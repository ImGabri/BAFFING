//! Listing price for items that are new to the game: a few percent under the
//! current lowest BIN instead of Coflnet's median-based price.
//!
//! Items from a fresh update lose value for weeks as players unlock them (the
//! Oxidized Pocket Lightning Rod averaged 40.3M on its release day,
//! 2026-12-08, and 23.9M nine days later), so a median of past sales sits
//! above what anyone pays now and the listing never sells. Data comes from
//! Coflnet's public, keyless API: the first day in an item's price history
//! gives its age, the active BIN list gives the lowest price.
//!
//! The same lookup also guards every other listing against going up under
//! the market ([`raise_to_market`]): Coflnet prices from median sales, which
//! lag a rising market, and 12% of listings (2026-12-15..21) were bought
//! within 5 minutes, usually by another sniper. When the cheapest comparable
//! BIN (same tag, rarity, stars and pet level) is above Coflnet's price, the
//! listing goes up 1% under it instead, at most 10% above Coflnet's price.
//! It only ever raises Coflnet's price.

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::Duration;

const API: &str = "https://sky.coflnet.com/api";
const TIMEOUT: Duration = Duration::from_secs(6);

/// Item tag → unix time of its first day of recorded sales.
static FIRST_SEEN: Lazy<Mutex<HashMap<String, i64>>> = Lazy::new(Default::default);
/// Our own player UUID without dashes, to skip our own listings.
static OWN_UUID: Lazy<Mutex<Option<String>>> = Lazy::new(Default::default);
/// Earliest time the next Coflnet request may go out (at most one a second,
/// even when Coflnet sends a burst of createAuction).
static NEXT_REQUEST: Lazy<Mutex<std::time::Instant>> =
    Lazy::new(|| Mutex::new(std::time::Instant::now()));

/// How far under the cheapest comparable BIN a listing goes (%).
pub const COMPARABLE_UNDERCUT_PERCENT: f64 = 1.0;
/// The comparable-BIN rule never lists more than this far above Coflnet (%).
pub const COMPARABLE_MAX_RAISE_PERCENT: u64 = 10;

/// Wait for this module's turn to call Coflnet (≤ 1 request a second).
async fn pace() {
    let wait = {
        let mut next = NEXT_REQUEST.lock();
        let now = std::time::Instant::now();
        let at = (*next).max(now);
        *next = at + Duration::from_millis(1_100);
        at - now
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent("frikadellen-baf")
        .build()
        .ok()
}

/// Whether the item's lowest BIN is a fair reference for this exact item.
/// Levelled pets and starred (dungeon-upgraded) items vary too much within
/// one tag.
pub fn lbin_applies(item_name: &str) -> bool {
    !item_name.contains("[Lvl") && !item_name.contains('✪')
}

/// Unix time of the first day in a price-history response.
fn first_day(history: &serde_json::Value) -> Option<i64> {
    let time = history.as_array()?.first()?.get("time")?.as_str()?;
    let day = chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S").ok()?;
    Some(day.and_utc().timestamp())
}

/// Lowest active BIN of a single item not listed by `own_uuid`.
fn lowest_foreign_bin(auctions: &serde_json::Value, own_uuid: Option<&str>) -> Option<u64> {
    auctions
        .as_array()?
        .iter()
        .filter(|a| a.get("bin").and_then(|b| b.as_bool()).unwrap_or(true))
        .filter(|a| a.get("count").and_then(|c| c.as_u64()).unwrap_or(1) == 1)
        .filter(|a| {
            let seller = a
                .get("auctioneerId")
                .and_then(|v| v.as_str())
                .map(|s| s.replace('-', ""));
            own_uuid.is_none() || seller.as_deref() != own_uuid
        })
        .filter_map(|a| a.get("startingBid").and_then(|v| v.as_u64()))
        .filter(|p| *p > 0)
        .min()
}

/// BIN listing fee: 1% under 10M, 2% under 100M, 2.5% above.
fn listing_fee(price: u64) -> u64 {
    if price < 10_000_000 {
        price / 100
    } else if price < 100_000_000 {
        price * 2 / 100
    } else {
        price * 25 / 1000
    }
}

/// Lowest price that still covers the buy price, the listing fee and the
/// 1% claim tax on sales over 1M.
pub fn break_even_price(buy_price: u64) -> u64 {
    proceeds_at_least(buy_price)
}

/// Lowest price whose proceeds after the listing fee and the 1% claim tax
/// (sales over 1M) are about `wanted`.
fn proceeds_at_least(wanted: u64) -> u64 {
    let mut price = wanted;
    for _ in 0..4 {
        let fee = listing_fee(price);
        let tax = if price > 1_000_000 { price / 100 } else { 0 };
        price = wanted + fee + tax;
    }
    price
}

/// The user's loss cap for a listing: at most this many percent of the buy
/// price lost after fees.
pub const MAX_LOSS_PERCENT: u64 = 5;
/// ... unless the item crashed: its lowest BIN is more than this many
/// percent under the buy price (an update made it cheaper), and then it is
/// sold at the market's price instead of sitting unsold.
pub const CRASH_PERCENT: u64 = 20;

/// Lowest listing price that loses at most [`MAX_LOSS_PERCENT`] of
/// `buy_price` after the listing fee and the claim tax.
pub fn max_loss_floor(buy_price: u64) -> u64 {
    proceeds_at_least(buy_price - buy_price * MAX_LOSS_PERCENT / 100)
}

/// Whether a price is more than [`CRASH_PERCENT`] under the buy price.
pub fn crashed(lbin: u64, buy_price: u64) -> bool {
    (lbin as u128) * 100 < (buy_price as u128) * (100 - CRASH_PERCENT) as u128
}

/// Whether an item lost its value since the buy: its lowest comparable BIN is
/// [`crashed`] (the user's rule). The BIN only lifts the loss floor. The item
/// is then listed at Coflnet's price, which knows its enchants and upgrades,
/// so a cheap bare copy can't drag an upgraded one down to its own price.
pub fn crash_confirmed(buy_price: u64, lbin: Option<u64>) -> bool {
    lbin.is_some_and(|l| crashed(l, buy_price))
}

/// Listing price under the user's loss cap: Coflnet's `price`, raised to
/// [`max_loss_floor`], except when `lbin` (if known) shows the item crashed
/// ([`crash_confirmed`]); then Coflnet's price as it is.
pub fn unprofitable_flip_price(price: u64, buy_price: u64, lbin: Option<u64>) -> u64 {
    if crash_confirmed(buy_price, lbin) {
        price
    } else {
        price.max(max_loss_floor(buy_price))
    }
}

/// `lbin` minus `undercut_percent`, rounded down to a tidy number the way
/// players price (to 1,000 over 1M, else to 10), never below `floor`.
pub fn undercut_price(lbin: u64, undercut_percent: f64, floor: u64) -> u64 {
    let raw = (lbin as f64 * (1.0 - undercut_percent / 100.0)).floor() as u64;
    let step = if raw > 1_000_000 { 1_000 } else { 10 };
    let tidy = raw / step * step;
    tidy.max(floor)
}

async fn own_uuid(client: &reqwest::Client, ingame_name: &str) -> Option<String> {
    if let Some(uuid) = OWN_UUID.lock().clone() {
        return Some(uuid);
    }
    let url = format!(
        "https://api.mojang.com/users/profiles/minecraft/{}",
        ingame_name
    );
    let json: serde_json::Value = client.get(&url).send().await.ok()?.json().await.ok()?;
    let id = json.get("id")?.as_str()?.to_string();
    *OWN_UUID.lock() = Some(id.clone());
    Some(id)
}

async fn age_days(client: &reqwest::Client, tag: &str) -> Option<i64> {
    let cached = FIRST_SEEN.lock().get(tag).copied();
    let first = match cached {
        Some(t) => t,
        None => {
            let url = format!("{}/item/price/{}/history/full", API, tag);
            let json: serde_json::Value = client.get(&url).send().await.ok()?.json().await.ok()?;
            let t = first_day(&json)?;
            FIRST_SEEN.lock().insert(tag.to_string(), t);
            t
        }
    };
    Some((chrono::Utc::now().timestamp() - first) / 86_400)
}

/// For an item at most `max_age_days` old, its lowest BIN from other sellers
/// and its age in days. `None` when the item is older or anything fails, in
/// which case the caller keeps Coflnet's price.
pub async fn new_item_lbin(tag: &str, ingame_name: &str, max_age_days: u64) -> Option<(u64, i64)> {
    if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let client = client()?;
    if !FIRST_SEEN.lock().contains_key(tag) {
        pace().await;
    }
    let age = age_days(&client, tag).await?;
    if age > max_age_days as i64 {
        return None;
    }
    Some((foreign_lbin(&client, tag, ingame_name).await?, age))
}

/// The lowest BIN of a single item of `tag` from other sellers, any age.
/// `None` when anything fails.
pub async fn lowest_bin(tag: &str, ingame_name: &str) -> Option<u64> {
    if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let client = client()?;
    foreign_lbin(&client, tag, ingame_name).await
}

async fn foreign_lbin(client: &reqwest::Client, tag: &str, ingame_name: &str) -> Option<u64> {
    let own = own_uuid(client, ingame_name).await;
    let url = format!("{}/auctions/tag/{}/active/bin", API, tag);
    pace().await;
    let json: serde_json::Value = client.get(&url).send().await.ok()?.json().await.ok()?;
    lowest_foreign_bin(&json, own.as_deref())
}

// ── Comparable-BIN check for every listing ──────────────────

/// What makes two listings of one tag the same item for pricing: dungeon
/// stars, master stars, pet level and a pet skin (✦).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Variant {
    stars: usize,
    master_stars: u32,
    pet_level: Option<u32>,
    skinned: bool,
}

impl Variant {
    fn of(name: &str) -> Self {
        let name = crate::utils::remove_minecraft_colors(name);
        let master_stars = name
            .chars()
            .filter_map(|c| match c {
                '➊' => Some(1),
                '➋' => Some(2),
                '➌' => Some(3),
                '➍' => Some(4),
                '➎' => Some(5),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let pet_level = name
            .split_once("[Lvl ")
            .and_then(|(_, rest)| rest.split_once(']'))
            .and_then(|(lvl, _)| lvl.trim().parse().ok());
        Variant {
            stars: name.matches('✪').count(),
            master_stars,
            pet_level,
            skinned: name.contains('✦'),
        }
    }
}

/// Tags whose items differ in ways the tag doesn't show (which enchant,
/// which potion, rune level, the price paid into a Midas weapon): their
/// lowest BIN says nothing about this one item.
fn tag_is_comparable(tag: &str) -> bool {
    const MIXED: &[&str] = &[
        "ENCHANTED_BOOK",
        "POTION",
        "SPLASH_POTION",
        "ATTRIBUTE_SHARD",
        "NEW_YEAR_CAKE",
        "NEW_YEAR_CAKE_BAG",
        "MIDAS_SWORD",
        "MIDAS_STAFF",
        "STARRED_MIDAS_SWORD",
        "STARRED_MIDAS_STAFF",
        "PET",
    ];
    !tag.is_empty()
        && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !MIXED.contains(&tag)
        && !tag.contains("RUNE")
}

/// Rarity of an item from its rarity lore line ("§6§lLEGENDARY SWORD",
/// "§d§l§ka§r §d§lMYTHIC CHESTPLATE §d§l§ka"), as Coflnet's `Rarity` filter
/// spells it. Only the last two non-empty lines are read.
pub fn rarity_from_lore(lore: &[String]) -> Option<&'static str> {
    const RARITIES: &[(&str, &str)] = &[
        ("VERY SPECIAL", "VERY_SPECIAL"),
        ("SPECIAL", "SPECIAL"),
        ("DIVINE", "DIVINE"),
        ("MYTHIC", "MYTHIC"),
        ("LEGENDARY", "LEGENDARY"),
        ("EPIC", "EPIC"),
        ("UNCOMMON", "UNCOMMON"),
        ("RARE", "RARE"),
        ("COMMON", "COMMON"),
    ];
    lore.iter()
        .rev()
        .map(|l| crate::utils::remove_minecraft_colors(l))
        .filter(|l| !l.trim().is_empty())
        .take(2)
        .find_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            RARITIES.iter().find_map(|(word, api)| {
                let parts: Vec<&str> = word.split(' ').collect();
                words
                    .windows(parts.len())
                    .any(|w| w == parts.as_slice())
                    .then_some(*api)
            })
        })
}

/// Tag and rarity of the single item at `slot` (mineflayer numbering) of
/// the cached inventory JSON, when the comparable-BIN check can price it.
/// Stacks, generic tags and items without a rarity line are left out.
pub fn comparable_inputs(inventory_json: &str, slot: u64) -> Option<(String, String)> {
    let inv: serde_json::Value = serde_json::from_str(inventory_json).ok()?;
    let item = inv.get("slots")?.as_array()?.get(slot as usize)?;
    if item.get("count").and_then(|c| c.as_u64()).unwrap_or(1) != 1 {
        return None;
    }
    let tag = item.get("tag")?.as_str()?;
    if !tag_is_comparable(tag) {
        return None;
    }
    let lore: Vec<String> = item
        .get("lore")?
        .as_array()?
        .iter()
        .filter_map(|l| l.as_str().map(str::to_string))
        .collect();
    let rarity = rarity_from_lore(&lore)?;
    Some((tag.to_string(), rarity.to_string()))
}

/// Cheapest single-item BIN not listed by `own_uuid` with the same rarity
/// and [`Variant`] as `want`.
fn lowest_comparable_bin(
    auctions: &serde_json::Value,
    own_uuid: Option<&str>,
    rarity: &str,
    want: &Variant,
) -> Option<u64> {
    let same: Vec<serde_json::Value> = auctions
        .as_array()?
        .iter()
        .filter(|a| {
            a.get("tier")
                .and_then(|t| t.as_str())
                .is_none_or(|t| t.eq_ignore_ascii_case(rarity))
        })
        .filter(|a| {
            a.get("itemName")
                .and_then(|n| n.as_str())
                .is_some_and(|n| Variant::of(n) == *want)
        })
        .cloned()
        .collect();
    lowest_foreign_bin(&serde_json::Value::Array(same), own_uuid)
}

/// Coflnet's price, raised to 1% under `comparable_lbin` when that is
/// higher, but never more than 10% above Coflnet's price. Never lower.
pub fn market_price(coflnet_price: u64, comparable_lbin: u64) -> u64 {
    let under = undercut_price(comparable_lbin, COMPARABLE_UNDERCUT_PERCENT, 0);
    let cap = coflnet_price.saturating_add(coflnet_price * COMPARABLE_MAX_RAISE_PERCENT / 100);
    under.min(cap).max(coflnet_price)
}

/// Lowest BIN of the same tag, rarity, stars, pet level and skin from other
/// sellers. `None` on master-starred items (Coflnet counts their stars its
/// own way) and on any failure.
pub async fn comparable_lbin(
    tag: &str,
    item_name: &str,
    rarity: &str,
    ingame_name: &str,
) -> Option<u64> {
    if !tag_is_comparable(tag) || !rarity.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
        return None;
    }
    let want = Variant::of(item_name);
    if want.master_stars > 0 {
        return None;
    }
    let client = client()?;
    let own = own_uuid(&client, ingame_name).await;
    let mut url = format!("{}/auctions/tag/{}/active/bin?Rarity={}", API, tag, rarity);
    if want.stars > 0 {
        url.push_str(&format!("&Stars={}", want.stars));
    }
    if let Some(level) = want.pet_level {
        url.push_str(&format!("&PetLevel={}", level));
    }
    pace().await;
    let json: serde_json::Value = client.get(&url).send().await.ok()?.json().await.ok()?;
    lowest_comparable_bin(&json, own.as_deref(), rarity, &want)
}

/// The price to list `item_name` at: Coflnet's `price`, raised by
/// [`market_price`] when the cheapest comparable BIN is higher. A failed
/// lookup keeps Coflnet's price.
pub async fn raise_to_market(
    price: u64,
    tag: &str,
    rarity: &str,
    item_name: &str,
    ingame_name: &str,
) -> u64 {
    let Some(lbin) = comparable_lbin(tag, item_name, rarity, ingame_name).await else {
        return price;
    };
    let raised = market_price(price, lbin);
    if raised > price {
        tracing::info!(
            "[createAuction] {} listed at {} instead of Coflnet's {}: cheapest comparable BIN ({} {}) is {}",
            item_name, raised, price, rarity, tag, lbin
        );
    }
    raised
}

/// `price`, held to the user's loss cap when it is under `buy_price`'s
/// [`max_loss_floor`]: see [`unprofitable_flip_price`]. `None` = no usable
/// buy price, keep `price`.
pub async fn loss_capped_price(
    price: u64,
    buy_price: Option<u64>,
    comparable: Option<&(String, String)>,
    item_name: &str,
    ingame_name: &str,
) -> u64 {
    let Some(buy_price) = buy_price.filter(|b| price < max_loss_floor(*b)) else {
        return price;
    };
    let lbin = match comparable {
        Some((tag, rarity)) => comparable_lbin(tag, item_name, rarity, ingame_name).await,
        None => None,
    };
    let capped = unprofitable_flip_price(price, buy_price, lbin);
    tracing::info!(
        "[createAuction] Loss cap: {} listed at {} instead of {} (bought {}, lowest comparable BIN {:?}{})",
        item_name,
        capped,
        price,
        buy_price,
        lbin,
        if capped == price { ", crashed: no floor" } else { "" }
    );
    capped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_comes_from_the_first_history_day() {
        let h = serde_json::json!([
            {"min": 1.0, "time": "2026-12-08T00:00:00"},
            {"min": 2.0, "time": "2026-12-17T00:00:00"}
        ]);
        assert_eq!(first_day(&h), Some(1_796_688_000));
        assert_eq!(first_day(&serde_json::json!([])), None);
    }

    #[test]
    fn own_listings_and_stacks_are_skipped() {
        let a = serde_json::json!([
            {"startingBid": 20_000_000, "count": 1, "bin": true, "auctioneerId": "abcd"},
            {"startingBid": 24_490_000, "count": 1, "bin": true, "auctioneerId": "ef01"},
            {"startingBid": 10_000_000, "count": 4, "bin": true, "auctioneerId": "ef02"},
            {"startingBid": 26_000_000, "count": 1, "bin": true, "auctioneerId": "ef03"}
        ]);
        assert_eq!(lowest_foreign_bin(&a, Some("abcd")), Some(24_490_000));
        assert_eq!(lowest_foreign_bin(&a, None), Some(20_000_000));
    }

    #[test]
    fn unprofitable_flips_list_at_most_five_percent_under_cost_unless_crashed() {
        // 10M buy: keep >= 9.5M after the 2% fee and 1% tax.
        let floor = max_loss_floor(10_000_000);
        let proceeds = floor - listing_fee(floor) - floor / 100;
        assert!((9_490_000..=9_510_000).contains(&proceeds), "{floor} -> {proceeds}");
        assert!(floor < break_even_price(10_000_000));
        // Coflnet says 8M: raised to the floor.
        assert_eq!(unprofitable_flip_price(8_000_000, 10_000_000, None), floor);
        assert_eq!(unprofitable_flip_price(8_000_000, 10_000_000, Some(9_000_000)), floor);
        // Coflnet above the floor: kept.
        assert_eq!(unprofitable_flip_price(11_000_000, 10_000_000, None), 11_000_000);
        // Crashed (lowest BIN more than 20% under the buy): Coflnet's price.
        assert!(crashed(7_900_000, 10_000_000));
        assert!(!crashed(8_000_000, 10_000_000));
        assert_eq!(unprofitable_flip_price(7_500_000, 10_000_000, Some(7_900_000)), 7_500_000);
        // Coflnet still values it higher: its price, not the lowest BIN's.
        assert_eq!(unprofitable_flip_price(8_500_000, 10_000_000, Some(7_900_000)), 8_500_000);
    }

    #[test]
    fn price_is_undercut_tidied_and_floored() {
        assert_eq!(undercut_price(24_490_000, 5.0, 0), 23_265_000);
        assert_eq!(undercut_price(24_490_000, 5.0, 24_000_000), 24_000_000);
        assert_eq!(undercut_price(51_234, 5.0, 0), 48_670);
        let be = break_even_price(23_999_980);
        // 2% listing fee + 1% claim tax on a ~24.7M price
        assert!(be > 24_700_000 && be < 24_800_000, "{be}");
    }

    #[test]
    fn comparable_price_only_raises_and_is_capped() {
        // Market above Coflnet: 1% under the cheapest comparable BIN.
        assert_eq!(market_price(30_000_000, 31_000_000), 30_690_000);
        // Far above: capped at +10%.
        assert_eq!(market_price(30_000_000, 60_000_000), 33_000_000);
        // Market below Coflnet: Coflnet's price stays.
        assert_eq!(market_price(30_000_000, 20_000_000), 30_000_000);
        // Within 1%: never under Coflnet.
        assert_eq!(market_price(30_000_000, 30_100_000), 30_000_000);
    }

    #[test]
    fn rarity_comes_from_the_rarity_line() {
        let lore = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            rarity_from_lore(&lore(&["§7Damage: §c+100", "", "§6§lLEGENDARY DUNGEON SWORD"])),
            Some("LEGENDARY")
        );
        assert_eq!(
            rarity_from_lore(&lore(&["§d§l§ka§r §d§lMYTHIC CHESTPLATE §d§l§ka"])),
            Some("MYTHIC")
        );
        assert_eq!(rarity_from_lore(&lore(&["§9§lUNCOMMON"])), Some("UNCOMMON"));
        assert_eq!(rarity_from_lore(&lore(&["§c§lVERY SPECIAL"])), Some("VERY_SPECIAL"));
        assert_eq!(rarity_from_lore(&lore(&["§7Rare items drop here", "§8Nothing"])), None);
    }

    #[test]
    fn comparable_listings_match_stars_level_and_skin() {
        let a = serde_json::json!([
            {"startingBid": 20_000_000, "count": 1, "bin": true, "auctioneerId": "own", "tier": "MYTHIC", "itemName": "Heroic Hyperion ✪✪✪✪✪"},
            {"startingBid": 21_000_000, "count": 1, "bin": true, "auctioneerId": "b", "tier": "MYTHIC", "itemName": "Heroic Hyperion ✪✪✪✪"},
            {"startingBid": 22_000_000, "count": 1, "bin": true, "auctioneerId": "c", "tier": "LEGENDARY", "itemName": "Hyperion ✪✪✪✪✪"},
            {"startingBid": 23_000_000, "count": 1, "bin": true, "auctioneerId": "d", "tier": "MYTHIC", "itemName": "Hyperion ✪✪✪✪✪➊"},
            {"startingBid": 24_000_000, "count": 1, "bin": true, "auctioneerId": "e", "tier": "MYTHIC", "itemName": "Suspicious Hyperion ✪✪✪✪✪"}
        ]);
        let want = Variant::of("Withered Hyperion ✪✪✪✪✪");
        assert_eq!(lowest_comparable_bin(&a, Some("own"), "MYTHIC", &want), Some(24_000_000));
        let pets = serde_json::json!([
            {"startingBid": 5_000_000, "count": 1, "bin": true, "auctioneerId": "b", "tier": "LEGENDARY", "itemName": "[Lvl 100] Baby Yeti ✦"},
            {"startingBid": 6_000_000, "count": 1, "bin": true, "auctioneerId": "c", "tier": "LEGENDARY", "itemName": "[Lvl 99] Baby Yeti"},
            {"startingBid": 7_000_000, "count": 1, "bin": true, "auctioneerId": "d", "tier": "LEGENDARY", "itemName": "[Lvl 100] Baby Yeti"}
        ]);
        let want = Variant::of("[Lvl 100] Baby Yeti");
        assert_eq!(want.pet_level, Some(100));
        assert_eq!(lowest_comparable_bin(&pets, None, "LEGENDARY", &want), Some(7_000_000));
    }

    #[test]
    fn comparable_inputs_skip_stacks_and_mixed_tags() {
        let inv = serde_json::json!({"slots": [
            null,
            {"count": 1, "tag": "HYPERION", "lore": ["§7x", "§d§lMYTHIC DUNGEON SWORD"]},
            {"count": 3, "tag": "HYPERION", "lore": ["§d§lMYTHIC DUNGEON SWORD"]},
            {"count": 1, "tag": "ENCHANTED_BOOK", "lore": ["§9§lUNCOMMON"]},
            {"count": 1, "tag": "RUNE", "lore": ["§5§lEPIC"]},
            {"count": 1, "tag": "PET_BABY_YETI", "lore": ["§6§lLEGENDARY"]}
        ]})
        .to_string();
        assert_eq!(
            comparable_inputs(&inv, 1),
            Some(("HYPERION".to_string(), "MYTHIC".to_string()))
        );
        assert_eq!(comparable_inputs(&inv, 0), None);
        assert_eq!(comparable_inputs(&inv, 2), None);
        assert_eq!(comparable_inputs(&inv, 3), None);
        assert_eq!(comparable_inputs(&inv, 4), None);
        assert!(comparable_inputs(&inv, 5).is_some());
    }

    #[test]
    fn pets_and_starred_items_keep_coflnet_price() {
        assert!(lbin_applies("Oxidized Pocket Lightning Rod"));
        assert!(!lbin_applies("[Lvl 100] Copper Golem"));
        assert!(!lbin_applies("Wolfhound Helmet ✪✪✪✪✪"));
    }
}
