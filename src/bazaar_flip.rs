//! Turns a filled buy order into its sell offer with the bazaar's own "Flip
//! Order" button (`bazaar_flip_orders`), instead of claiming the goods and
//! putting them up again.
//!
//! A right click on the filled order opens "Order options", a left click on
//! "Flip Order" there the price sign; then Hypixel turns the order into a sell
//! offer of all its units in the same order slot. That saves 3 to 4 clicks,
//! about 26 s and the room in the inventory per lot, and probably the offer's
//! share of the daily limit (`bazaar_limit`).
//!
//! It goes live in stages, because nobody here has seen the options of a filled
//! order yet: `log` writes down what it would do, `probe` opens the options of
//! up to [`MAX_PROBES`] orders and writes them down, `on` flips.
//!
//! Here are the rules ([`verdict`], [`button_fits`]), the counts of the session
//! ([`Session`]) and the flip whose answer is missing ([`Pending`], kept in
//! `bazaar_flip.json`). The clicks are in `src/bot/client/order_flip.rs`.
//!
//! One lock at a time: [`mode`] looks at the session, and a parking_lot lock
//! taken twice by one thread freezes the bot (2026-12-22). So nothing is booked
//! or logged under one either.
//!
//! Log lines, all `[BzFlip]`: `WOULD FLIP`, `not flipping`, `flipping`,
//! `FLIPPED`, `failed (n of 2)`, `UNKNOWN`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::bazaar_ledger::item_key;
use crate::bazaar_market::MarketQuote;
use crate::bazaar_night::ShownBuy;

/// Longest a flip takes from its right click to the end of the pass.
pub const FLIP_MAX_SECS: u64 = 15;
/// The queue's timeout for a visit to the orders. The longer one is for a flip:
/// a visit reads the orders 10 s after its start at the latest.
const VISIT_SECS: u64 = 15;
const FLIP_VISIT_SECS: u64 = 26;
/// So many failed flips switch them off until the next start.
pub const MAX_FAILURES: u32 = 2;
/// Orders whose options `probe` looks at in a session.
pub const MAX_PROBES: u32 = 3;
/// Items whose order text is written down in a session.
const MAX_LORES: usize = 10;
/// Right clicks on one order: a flip that gave way to an AH buy may be tried
/// once more, a probe not.
const MAX_CLICKS_PROBE: u32 = 1;
const MAX_CLICKS_ON: u32 = 2;
/// After so many looks that show neither the buy order nor its offer, a flip
/// without an answer is given up.
const MAX_LOOKS: u32 = 3;
/// A flip that was given up is still booked if its line comes within this time.
const LATE_MAX: Duration = Duration::from_secs(60);
const RECORD_FILE: &str = "bazaar_flip.json";

// ── Mode ────────────────────────────────────────────────────────────────────

/// Setting `bazaar_flip_orders`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Log,
    Probe,
    On,
}

/// The mode for a config value, and what to tell the user about it.
pub fn parse_mode(value: &str) -> (Mode, Option<&'static str>) {
    match value.trim().to_lowercase().as_str() {
        "off" => (Mode::Off, None),
        "log" => (Mode::Log, None),
        "probe" => (Mode::Probe, None),
        "on" => (Mode::On, None),
        _ => (
            Mode::Off,
            Some(
                "bazaar_flip_orders must be \"off\", \"log\", \"probe\" or \"on\" — flips are off",
            ),
        ),
    }
}

/// What this module remembers.
struct Shared {
    configured: Mutex<Mode>,
    /// See [`visit_timeout_secs`].
    visit_secs: Mutex<u64>,
    session: Mutex<Session>,
    records: Mutex<Records>,
}

impl Shared {
    fn new() -> Self {
        Self {
            configured: Mutex::default(),
            visit_secs: Mutex::new(VISIT_SECS),
            session: Mutex::default(),
            records: Mutex::new(Records {
                file: record_path(),
                ..Records::default()
            }),
        }
    }
}

#[cfg(not(test))]
fn shared() -> &'static Shared {
    static SHARED: Lazy<Shared> = Lazy::new(Shared::new);
    &SHARED
}

/// Each test thread has its own: tests run side by side, and one that saves the
/// panel's settings must not switch off the flips of another.
#[cfg(test)]
fn shared() -> &'static Shared {
    thread_local!(static SHARED: &'static Shared = Box::leak(Box::new(Shared::new())));
    SHARED.with(|s| *s)
}

/// Apply `bazaar_flip_orders`: at the start and after a save in the panel. What
/// the session counted stays, so that no save revives flips that failed.
pub fn configure(value: &str) {
    let (mode, problem) = parse_mode(value);
    if let Some(problem) = problem {
        warn!("[BzFlip] {}", problem);
    }
    let before = std::mem::replace(&mut *shared().configured.lock(), mode);
    let found = shared().records.lock().read_file();
    match found {
        Ok(Some(p)) => info!(
            "[BzFlip] A flip from before the restart is open: {} x{} @ {:.1}, the next look at the orders decides",
            p.name, p.units, p.sell_price
        ),
        Ok(None) => {}
        Err(e) => warn!("[BzFlip] {} is unreadable ({}), no flip is open", RECORD_FILE, e),
    }
    if mode == before {
        return;
    }
    info!(
        "[BzFlip] Filled buy orders: {}",
        match mode {
            Mode::Off => "claimed, no flips any more",
            Mode::Log => "log only, no click",
            Mode::Probe => "looking at the options of up to 3 orders",
            Mode::On => "flipped to sell offers",
        }
    );
    if mode != self::mode() {
        warn!("[BzFlip] Two flips failed in this session: they stay off until the next start");
    }
}

/// The configured mode, but off once too many flips failed.
fn mode_of(configured: Mode, session: &Session) -> Mode {
    if session.failures >= MAX_FAILURES {
        Mode::Off
    } else {
        configured
    }
}

/// What to do with filled buy orders right now.
pub fn mode() -> Mode {
    let configured = *shared().configured.lock();
    mode_of(configured, &shared().session.lock())
}

fn visit_secs(mode: Mode, ignores_ah_window: bool) -> u64 {
    match mode {
        // The night module counts on a short look (`bazaar_night::LOOK_MAX`):
        // the bot must not go offline with a menu open.
        _ if ignores_ah_window => VISIT_SECS,
        Mode::Probe | Mode::On => FLIP_VISIT_SECS,
        Mode::Off | Mode::Log => VISIT_SECS,
    }
}

/// The queue's timeout for the visit to the orders that it starts now.
pub fn visit_timeout_secs() -> u64 {
    let secs = visit_secs(mode(), crate::bazaar_cleanup::ignores_ah_window());
    *shared().visit_secs.lock() = secs;
    secs
}

/// Whether the running visit has the time for a flip. The queue asks for the
/// timeout once, so not when flips were switched on in the panel meanwhile.
pub fn visit_has_time() -> bool {
    *shared().visit_secs.lock() >= FLIP_VISIT_SECS
}

// ── The order ───────────────────────────────────────────────────────────────

/// A filled buy order.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub name: String,
    pub tag: Option<String>,
    pub units: u64,
    pub price: f64,
}

impl Order {
    pub fn key(&self) -> String {
        order_key(&self.name, self.units, self.price)
    }
}

fn order_key(name: &str, units: u64, price: f64) -> String {
    format!("{}|{}|{:.1}", item_key(name), units, price)
}

/// A sell offer in the orders window.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub name: String,
    pub units: u64,
    pub price: f64,
}

/// Whether two prices are the same but for how Hypixel shows them.
pub fn same_price(a: f64, b: f64) -> bool {
    (a - b).abs() <= (b * 1e-6).max(0.15)
}

fn count(text: &str) -> Option<u64> {
    text.replace(',', "").parse().ok()
}

/// Units of a buy order that is full and that nothing was taken out of, by its
/// text. "Filled" still counts what was claimed before, and large numbers are
/// shortened ("71.7k"): then it is None.
pub fn full_units(lore: &[String]) -> Option<u64> {
    static ORDERED: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"^\s*Order amount: ([\d,]+)x\s*$").unwrap());
    static FILLED: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"^\s*Filled: ([\d,]+)/([\d,]+)(?:\s|$)").unwrap());
    static WAITING: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"^\s*You have ([\d,]+) items? to claim").unwrap());

    let lore: Vec<String> = lore
        .iter()
        .map(|l| crate::utils::remove_minecraft_colors(l))
        .collect();
    let find = |line: &Regex| lore.iter().find_map(|l| line.captures(l));
    let ordered = count(&find(&ORDERED)?[1])?;
    let filled = find(&FILLED)?;
    let shown = [
        count(&filled[1])?,
        count(&filled[2])?,
        count(&find(&WAITING)?[1])?,
    ];
    (ordered > 0 && shown.iter().all(|n| *n == ordered)).then_some(ordered)
}

/// The facts that decide whether an order is flipped.
#[derive(Clone, Debug)]
pub struct Look {
    /// `enable_bazaar_flips`. Without it the bot puts up no offer by itself.
    pub flips_enabled: bool,
    /// Whether a yes leads to a click, and whether the visit has time for it.
    pub clicks: bool,
    pub has_time: bool,
    pub cleanup_or_break: bool,
    /// The last flip has no answer yet.
    pub pending: bool,
    pub tried: bool,
    pub units: Option<u64>,
    /// The order log has it. The owner's own order is only claimed: a flip
    /// would put its goods up for sale at once.
    pub ordered_here: bool,
    pub never_sold: bool,
    pub craft_waits: bool,
    pub for_later: bool,
    /// More of it waits for its offer, or lies in the inventory (None: can't be
    /// read). The normal way sells that together.
    pub more_waits: bool,
    pub more_here: Option<bool>,
    pub quote: Option<MarketQuote>,
    pub floor: Option<f64>,
}

/// The price to flip an order at, or why it is not flipped.
pub fn verdict(look: &Look) -> Result<f64, &'static str> {
    for (holds, reason) in [
        (!look.flips_enabled, "bazaar flips are switched off"),
        (
            look.clicks && !look.has_time,
            "this visit started with the short timeout",
        ),
        (look.cleanup_or_break, "login cleanup or break"),
        (look.pending, "the last flip has no answer yet"),
        (look.tried, "tried before in this session"),
        (look.units.is_none(), "its units can't be read exactly"),
        (!look.ordered_here, "not ordered by the bot"),
        (look.never_sold, "never sold or kept for a craft"),
        (look.craft_waits, "a craft waits for it"),
        (look.for_later, "collected for later"),
        (look.more_waits, "more of it waits for its offer"),
        (
            look.more_here == Some(true),
            "more of it lies in the inventory",
        ),
        (look.more_here.is_none(), "the inventory can't be read"),
        (look.quote.is_none(), "no fresh price"),
    ] {
        if holds {
            return Err(reason);
        }
    }
    crate::bazaar_pricing::new_offer_price(None, look.quote, look.floor).ok_or("nobody sells it")
}

/// A flip in the log: item, units and price, and where the price comes from.
pub fn describe(order: &Order, price: f64, look: &Look) -> String {
    let coins = |p: Option<f64>| p.map_or("none".to_string(), |p| format!("{p:.1}"));
    format!(
        "{} x{} @ {:.1} (paid {:.1}, lowest offer {}, floor {})",
        order.name,
        order.units,
        price,
        order.price,
        coins(look.quote.map(|q| q.best_ask)),
        coins(look.floor)
    )
}

/// The price as it is typed: one decimal, no separators.
pub fn sign_text(price: f64) -> String {
    format!("{price:.1}")
}

// ── The button ──────────────────────────────────────────────────────────────

pub const BUTTON: &str = "Flip Order";
/// In the button's text when Hypixel won't flip the order.
pub const REFUSAL: &str = "can't be flipped";

/// The numbers in a text, without shortened ones ("71.7k").
fn numbers(text: &str) -> Vec<f64> {
    static NUMBER: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(\d[\d,]*(?:\.\d+)?)([a-zA-Z]?)").unwrap());
    NUMBER
        .captures_iter(&crate::utils::remove_minecraft_colors(text))
        .filter(|c| !matches!(&c[2], "k" | "K" | "m" | "M" | "b" | "B"))
        .filter_map(|c| c[1].replace(',', "").parse().ok())
        .collect()
}

/// Whether the button in slot 15 of "Order options" flips this very order, or
/// why not. Its second line has the units, its fourth the price paid; that is
/// what mods read there, the first probes have to confirm it.
pub fn button_fits(name: &str, lore: &[String], order: &Order) -> Result<(), String> {
    if !name.contains(BUTTON) {
        return Err(format!("it is \"{name}\""));
    }
    if let Some(line) = lore.iter().find(|l| l.to_lowercase().contains(REFUSAL)) {
        return Err(format!("it says \"{}\"", line.trim()));
    }
    let line = |i: usize| lore.get(i).map_or("", |l| l.trim());
    if !numbers(line(1)).contains(&(order.units as f64)) {
        return Err(format!(
            "\"{}\" does not have the {} units",
            line(1),
            order.units
        ));
    }
    if !numbers(line(3)).iter().any(|p| same_price(*p, order.price)) {
        return Err(format!(
            "\"{}\" does not have the price {:.1}",
            line(3),
            order.price
        ));
    }
    Ok(())
}

/// Units and item of "[Bazaar] Order Flipped! 3x Enchanted Sugar for 123,521
/// coins of total expected profit." A loss may be worded in another way, so the
/// end is left open.
pub fn parse_flipped(line: &str) -> Option<(u64, String)> {
    static FLIPPED: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"^\[Bazaar\] Order Flipped! ([\d,]+)x (.+?) for (.+)$").unwrap());
    let c = FLIPPED.captures(line.trim())?;
    Some((count(&c[1])?, c[2].trim().to_string()))
}

// ── The session ─────────────────────────────────────────────────────────────

/// What flips came to since the start, and what was logged.
#[derive(Debug, Default)]
pub struct Session {
    lores: HashSet<String>,
    /// Order and reason of the last "not flipping" line.
    last_no: Option<(String, &'static str)>,
    probes: u32,
    failures: u32,
    /// Orders that are claimed from now on.
    done: HashSet<String>,
    /// Right clicks on an order.
    clicks: HashMap<String, u32>,
}

impl Session {
    /// Whether the text of this item's order is still to be written down.
    pub fn wants_lore(&mut self, name: &str) -> bool {
        self.lores.len() < MAX_LORES && self.lores.insert(item_key(name))
    }

    /// Whether this "no" is news: the same order is looked at again and again.
    pub fn is_news(&mut self, order: &str, reason: &'static str) -> bool {
        let no = Some((order.to_string(), reason));
        let news = self.last_no != no;
        self.last_no = no;
        news
    }

    /// Whether a good order leads to a click: `log` never clicks, `probe` only
    /// a few times.
    pub fn clicks(&self, mode: Mode) -> bool {
        mode == Mode::On || (mode == Mode::Probe && self.probes < MAX_PROBES)
    }

    pub fn tried(&self, order: &str, mode: Mode) -> bool {
        let most = match mode {
            Mode::Probe => MAX_CLICKS_PROBE,
            Mode::On => MAX_CLICKS_ON,
            Mode::Off | Mode::Log => u32::MAX,
        };
        self.done.contains(order) || self.clicks.get(order).is_some_and(|n| *n >= most)
    }

    /// Count a right click right before it goes out. Returns the probes so far.
    pub fn right_click(&mut self, order: &str, mode: Mode) -> u32 {
        *self.clicks.entry(order.to_string()).or_default() += 1;
        self.probes += u32::from(mode == Mode::Probe);
        self.probes
    }

    /// The order is claimed on the next pass.
    pub fn done(&mut self, order: &str) {
        self.done.insert(order.to_string());
    }

    /// The same, and it counts as a failure. Returns how many there are.
    pub fn failed(&mut self, order: &str) -> u32 {
        self.done(order);
        self.failures += 1;
        self.failures
    }

    /// The order became an offer: the next one like it starts anew.
    fn flipped(&mut self, order: &str) {
        self.done.remove(order);
        self.clicks.remove(order);
    }
}

/// Look at the session, or change it. `f` must neither log nor ask for the
/// [`mode`]: it runs under the lock.
pub fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> R {
    f(&mut shared().session.lock())
}

// ── The flip without an answer ──────────────────────────────────────────────

/// A flip whose price went out on the sign.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub name: String,
    pub units: u64,
    pub buy_price: f64,
    pub sell_price: f64,
    pub sent_unix: u64,
    /// Looks at the orders that didn't show what came of it.
    pub looks: u32,
    /// Offers and filled buy orders that looked just the same before.
    pub sells_before: usize,
    pub buys_before: usize,
}

impl Pending {
    /// For an order in the window that shows these offers and buy orders.
    pub fn new(order: &Order, sell_price: f64, sells: &[Offer], buys: &[ShownBuy]) -> Self {
        let mut p = Self {
            name: order.name.clone(),
            units: order.units,
            buy_price: order.price,
            sell_price,
            sent_unix: 0,
            looks: 0,
            sells_before: 0,
            buys_before: 0,
        };
        p.sells_before = p.offers_in(sells);
        p.buys_before = p.buys_in(buys);
        p
    }

    pub fn order_key(&self) -> String {
        order_key(&self.name, self.units, self.buy_price)
    }

    /// Offers that look like the one the flip makes.
    fn offers_in(&self, sells: &[Offer]) -> usize {
        let key = item_key(&self.name);
        let same = |o: &&Offer| {
            o.units == self.units
                && same_price(o.price, self.sell_price)
                && item_key(&o.name) == key
        };
        sells.iter().filter(same).count()
    }

    /// Filled buy orders that look like the one it started from.
    fn buys_in(&self, buys: &[ShownBuy]) -> usize {
        let key = item_key(&self.name);
        let same = |b: &&ShownBuy| {
            b.units == self.units
                && b.filled >= b.units
                && same_price(b.price, self.buy_price)
                && item_key(&b.name) == key
        };
        buys.iter().filter(same).count()
    }
}

/// What the orders window says about a flip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Worked,
    Failed,
    Unclear,
}

pub fn outcome(p: &Pending, sells: &[Offer], buys: &[ShownBuy]) -> Outcome {
    if p.offers_in(sells) > p.sells_before {
        Outcome::Worked
    // More than before: an order just like it filled meanwhile.
    } else if p.buys_in(buys) >= p.buys_before.max(1) {
        Outcome::Failed
    } else {
        Outcome::Unclear
    }
}

/// The flip without an answer, one at most, on disk too. Whoever takes it out
/// books it: Hypixel's line or a look at the orders, never both.
#[derive(Default)]
struct Records {
    file: Option<PathBuf>,
    /// The file was read, see [`Records::read_file`].
    read: bool,
    open: Option<Pending>,
    /// A flip that a look at the orders gave up, and when: its line may still
    /// come.
    last: Option<(Pending, Instant)>,
}

/// None in tests: they must not write into the folder of the program.
fn record_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(RECORD_FILE))
}

impl Records {
    /// The flip from before the restart, at the first call only: later the file
    /// could bring back one that was booked just now.
    fn read_file(&mut self) -> Result<Option<Pending>, String> {
        let Some(path) = self.file.as_ref().filter(|_| !self.read) else {
            return Ok(None);
        };
        self.read = true;
        let Ok(json) = std::fs::read(path) else {
            return Ok(None);
        };
        match serde_json::from_slice(&json) {
            Ok(p) => {
                self.open = Some(p);
                Ok(self.open.clone())
            }
            Err(e) => {
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                Err(e.to_string())
            }
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.file else {
            return Ok(());
        };
        match &self.open {
            Some(p) => crate::utils::write_atomic(path, &serde_json::to_vec(p)?, false),
            None => match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        }
    }

    /// Make a change and keep the file in line with it.
    fn change<R>(&mut self, change: impl FnOnce(&mut Self) -> R) -> (R, std::io::Result<()>) {
        let before = self.open.clone();
        let answer = change(self);
        let saved = if self.open == before {
            Ok(())
        } else {
            self.save()
        };
        (answer, saved)
    }

    /// The price of a flip goes out.
    fn sent(&mut self, p: Pending) {
        self.open = Some(p);
        self.last = None;
    }

    /// The flip that Hypixel's line answers, and whether it was given up before.
    /// None: no flip of ours.
    fn answered(&mut self, units: u64, item: &str, now: Instant) -> Option<(Pending, bool)> {
        let key = item_key(item);
        let fits = |p: &Pending| p.units == units && item_key(&p.name) == key;
        if let Some(p) = self.open.take_if(|p| fits(p)) {
            return Some((p, false));
        }
        let in_time = |at: Instant| now.saturating_duration_since(at) <= LATE_MAX;
        self.last
            .take_if(|(p, at)| fits(p) && in_time(*at))
            .map(|(p, _)| (p, true))
    }

    /// Goods of this item were claimed: no line comes after that.
    fn claimed(&mut self, item: &str) {
        self.last
            .take_if(|(p, _)| item_key(&p.name) == item_key(item));
    }

    /// What a look at the orders window decides about the open flip, if
    /// anything. Unclear: it is given up.
    fn seen(
        &mut self,
        sells: &[Offer],
        buys: &[ShownBuy],
        now: Instant,
    ) -> Option<(Outcome, Pending)> {
        let mut p = self.open.take()?;
        let outcome = outcome(&p, sells, buys);
        if outcome == Outcome::Unclear {
            p.looks += 1;
            if p.looks < MAX_LOOKS {
                self.open = Some(p);
                return None;
            }
        }
        if outcome != Outcome::Worked {
            self.last = Some((p.clone(), now));
        }
        Some((outcome, p))
    }
}

fn change_records<R>(change: impl FnOnce(&mut Records) -> R) -> R {
    let (answer, saved) = shared().records.lock().change(change);
    if let Err(e) = saved {
        warn!("[BzFlip] Could not save {}: {}", RECORD_FILE, e);
    }
    answer
}

/// Whether a flip has no answer yet. No other starts meanwhile.
pub fn is_pending() -> bool {
    shared().records.lock().open.is_some()
}

/// The price of a flip goes out on the sign.
pub fn note_sent(p: Pending) {
    change_records(|r| r.sent(p));
}

/// "Order Flipped!" came: the flip to book, and whether a look at the orders
/// had given it up. None when none of ours fits.
pub fn take_answered(units: u64, item: &str) -> Option<(Pending, bool)> {
    let answered = change_records(|r| r.answered(units, item, Instant::now()));
    if let Some((p, _)) = &answered {
        with_session(|s| s.flipped(&p.order_key()));
    }
    answered
}

/// Goods of this item were claimed from a buy order.
pub fn note_claimed(item: &str) {
    change_records(|r| r.claimed(item));
}

/// What the orders window decides about the flip without an answer, if there is
/// one: `Worked` is to be booked, the others are not.
pub fn take_seen(sells: &[Offer], buys: &[ShownBuy]) -> Option<(Outcome, Pending)> {
    let seen = change_records(|r| r.seen(sells, buys, Instant::now()));
    if let Some((Outcome::Worked, p)) = &seen {
        with_session(|s| s.flipped(&p.order_key()));
    }
    seen
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// For the tests of the client: a new session in this mode, no flip open.
    pub(crate) fn start(mode: Mode) {
        *shared().configured.lock() = mode;
        *shared().visit_secs.lock() = VISIT_SECS;
        *shared().session.lock() = Session::default();
        *shared().records.lock() = Records::default();
    }

    /// The same: failures of the session, and the flip without an answer.
    pub(crate) fn failures() -> u32 {
        with_session(|s| s.failures)
    }

    pub(crate) fn open() -> Option<Pending> {
        shared().records.lock().open.clone()
    }

    fn order() -> Order {
        Order {
            name: "Glistening Scale".into(),
            tag: Some("GLISTENING_SCALE".into()),
            units: 12,
            price: 35_926.9,
        }
    }

    fn text(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|l| l.to_string()).collect()
    }

    fn offer(name: &str, units: u64, price: f64) -> Offer {
        Offer {
            name: name.into(),
            units,
            price,
        }
    }

    fn buy(units: u64, filled: u64, price: f64) -> ShownBuy {
        let name = "§a\u{e003} Glistening Scale".to_string();
        ShownBuy {
            slot: 20,
            name,
            price,
            units,
            filled,
            claimable: filled > 0,
        }
    }

    /// The flip of [`order`] in a window with nothing else like it.
    fn pending() -> Pending {
        Pending::new(&order(), 36_899.9, &[], &[buy(12, 12, 35_926.9)])
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("baf-bzflip-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(RECORD_FILE)
    }

    fn records_at(file: &std::path::Path) -> Records {
        Records {
            file: Some(file.to_path_buf()),
            ..Records::default()
        }
    }

    #[test]
    fn only_the_four_words_switch_flips() {
        for (value, mode) in [
            ("off", Mode::Off),
            ("log", Mode::Log),
            (" Probe ", Mode::Probe),
            ("ON", Mode::On),
        ] {
            assert_eq!(parse_mode(value), (mode, None), "{value}");
        }
        for value in ["", "true", "false", "yes", "1", "flip", "on!"] {
            let (mode, problem) = parse_mode(value);
            assert_eq!(mode, Mode::Off, "{value}");
            assert!(
                problem.is_some_and(|p| p.ends_with("flips are off")),
                "{value}"
            );
        }
    }

    #[test]
    fn units_must_be_exact_and_nothing_taken_out() {
        const ORDERED: &str = "Order amount: 12x";
        const FILLED: &str = "Filled: 12/12 100%!";
        const WAITING: &str = "You have 12 items to claim!";
        let units = |ordered: &str, filled: &str, waiting: &str| {
            let price = "Price per unit: 35,926.9 coins";
            full_units(&text(&[
                "Worth 431k coins",
                "",
                ordered,
                filled,
                "",
                price,
                "",
                waiting,
                "",
            ]))
        };
        assert_eq!(units(ORDERED, FILLED, WAITING), Some(12));
        assert_eq!(
            units(
                "Order amount: 1x",
                "Filled: 1/1 100%!",
                "You have 1 item to claim!"
            ),
            Some(1)
        );
        assert_eq!(
            units(
                "§7Order amount: §a1,024§7x",
                "§7Filled: §a1,024§7/1,024 §a§l100%!",
                "§aYou have §21,024 items §ato claim!"
            ),
            Some(1_024)
        );
        for (ordered, filled, waiting) in [
            // Some were taken out before.
            (ORDERED, FILLED, "You have 5 items to claim!"),
            (
                ORDERED,
                "Filled: 11/12 91.7%",
                "You have 11 items to claim!",
            ),
            // Shortened.
            (
                "Order amount: 71.7kx",
                "Filled: 71.7k/71.7k 100%!",
                "You have 71.7k items to claim!",
            ),
            (
                "Order amount: 71,680x",
                "Filled: 71.7k/71.7k 100%!",
                "You have 71,680 items to claim!",
            ),
            (
                "Order amount: 71x",
                "Filled: 71/71.7k 0.1%",
                "You have 71 items to claim!",
            ),
            (
                "Order amount: 71x",
                "Filled: 71/71 100%!",
                "You have 71.7k items to claim!",
            ),
            // A line is missing, or says nothing.
            ("", FILLED, WAITING),
            (ORDERED, "", WAITING),
            (ORDERED, FILLED, "Click to claim!"),
            (
                "Order amount: 0x",
                "Filled: 0/0 100%!",
                "You have 0 items to claim!",
            ),
        ] {
            assert_eq!(
                units(ordered, filled, waiting),
                None,
                "{ordered}, {filled}, {waiting}"
            );
        }
    }

    fn clean_look() -> Look {
        Look {
            flips_enabled: true,
            clicks: true,
            has_time: true,
            cleanup_or_break: false,
            pending: false,
            tried: false,
            units: Some(12),
            ordered_here: true,
            never_sold: false,
            craft_waits: false,
            for_later: false,
            more_waits: false,
            more_here: Some(false),
            quote: Some(MarketQuote {
                best_bid: 33_000.0,
                best_ask: 36_900.0,
                ..Default::default()
            }),
            floor: Some(36_335.7),
        }
    }

    #[test]
    fn each_reason_keeps_an_order_from_flipping() {
        assert_eq!(verdict(&clean_look()), Ok(36_899.9));
        let cases: [(&str, fn(&mut Look)); 15] = [
            ("bazaar flips are switched off", |l| l.flips_enabled = false),
            ("this visit started with the short timeout", |l| {
                l.has_time = false
            }),
            ("login cleanup or break", |l| l.cleanup_or_break = true),
            ("the last flip has no answer yet", |l| l.pending = true),
            ("tried before in this session", |l| l.tried = true),
            ("its units can't be read exactly", |l| l.units = None),
            ("not ordered by the bot", |l| l.ordered_here = false),
            ("never sold or kept for a craft", |l| l.never_sold = true),
            ("a craft waits for it", |l| l.craft_waits = true),
            ("collected for later", |l| l.for_later = true),
            ("more of it waits for its offer", |l| l.more_waits = true),
            ("more of it lies in the inventory", |l| {
                l.more_here = Some(true)
            }),
            ("the inventory can't be read", |l| l.more_here = None),
            ("no fresh price", |l| l.quote = None),
            ("nobody sells it", |l| {
                l.quote = Some(MarketQuote {
                    best_bid: 33_000.0,
                    ..Default::default()
                })
            }),
        ];
        // All that come later hold as well: the first one is the reason.
        for first in 0..cases.len() {
            let mut look = clean_look();
            cases[first].1(&mut look);
            assert_eq!(verdict(&look), Err(cases[first].0));
            for (_, worse) in cases[first..].iter().rev() {
                worse(&mut look);
            }
            assert_eq!(verdict(&look), Err(cases[first].0), "with all after it");
        }
        // Without a click the time does not matter.
        assert!(verdict(&Look {
            clicks: false,
            has_time: false,
            ..clean_look()
        })
        .is_ok());
        // The floor of a new lot wins over the market.
        let cheap = MarketQuote {
            best_ask: 36_000.0,
            ..clean_look().quote.unwrap()
        };
        assert_eq!(
            verdict(&Look {
                quote: Some(cheap),
                ..clean_look()
            }),
            Ok(36_335.7)
        );
        assert_eq!(
            verdict(&Look {
                quote: Some(cheap),
                floor: None,
                ..clean_look()
            }),
            Ok(35_999.9)
        );
    }

    #[test]
    fn a_flip_is_described_with_its_price() {
        let line = |look: &Look| describe(&order(), 36_899.9, look);
        assert_eq!(
            line(&clean_look()),
            "Glistening Scale x12 @ 36899.9 (paid 35926.9, lowest offer 36900.0, floor 36335.7)"
        );
        assert!(line(&Look {
            floor: None,
            ..clean_look()
        })
        .ends_with("floor none)"));
    }

    #[test]
    fn the_button_must_be_this_order() {
        let lore = |units: &str, price: &str| text(&["Flip into an offer.", units, "", price, ""]);
        let fits = |name: &str, lore: &[String]| button_fits(name, lore, &order());
        const PRICE: &str = "Buy price: 35,926.9 coins";
        assert_eq!(fits(BUTTON, &lore("Volume: 12x", PRICE)), Ok(()));
        // As Hypixel may show them: in colours, the price rounded.
        assert_eq!(
            fits(
                "§aFlip Order",
                &lore("§7Volume: §a12§7x", "§6§635,927 coins")
            ),
            Ok(())
        );
        for (name, lore, why) in [
            (
                "Cancel Order",
                lore("Volume: 12x", PRICE),
                "it is \"Cancel Order\"",
            ),
            (
                BUTTON,
                text(&["This order Can't be flipped!"]),
                "it says \"This order Can't be flipped!\"",
            ),
            (
                BUTTON,
                lore("Volume: 112x", PRICE),
                "\"Volume: 112x\" does not have the 12 units",
            ),
            (
                BUTTON,
                lore("Volume: 12.5x", PRICE),
                "\"Volume: 12.5x\" does not have the 12 units",
            ),
            (
                BUTTON,
                lore("Volume: 12kx", PRICE),
                "\"Volume: 12kx\" does not have the 12 units",
            ),
            (
                BUTTON,
                lore("Volume: 12x", "Buy price: 35,928 coins"),
                "\"Buy price: 35,928 coins\" does not have the price 35926.9",
            ),
            (
                BUTTON,
                lore("Volume: 12x", "36k coins"),
                "\"36k coins\" does not have the price 35926.9",
            ),
            (
                BUTTON,
                text(&["", "Volume: 12x"]),
                "\"\" does not have the price 35926.9",
            ),
            (BUTTON, Vec::new(), "\"\" does not have the 12 units"),
        ] {
            assert_eq!(fits(name, &lore), Err(why.to_string()));
        }
    }

    #[test]
    fn the_sign_gets_one_decimal_and_no_separators() {
        assert_eq!(sign_text(36_335.7), "36335.7");
        assert_eq!(sign_text(1_234_567.0), "1234567.0");
        assert_eq!(sign_text(36_899.899_999_9), "36899.9");
    }

    #[test]
    fn the_flipped_line_is_read_in_any_ending() {
        for (line, units, item) in [
            (
                "[Bazaar] Order Flipped! 3x Enchanted Sugar for 123,521 coins of total expected profit.",
                3,
                "Enchanted Sugar",
            ),
            (
                "[Bazaar] Order Flipped! 1,024x Fine Jasper Gemstone for 1,200 coins of total expected loss.",
                1_024,
                "Fine Jasper Gemstone",
            ),
            ("[Bazaar] Order Flipped! 1x Ultimate Swarm I for a loss!", 1, "Ultimate Swarm I"),
        ] {
            assert_eq!(parse_flipped(line), Some((units, item.to_string())), "{line}");
        }
        for line in [
            "[214] [MVP+] Someone: [Bazaar] Order Flipped! 3x Enchanted Sugar for 1 coins",
            "[Bazaar] Order Flipped!",
            "[Bazaar] Sell Offer Setup! 3x Enchanted Sugar for 123,521 coins.",
        ] {
            assert_eq!(parse_flipped(line), None, "{line}");
        }
    }

    #[test]
    fn two_failures_switch_it_off() {
        configure("on");
        assert_eq!((mode(), visit_timeout_secs()), (Mode::On, FLIP_VISIT_SECS));
        assert_eq!(with_session(|s| s.failed("a")), 1);
        assert_eq!(mode(), Mode::On);
        assert!(with_session(
            |s| s.tried("a", Mode::On) && !s.tried("b", Mode::On)
        ));
        assert_eq!(with_session(|s| s.failed("b")), 2);
        assert_eq!((mode(), visit_timeout_secs()), (Mode::Off, VISIT_SECS));
        // No save in the panel revives it.
        for value in ["on", "probe", "log", "off", "on"] {
            configure(value);
            assert_eq!(mode(), Mode::Off, "{value}");
        }
    }

    #[test]
    fn the_long_timeout_is_only_for_visits_that_may_flip() {
        for (mode, secs) in [
            (Mode::Off, 15),
            (Mode::Log, 15),
            (Mode::Probe, 26),
            (Mode::On, 26),
        ] {
            assert_eq!(visit_secs(mode, false), secs, "{mode:?}");
            // Login cleanup and break.
            assert_eq!(visit_secs(mode, true), 15, "{mode:?}");
        }
        // Switched on in the panel while a visit runs.
        configure("log");
        assert_eq!(visit_timeout_secs(), 15);
        configure("on");
        assert!(!visit_has_time());
        let look = Look {
            has_time: visit_has_time(),
            ..clean_look()
        };
        assert_eq!(
            verdict(&look),
            Err("this visit started with the short timeout")
        );
        assert_eq!(visit_timeout_secs(), 26);
        assert!(visit_has_time());
    }

    #[test]
    fn a_panel_save_brings_no_record_back() {
        let file = temp_file("panel");
        records_at(&file).change(|r| r.sent(pending())).1.unwrap();
        // The program starts, Hypixel's line comes, the panel saves.
        let mut r = records_at(&file);
        assert_eq!(r.read_file(), Ok(Some(pending())));
        let (answered, saved) = r.change(|r| r.answered(12, "Glistening Scale", Instant::now()));
        saved.unwrap();
        assert_eq!(answered, Some((pending(), false)));
        // Even if the file could not be deleted.
        std::fs::write(&file, serde_json::to_vec(&pending()).unwrap()).unwrap();
        assert_eq!((r.read_file(), r.open), (Ok(None), None));
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_late_answer_is_booked_once() {
        let now = Instant::now();
        let after = |secs: u64| now + Duration::from_secs(secs);
        let line = |r: &mut Records, secs: u64| r.answered(12, "Glistening Scale", after(secs));
        let given_up = |looks: u32| {
            let mut r = Records::default();
            r.sent(Pending { looks, ..pending() });
            r
        };
        // The window still shows the buy order.
        let mut failed = given_up(0);
        let (outcome, p) = failed.seen(&[], &[buy(12, 12, 35_926.9)], now).unwrap();
        assert_eq!((outcome, failed.open.is_none()), (Outcome::Failed, true));
        assert_eq!(
            failed.answered(11, "Glistening Scale", after(1)),
            None,
            "other units"
        );
        assert_eq!(
            failed.answered(12, "Glistening Scales", after(1)),
            None,
            "other item"
        );
        assert_eq!(line(&mut failed, 60), Some((p, true)));
        assert_eq!(line(&mut failed, 60), None, "booked once");
        // The third look without a trace.
        let mut unknown = given_up(2);
        let (outcome, p) = unknown.seen(&[], &[], now).unwrap();
        assert_eq!(outcome, Outcome::Unclear);
        assert_eq!(line(&mut unknown, 1), Some((p, true)));
        // Too late, or claimed meanwhile, or another flip went out.
        let mut late = given_up(2);
        late.seen(&[], &[], now).unwrap();
        assert_eq!(line(&mut late, 61), None);
        late.claimed("Flawed Opal Gemstone");
        assert!(late.last.is_some());
        late.claimed("Glistening Scale");
        assert_eq!(line(&mut late, 1), None);
        let mut next = given_up(2);
        next.seen(&[], &[], now).unwrap();
        next.sent(Pending {
            units: 3,
            ..pending()
        });
        assert_eq!(line(&mut next, 1), None);
        // The window showed the offer: the line says nothing new.
        let mut worked = given_up(0);
        let (outcome, _) = worked
            .seen(&[offer("Glistening Scale", 12, 36_899.9)], &[], now)
            .unwrap();
        assert_eq!((outcome, line(&mut worked, 1)), (Outcome::Worked, None));
    }

    #[test]
    fn probes_and_lore_are_limited() {
        let mut s = Session::default();
        for n in 1..=3 {
            let order = format!("order {n}");
            assert!(s.clicks(Mode::Probe) && !s.tried(&order, Mode::Probe));
            assert_eq!(s.right_click(&order, Mode::Probe), n);
            // Also when it gave way to a buy and is not done.
            assert!(s.tried(&order, Mode::Probe));
        }
        assert!(!s.clicks(Mode::Probe) && s.clicks(Mode::On) && !s.clicks(Mode::Log));

        // Two tries for a flip that gives way.
        let mut s = Session::default();
        for tried in [false, false, true] {
            assert_eq!(s.tried("order", Mode::On), tried);
            s.right_click("order", Mode::On);
        }
        assert!(!s.tried("another", Mode::On) && !s.tried("order", Mode::Log));
        s.done("order");
        assert!(s.tried("order", Mode::Log));
        s.flipped("order");
        assert!(!s.tried("order", Mode::On));

        let items: Vec<String> = ('a'..='l').map(String::from).collect();
        let written = items
            .iter()
            .filter(|i| s.wants_lore(i) && !s.wants_lore(i))
            .count();
        assert_eq!(written, 10);

        // A "no" is news once in a row.
        for (order, reason, news) in [
            ("a", "no fresh price", true),
            ("a", "no fresh price", false),
            ("a", "nobody sells it", true),
            ("b", "nobody sells it", true),
            ("a", "nobody sells it", true),
        ] {
            assert_eq!(s.is_news(order, reason), news, "{order}, {reason}");
        }
    }

    #[test]
    fn the_window_decides_an_unanswered_flip() {
        let mine = || offer("Glistening Scale", 12, 36_899.9);
        let bought = || buy(12, 12, 35_926.9);
        let p = pending();
        assert_eq!((p.sells_before, p.buys_before), (0, 1));
        for (sells, buys, what) in [
            (vec![mine()], vec![], Outcome::Worked),
            // Hypixel rounds large prices, the item has its icon.
            (
                vec![offer("§a\u{e003} Glistening Scale", 12, 36_900.0)],
                vec![],
                Outcome::Worked,
            ),
            (vec![], vec![bought()], Outcome::Failed),
            (vec![], vec![], Outcome::Unclear),
            // Others of the item say nothing.
            (
                vec![offer("Glistening Scale", 11, 36_899.9)],
                vec![buy(12, 3, 35_926.9)],
                Outcome::Unclear,
            ),
            (
                vec![offer("Glistening Scale", 12, 36_901.0)],
                vec![buy(12, 12, 35_900.0)],
                Outcome::Unclear,
            ),
            (
                vec![offer("Flawed Opal Gemstone", 12, 36_899.9)],
                vec![],
                Outcome::Unclear,
            ),
        ] {
            assert_eq!(outcome(&p, &sells, &buys), what, "{sells:?}, {buys:?}");
        }
        // One offer and one more buy order just like them were there before.
        let p = Pending::new(&order(), 36_899.9, &[mine()], &[bought(), bought()]);
        assert_eq!((p.sells_before, p.buys_before), (1, 2));
        assert_eq!(outcome(&p, &[mine()], &[bought()]), Outcome::Unclear);
        assert_eq!(
            outcome(&p, &[mine()], &[bought(), bought()]),
            Outcome::Failed
        );
        assert_eq!(outcome(&p, &[mine(), mine()], &[bought()]), Outcome::Worked);
        // An order just like it filled meanwhile.
        assert_eq!(
            outcome(&pending(), &[], &[bought(), bought()]),
            Outcome::Failed
        );
        assert_eq!(outcome(&pending(), &[mine()], &[bought()]), Outcome::Worked);
    }

    #[test]
    fn three_looks_without_a_trace_give_up() {
        let file = temp_file("looks");
        let mut r = records_at(&file);
        r.change(|r| r.sent(pending())).1.unwrap();
        for looks in 1..=2 {
            assert_eq!(r.change(|r| r.seen(&[], &[], Instant::now())).0, None);
            // A restart does not start the count anew.
            assert_eq!(
                records_at(&file).read_file(),
                Ok(Some(Pending { looks, ..pending() }))
            );
        }
        let (seen, _) = r.change(|r| r.seen(&[], &[], Instant::now()));
        assert_eq!(
            seen,
            Some((
                Outcome::Unclear,
                Pending {
                    looks: 3,
                    ..pending()
                }
            ))
        );
        assert!(r.open.is_none() && !file.exists());
        assert_eq!(
            r.change(|r| r.seen(&[], &[], Instant::now())).0,
            None,
            "nothing is open"
        );
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_pending_flip_survives_a_restart() {
        let file = temp_file("restart");
        assert_eq!(records_at(&file).read_file(), Ok(None), "no file");
        records_at(&file).change(|r| r.sent(pending())).1.unwrap();
        assert_eq!(records_at(&file).read_file(), Ok(Some(pending())));
        // Torn, or of another version.
        for broken in [
            "{\"name\":\"Glist",
            "{\"name\":\"Glistening Scale\",\"units\":12}",
            "",
        ] {
            std::fs::write(&file, broken).unwrap();
            let mut r = records_at(&file);
            assert!(r.read_file().is_err() && r.open.is_none(), "{broken}");
            assert!(!file.exists(), "put aside: {broken}");
        }
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
}
