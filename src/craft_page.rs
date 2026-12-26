//! The recipe page that `/viewrecipe ID` opens, and whether its one button,
//! "Supercraft", may be clicked.
//!
//! The page has to prove itself: the recipe, its amounts, and where the parts
//! would come from. Supercraft also takes from sacks, ender chest and
//! backpacks, and those hold the owner's things. One thing that doesn't fit
//! means no click.
//!
//! Only pure functions live here; src/craft_engine.rs decides what to craft.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::bazaar_cleanup::norm;
use crate::bot::menu_guard::MenuStep;
use crate::craft_engine::Recipe;
use crate::utils::remove_minecraft_colors;

/// Units per product id.
pub type Counts = BTreeMap<String, u64>;

/// Slots of the page itself; the player's own 36 follow.
const PAGE_SLOTS: usize = 54;
const OWN_SLOTS: usize = 36;
const GRID: [usize; 9] = [10, 11, 12, 19, 20, 21, 28, 29, 30];
const TABLE_SLOT: usize = 23;
pub const RESULT_SLOT: usize = 25;
pub const BUTTON_SLOT: usize = 32;
const BUTTON: &str = "Supercraft";

/// Inventory slots that have to be free for the result.
pub const MIN_FREE_SLOTS: u8 = 3;

/// Button lines every page of 2026-12-25 had, besides one per part. A line
/// nobody has read yet stops the click until the recipe file allows it.
const KNOWN_LINES: [&str; 5] = [
    "",
    "Ingredients are taken from your",
    "inventory, sacks, ender chests and",
    "backpacks.",
    "Right-Click to set amount!",
];

/// It would use up the account's own ring or talisman.
const USES_ACCESSORY: &str = "accessory is upgraded";

/// Button text that always forbids the click.
const FORBIDDEN: [&str; 8] = [
    "✖",
    "Missing ingredients",
    "not unlocked",
    "haven't unlocked",
    "Cannot be",
    "enough space",
    "into your sacks",
    USES_ACCESSORY,
];

/// One ingredient. All texts without colour codes.
#[derive(Debug, Clone, PartialEq)]
pub struct PagePart {
    pub tag: String,
    /// As shown, which can differ from the id: "Enchanted Raw Cod" is
    /// ENCHANTED_RAW_FISH.
    pub name: String,
    pub need: u64,
    /// Units the game finds, those in sacks and chests included.
    pub have: u64,
    /// Its line is marked "✔".
    pub enough: bool,
    /// Its whole line on the button.
    pub line: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub title: String,
    pub tag: String,
    pub name: String,
    pub rarity: Option<String>,
    pub out: u64,
    pub parts: Vec<PagePart>,
    /// Every line of the button.
    pub button: Vec<String>,
    /// Units in the player's own slots of the same window.
    pub own: Counts,
}

/// The bot's window or inventory JSON; an empty inventory slot is null.
#[derive(Deserialize)]
struct Window {
    title: Option<String>,
    slots: Vec<Option<Slot>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Slot {
    #[serde(rename = "displayName")]
    name: String,
    tag: Option<String>,
    count: u64,
    lore: Vec<String>,
}

fn text(shown: &str) -> String {
    remove_minecraft_colors(shown).trim().to_string()
}

fn count_units<'a>(slots: impl Iterator<Item = &'a Slot>) -> Counts {
    let mut units = Counts::new();
    for slot in slots {
        if let Some(tag) = &slot.tag {
            *units.entry(tag.clone()).or_default() += slot.count;
        }
    }
    units
}

/// The player's own slots in the bot's cached inventory JSON.
fn own_slots(inventory_json: &str) -> Vec<Slot> {
    let slots = serde_json::from_str::<Window>(inventory_json).map_or_else(|_| Vec::new(), |w| w.slots);
    slots.into_iter().skip(9).take(OWN_SLOTS).flatten().collect()
}

/// Units per product id in the inventory.
pub fn own_units(inventory_json: &str) -> Counts {
    count_units(own_slots(inventory_json).iter())
}

/// [`own_units`] of an inventory that SkyBlock has filled: its menu star is
/// there. A window that closes before its contents came leaves an empty one
/// behind (28 s on 2026-12-21), and a lobby has its own. Neither says that a
/// part is missing.
pub fn loaded_units(inventory_json: &str) -> Option<Counts> {
    Some(own_units(inventory_json)).filter(|units| units.contains_key("SKYBLOCK_MENU"))
}

/// Products with two or more units in one slot of the inventory: they stack.
pub fn stacked(inventory_json: &str) -> Vec<String> {
    own_slots(inventory_json).into_iter().filter(|s| s.count > 1).filter_map(|s| s.tag).collect()
}

/// "✖ 0/14 Wither Catalyst", "✔ 177,889/32 (5,559x) Name".
struct PartLine<'a> {
    enough: bool,
    have: u64,
    need: u64,
    name: &'a str,
}

fn part_line(line: &str) -> Option<PartLine<'_>> {
    let number = |s: &str| s.replace(',', "").parse::<u64>().ok();
    let enough = line.starts_with('✔');
    let rest = line.strip_prefix(['✔', '✖'])?.trim_start();
    let (counts, name) = rest.split_once(' ')?;
    let (have, need) = counts.split_once('/')?;
    // How many sets the parts are enough for.
    let name = name
        .strip_prefix('(')
        .and_then(|r| r.split_once("x) "))
        .filter(|(sets, _)| number(sets).is_some())
        .map_or(name, |(_, name)| name);
    Some(PartLine { enough, have: number(have)?, need: number(need)?, name })
}

/// Read a recipe page from the bot's window JSON. A page that hasn't arrived
/// completely is an error too.
pub fn read(window_json: &str) -> Result<Page, String> {
    let window: Window =
        serde_json::from_str(window_json).map_err(|e| format!("unreadable window: {e}"))?;
    let slots: Vec<Slot> = window.slots.into_iter().map(Option::unwrap_or_default).collect();
    if slots.len() != PAGE_SLOTS + OWN_SLOTS {
        return Err(format!("{} slots instead of {}", slots.len(), PAGE_SLOTS + OWN_SLOTS));
    }
    let result = &slots[RESULT_SLOT];
    let (title, name) = (text(&window.title.unwrap_or_default()), text(&result.name));
    let tag = result.tag.clone().ok_or("no result on the page")?;
    if norm(&name).is_empty() || norm(&title) != norm(&name) {
        return Err(format!("\"{title}\" shows \"{name}\""));
    }
    for (slot, expected) in [(TABLE_SLOT, "Crafting Table"), (BUTTON_SLOT, BUTTON)] {
        let shown = text(&slots[slot].name);
        if shown != expected {
            return Err(format!("slot {slot} holds \"{shown}\", expected \"{expected}\""));
        }
    }

    // What the grid shows: product id -> (shown name, units).
    let mut grid: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for slot in GRID.map(|i| &slots[i]).into_iter().filter(|s| s.count > 0) {
        let name = text(&slot.name);
        let tag = slot.tag.clone().ok_or_else(|| format!("\"{name}\" in the grid has no id"))?;
        grid.entry(tag).or_insert((name, 0)).1 += slot.count;
    }
    let button: Vec<String> = slots[BUTTON_SLOT].lore.iter().map(|l| text(l)).collect();
    let listed: Vec<(&String, PartLine)> =
        button.iter().filter_map(|line| Some((line, part_line(line)?))).collect();
    if grid.is_empty() || grid.len() != listed.len() {
        return Err(format!("{} parts in the grid, {} on the button", grid.len(), listed.len()));
    }
    let mut parts = Vec::new();
    for (tag, (name, units)) in grid {
        // The button has no ids, only names.
        let mut same = listed.iter().filter(|(_, p)| norm(p.name) == norm(&name));
        let (Some((line, p)), None) = (same.next(), same.next()) else {
            return Err(format!("not one button line for {name}"));
        };
        if p.need != units {
            return Err(format!("{units}x {name} in the grid, \"{line}\" on the button"));
        }
        let line = (*line).clone();
        parts.push(PagePart { tag, name, need: p.need, have: p.have, enough: p.enough, line });
    }
    // Without them the parts we hold would look like the owner's.
    let own = count_units(slots[PAGE_SLOTS..].iter());
    if own.is_empty() {
        return Err("our own slots are empty".to_string());
    }
    Ok(Page {
        title,
        tag,
        name,
        rarity: crate::new_item_pricing::rarity_from_lore(&result.lore).map(str::to_string),
        out: result.count,
        parts,
        button,
        own,
    })
}

impl Page {
    /// The recipe as the game shows it.
    pub fn part_counts(&self) -> Counts {
        self.parts.iter().map(|p| (p.tag.clone(), p.need)).collect()
    }

    fn own(&self, part: &PagePart) -> u64 {
        self.own.get(&part.tag).copied().unwrap_or(0)
    }

    fn parts_that(&self, fits: impl Fn(&PagePart, u64) -> bool) -> Vec<String> {
        self.parts.iter().filter(|p| fits(p, self.own(p))).map(|p| p.tag.clone()).collect()
    }

    /// The craft would use up an accessory the account wears.
    pub fn uses_accessory(&self) -> bool {
        self.button.iter().any(|l| l.contains(USES_ACCESSORY))
    }
}

/// Parts of which the game finds more than our own slots hold. The rest lies
/// in sacks, ender chest or backpacks: the owner's.
pub fn foreign(page: &Page) -> Vec<String> {
    page.parts_that(|p, own| p.have > own)
}

/// Parts of which none lie anywhere else: the game finds exactly our own units
/// while those are too few. Once there are enough it may cut the number.
pub fn clean(page: &Page) -> Vec<String> {
    page.parts_that(|p, own| own < p.need && p.have == own)
}

/// Each number as one "#", as the recipe file writes the lines it allows.
fn masked(line: &str) -> String {
    let mut out = String::new();
    for c in line.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }) {
        if c != '#' || !out.ends_with('#') {
            out.push(c);
        }
    }
    out
}

/// Button lines nobody has read yet, and `button_ok` of the recipe file
/// doesn't allow either.
pub fn unknown_lines<'a>(page: &'a Page, button_ok: &[String]) -> Vec<&'a str> {
    let known = |line: &str| {
        KNOWN_LINES.contains(&line)
            || part_line(line).is_some()
            || forbidden(line).is_some()
            || button_ok.iter().any(|ok| masked(ok.trim()) == masked(line))
    };
    page.button.iter().map(String::as_str).filter(|l| !known(l)).collect()
}

fn forbidden(line: &str) -> Option<&'static str> {
    let line = line.to_lowercase();
    FORBIDDEN.into_iter().find(|text| line.contains(&text.to_lowercase()))
}

/// Why Supercraft must not be clicked on this page, None when it may.
pub fn refusal(page: &Page, recipe: &Recipe, free_slots: u8, button_ok: &[String]) -> Option<String> {
    if page.tag != recipe.id {
        return Some(format!("the page makes {}", page.tag));
    }
    if page.out != recipe.out || page.part_counts() != recipe.parts {
        return Some("the page shows another recipe".to_string());
    }
    if let Some(bad) = page.button.iter().find_map(|l| forbidden(l)) {
        return Some(format!("the button says \"{bad}\""));
    }
    for p in &page.parts {
        let own = page.own(p);
        if !p.enough || p.have < p.need {
            return Some(format!("only {}/{} {}", p.have, p.need, p.name));
        }
        // More would come out of the owner's sacks or chests. With more than
        // enough here the number may be cut to the need.
        if p.have != own && !(own > p.need && p.have == p.need) {
            return Some(format!("the game finds {} {}, {own} are ours", p.have, p.name));
        }
    }
    if let Some(line) = unknown_lines(page, button_ok).first() {
        return Some(format!("unknown button line \"{line}\""));
    }
    (free_slots < MIN_FREE_SLOTS).then(|| format!("only {free_slots} free inventory slots"))
}

/// The one click of this page, for the guard that compares it with the open
/// menu. Any other missing part shows "✖".
pub fn click_step(page: &Page) -> MenuStep<'_> {
    MenuStep {
        title: &page.title,
        container_slots: PAGE_SLOTS,
        slot: BUTTON_SLOT as i16,
        item: BUTTON,
        lore_needs: page.parts.first().map_or("✔", |p| &p.line),
        lore_forbids: &FORBIDDEN,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::bot::menu_guard::MenuView;
    use once_cell::sync::Lazy;
    use serde_json::{json, Value};

    /// The 34 recipe pages saved in the game on 2026-12-25, one per line, each
    /// with the recipe another source lists. Fields nobody reads are left out.
    static PAGES: Lazy<Vec<(Recipe, Value)>> = Lazy::new(|| {
        let page = |line: &str| {
            let mut saved: Value = serde_json::from_str(line).unwrap();
            (serde_json::from_value(saved["recipe"].take()).unwrap(), saved["page"].take())
        };
        include_str!("../tests/data/recipe_pages.jsonl").lines().map(page).collect()
    });

    pub(crate) fn saved_page(id: &str) -> (Recipe, Value) {
        PAGES.iter().find(|(r, _)| r.id == id).unwrap().clone()
    }

    /// Put `units` of a part into free own slots of the page.
    pub(crate) fn put(page: &mut Value, tag: &str, mut units: u64) {
        for slot in page["slots"].as_array_mut().unwrap()[PAGE_SLOTS..].iter_mut() {
            if units > 0 && slot["empty"] == true {
                let count = units.min(64);
                *slot = json!({"empty": false, "displayName": "part", "tag": tag, "count": count});
                units -= count;
            }
        }
        assert_eq!(units, 0, "no room for {tag}");
    }

    /// The page as it should look with every part in the inventory.
    pub(crate) fn full(page: &Value) -> Value {
        let mut page = page.clone();
        for part in read(&page.to_string()).unwrap().parts {
            if !part.enough {
                put(&mut page, &part.tag, part.need);
            }
        }
        let lore = page["slots"][BUTTON_SLOT]["lore"].as_array_mut().unwrap();
        lore.retain(|l| !l.as_str().unwrap().contains("Missing"));
        for line in lore.iter_mut() {
            let shown = text(line.as_str().unwrap());
            if let Some(p) = part_line(&shown) {
                *line = json!(format!(" §a✔ §a{0}§a/{0} §9{1}", p.need, p.name));
            }
        }
        page
    }

    fn page_refusal(recipe: &Recipe, page: &Value, free: u8, ok: &[&str]) -> Option<String> {
        let ok: Vec<String> = ok.iter().map(|s| s.to_string()).collect();
        read(&page.to_string()).map_or_else(Some, |p| refusal(&p, recipe, free, &ok))
    }

    /// The same page through the guard in front of the click.
    fn guard_refusal(page: &Value) -> Option<String> {
        let read = read(&page.to_string()).unwrap();
        let button = &page["slots"][BUTTON_SLOT];
        let lore: Vec<String> = button["lore"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| remove_minecraft_colors(l.as_str().unwrap()))
            .collect();
        click_step(&read).refusal(&MenuView {
            window_id: 7,
            title: &remove_minecraft_colors(page["title"].as_str().unwrap()),
            container_slots: page["slots"].as_array().unwrap().len() - OWN_SLOTS,
            cursor_empty: true,
            item: Some((button["displayName"].as_str().unwrap(), &lore)),
        })
    }

    #[test]
    fn only_an_inventory_that_skyblock_filled_counts() {
        let loaded = |items: &[(&str, Option<&str>)]| {
            let mut slots = vec![Value::Null; 46];
            for (slot, (name, tag)) in slots[36..].iter_mut().zip(items) {
                *slot = json!({"displayName": name, "tag": tag, "count": 1});
            }
            loaded_units(&json!({ "slots": slots }).to_string())
        };
        assert_eq!(loaded(&[]), None, "a window closed before its contents came");
        assert_eq!(loaded(&[("Game Menu", Some("GAME_MENU")), ("Profile", None)]), None, "a lobby");
        let units = loaded(&[("Devourer", Some("DEVOURER")), ("SkyBlock Menu", Some("SKYBLOCK_MENU"))]);
        assert_eq!(units.unwrap()["DEVOURER"], 1);
    }

    #[test]
    fn every_saved_page_reads_like_its_recipe() {
        assert_eq!(PAGES.len(), 34);
        for (recipe, saved) in PAGES.iter() {
            let page = read(&saved.to_string()).unwrap_or_else(|e| panic!("{}: {e}", recipe.id));
            assert_eq!((&page.tag, page.out), (&recipe.id, recipe.out));
            assert_eq!(page.part_counts(), recipe.parts, "{}", recipe.id);
            assert_eq!(norm(&page.title), norm(&page.name));
            assert!(norm(&page.name).ends_with(&norm(&recipe.name)), "{} {}", page.name, recipe.name);
            assert!(page.rarity.is_some(), "{}", recipe.id);
            assert_eq!(page.own.get("SKYBLOCK_MENU"), Some(&1));
            // Something was missing on each of them.
            assert!(page.parts.iter().any(|p| !p.enough && p.have < p.need), "{}", recipe.id);
            assert!(page.parts.iter().all(|p| p.enough == (p.have >= p.need)), "{}", recipe.id);
            assert!(refusal(&page, recipe, 20, &[]).is_some(), "{}", recipe.id);
        }
        let gobbler = read(&saved_page("CATACOMBS_GOBBLER").1.to_string()).unwrap();
        assert_eq!(gobbler.rarity.as_deref(), Some("EPIC"));
        assert_eq!(gobbler.parts[1].line, "✖ 0/14 Wither Catalyst");
        // The shown name is not the id.
        let cod = PAGES.iter().find(|(r, _)| r.parts.contains_key("ENCHANTED_RAW_FISH"));
        let cod = read(&cod.unwrap().1.to_string()).unwrap();
        assert!(cod.parts.iter().any(|p| p.tag == "ENCHANTED_RAW_FISH" && p.name == "Enchanted Raw Cod"));
    }

    #[test]
    fn saved_pages_pass_the_guard_only_when_full() {
        let mut accepted = 0;
        for (recipe, saved) in PAGES.iter() {
            assert!(guard_refusal(saved).unwrap().contains("says \"✖\""), "{}", recipe.id);
            let page = full(saved);
            if read(&page.to_string()).unwrap().uses_accessory() {
                assert!(guard_refusal(&page).unwrap().contains(USES_ACCESSORY));
                assert!(page_refusal(recipe, &page, 20, &[]).unwrap().contains(USES_ACCESSORY));
                continue;
            }
            assert_eq!(guard_refusal(&page), None, "{}", recipe.id);
            assert_eq!(page_refusal(recipe, &page, 20, &[]), None, "{}", recipe.id);
            accepted += 1;
        }
        assert_eq!(accepted, 31);
    }

    #[test]
    fn a_page_that_is_wrong_in_one_thing_is_refused() {
        let (recipe, saved) = saved_page("CATACOMBS_GOBBLER");
        let good = full(&saved);
        assert_eq!(page_refusal(&recipe, &good, MIN_FREE_SLOTS, &[]), None);
        let wrong = |change: &dyn Fn(&mut Value)| {
            let mut page = good.clone();
            change(&mut page);
            page_refusal(&recipe, &page, 20, &[]).expect("must be refused")
        };
        assert!(wrong(&|p| p["title"] = json!("Craft Item")).contains("shows"));
        assert!(wrong(&|p| p["title"] = Value::Null).contains("shows"));
        assert!(wrong(&|p| {
            p["slots"].as_array_mut().unwrap().pop();
        })
        .contains("89 slots"));
        let slot = |i: usize, key: &'static str, to: Value| {
            wrong(&move |p| p["slots"][i][key] = to.clone())
        };
        assert!(slot(23, "displayName", json!("Anvil")).contains("slot 23"));
        assert!(slot(25, "tag", json!("NULL_BLADE")).contains("makes NULL_BLADE"));
        assert!(slot(25, "count", json!(2)).contains("another recipe"));
        assert!(slot(10, "count", json!(3)).contains("15x Wither Catalyst"));
        assert!(slot(20, "tag", json!("OTHER")).contains("another recipe"));
        assert!(slot(32, "displayName", json!("Supercraft (2x crafts)")).contains("slot 32"));
        assert!(page_refusal(&recipe, &good, 2, &[]).unwrap().contains("2 free"));
        // Another recipe's page is no page for this one.
        let other = full(&saved_page("PULSE_RING").1);
        assert!(page_refusal(&recipe, &other, 20, &[]).unwrap().contains("PULSE_RING"));
    }

    #[test]
    fn an_unknown_button_line_stops_the_click() {
        let (recipe, saved) = saved_page("CATACOMBS_GOBBLER");
        let with = |line: &str, ok: &[&str]| {
            let mut page = full(&saved);
            page["slots"][32]["lore"].as_array_mut().unwrap().push(json!(line));
            page_refusal(&recipe, &page, 20, ok)
        };
        assert_eq!(with("§bRight-Click to set amount!", &[]), None);
        assert!(with("§eClick to craft!", &[]).unwrap().contains("unknown button line \"Click to craft!\""));
        assert_eq!(with("§eClick to craft!", &["Click to craft!"]), None);
        // Numbers may differ, the words may not.
        assert_eq!(with("§eClick to craft 12x!", &["Click to craft #x!"]), None);
        assert!(with("§eClick to craft all!", &["Click to craft #x!"]).is_some());
        for bad in [
            "Recipe not unlocked!",
            "You haven't unlocked this recipe!",
            "Cannot be Supercrafted!",
            "There isn't enough space in your inventory",
            "Crafting 1 item into your sacks!",
            "Your accessory is upgraded in your",
        ] {
            assert!(with(bad, &[bad]).unwrap().contains("the button says"), "{bad}");
        }
    }

    /// A Gobbler page on which the game finds `have` catalysts and `own` of
    /// them lie in our slots.
    fn catalysts(have: &str, own: u64) -> (Recipe, Value) {
        let (recipe, mut page) = saved_page("CATACOMBS_GOBBLER");
        put(&mut page, "DEVOURER", 1);
        put(&mut page, "WITHER_CATALYST", own);
        let units: u64 = have.split('/').next().unwrap().replace(',', "").parse().unwrap();
        let mark = if units >= 14 { '✔' } else { '✖' };
        page["slots"][32]["lore"] =
            json!([format!(" §a{mark} §a{have} §9Wither Catalyst"), " §a✔ §a1§a/1 §6Devourer"]);
        (recipe, page)
    }

    #[test]
    fn foreign_stock_stops_the_click() {
        let refused = |have: &str, own: u64| {
            let (recipe, page) = catalysts(have, own);
            page_refusal(&recipe, &page, 20, &[])
        };
        assert_eq!(refused("14/14", 14), None);
        assert_eq!(refused("20/14", 20), None);
        // Cut to the need while more lie here.
        assert_eq!(refused("14/14", 20), None);
        assert_eq!(refused("177,889/14 (12,706x)", 14).unwrap(), "the game finds 177889 Wither Catalyst, 14 are ours");
        assert!(refused("20/14", 14).unwrap().contains("14 are ours"));
        // Lag: the page doesn't know all of ours yet.
        assert!(refused("14/14", 13).unwrap().contains("13 are ours"));
        assert!(refused("16/14", 20).unwrap().contains("20 are ours"));
        assert!(refused("13/14", 14).unwrap().contains("says \"✖\""));

        let foreign_of = |have: &str, own: u64| {
            foreign(&read(&catalysts(have, own).1.to_string()).unwrap())
        };
        assert_eq!(foreign_of("5/14", 0), ["WITHER_CATALYST"]);
        assert_eq!(foreign_of("20/14 (1x)", 14), ["WITHER_CATALYST"]);
        assert!(foreign_of("14/14", 20).is_empty());
    }

    #[test]
    fn parts_are_clean_only_while_too_few() {
        let clean_of = |have: &str, own: u64| {
            clean(&read(&catalysts(have, own).1.to_string()).unwrap())
        };
        assert_eq!(clean_of("0/14", 0), ["WITHER_CATALYST"]);
        assert_eq!(clean_of("5/14", 5), ["WITHER_CATALYST"]);
        assert!(clean_of("5/14", 0).is_empty());
        // Enough here: "14/14" would hide units in the sacks.
        assert!(clean_of("14/14", 14).is_empty());
        let page = read(&saved_page("CATACOMBS_GOBBLER").1.to_string()).unwrap();
        assert_eq!(clean(&page), ["DEVOURER", "WITHER_CATALYST"]);
    }

    #[test]
    fn half_loaded_pages_are_not_pages() {
        let page = saved_page("CATACOMBS_GOBBLER").1;
        for slot in [23, 25, 32] {
            let mut half = page.clone();
            half["slots"][slot] = json!({"slot": slot, "empty": true});
            assert!(read(&half.to_string()).is_err(), "slot {slot}");
        }
        let mut half = page.clone();
        half["slots"][32]["lore"].as_array_mut().unwrap().remove(1);
        assert!(read(&half.to_string()).unwrap_err().contains("2 parts in the grid, 1 on the button"));
        let mut bare = page.clone();
        for slot in GRID {
            bare["slots"][slot] = json!({"slot": slot, "empty": true});
        }
        bare["slots"][32]["lore"] = json!([]);
        assert!(read(&bare.to_string()).is_err());
        // Without our own slots every part would look like the owner's.
        let mut half = page.clone();
        half["slots"].as_array_mut().unwrap()[PAGE_SLOTS..].fill(json!({"empty": true}));
        assert!(read(&half.to_string()).unwrap_err().contains("our own slots"));
        assert!(read(r#"{"open":false,"title":null,"slots":[]}"#).is_err());
        assert!(read("").is_err());
    }

    #[test]
    fn units_are_counted_in_our_own_slots_only() {
        let mut slots = vec![Value::Null; 46];
        slots[5] = json!({"tag": "DEVOURER", "count": 9}); // armor
        slots[9] = json!({"tag": "WITHER_CATALYST", "count": 9, "displayName": "Wither Catalyst"});
        slots[44] = json!({"tag": "WITHER_CATALYST", "count": 5});
        slots[20] = json!({"name": "minecraft:stone", "count": 3});
        let units = own_units(&json!({ "slots": slots }).to_string());
        assert_eq!(units, Counts::from([("WITHER_CATALYST".to_string(), 14)]));
        assert!(own_units("").is_empty());
    }
}
