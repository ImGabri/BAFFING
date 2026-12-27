//! String utility functions

use std::collections::HashSet;

use once_cell::sync::Lazy;
use parking_lot::RwLock;

/// Items that cannot stack in Minecraft/Hypixel SkyBlock (max stack size = 1).
/// When buying these items, the order amount must be capped to available
/// inventory slots since each unit occupies one slot.
const UNSTACKABLE_ITEM_NAMES: &[&str] = &["enchanted book"];

/// Item tag prefixes that indicate unstackable items.
const UNSTACKABLE_TAG_PREFIXES: &[&str] = &["ENCHANTMENT_"];

/// Bazaar goods seen lying one per slot in the bot's own inventory. The Hot
/// Potato Book by its order book (2026-12-26): never an order over 256 units,
/// Hypixel's limit for goods that don't stack, and 13 of exactly 256.
const UNSTACKABLE_TAGS: &[&str] = &[
    "FUMING_POTATO_BOOK",
    "HOT_POTATO_BOOK",
    "JADERALD",
    "PRECURSOR_GEAR",
    "SCORCHED_POWER_CRYSTAL",
];

/// More of them, found while running (`note_unstackable`) and kept in
/// `bazaar_unstackable.json` next to the program. Tests never touch the file.
static LEARNED_UNSTACKABLE: Lazy<RwLock<HashSet<String>>> = Lazy::new(|| {
    let saved = (!cfg!(test))
        .then(|| std::fs::read(learned_unstackable_path()).ok())
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    RwLock::new(saved.unwrap_or_default())
});

fn learned_unstackable_path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("bazaar_unstackable.json")))
        .unwrap_or_else(|| std::path::PathBuf::from("bazaar_unstackable.json"))
}

/// Remember that a good doesn't stack; true when that is new.
pub fn note_unstackable(item_tag: &str) -> bool {
    if is_unstackable_item("", Some(item_tag)) {
        return false;
    }
    let mut learned = LEARNED_UNSTACKABLE.write();
    let new = learned.insert(item_tag.to_string());
    if new && !cfg!(test) {
        let saved = serde_json::to_vec(&*learned)
            .map_err(std::io::Error::other)
            .and_then(|json| crate::utils::write_atomic(&learned_unstackable_path(), &json, false));
        if let Err(e) = saved {
            tracing::warn!("[BzInventory] Could not save bazaar_unstackable.json: {}", e);
        }
    }
    new
}

/// Returns true if the given bazaar item is unstackable (max stack size = 1).
/// Checks both the item name and the optional item tag.
pub fn is_unstackable_item(item_name: &str, item_tag: Option<&str>) -> bool {
    let lower = item_name.to_lowercase();
    if UNSTACKABLE_ITEM_NAMES.iter().any(|&n| lower.contains(n)) {
        return true;
    }
    item_tag.is_some_and(|tag| {
        UNSTACKABLE_TAG_PREFIXES.iter().any(|&prefix| tag.starts_with(prefix))
            || UNSTACKABLE_TAGS.contains(&tag)
            || (tag.ends_with("_GEM")
                && (tag.starts_with("FLAWLESS_") || tag.starts_with("PERFECT_")))
            || LEARNED_UNSTACKABLE.read().contains(tag)
    })
}

/// Format a number with thousands separators
pub fn format_number_with_separators(n: u64) -> String {
    let s = n.to_string();
    let mut result = String::new();
    let chars: Vec<char> = s.chars().collect();

    for (i, ch) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(*ch);
    }

    result
}

/// Remove Minecraft color codes from text
/// Format: §x where x is a color code
pub fn remove_minecraft_colors(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars();

    while let Some(ch) = chars.next() {
        if ch == '§' || ch == '┬' {
            // Skip the next character (color code)
            chars.next();
        } else {
            result.push(ch);
        }
    }

    result
}

/// Convert string to title case
pub fn to_title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
                }
            }
        })
        .collect::<Vec<String>>()
        .join(" ")
}

/// Longest line the vanilla chat box accepts, leading `/` included.
pub const VANILLA_CHAT_MAX_CHARS: usize = 256;

/// Reduce `text` to what a vanilla client can put in a chat message or command.
///
/// The vanilla chat box refuses `§`, control characters and DEL
/// (`StringUtil.isAllowedChatCharacter`), and stops at 256 characters. A packet
/// carrying anything else cannot come from a real client: Hypixel kicks it with
/// "Illegal characters in chat". Colour codes are dropped together with their
/// code character, so `§cRed Gift` becomes `Red Gift`, which is what a person
/// would have typed.
pub fn vanilla_chat_text(text: &str) -> String {
    remove_minecraft_colors(text)
        .chars()
        .filter(|&c| c != '§' && c >= ' ' && c != '\u{7f}')
        .take(VANILLA_CHAT_MAX_CHARS)
        .collect()
}

/// The `/bz` search term for an order: the item tag when COFL sent one, else the
/// title-cased item name with its colour codes removed. COFL's `placeOrder`
/// names can carry them (`§cRed Gift`), and `to_title_case` alone would turn
/// that into `§cred Gift`.
///
/// The search does not know tags; it then shows our own inventory below an
/// empty result, and the item is found there by its name. An enchanted book
/// lies there as "Enchanted Book", so a book is searched by name (2026-12-26:
/// 17 of 17 tag searches for books found nothing).
pub fn bazaar_search_term(item_name: &str, item_tag: Option<&str>) -> String {
    match item_tag.filter(|t| !t.is_empty() && !t.starts_with("ENCHANTMENT_")) {
        Some(tag) => tag.to_string(),
        None => to_title_case(&remove_minecraft_colors(item_name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_number_with_separators() {
        assert_eq!(format_number_with_separators(1000), "1,000");
        assert_eq!(format_number_with_separators(1000000), "1,000,000");
        assert_eq!(format_number_with_separators(123), "123");
    }

    #[test]
    fn test_remove_minecraft_colors() {
        assert_eq!(remove_minecraft_colors("§aGreen§r Text"), "Green Text");
        assert_eq!(
            remove_minecraft_colors("§6Buy Item Right Now"),
            "Buy Item Right Now"
        );
    }

    #[test]
    fn test_to_title_case() {
        assert_eq!(to_title_case("hello world"), "Hello World");
        assert_eq!(to_title_case("HELLO WORLD"), "Hello World");
        assert_eq!(to_title_case("hello"), "Hello");
    }

    #[test]
    fn vanilla_chat_text_drops_what_the_chat_box_refuses() {
        // The exact command that got an account kicked on 2026-12-01.
        assert_eq!(vanilla_chat_text("/bz §cred Gift"), "/bz red Gift");
        assert_eq!(vanilla_chat_text("/bz Red\u{7f} Gift\n"), "/bz Red Gift");
        assert_eq!(vanilla_chat_text("/msg a\u{0}b"), "/msg ab");
        assert_eq!(vanilla_chat_text("trailing §"), "trailing ");
        assert_eq!(
            vanilla_chat_text("/viewauction fbec42c4675540d589ee28345f6cb515"),
            "/viewauction fbec42c4675540d589ee28345f6cb515"
        );
        assert_eq!(
            vanilla_chat_text("/tip SuburbanCelery smash"),
            "/tip SuburbanCelery smash"
        );
        let long = "a".repeat(300);
        assert_eq!(
            vanilla_chat_text(&long).chars().count(),
            VANILLA_CHAT_MAX_CHARS
        );
    }

    #[test]
    fn bazaar_search_term_strips_colour_codes_from_cofl_names() {
        assert_eq!(bazaar_search_term("§cRed Gift", None), "Red Gift");
        assert_eq!(
            bazaar_search_term("King Minos Shard", None),
            "King Minos Shard"
        );
        assert_eq!(
            bazaar_search_term("§cRed Gift", Some("RED_GIFT")),
            "RED_GIFT"
        );
        assert_eq!(bazaar_search_term("§cRed Gift", Some("")), "Red Gift");
        assert_eq!(
            bazaar_search_term("§9Swarm I", Some("ENCHANTMENT_ULTIMATE_SWARM_1")),
            "Swarm I"
        );
    }

    #[test]
    fn test_is_unstackable_item_enchanted_book_name() {
        assert!(is_unstackable_item("Enchanted Book", None));
        assert!(is_unstackable_item("enchanted book", None));
    }

    #[test]
    fn test_is_unstackable_item_enchantment_tag() {
        assert!(is_unstackable_item(
            "Enchanted Book",
            Some("ENCHANTMENT_ICE_COLD_1")
        ));
        assert!(is_unstackable_item(
            "Enchanted Book",
            Some("ENCHANTMENT_BLAST_PROTECTION_7")
        ));
        // Even with a non-book name, the tag prefix should match
        assert!(is_unstackable_item(
            "Some Item",
            Some("ENCHANTMENT_SHARPNESS_6")
        ));
    }

    #[test]
    fn goods_seen_one_per_slot_are_unstackable() {
        for tag in [
            "FUMING_POTATO_BOOK",
            "HOT_POTATO_BOOK",
            "FLAWLESS_AMBER_GEM",
            "PERFECT_RUBY_GEM",
            "PRECURSOR_GEAR",
        ] {
            assert!(is_unstackable_item("x", Some(tag)), "{tag}");
        }
        for tag in ["FINE_RUBY_GEM", "GLACITE_JEWEL", "FLAWLESS_THING"] {
            assert!(!is_unstackable_item("x", Some(tag)), "{tag}");
        }
        // New only once.
        assert!(note_unstackable("TEST_NOTED_ONCE"));
        assert!(!note_unstackable("TEST_NOTED_ONCE"));
        assert!(!note_unstackable("JADERALD"));
    }

    #[test]
    fn test_is_unstackable_item_stackable() {
        assert!(!is_unstackable_item("Enchanted Diamond", None));
        assert!(!is_unstackable_item(
            "Enchanted Raw Salmon",
            Some("ENCHANTED_RAW_SALMON")
        ));
        assert!(!is_unstackable_item("Rough Peridot Gemstone", None));
    }
}
