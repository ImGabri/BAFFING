//! Which inventory item an AH listing is for, and which listing wins.
//!
//! * **Identity.** Coflnet's createAuction names a slot, but items move
//!   between its message and the listing. On 2026-12-19 the slot held another
//!   item by then: a 29.0M helmet went up at a Tiger's 47.0M. A listing is
//!   therefore resolved by item uuid, then by exact name ([`resolve_listing`]),
//!   and not made at all when neither is found.
//! * **Precedence.** A cancel or listing asked for in the web panel (the
//!   relist service uses it too) holds back Coflnet's own listing of that
//!   item for [`MANUAL_HOLD`], which used to go up first at another price
//!   (17 of 104 panel listings). The held listing is only delayed, never
//!   dropped, so an item the panel gave up on still gets listed.
//! * **Price.** Whatever asked for a listing: [`too_dear`] refuses a price that
//!   can't be right. On 2026-12-28 fifteen Golemhearts worth 4M went up for 69M,
//!   937M and 12,656M, because a script named the price of the stack and the bot
//!   took it for the price of one: 341M of listing fees. Coflnet names the price
//!   of the stack too (2027-01-01: 24 Berberis Bunches worth 4.5M went up at
//!   107.8M), so [`price_for_all`] settles what its price is for. A good refused at
//!   Coflnet's price stays out of the inventory sent to Coflnet for
//!   [`REFUSED_KEEP`], else it is asked for again and again before the others.
//! * **Fresh claims.** Notes the last createAuction per item, so a claimed
//!   flip Coflnet hasn't asked to list yet triggers one inventory request.

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::time::{Duration, Instant};

// ── Identity ─────────────────────────────────────────────────

/// One stack in the player's inventory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldItem {
    /// Mineflayer inventory slot (9-44).
    pub slot: usize,
    /// Display name, colour codes allowed.
    pub name: Option<String>,
    /// SkyBlock item uuid; stackable items have none.
    pub uuid: Option<String>,
    pub count: i64,
}

/// Whether Coflnet's item id is an item uuid. Items without one come with
/// their bare tag instead ("RUNE", "GOLD_GIFT").
pub fn is_item_uuid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

/// The item uuid in an item's custom data (with or without the old
/// "ExtraAttributes" level).
pub fn uuid_in_custom_data(data: &serde_json::Value) -> Option<String> {
    data.get("ExtraAttributes")
        .and_then(|e| e.get("uuid"))
        .or_else(|| data.get("uuid"))
        .and_then(|u| u.as_str())
        .map(str::to_string)
}

/// The player's items in the bot's cached inventory JSON.
pub fn held_items(inventory_json: &str) -> Vec<HeldItem> {
    let Ok(inv) = serde_json::from_str::<serde_json::Value>(inventory_json) else {
        return Vec::new();
    };
    let Some(slots) = inv.get("slots").and_then(|s| s.as_array()) else {
        return Vec::new();
    };
    slots
        .iter()
        .enumerate()
        .filter(|(i, it)| (9..=44).contains(i) && it.is_object())
        .map(|(slot, it)| HeldItem {
            slot,
            name: it
                .get("displayName")
                .and_then(|n| n.as_str())
                .map(str::to_string),
            uuid: it
                .get("nbt")
                .and_then(|n| n.get("minecraft:custom_data"))
                .and_then(|cd| {
                    cd.get("nbt")
                        .and_then(uuid_in_custom_data)
                        .or_else(|| uuid_in_custom_data(cd))
                }),
            count: it.get("count").and_then(|c| c.as_i64()).unwrap_or(1),
        })
        .collect()
}

/// The held item a listing is for: the one with the listing's uuid; without a
/// (readable) uuid the one in the given slot if its name is exactly the
/// listing's, else the first with exactly that name. `None` = not held, or
/// not certain: don't list.
pub fn resolve_listing<'a>(
    held: &'a [HeldItem],
    item_name: &str,
    slot: Option<u64>,
    item_id: Option<&str>,
) -> Option<&'a HeldItem> {
    if let Some(id) = item_id.filter(|i| is_item_uuid(i)) {
        let found = held
            .iter()
            .find(|h| h.uuid.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(id)));
        // Uuids are readable and this one isn't here: already listed or gone.
        // A same-named copy is a different item with its own price.
        if found.is_some() || held.iter().any(|h| h.uuid.is_some()) {
            return found;
        }
    }
    let wanted = crate::challenge::item_key(item_name);
    if wanted.is_empty() {
        return None;
    }
    let same = |h: &&HeldItem| {
        h.name
            .as_deref()
            .is_some_and(|n| crate::challenge::item_key(n) == wanted)
    };
    held.iter()
        .filter(|h| slot == Some(h.slot as u64))
        .find(same)
        .or_else(|| held.iter().find(same))
}

/// The item a panel listing means: the one in `slot`, if its name is
/// `item_name` apart from decoration (Coflnet names, which the relist service
/// sends, can lack stars the item has).
pub fn panel_item<'a>(held: &'a [HeldItem], item_name: &str, slot: u64) -> Option<&'a HeldItem> {
    let wanted = name_key(item_name);
    held.iter().find(|h| {
        h.slot as u64 == slot
            && !wanted.is_empty()
            && h.name.as_deref().is_some_and(|n| name_key(n) == wanted)
    })
}

/// Whether `name` starts with a stack count ("3x "): its price is for the
/// whole stack.
pub fn has_count_prefix(name: &str) -> bool {
    let clean = crate::utils::remove_minecraft_colors(name);
    clean
        .trim()
        .split_once("x ")
        .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

// ── Prices that can't be right ───────────────────────────────

/// Nothing is listed above this. The owner never buys over 1.1B.
pub const MAX_LIST_PRICE: u64 = 1_500_000_000;
/// Nor above this many times what it cost or was expected to bring.
const MAX_TIMES_WORTH: u64 = 3;
/// Cheaper listings may be: a wrong one costs 400,000 coins at most.
const WORTH_COUNTS_FROM: u64 = 20_000_000;

/// Why a stack must not go up at `price` for all of it, None = it may. `worth` =
/// `ah_ledger::worth` of it, None for crafted and for unknown goods.
pub fn too_dear(price: u64, worth: Option<u64>) -> Option<String> {
    if price > MAX_LIST_PRICE {
        return Some(format!("nothing goes up above {MAX_LIST_PRICE}"));
    }
    worth
        .filter(|w| price > WORTH_COUNTS_FROM && price > w.saturating_mul(MAX_TIMES_WORTH))
        .map(|w| format!("over {MAX_TIMES_WORTH} times the {w} it cost or should bring"))
}

/// Coflnet's `price` for a stack of `count` as one for all of it. Its message doesn't
/// say whether the price is for all or for each: the reading closer to the stack's
/// `worth` counts, in times, not in coins. Without a worth it is for all of them, as
/// all three were that it named for a stack so far (2026-12-27 to 2027-01-01).
pub fn price_for_all(price: u64, count: u32, worth: Option<u64>) -> u64 {
    let each = price.saturating_mul(count.into());
    let square = |a: u64, b: u64| u128::from(a) * u128::from(b);
    if worth.is_some_and(|w| square(w, w) > square(price, each)) {
        each
    } else {
        price
    }
}

// ── Goods refused at Coflnet's price ─────────────────────────

/// How long such a good is left out of what Coflnet gets to see. Coflnet asks for the
/// first good that isn't listed about every 20 s, and the ones behind it wait.
pub const REFUSED_KEEP: Duration = Duration::from_secs(30 * 60);
/// ([`listing_key`], until when).
static REFUSED: Lazy<Mutex<Vec<(String, Instant)>>> = Lazy::new(Default::default);

/// Coflnet's price for this item can't be right.
pub fn note_refused(item_name: &str, item_id: Option<&str>) {
    let key = listing_key(item_name, item_id);
    let now = Instant::now();
    let mut refused = REFUSED.lock();
    refused.retain(|(k, until)| *k != key && *until > now);
    refused.push((key, now + REFUSED_KEEP));
}

/// The bot's cached inventory JSON as Coflnet gets it: the slots of refused goods
/// are empty.
pub fn without_refused(inventory_json: String) -> String {
    hide_refused(inventory_json, Instant::now())
}

fn hide_refused(inventory_json: String, now: Instant) -> String {
    let refused: Vec<String> = {
        let refused = REFUSED.lock();
        let live = refused.iter().filter(|(_, until)| *until > now);
        live.map(|(key, _)| key.clone()).collect()
    };
    let hidden: Vec<HeldItem> = if refused.is_empty() {
        Vec::new()
    } else {
        let mut held = held_items(&inventory_json);
        held.retain(|h| {
            let name = h.name.as_deref().unwrap_or_default();
            refused.contains(&listing_key(name, h.uuid.as_deref())) || refused.contains(&name_key(name))
        });
        held
    };
    if hidden.is_empty() {
        return inventory_json;
    }
    let Ok(mut inventory) = serde_json::from_str::<serde_json::Value>(&inventory_json) else {
        return inventory_json;
    };
    for item in hidden {
        inventory["slots"][item.slot] = serde_json::Value::Null;
    }
    inventory.to_string()
}

// ── Panel listings before Coflnet's ──────────────────────────

/// How long after a panel cancel or listing Coflnet's listing of the same
/// item waits. The relist service cancels and lists within about 40 s and
/// repeats a failed listing a minute later, which starts a new hold.
pub const MANUAL_HOLD: Duration = Duration::from_secs(90);
/// Expired holds are kept this long, so a cancel that waited in the queue
/// can still be renewed when it goes through.
const HOLD_KEEP: Duration = Duration::from_secs(300);

/// (item uuid or [`name_key`], hold end).
static HOLDS: Lazy<Mutex<Vec<(String, Instant)>>> = Lazy::new(Default::default);
/// Items whose held listing is already waiting to be queued again.
static DEFERRED: Lazy<Mutex<Vec<String>>> = Lazy::new(Default::default);

/// Name without markers, stars, reforge symbols and punctuation.
fn name_key(name: &str) -> String {
    crate::auction_ownership::normalize_item_name(&crate::challenge::item_key(name))
}

/// What a listing is held under: its uuid, else its name.
fn listing_key(item_name: &str, item_id: Option<&str>) -> String {
    match item_id.filter(|i| is_item_uuid(i)) {
        Some(id) => id.to_ascii_lowercase(),
        None => name_key(item_name),
    }
}

fn hold(key: String) {
    if key.is_empty() {
        return;
    }
    let now = Instant::now();
    let mut holds = HOLDS.lock();
    holds.retain(|(k, until)| *k != key && now.saturating_duration_since(*until) < HOLD_KEEP);
    holds.push((key, now + MANUAL_HOLD));
}

/// The panel asked to cancel an auction. Its uuid isn't known here, so every
/// item of that name is held.
pub fn note_panel_cancel(item_name: &str) {
    hold(name_key(item_name));
}

/// An auction was cancelled: renew the hold if the panel asked for it.
pub fn note_cancelled(item_name: &str) {
    let key = name_key(item_name);
    let asked = HOLDS.lock().iter().any(|(k, _)| *k == key);
    if asked {
        hold(key);
    }
}

/// The panel asked to list an item, or that listing is starting now.
pub fn note_panel_listing(item_name: &str, item_id: Option<&str>) {
    hold(listing_key(item_name, item_id));
}

/// How much longer Coflnet's listing of this item has to wait.
pub fn hold_left(item_name: &str, item_id: Option<&str>) -> Option<Duration> {
    let (by_name, by_id) = (name_key(item_name), listing_key(item_name, item_id));
    let now = Instant::now();
    HOLDS
        .lock()
        .iter()
        .filter(|(k, until)| (*k == by_name || *k == by_id) && *until > now)
        .map(|(_, until)| *until - now)
        .max()
}

/// Reserve the one delayed listing this item may have; false if one is
/// already waiting. Released by [`end_deferral`].
pub fn start_deferral(item_name: &str, item_id: Option<&str>) -> bool {
    let key = listing_key(item_name, item_id);
    let mut deferred = DEFERRED.lock();
    if deferred.contains(&key) {
        return false;
    }
    deferred.push(key);
    true
}

pub fn end_deferral(item_name: &str, item_id: Option<&str>) {
    let key = listing_key(item_name, item_id);
    DEFERRED.lock().retain(|k| *k != key);
}

// ── Claimed flips Coflnet hasn't asked to list ───────────────

/// How long after "You claimed ..." Coflnet gets to send createAuction by
/// itself (normally about 2 s after it reads the inventory).
pub const CLAIM_LISTING_GRACE: Duration = Duration::from_secs(15);

/// ([`name_key`], when) of recent createAuction messages.
static CREATE_AUCTIONS: Lazy<Mutex<Vec<(String, Instant)>>> = Lazy::new(Default::default);
static LAST_CLAIM_REQUEST: Lazy<Mutex<Option<Instant>>> = Lazy::new(Default::default);

/// The item of a "You claimed <item> from <seller>'s auction!" chat line.
pub fn claimed_item(clean_chat: &str) -> Option<&str> {
    let rest = clean_chat.trim().strip_prefix("You claimed ")?;
    let (item, _) = rest.strip_suffix("'s auction!")?.rsplit_once(" from ")?;
    let item = item.trim();
    (!item.is_empty()).then_some(item)
}

/// Coflnet asked to list this item.
pub fn note_create_auction(item_name: &str) {
    let mut seen = CREATE_AUCTIONS.lock();
    seen.retain(|(_, at)| at.elapsed() < HOLD_KEEP);
    seen.push((name_key(item_name), Instant::now()));
}

/// Whether to ask Coflnet to read the inventory for an item claimed at
/// `claimed_at`: not if it has asked to list it since, nor if another claim's
/// request has gone out since. A `true` counts as that request.
pub fn needs_listing_request(item_name: &str, claimed_at: Instant) -> bool {
    let key = name_key(item_name);
    let asked = CREATE_AUCTIONS
        .lock()
        .iter()
        .any(|(k, at)| *k == key && *at >= claimed_at);
    if asked {
        return false;
    }
    let mut last = LAST_CLAIM_REQUEST.lock();
    if last.is_some_and(|at| at >= claimed_at) {
        return false;
    }
    *last = Some(Instant::now());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELMET: &str = "0d703744-71f6-4932-aa7b-6ee092b36dd1";
    const TIGER: &str = "1d703744-71f6-4932-aa7b-6ee092b36dd2";

    fn item(slot: usize, name: &str, uuid: Option<&str>) -> HeldItem {
        HeldItem {
            slot,
            name: Some(name.to_string()),
            uuid: uuid.map(str::to_string),
            count: 1,
        }
    }

    fn slot_of(held: &[HeldItem], name: &str, slot: u64, id: Option<&str>) -> Option<usize> {
        resolve_listing(held, name, Some(slot), id).map(|h| h.slot)
    }

    #[test]
    fn a_listing_never_takes_another_item() {
        // 2026-12-19: the Tiger's slot held the helmet by then.
        let held = [item(36, "§6Mantid Helianthus Helmet", Some(HELMET))];
        assert_eq!(slot_of(&held, "[Lvl 100] Tiger", 36, Some(TIGER)), None);
        assert_eq!(slot_of(&held, "[Lvl 100] Tiger", 36, None), None);
        // A same-named copy with another uuid is not the item either.
        let held = [item(36, "[Lvl 100] Tiger", Some(HELMET))];
        assert_eq!(slot_of(&held, "[Lvl 100] Tiger", 36, Some(TIGER)), None);
        assert_eq!(slot_of(&[], "[Lvl 100] Tiger", 36, Some(TIGER)), None);
    }

    #[test]
    fn a_moved_item_is_listed_from_where_it_is() {
        let held = [
            item(20, "[Lvl 100] Tiger", Some(TIGER)),
            item(36, "Mantid Helianthus Helmet", Some(HELMET)),
        ];
        // Coflnet's name markers don't matter.
        assert_eq!(slot_of(&held, "[Lvl 100] Tiger!", 36, Some(TIGER)), Some(20));
        assert_eq!(slot_of(&held, "[Lvl 100] Tiger-us", 36, None), Some(20));
    }

    #[test]
    fn items_without_a_uuid_go_by_exact_name() {
        let held = [
            item(12, "◆ Enchant Rune II", None),
            item(13, "◆ Enchant Rune III", None),
            item(43, "§7◆ Enchant Rune III", None),
        ];
        assert_eq!(slot_of(&held, "◆ Enchant Rune III", 43, Some("RUNE")), Some(43));
        assert_eq!(slot_of(&held, "◆ Enchant Rune III", 12, Some("RUNE")), Some(13));
        assert_eq!(slot_of(&held, "◆ Enchant Rune", 12, Some("RUNE")), None);
        // No uuid readable at all: the exact name decides.
        assert_eq!(slot_of(&held, "◆ Enchant Rune II", 12, Some(TIGER)), Some(12));
        assert_eq!(slot_of(&held, "", 12, None), None);
        assert!(!is_item_uuid("RUNE") && is_item_uuid(TIGER));
    }

    #[test]
    fn inventory_json_gives_names_uuids_and_counts() {
        let mut slots = vec![serde_json::Value::Null; 46];
        slots[10] = serde_json::json!({"displayName": "A", "count": 1,
            "nbt": {"minecraft:custom_data": {"nbt": {"ExtraAttributes": {"uuid": HELMET}}}}});
        slots[11] = serde_json::json!({"displayName": "B", "count": 1,
            "nbt": {"minecraft:custom_data": {"id": "PET", "uuid": TIGER}}});
        slots[12] = serde_json::json!({"displayName": "C", "count": 5, "nbt": null});
        let held = held_items(&serde_json::json!({ "slots": slots }).to_string());
        assert_eq!(held.len(), 3);
        assert_eq!(held[0], item(10, "A", Some(HELMET)));
        assert_eq!(held[1], item(11, "B", Some(TIGER)));
        assert_eq!((held[2].slot, held[2].count, &held[2].uuid), (12, 5, &None));
        assert!(held_items("not json").is_empty());
    }

    #[test]
    fn a_panel_listing_may_leave_out_the_stars() {
        let held = [item(30, "Glowstone Gauntlet ✪✪✪✪✪", Some(HELMET))];
        assert!(panel_item(&held, "Glowstone Gauntlet ", 30).is_some());
        assert!(panel_item(&held, "Glowstone Gauntlet", 31).is_none());
        assert!(panel_item(&held, "Magma Gauntlet", 30).is_none());
    }

    #[test]
    fn panel_actions_hold_back_coflnets_listing() {
        const ID: &str = "2d703744-71f6-4932-aa7b-6ee092b36dd3";
        assert_eq!(hold_left("Hold Test Sword", Some(ID)), None);
        note_cancelled("Hold Test Sword");
        assert_eq!(hold_left("Hold Test Sword", Some(ID)), None);
        // A cancel holds the name, whatever stars or marker it carries.
        note_panel_cancel("Hold Test Sword");
        assert!(hold_left("Hold Test Sword ✪✪✪!", Some(ID)).is_some_and(|d| d <= MANUAL_HOLD));
        // A listing with a uuid holds only that copy.
        note_panel_listing("Hold Test Bow", Some(ID));
        assert!(hold_left("Hold Test Bow", Some(ID)).is_some());
        assert_eq!(hold_left("Hold Test Bow", Some(HELMET)), None);
        assert_eq!(hold_left("Hold Test Bow", None), None);
        // One delayed listing per item.
        assert!(start_deferral("Hold Test Bow", Some(ID)));
        assert!(!start_deferral("Hold Test Bow", Some(ID)));
        end_deferral("Hold Test Bow", Some(ID));
        assert!(start_deferral("Hold Test Bow", Some(ID)));
    }

    #[test]
    fn a_claim_asks_for_a_listing_once() {
        assert_eq!(
            claimed_item("You claimed Sword from the End from [VIP] _Inv1te_'s auction!"),
            Some("Sword from the End")
        );
        assert_eq!(claimed_item("You claimed 5x Foo!"), None);
        let claimed = Instant::now();
        note_create_auction("Claim Test Sword!");
        assert!(!needs_listing_request("Claim Test Sword", claimed));
        assert!(needs_listing_request("Claim Test Bow", claimed));
        // That request covers everything claimed before it.
        assert!(!needs_listing_request("Claim Test Shield", claimed));
    }

    #[test]
    fn a_stacks_price_is_read_by_its_worth() {
        // Every price Coflnet named for a stack so far: (price, pieces, target).
        for (price, count, worth) in [
            (3_599_000, 15, 4_000_000),
            (3_599_999, 15, 4_000_000),
            (4_490_000, 24, 4_537_124),
        ] {
            assert_eq!(price_for_all(price, count, Some(worth)), price);
            assert_eq!(price_for_all(price, count, None), price);
        }
        // Three phones bought for 12M each: 11.9M is one's price, 35M that of all.
        assert_eq!(price_for_all(11_900_000, 3, Some(36_000_000)), 35_700_000);
        assert_eq!(price_for_all(35_000_000, 3, Some(36_000_000)), 35_000_000);
        // Two pieces worth 10M: in the middle between both readings lies 7.07M.
        assert_eq!(price_for_all(7_080_000, 2, Some(10_000_000)), 7_080_000);
        assert_eq!(price_for_all(7_060_000, 2, Some(10_000_000)), 14_120_000);
        assert_eq!(price_for_all(u64::MAX, 64, Some(u64::MAX)), u64::MAX);
    }

    /// Coflnet asks for the first good it sees, so a refused one must not be there.
    #[test]
    fn a_refused_good_is_not_shown_to_coflnet() {
        const ID: &str = "3d703744-71f6-4932-aa7b-6ee092b36dd4";
        let named = |name: &str, count: u32, uuid: Option<&str>| {
            serde_json::json!({"displayName": name, "count": count,
                "nbt": {"minecraft:custom_data": {"uuid": uuid}}})
        };
        let mut slots = vec![serde_json::Value::Null; 46];
        slots[9] = named("§aRefuse Test Bunch", 24, None);
        slots[10] = named("Refuse Test Sword", 1, Some(ID));
        slots[11] = named("Refuse Test Sword", 1, Some(HELMET));
        slots[12] = named("Refuse Test Bow", 1, Some(TIGER));
        let all = serde_json::json!({"type": "minecraft:inventory", "slots": slots}).to_string();
        let shown = |at: Instant| -> Vec<usize> {
            held_items(&hide_refused(all.clone(), at)).iter().map(|h| h.slot).collect()
        };
        let now = Instant::now();
        assert_eq!(shown(now), [9, 10, 11, 12]);
        // Coflnet names a good without a uuid by its tag; of two swords one is refused.
        note_refused("Refuse Test Bunch", Some("REFUSE_TEST_BUNCH"));
        note_refused("Refuse Test Sword.", Some(ID));
        assert_eq!(shown(now), [11, 12]);
        let sent: serde_json::Value = serde_json::from_str(&without_refused(all.clone())).unwrap();
        assert_eq!(sent["type"], "minecraft:inventory");
        assert_eq!(sent["slots"].as_array().map(Vec::len), Some(46), "the others keep their slots");
        // Later Coflnet may name another price.
        assert_eq!(shown(now + REFUSED_KEEP + Duration::from_secs(1)), [9, 10, 11, 12]);
        assert_eq!(hide_refused("not json".to_string(), now), "not json");
    }

    #[test]
    fn stack_prices_are_recognised() {
        assert!(has_count_prefix("§f3x Goblin Omelette"));
        assert!(!has_count_prefix("Goblin Omelette"));
        assert!(!has_count_prefix("Phoenix x Wing"));
    }
}
