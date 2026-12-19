//! Listing price for items that are new to the game: a few percent under the
//! current lowest BIN instead of Coflnet's median-based price.
//!
//! Items from a fresh update lose value for weeks as players unlock them (the
//! Oxidized Pocket Lightning Rod averaged 40.3M on its release day,
//! 2026-12-08, and 23.9M nine days later), so a median of past sales sits
//! above what anyone pays now and the listing never sells. Data comes from
//! Coflnet's public, keyless API: the first day in an item's price history
//! gives its age, the active BIN list gives the lowest price.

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
    let mut price = buy_price;
    for _ in 0..4 {
        let fee = listing_fee(price);
        let tax = if price > 1_000_000 { price / 100 } else { 0 };
        price = buy_price + fee + tax;
    }
    price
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
    let age = age_days(&client, tag).await?;
    if age > max_age_days as i64 {
        return None;
    }
    let own = own_uuid(&client, ingame_name).await;
    let url = format!("{}/auctions/tag/{}/active/bin", API, tag);
    let json: serde_json::Value = client.get(&url).send().await.ok()?.json().await.ok()?;
    Some((lowest_foreign_bin(&json, own.as_deref())?, age))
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
    fn price_is_undercut_tidied_and_floored() {
        assert_eq!(undercut_price(24_490_000, 5.0, 0), 23_265_000);
        assert_eq!(undercut_price(24_490_000, 5.0, 24_000_000), 24_000_000);
        assert_eq!(undercut_price(51_234, 5.0, 0), 48_670);
        let be = break_even_price(23_999_980);
        // 2% listing fee + 1% claim tax on a ~24.7M price
        assert!(be > 24_700_000 && be < 24_800_000, "{be}");
    }

    #[test]
    fn pets_and_starred_items_keep_coflnet_price() {
        assert!(lbin_applies("Oxidized Pocket Lightning Rod"));
        assert!(!lbin_applies("[Lvl 100] Copper Golem"));
        assert!(!lbin_applies("Wolfhound Helmet ✪✪✪✪✪"));
    }
}
