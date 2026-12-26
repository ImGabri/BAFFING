//! Auction items the bot keeps until a set time instead of listing them.
//!
//! Some items get dearer at a known time: level 100 Bat pets cost 18-21M between
//! two Spooky Festivals and 28-35M in the hours before one (all six festivals of
//! December 2026). `ah_hold.json` next to the program names them by product id; it
//! is read again whenever it changes:
//!
//! ```json
//! [{"tag": "PET_BAT", "until": "2026-12-28T21:30:00Z"}]
//! ```
//!
//! Until then Coflnet's requests to list such an item are ignored. Listing it by
//! hand in the web panel still works. No file: nothing is held.

use std::path::PathBuf;
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::Deserialize;
use tracing::{info, warn};

const HOLD_FILE: &str = "ah_hold.json";

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hold {
    tag: String,
    until: DateTime<Utc>,
}

/// The holds and the time of the file they were read from.
static HOLDS: Lazy<Mutex<(Option<SystemTime>, Vec<Hold>)>> = Lazy::new(Default::default);

fn hold_path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(HOLD_FILE))
}

fn until_of(holds: &[Hold], tag: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let hold = holds.iter().find(|h| h.tag.eq_ignore_ascii_case(tag) && now < h.until);
    hold.map(|h| h.until)
}

/// Until when an item with this product id is held back, None to list it. A file
/// that can't be read keeps the holds before it.
pub fn held_until(tag: &str) -> Option<DateTime<Utc>> {
    let mut holds = HOLDS.lock();
    let path = hold_path()?;
    let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    if holds.0 != changed {
        holds.0 = changed;
        let read = match changed {
            None => Ok(Vec::new()),
            Some(_) => std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|json| serde_json::from_str(&json).map_err(|e| e.to_string())),
        };
        match read {
            Ok(list) => {
                info!("[AhHold] {} item(s) are held back: {:?}", list.len(), list);
                holds.1 = list;
            }
            Err(e) => warn!("[AhHold] {} is unreadable ({}), nothing changed", HOLD_FILE, e),
        }
    }
    until_of(&holds.1, tag, Utc::now())
}

/// The product id of the item in an inventory slot (mineflayer numbering).
pub fn tag_at(inventory_json: &str, slot: u64) -> Option<String> {
    let inventory: serde_json::Value = serde_json::from_str(inventory_json).ok()?;
    let item = inventory.get("slots")?.as_array()?.get(slot as usize)?;
    item.get("tag")?.as_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_is_held_until_its_time() {
        let holds: Vec<Hold> =
            serde_json::from_str(r#"[{"tag": "PET_BAT", "until": "2026-12-28T21:30:00Z"}]"#).unwrap();
        let at = |t: &str| t.parse::<DateTime<Utc>>().unwrap();
        assert_eq!(until_of(&holds, "PET_BAT", at("2026-12-26T12:00:00Z")), Some(at("2026-12-28T21:30:00Z")));
        assert_eq!(until_of(&holds, "pet_bat", at("2026-12-28T21:30:00Z")), None, "its time has come");
        assert_eq!(until_of(&holds, "PET_BABY_YETI", at("2026-12-26T12:00:00Z")), None);
        assert!(serde_json::from_str::<Vec<Hold>>(r#"[{"tag": "PET_BAT"}]"#).is_err());
    }

    #[test]
    fn the_product_id_is_read_from_the_slot() {
        let mut slots = vec![serde_json::Value::Null; 46];
        slots[12] = serde_json::json!({"displayName": "[Lvl 100] Bat", "tag": "PET_BAT", "count": 1});
        let inventory = serde_json::json!({ "slots": slots }).to_string();
        assert_eq!(tag_at(&inventory, 12).as_deref(), Some("PET_BAT"));
        assert_eq!(tag_at(&inventory, 13), None);
        assert_eq!(tag_at(&inventory, 99), None);
        assert_eq!(tag_at("", 12), None);
    }
}
