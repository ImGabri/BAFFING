//! What the bazaar's "Instant Buy" page and the anvil (`/av`) show, and which
//! click comes next. Used by src/bot/client/book_visit.rs, which only sends
//! what [`next_move`] asks for; src/book_combine.rs decides what to buy.
//!
//! A book is known by the enchantment in its item data ([`book_id`]), never by
//! its name: every one of them is called "Enchanted Book" in the inventory. The
//! names only have to match on the bazaar's pages, exactly ("Legion I" is a part
//! of "Legion II").
//!
//! Read live: the search, product and "Instant Buy" pages with a Booster Cookie
//! (2026-12-22 and 12-26), the empty anvil (2026-12-25). Only from the code of
//! two open mods: that slot 13 shows what two books would make, and after the
//! click on "Combine Items" holds it, with both inputs empty. A text nobody has
//! read yet therefore stops the visit, see [`button_refusal`].
//!
//! Only pure functions live here.

use std::collections::BTreeMap;

use once_cell::sync::Lazy;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

/// Books per bazaar id ("ENCHANTMENT_QUANTUM_3").
pub type Books = BTreeMap<String, u64>;

pub const LEFT: usize = 29;
pub const RIGHT: usize = 33;
pub const RESULT: usize = 13;
pub const COMBINE: usize = 22;
/// "Buy Instantly" on the product page, "Buy only one!" on the page behind it.
pub const BUY_SLOT: usize = 10;

const ANVIL_TITLE: &str = "Anvil";
const ANVIL_SLOTS: usize = 54;
const PRODUCT_SLOTS: usize = 36;
const BAG_SLOTS: usize = 36;
const COMBINE_NAME: &str = "Combine Items";

/// A window title may be cut from about here on ("Book Modifiers ➜ Fuming Potato ").
const LONGEST_TITLE: usize = 30;

// ── What a window shows ─────────────────────────────────────────────────────

/// An item in a slot. Texts without colour codes.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Cell {
    pub name: String,
    pub lore: Vec<String>,
    /// The SkyBlock id, for a book with one enchantment its [`book_id`].
    pub id: Option<String>,
    pub count: i64,
}

impl Cell {
    /// Exactly one book of this id.
    fn is(&self, id: &str) -> bool {
        self.count == 1 && self.id.as_deref() == Some(id)
    }

    fn shown(&self) -> String {
        self.id
            .as_ref()
            .map_or_else(|| self.name.clone(), |id| format!("{} ({id})", self.name))
    }
}

/// An open window, all of it from one look.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct View {
    pub title: String,
    /// The slots of the window itself.
    pub own: Vec<Option<Cell>>,
    /// The player's 36.
    pub bag: Vec<Option<Cell>>,
    pub cursor: Option<Cell>,
}

impl View {
    fn at(&self, slot: usize) -> Option<&Cell> {
        self.own.get(slot)?.as_ref()
    }

    /// The books in the player's own slots.
    pub fn bag_books(&self) -> Books {
        count_books(self.bag.iter().flatten())
    }

    fn in_bag(&self, id: &str) -> u64 {
        self.bag_books().get(id).copied().unwrap_or(0)
    }

    fn free_bag_slot(&self) -> Option<usize> {
        self.bag.iter().position(Option::is_none)
    }
}

fn count_books<'a>(cells: impl Iterator<Item = &'a Cell>) -> Books {
    let mut books = Books::new();
    for cell in cells {
        if let Some(id) = cell.id.as_ref().filter(|id| id.starts_with("ENCHANTMENT_")) {
            *books.entry(id.clone()).or_default() += cell.count.max(1) as u64;
        }
    }
    books
}

/// The bazaar id in the custom data of an enchanted book with exactly one
/// enchantment, None for any other item. The client's JSON has the data with and
/// without a "nbt" and an "ExtraAttributes" level.
pub fn book_id(custom_data: &Value) -> Option<String> {
    let data = custom_data.get("nbt").unwrap_or(custom_data);
    let data = data.get("ExtraAttributes").unwrap_or(data);
    if data.get("id")?.as_str()? != "ENCHANTED_BOOK" {
        return None;
    }
    let mut enchantments = data.get("enchantments")?.as_object()?.iter();
    let (name, level) = enchantments.next()?;
    if enchantments.next().is_some() {
        return None;
    }
    let level = level.as_u64().filter(|level| *level > 0)?;
    Some(format!("ENCHANTMENT_{}_{level}", name.to_uppercase()))
}

/// The books in the bot's inventory JSON (slots 9 to 44). None until SkyBlock has
/// filled the inventory: its menu star is there. A window that closed before its
/// contents came leaves an empty one behind, and that must not look like books
/// that are gone.
pub fn inventory_books(inventory_json: &str) -> Option<Books> {
    let inventory: Value = serde_json::from_str(inventory_json).ok()?;
    let slots = inventory.get("slots")?.as_array()?;
    let mut books = Books::new();
    let mut loaded = false;
    for slot in slots.iter().skip(9).take(BAG_SLOTS) {
        loaded |= slot.get("tag").is_some_and(|tag| tag == "SKYBLOCK_MENU");
        let id = slot
            .get("nbt")
            .and_then(|nbt| book_id(nbt.get("minecraft:custom_data")?));
        if let Some(id) = id {
            *books.entry(id).or_default() += slot
                .get("count")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1);
        }
    }
    loaded.then_some(books)
}

// ── The bazaar's pages ──────────────────────────────────────────────────────

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

pub fn search_title(name: &str) -> String {
    format!("Bazaar ➜ \"{name}\"")
}

pub fn buy_title(name: &str) -> String {
    format!("{name} ➜ Instant Buy")
}

/// Whether the page of this product is certain to carry its whole name.
pub fn titles_fit(name: &str) -> bool {
    buy_title(name).chars().count() <= LONGEST_TITLE
}

/// Whether this is the page of the product, "Quantum ➜ Quantum III".
pub fn is_product_page(title: &str, name: &str) -> bool {
    title
        .trim()
        .rsplit_once(" ➜ ")
        .is_some_and(|(_, product)| same(product, name))
}

/// The one search result with exactly this name.
pub fn search_result(v: &View, name: &str) -> Result<usize, String> {
    let mut found = (0..v.own.len()).filter(|i| v.at(*i).is_some_and(|c| same(&c.name, name)));
    match (found.next(), found.next()) {
        (Some(slot), None) => Ok(slot),
        (None, _) => Err(format!("no \"{name}\" in the search results")),
        _ => Err(format!("\"{name}\" is in the search results twice")),
    }
}

/// "Buy Instantly" on the product page.
pub fn buy_button(v: &View, name: &str) -> Result<usize, String> {
    if !is_product_page(&v.title, name) {
        return Err(format!("\"{}\" is not the page of \"{name}\"", v.title));
    }
    let shown = v.at(BUY_SLOT).map_or("nothing", |c| c.name.as_str());
    if v.own.len() != PRODUCT_SLOTS || !same(shown, "Buy Instantly") {
        return Err(format!(
            "slot {BUY_SLOT} of {} holds \"{shown}\", not \"Buy Instantly\"",
            v.own.len()
        ));
    }
    Ok(BUY_SLOT)
}

static PRICE_LINE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Price(?: per unit)?: ([\d,]+(?:\.\d+)?) coins$").unwrap());
static AMOUNT_LINE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^Amount: ([\d,]+)x?$").unwrap());

/// Words on "Buy only one!" that forbid the click.
const NOT_TO_BE_BOUGHT: [&str; 6] = [
    "cannot",
    "can't",
    "don't have",
    "not enough",
    "no sell offers",
    "inventory is full",
];

/// What one book costs on the "Instant Buy" page, if that is the page of this
/// book and its first button buys exactly one.
pub fn price_of_one(v: &View, name: &str) -> Result<f64, String> {
    if !same(&v.title, &buy_title(name)) {
        return Err(format!(
            "\"{}\" is open, expected \"{}\"",
            v.title,
            buy_title(name)
        ));
    }
    let button = v
        .at(BUY_SLOT)
        .ok_or_else(|| format!("slot {BUY_SLOT} is empty"))?;
    if v.own.len() != PRODUCT_SLOTS || !same(&button.name, "Buy only one!") {
        return Err(format!(
            "slot {BUY_SLOT} of {} holds \"{}\", not \"Buy only one!\"",
            v.own.len(),
            button.name
        ));
    }
    let lore: Vec<&str> = button.lore.iter().map(|line| line.trim()).collect();
    for line in &lore {
        if let Some(bad) = NOT_TO_BE_BOUGHT
            .iter()
            .find(|bad| line.to_lowercase().contains(*bad))
        {
            return Err(format!("\"Buy only one!\" says \"{bad}\""));
        }
    }
    // The name says one already; the lines may not say anything else.
    let amounts: Vec<String> = lore
        .iter()
        .filter_map(|l| AMOUNT_LINE.captures(l))
        .map(|c| c[1].to_string())
        .collect();
    if amounts.iter().any(|amount| amount != "1") {
        return Err(format!("\"Buy only one!\" names the amounts {amounts:?}"));
    }
    let mut prices: Vec<f64> = lore
        .iter()
        .filter_map(|l| PRICE_LINE.captures(l))
        .filter_map(|c| c[1].replace(',', "").parse().ok())
        .collect();
    // In total and per unit.
    prices.dedup();
    match prices[..] {
        [price] if price > 0.0 => Ok(price),
        _ => Err(format!("\"Buy only one!\" names the prices {prices:?}")),
    }
}

/// "[Bazaar] Bought 1x Booster Cookie for 14,083,799 coins!"
#[derive(Clone, Debug, PartialEq)]
pub struct Bought {
    pub count: u64,
    pub name: String,
    pub coins: f64,
}

/// Read that chat line (without colour codes). A player who writes it has their
/// name in front of it.
pub fn bought_line(line: &str) -> Option<Bought> {
    static LINE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"^\[Bazaar\] Bought ([\d,]+)x (.+?) for ([\d,]+(?:\.\d+)?) coins!?$").unwrap()
    });
    let c = LINE.captures(line.trim())?;
    let count = c[1].replace(',', "").parse().ok().filter(|n| *n > 0)?;
    let coins = c[3].replace(',', "").parse().ok()?;
    Some(Bought {
        count,
        name: c[2].trim().to_string(),
        coins,
    })
}

// ── The anvil ───────────────────────────────────────────────────────────────

/// Lines on "Combine Items" that may be there.
const KNOWN_LINES: [&str; 4] = [
    "",
    "Combine the items in the slots to the",
    "left and right below.",
    "Click to combine!",
];

/// Why "Combine Items" may not be clicked. Combining books costs nothing and
/// needs no level, so any other line stops the click: a cost, a warning, or a
/// harmless text nobody has read yet. `allowed` = the lines the owner has read
/// (config `book_anvil_lines`). Names every such line: the owner should have to
/// look at the page only once.
fn button_refusal(v: &View, allowed: &[String]) -> Option<String> {
    let known = |line: &str| {
        KNOWN_LINES.iter().any(|k| same(k, line)) || allowed.iter().any(|a| same(a, line))
    };
    let Some(button) = v.at(COMBINE).filter(|b| same(&b.name, COMBINE_NAME)) else {
        let shown = v.at(COMBINE).map_or("nothing", |c| c.name.as_str());
        return Some(format!(
            "slot {COMBINE} holds \"{shown}\", not \"{COMBINE_NAME}\""
        ));
    };
    let unread = button.lore.iter().filter(|line| !known(line));
    // A cost might also stand on one of the panes around it.
    let costs = |line: &&String| {
        let text = line.to_lowercase();
        (text.contains("cost") || text.contains("coins") || text.contains("exp level"))
            && !known(line)
    };
    let panes = (0..v.own.len()).filter(|i| ![LEFT, RIGHT, RESULT, COMBINE].contains(i));
    let around = panes
        .filter_map(|i| v.at(i))
        .flat_map(|c| &c.lore)
        .filter(costs);
    let mut lines: Vec<String> = Vec::new();
    for line in unread.chain(around) {
        let line = format!("\"{}\"", line.trim());
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    (!lines.is_empty()).then(|| {
        format!(
            "the anvil says {}: not in book_anvil_lines",
            lines.join(", ")
        )
    })
}

fn is_anvil(v: &View) -> Result<(), String> {
    if !same(&v.title, ANVIL_TITLE) || v.own.len() != ANVIL_SLOTS || v.bag.len() != BAG_SLOTS {
        return Err(format!(
            "\"{}\" with {} slots is open, not the anvil",
            v.title,
            v.own.len()
        ));
    }
    Ok(())
}

/// Whether the empty anvil looks as it did when it was read on 2026-12-25.
pub fn empty_anvil(v: &View, allowed: &[String]) -> Result<(), String> {
    is_anvil(v)?;
    for slot in [LEFT, RIGHT] {
        if let Some(cell) = v.at(slot) {
            return Err(format!("slot {slot} of the anvil holds {}", cell.shown()));
        }
    }
    match v.at(RESULT) {
        None => Err(format!("slot {RESULT} of the anvil is empty")),
        Some(cell) if cell.id.is_some() => Err(format!("the anvil still holds {}", cell.shown())),
        Some(_) => button_refusal(v, allowed).map_or(Ok(()), Err),
    }
}

/// Whether the window's items are there.
pub fn anvil_filled(v: &View) -> bool {
    v.at(RESULT).is_some() && v.at(COMBINE).is_some()
}

/// Two books of `low` become one of `high`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub low: String,
    pub high: String,
}

/// A click in the anvil's window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    /// Shift-click a book in the player's slot (0 to 35): it goes to the first
    /// free input.
    Put(usize),
    /// Click "Combine Items".
    Combine,
    /// Shift-click the finished book.
    Take,
    /// Click it, when the shift-click did nothing: it then is on the cursor.
    PickUp,
    /// Put the book on the cursor into a free slot of the player's (0 to 35).
    PutDown(usize),
    /// Shift-click a book in an input: it goes back to the player.
    TakeBack(usize),
}

impl Press {
    /// The slot in the window, and whether it is a shift-click.
    pub fn target(self) -> (usize, bool) {
        match self {
            Press::Put(bag) => (ANVIL_SLOTS + bag, true),
            Press::Combine => (COMBINE, false),
            Press::Take => (RESULT, true),
            Press::PickUp => (RESULT, false),
            Press::PutDown(bag) => (ANVIL_SLOTS + bag, false),
            Press::TakeBack(slot) => (slot, true),
        }
    }

    /// Whether the window shows what the click was for: the book that was clicked
    /// is in its new place. `before` = the window it was sent into.
    pub fn proved(self, before: &View, now: &View) -> bool {
        let id = |cell: Option<&Cell>| cell.and_then(|c| c.id.clone()).unwrap_or_default();
        let has = |cell: Option<&Cell>, book: &str| cell.is_some_and(|c| c.is(book));
        let gained = |book: &str| now.in_bag(book) > before.in_bag(book);
        let inputs = |v: &View, book: &str| {
            [LEFT, RIGHT]
                .iter()
                .filter(|s| has(v.at(**s), book))
                .count()
        };
        match self {
            Press::Put(bag) => {
                let book = id(before.bag.get(bag).and_then(Option::as_ref));
                now.bag.get(bag).is_some_and(Option::is_none)
                    && inputs(now, &book) == inputs(before, &book) + 1
            }
            // The preview before the click looks like the result after it: only the
            // empty inputs tell them apart.
            Press::Combine => {
                let book = id(before.at(RESULT));
                let taken = has(now.cursor.as_ref(), &book);
                now.at(LEFT).is_none()
                    && now.at(RIGHT).is_none()
                    && (now.cursor.is_none() || taken)
                    && (taken || has(now.at(RESULT), &book) || gained(&book))
            }
            Press::Take | Press::PickUp => {
                let book = id(before.at(RESULT));
                !has(now.at(RESULT), &book) && (gained(&book) || has(now.cursor.as_ref(), &book))
            }
            Press::PutDown(_) => now.cursor.is_none() && gained(&id(before.cursor.as_ref())),
            Press::TakeBack(slot) => now.at(slot).is_none() && gained(&id(before.at(slot))),
        }
    }
}

/// What the visit has done so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub puts: u8,
    pub combined: bool,
    pub takes: u8,
    /// Books of the higher level in the inventory when the window opened.
    pub had: u64,
}

impl Progress {
    pub fn note(&mut self, press: Press) {
        match press {
            Press::Put(_) => self.puts += 1,
            Press::Combine => self.combined = true,
            Press::Take | Press::PickUp => self.takes += 1,
            Press::PutDown(_) | Press::TakeBack(_) => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Move {
    Press(Press),
    /// The window may still change; what is missing.
    Wait(&'static str),
    Stop(String),
    /// "Combine Items" isn't as anybody has read it ([`button_refusal`]). Another
    /// visit would see the same.
    Unread(String),
    /// The new book is in the inventory and the anvil is empty.
    Done,
}

/// The next step of combining one pair. No click that isn't certain, and
/// "Combine Items" at most once.
pub fn next_move(v: &View, pair: &Pair, done: &Progress, allowed: &[String]) -> Move {
    if let Err(why) = is_anvil(v) {
        return Move::Stop(why);
    }
    if let Some(book) = &v.cursor {
        return put_down(v, book, &[&pair.low, &pair.high]);
    }
    let (left, right, result) = (v.at(LEFT), v.at(RIGHT), v.at(RESULT));
    if done.combined {
        return match (left, right, result) {
            (None, None, Some(r)) if r.is(&pair.high) => match done.takes {
                0 => Move::Press(Press::Take),
                1 => Move::Press(Press::PickUp),
                _ => Move::Stop("the finished book can't be taken".to_string()),
            },
            (None, None, _) if v.in_bag(&pair.high) > done.had => Move::Done,
            _ => Move::Wait("the finished book"),
        };
    }
    if let Some(other) = [left, right]
        .into_iter()
        .flatten()
        .find(|c| !c.is(&pair.low))
    {
        return Move::Stop(format!("the anvil holds {}", other.shown()));
    }
    let filled = usize::from(left.is_some()) + usize::from(right.is_some());
    if filled != usize::from(done.puts) {
        return if done.puts == 0 {
            Move::Stop("a book lies in the anvil already".to_string())
        } else {
            Move::Wait("the book in the anvil")
        };
    }
    if filled == 2 {
        return match result {
            Some(r) if r.is(&pair.high) => match button_refusal(v, allowed) {
                Some(why) => Move::Unread(why),
                None => Move::Press(Press::Combine),
            },
            Some(r) if r.id.is_some() => {
                Move::Stop(format!("two {} would make {}", pair.low, r.shown()))
            }
            _ => Move::Wait("the book the two would make"),
        };
    }
    if filled == 0 {
        if let Some(why) = button_refusal(v, allowed) {
            return Move::Unread(why);
        }
        if let Err(why) = empty_anvil(v, allowed) {
            return Move::Stop(why);
        }
    }
    if v.in_bag(&pair.low) < 2 - filled as u64 {
        return Move::Stop(format!("fewer than two {} in the inventory", pair.low));
    }
    match v
        .bag
        .iter()
        .position(|c| c.as_ref().is_some_and(|c| c.is(&pair.low)))
    {
        Some(bag) => Move::Press(Press::Put(bag)),
        None => Move::Stop(format!("no single {} in the inventory", pair.low)),
    }
}

fn put_down(v: &View, book: &Cell, ours: &[&str]) -> Move {
    if !ours.iter().any(|id| book.is(id)) {
        return Move::Stop(format!("{} is on the cursor", book.shown()));
    }
    match v.free_bag_slot() {
        Some(bag) => Move::Press(Press::PutDown(bag)),
        None => Move::Stop("no free slot for the book on the cursor".to_string()),
    }
}

/// Bring our books out of the anvil, before the visit gives up or because one is
/// missing. What isn't ours stays where it is.
pub fn way_back(v: &View, ours: &[&str]) -> Move {
    if let Err(why) = is_anvil(v) {
        return Move::Stop(why);
    }
    if let Some(book) = &v.cursor {
        return put_down(v, book, ours);
    }
    let holds = |slot: usize| v.at(slot).is_some_and(|c| ours.iter().any(|id| c.is(id)));
    if v.free_bag_slot().is_none() {
        return Move::Stop("no free slot for the books in the anvil".to_string());
    }
    if let Some(slot) = [LEFT, RIGHT].into_iter().find(|slot| holds(*slot)) {
        return Move::Press(Press::TakeBack(slot));
    }
    // With books in the inputs it only shows what they would make.
    if v.at(LEFT).is_none() && v.at(RIGHT).is_none() && holds(RESULT) {
        return Move::Press(Press::Take);
    }
    Move::Done
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    // Pages the way the bot saves them, for src/bot/client/book_visit_tests.rs too.
    // The search, product and "Instant Buy" pages look as they did on 2026-12-26,
    // the empty anvil as on 2026-12-25; everything else in the anvil is a guess.

    /// "ENCHANTMENT_QUANTUM_3" as an item, the way it lies in an inventory.
    pub fn book(id: &str) -> Value {
        let (name, level) = id
            .strip_prefix("ENCHANTMENT_")
            .unwrap()
            .rsplit_once('_')
            .unwrap();
        json!({
            "count": 1,
            "displayName": "Enchanted Book",
            "lore": [format!("{name} {level}"), "", "Combinable in Anvil", "", "RARE"],
            "tag": "ENCHANTED_BOOK",
            "enchantments": {name.to_lowercase(): level.parse::<u64>().unwrap()},
        })
    }

    pub fn thing(name: &str, lore: &[&str]) -> Value {
        json!({"count": 1, "displayName": name, "lore": lore})
    }

    /// A menu of `own` slots. `bag` lies in the player's slots from the first on, ""
    /// for an empty one, and the SkyBlock menu in the last.
    pub fn menu(own: usize, things: &[(usize, Value)], bag: &[&str]) -> Value {
        let mut slots = vec![json!({"empty": true}); own + BAG_SLOTS];
        for (slot, thing) in things {
            slots[*slot] = thing.clone();
        }
        for (slot, id) in bag.iter().enumerate().filter(|(_, id)| !id.is_empty()) {
            slots[own + slot] = book(id);
        }
        let mut star = thing("SkyBlock Menu (Click)", &[]);
        star["tag"] = json!("SKYBLOCK_MENU");
        slots[own + 35] = star;
        json!({ "slots": slots })
    }

    pub fn results(names: &[&str], bag: &[&str]) -> Value {
        let found: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, name)| (11 + i, thing(name, &[])))
            .collect();
        menu(54, &found, bag)
    }

    pub fn product(bag: &[&str]) -> Value {
        let lore = [
            "Price per unit: 1,300,000 coins",
            "",
            "Click to pick amount!",
        ];
        menu(
            36,
            &[
                (BUY_SLOT, thing("Buy Instantly", &lore)),
                (15, thing("Create Buy Order", &[])),
            ],
            bag,
        )
    }

    pub fn instant_buy(name: &str, price: &str, bag: &[&str]) -> Value {
        let price = format!("Price: {price} coins");
        let lore = [name, "", "Amount: 1x", "", &price, "", "Click to buy now!"];
        menu(
            36,
            &[
                (BUY_SLOT, thing("Buy only one!", &lore)),
                (12, thing("Buy a stack!", &[])),
            ],
            bag,
        )
    }

    /// The anvil with books in its left, right and result slot, "" for none.
    pub fn anvil(inside: [&str; 3], bag: &[&str]) -> Value {
        let combine = [
            "Combine the items in the slots to the",
            "left and right below.",
        ];
        let place = [
            "Place a target item in the left slot",
            "and a sacrifice item in the right slot",
        ];
        // Everything but the inputs is full of panes.
        let mut things: Vec<_> = (0..ANVIL_SLOTS)
            .filter(|i| ![LEFT, RIGHT].contains(i))
            .map(|i| (i, thing("", &[])))
            .collect();
        things.push((
            11,
            thing("Item to Upgrade", &["The item you want to upgrade should"]),
        ));
        things.push((RESULT, thing("Anvil", &place)));
        things.push((COMBINE, thing("Combine Items", &combine)));
        for (slot, id) in [LEFT, RIGHT, RESULT].into_iter().zip(inside) {
            if !id.is_empty() {
                things.push((slot, book(id)));
            }
        }
        menu(54, &things, bag)
    }

    /// A saved page as the parser gets it.
    fn view(title: &str, page: &Value) -> View {
        let cell = |slot: &Value| {
            (slot["empty"] != true).then(|| {
                let mut data = slot.clone();
                data["id"] = slot["tag"].clone();
                Cell {
                    name: slot["displayName"].as_str().unwrap().to_string(),
                    lore: serde_json::from_value(slot["lore"].clone()).unwrap(),
                    id: book_id(&data).or_else(|| slot["tag"].as_str().map(String::from)),
                    count: slot["count"].as_i64().unwrap(),
                }
            })
        };
        let slots: Vec<_> = page["slots"].as_array().unwrap().iter().map(cell).collect();
        let (own, bag) = slots.split_at(slots.len() - BAG_SLOTS);
        View {
            title: title.to_string(),
            own: own.to_vec(),
            bag: bag.to_vec(),
            cursor: None,
        }
    }

    const Q3: &str = "ENCHANTMENT_QUANTUM_3";
    const Q4: &str = "ENCHANTMENT_QUANTUM_4";
    const NAME: &str = "Quantum III";

    fn pair() -> Pair {
        Pair {
            low: Q3.into(),
            high: Q4.into(),
        }
    }

    fn in_anvil(inside: [&str; 3], bag: &[&str]) -> View {
        view("Anvil", &anvil(inside, bag))
    }

    fn after(puts: u8) -> Progress {
        Progress {
            puts,
            ..Progress::default()
        }
    }

    fn combined(takes: u8) -> Progress {
        Progress {
            puts: 2,
            combined: true,
            takes,
            had: 0,
        }
    }

    fn next(v: &View, done: &Progress) -> Move {
        next_move(v, &pair(), done, &[])
    }

    fn unread(v: &View, done: &Progress, lines: &[&str]) {
        match next(v, done) {
            Move::Unread(said) if lines.iter().all(|line| said.contains(line)) => {}
            other => panic!("{other:?}, expected a word on {lines:?}"),
        }
    }

    fn stops(v: &View, done: &Progress, why: &str) {
        match next(v, done) {
            Move::Stop(said) if said.contains(why) => {}
            other => panic!("{other:?}, expected a stop with \"{why}\""),
        }
    }

    #[test]
    fn a_book_is_known_by_its_enchantment() {
        let data =
            json!({"id": "ENCHANTED_BOOK", "enchantments": {"ultimate_wise": 5}, "uuid": "x"});
        let id = Some("ENCHANTMENT_ULTIMATE_WISE_5".to_string());
        assert_eq!(book_id(&data), id);
        assert_eq!(book_id(&json!({ "nbt": data })), id);
        assert_eq!(book_id(&json!({"nbt": {"ExtraAttributes": data}})), id);
        // Two enchantments, none, another item, no level.
        for other in [
            json!({"id": "ENCHANTED_BOOK", "enchantments": {"quantum": 3, "growth": 5}}),
            json!({"id": "ENCHANTED_BOOK", "enchantments": {}}),
            json!({"id": "ENCHANTED_BOOK"}),
            json!({"id": "HYPERION", "enchantments": {"quantum": 3}}),
            json!({"id": "ENCHANTED_BOOK", "enchantments": {"quantum": 0}}),
        ] {
            assert_eq!(book_id(&other), None, "{other}");
        }
    }

    #[test]
    fn an_inventory_counts_only_once_it_is_loaded() {
        let slot = |id: &str| {
            let book = book(id);
            let data = json!({"id": "ENCHANTED_BOOK", "enchantments": book["enchantments"]});
            json!({"count": 1, "tag": "ENCHANTED_BOOK", "nbt": {"minecraft:custom_data": data}})
        };
        let mut slots = vec![Value::Null; 46];
        (slots[9], slots[20], slots[21]) = (slot(Q3), slot(Q3), slot(Q4));
        // Armour and the crafting grid aren't the inventory.
        slots[5] = slot(Q3);
        let json = |slots: &[Value]| json!({ "slots": slots }).to_string();
        assert_eq!(inventory_books(&json(&slots)), None, "no menu star");
        slots[44] = json!({"count": 1, "tag": "SKYBLOCK_MENU"});
        let books = inventory_books(&json(&slots)).unwrap();
        assert_eq!(
            books,
            Books::from([(Q3.to_string(), 2), (Q4.to_string(), 1)])
        );
        assert_eq!(inventory_books("nonsense"), None);
    }

    #[test]
    fn only_the_exact_name_is_clicked_in_the_search() {
        let found = |names: &[&str]| search_result(&view("x", &results(names, &[])), "Quantum I");
        assert_eq!(found(&["Quantum II", "Quantum I", "Quantum III"]), Ok(12));
        assert!(
            found(&["Quantum II", "Quantum III"]).is_err(),
            "a part of other names"
        );
        assert!(found(&["Quantum I", "Quantum I"]).is_err());
    }

    #[test]
    fn buy_instantly_is_clicked_on_the_page_of_the_book_only() {
        let button = |title: &str| buy_button(&view(title, &product(&[])), NAME);
        assert_eq!(button("Quantum ➜ Quantum III"), Ok(BUY_SLOT));
        for title in [
            "Quantum ➜ Quantum II",
            "Quantum III",
            "Quantum III ➜ Instant Buy",
            "Big Quantum III",
        ] {
            assert!(button(title).is_err(), "{title}");
        }
        let other = menu(36, &[(BUY_SLOT, thing("Sell Instantly", &[]))], &[]);
        assert!(buy_button(&view("Quantum ➜ Quantum III", &other), NAME).is_err());
    }

    #[test]
    fn buy_only_one_is_clicked_only_when_it_says_so() {
        let title = "Quantum III ➜ Instant Buy";
        let page = instant_buy(NAME, "1,300,000.5", &[]);
        assert_eq!(price_of_one(&view(title, &page), NAME), Ok(1_300_000.5));

        let read = |lore: &[&str]| {
            let mut page = page.clone();
            page["slots"][BUY_SLOT]["lore"] = json!(lore);
            price_of_one(&view(title, &page), NAME)
        };
        assert_eq!(
            read(&["Price per unit: 5 coins", "Price: 5 coins"]),
            Ok(5.0)
        );
        let changed = |lore: &[&str]| read(lore).unwrap_err();
        assert!(changed(&["Amount: 64x", "Price: 5 coins"]).contains("64"));
        assert!(changed(&["Amount: 1x"]).contains("prices"));
        assert!(changed(&["Amount: 1x", "Price: 5 coins", "Price: 6 coins"]).contains("prices"));
        assert!(
            changed(&["Amount: 1x", "Price: 5 coins", "You cannot afford this!"])
                .contains("cannot")
        );
        assert!(
            changed(&["Amount: 1x", "Price: 5 coins", "No sell offers!"])
                .contains("no sell offers")
        );

        // Another window, another book, another level, another button.
        for title in [
            "Quantum II ➜ Instant Buy",
            "Are you sure?",
            "Quantum III ➜ Instant Sell",
        ] {
            assert!(price_of_one(&view(title, &page), NAME)
                .unwrap_err()
                .contains("is open"));
        }
        let mut stack = page.clone();
        stack["slots"][BUY_SLOT]["displayName"] = json!("Buy a stack!");
        assert!(price_of_one(&view(title, &stack), NAME)
            .unwrap_err()
            .contains("Buy a stack!"));
    }

    #[test]
    fn a_name_that_may_be_cut_in_a_title_is_left_out() {
        assert!(titles_fit("Quantum III") && titles_fit("Big Brain V"));
        assert!(!titles_fit("First Impression III"));
    }

    #[test]
    fn only_the_bazaars_own_line_counts_as_bought() {
        let line = "[Bazaar] Bought 1x Quantum III for 1,300,000.5 coins!";
        let bought = Bought {
            count: 1,
            name: NAME.into(),
            coins: 1_300_000.5,
        };
        assert_eq!(bought_line(line), Some(bought));
        for other in [
            "Somebody: [Bazaar] Bought 1x Quantum III for 1 coins!",
            "[MVP+] Somebody: [Bazaar] Bought 1x Quantum III for 1 coins!",
            "[Bazaar] Sold 1x Quantum III for 1,300,000 coins!",
            "[Bazaar] Executing instant buy...",
        ] {
            assert_eq!(bought_line(other), None, "{other}");
        }
    }

    #[test]
    fn a_pair_is_combined_click_by_click() {
        let v = in_anvil([""; 3], &["ENCHANTMENT_GROWTH_5", Q3, Q3]);
        assert_eq!(next(&v, &after(0)), Move::Press(Press::Put(1)));
        let v = in_anvil([Q3, "", ""], &["ENCHANTMENT_GROWTH_5", Q3]);
        assert_eq!(next(&v, &after(1)), Move::Press(Press::Put(1)));
        let v = in_anvil([Q3, Q3, Q4], &[]);
        assert_eq!(next(&v, &after(2)), Move::Press(Press::Combine));
        let v = in_anvil(["", "", Q4], &[]);
        assert_eq!(next(&v, &combined(0)), Move::Press(Press::Take));
        assert_eq!(
            next(&v, &combined(1)),
            Move::Press(Press::PickUp),
            "the shift-click did nothing"
        );
        assert!(matches!(next(&v, &combined(2)), Move::Stop(_)));
        let mut held = in_anvil([""; 3], &[Q3]);
        held.cursor = in_anvil([Q4, "", ""], &[]).own[LEFT].clone();
        assert_eq!(next(&held, &combined(2)), Move::Press(Press::PutDown(1)));
        assert_eq!(next(&in_anvil([""; 3], &[Q4]), &combined(1)), Move::Done);
        // It was there before.
        let had = Progress {
            had: 1,
            ..combined(1)
        };
        assert!(matches!(
            next(&in_anvil([""; 3], &[Q4]), &had),
            Move::Wait(_)
        ));
        // Nothing is clicked twice while the window lags behind.
        assert!(matches!(
            next(&in_anvil([""; 3], &[Q3, Q3]), &after(1)),
            Move::Wait(_)
        ));
        assert!(matches!(
            next(&in_anvil([Q3, Q3, Q4], &[]), &combined(0)),
            Move::Wait(_)
        ));
        assert_eq!(Press::Put(1).target(), (55, true));
        assert_eq!(Press::Combine.target(), (22, false));
    }

    #[test]
    fn a_line_nobody_has_read_stops_the_combine() {
        let with = |slot: usize, line: &str| {
            let mut page = anvil([Q3, Q3, Q4], &[]);
            page["slots"][slot]["lore"]
                .as_array_mut()
                .unwrap()
                .push(json!(line));
            view("Anvil", &page)
        };
        unread(
            &with(COMBINE, "Cost: 5 Exp Levels"),
            &after(2),
            &["Exp Levels"],
        );
        unread(
            &with(COMBINE, "The result can't be traded"),
            &after(2),
            &["can't be traded"],
        );
        unread(&with(11, "This costs 500 coins"), &after(2), &["500 coins"]);
        assert_eq!(
            next(&with(COMBINE, "Click to combine!"), &after(2)),
            Move::Press(Press::Combine)
        );
        // The owner has read this one.
        let allowed = ["A new line".to_string()];
        let v = with(COMBINE, "A new line");
        assert_eq!(
            next_move(&v, &pair(), &after(2), &allowed),
            Move::Press(Press::Combine)
        );
        // Not even the first book goes in when the empty anvil names a cost.
        let mut page = anvil([""; 3], &[Q3, Q3]);
        page["slots"][COMBINE]["lore"] = json!(["Cost: 5 Exp Levels"]);
        unread(&view("Anvil", &page), &after(0), &["Exp Levels"]);
        page["slots"][COMBINE]["displayName"] = json!("Error!");
        unread(&view("Anvil", &page), &after(0), &["Error!"]);
    }

    /// Whoever allows them reads them all at once.
    #[test]
    fn every_unread_line_is_named() {
        let mut page = anvil([Q3, Q3, Q4], &[]);
        page["slots"][COMBINE]["lore"] = json!(["", "Cost", "0 Exp Levels", "Click to combine!"]);
        page["slots"][11]["lore"] = json!(["Costs 500 coins", "0 Exp Levels"]);
        let v = view("Anvil", &page);
        unread(
            &v,
            &after(2),
            &["\"Cost\", \"0 Exp Levels\", \"Costs 500 coins\":"],
        );
        let all = ["Cost", "0 Exp Levels", "Costs 500 coins"].map(String::from);
        assert_eq!(
            next_move(&v, &pair(), &after(2), &all),
            Move::Press(Press::Combine)
        );
        assert!(matches!(
            next_move(&v, &pair(), &after(2), &all[..2]),
            Move::Unread(why) if !why.contains("Exp Levels")
        ));
    }

    #[test]
    fn only_the_right_book_comes_out() {
        let (q5, b4) = ("ENCHANTMENT_QUANTUM_5", "ENCHANTMENT_BIG_BRAIN_4");
        for wrong in [Q3, q5, b4] {
            stops(&in_anvil([Q3, Q3, wrong], &[]), &after(2), wrong);
        }
        // "These items cannot be combined!"
        let mut page = anvil([Q3, Q3, ""], &[]);
        page["slots"][RESULT] = thing("Error", &["These items cannot be combined!"]);
        assert!(matches!(
            next(&view("Anvil", &page), &after(2)),
            Move::Wait(_)
        ));
        // What isn't of this pair is never touched.
        stops(&in_anvil([Q3, b4, ""], &[]), &after(2), b4);
        stops(&in_anvil([b4, "", ""], &[Q3, Q3]), &after(0), b4);
        stops(&in_anvil([Q3, "", ""], &[Q3, Q3]), &after(0), "already");
        stops(&in_anvil(["", "", b4], &[Q3, Q3]), &after(0), b4);
        let mut held = in_anvil([""; 3], &[Q3, Q3]);
        held.cursor = in_anvil([b4, "", ""], &[]).own[LEFT].clone();
        stops(&held, &after(0), "cursor");
        stops(&in_anvil([""; 3], &[Q3]), &after(0), "fewer than two");
        // Two books on one slot are no single book.
        let mut page = anvil([""; 3], &[Q3]);
        page["slots"][54]["count"] = json!(2);
        stops(&view("Anvil", &page), &after(0), "no single");
        // Another window, or one of another size.
        stops(
            &view("Bazaar", &anvil([""; 3], &[Q3, Q3])),
            &after(0),
            "not the anvil",
        );
        stops(
            &view("Anvil", &menu(36, &[], &[Q3, Q3])),
            &after(0),
            "not the anvil",
        );
    }

    #[test]
    fn a_book_on_the_cursor_needs_a_free_slot() {
        let mut v = in_anvil([""; 3], &[Q3; 35]);
        v.cursor = v.bag[0].clone();
        stops(&v, &after(0), "no free slot");
    }

    #[test]
    fn the_way_back_takes_only_what_is_ours() {
        let b4 = "ENCHANTMENT_BIG_BRAIN_4";
        let back = |v: &View| way_back(v, &[Q3, Q4]);
        assert_eq!(
            back(&in_anvil([Q3, Q3, Q4], &[])),
            Move::Press(Press::TakeBack(LEFT))
        );
        assert_eq!(
            back(&in_anvil(["", Q3, ""], &[])),
            Move::Press(Press::TakeBack(RIGHT))
        );
        assert_eq!(back(&in_anvil(["", "", Q4], &[])), Move::Press(Press::Take));
        // It is only shown what the two would make.
        assert_eq!(back(&in_anvil([b4, b4, Q4], &[])), Move::Done);
        assert_eq!(back(&in_anvil([b4, "", b4], &[])), Move::Done);
        assert_eq!(back(&in_anvil([""; 3], &[Q3])), Move::Done);
        let mut held = in_anvil([Q3, "", ""], &[]);
        held.cursor = held.own[LEFT].clone();
        assert_eq!(back(&held), Move::Press(Press::PutDown(0)));
        held.cursor.as_mut().unwrap().id = Some(b4.into());
        assert!(matches!(back(&held), Move::Stop(_)));
        assert!(
            matches!(back(&in_anvil([Q3, "", ""], &[b4; 35])), Move::Stop(_)),
            "full inventory"
        );
        assert!(matches!(
            back(&view("Bazaar", &anvil([Q3, "", ""], &[]))),
            Move::Stop(_)
        ));
    }

    #[test]
    fn a_click_is_proved_by_the_book_in_its_new_place() {
        let start = in_anvil([""; 3], &[Q3, Q3]);
        let one_in = in_anvil([Q3, "", ""], &["", Q3]);
        assert!(Press::Put(0).proved(&start, &one_in));
        assert!(!Press::Put(0).proved(&start, &start));

        // The preview is no result.
        let full = in_anvil([Q3, Q3, Q4], &[]);
        assert!(!Press::Combine.proved(&full, &full));
        assert!(
            !Press::Combine.proved(&full, &in_anvil([""; 3], &[Q3, Q3])),
            "it gave them back"
        );
        let made = in_anvil(["", "", Q4], &[]);
        assert!(Press::Combine.proved(&full, &made));
        assert!(Press::Combine.proved(&full, &in_anvil([""; 3], &[Q4])));
        // The client's guess that the button is on the cursor.
        let mut guess = made.clone();
        guess.cursor = full.own[COMBINE].clone();
        assert!(!Press::Combine.proved(&full, &guess));

        let done = in_anvil([""; 3], &[Q4]);
        assert!(Press::Take.proved(&made, &done) && !Press::Take.proved(&made, &made));
        let mut held = in_anvil([""; 3], &[]);
        held.cursor = made.own[RESULT].clone();
        assert!(Press::PickUp.proved(&made, &held));
        assert!(Press::PutDown(0).proved(&held, &done) && !Press::PutDown(0).proved(&held, &held));
        assert!(
            Press::TakeBack(LEFT).proved(&in_anvil([Q3, "", ""], &[]), &in_anvil([""; 3], &[Q3]))
        );
    }
}
