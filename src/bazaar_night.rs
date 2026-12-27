//! Buy orders of the bot's own that stay open during a break.
//!
//! The pre-break pass (`bazaar_cleanup::pre_break_refresh`) cancels every open
//! BUY order, then it puts new ones up. The login cleanup claims and offers what
//! came in. Which goods depends on the length of the break ([`plan`]):
//!
//! - Night orders, up to `bazaar_night_orders`, before a break of
//!   [`MIN_BREAK_SECS`] or more: goods that trade a lot, have been a few percent
//!   apart all day and are not dearer than usual. They fill from hours of
//!   instasells.
//! - Break orders, up to `bazaar_break_orders`, before a shorter one from
//!   [`MIN_SHORT_BREAK_SECS`] on: what the bot would pick in the daytime
//!   (`bazaar_picker`), the best rank first.
//!
//! Night orders in a replay of 13 December nights, placed between 00:55 and 02:45
//! (/root/backtest/nopremium/NIGHT-ORDERS.md): 4 orders made about 8M a night and
//! 8 about 14M; half of the orders filled at all. About one night in 25 lost
//! coins, 10M at worst, when a good got much cheaper overnight. No real night
//! order had been placed when this was written, so it starts with 4.
//!
//! Break orders in a replay of 76 moments of 2026-12-26
//! (/root/backtest/bz20/brk2.py): an order earns most in its first minutes. 10
//! fresh ones brought 3.4M in a break of 19 min, old ones left open 1.6M.
//!
//! Nothing is placed twice:
//! - The queue drops every BUY order in the pre-break pass. It lets one through,
//!   once: the order [`place`] has just announced ([`blocked_before_break`]).
//! - The pass runs once per process, however often a break is asked for.
//! - An order is up when Hypixel says so in chat, or when the orders window
//!   shows it. It is tried once more only if the window doesn't show it and
//!   Hypixel never said it was working on it ([`verdict`]).
//! - Only the pre-break pass places orders, and the break's marker is on disk
//!   before that pass: a restart waits the break out and places nothing.
//!
//! The list (`bazaar_night_orders.json`) is saved before each order goes out, so
//! a restarted bot knows them all. It gives them up once the orders window no
//! longer shows them; until then they are ordinary orders, except that a filled
//! one is claimed only while its goods fit into the inventory ([`note_window`]).
//!
//! Log lines, all `[BzNight]`:
//! - `PLACED <name> (<id>) x<units> @ <price> ...` with value and expected profit,
//!   `NOT CONFIRMED` with the same when Hypixel's answer didn't come;
//! - `RESULT <name> (<id>) filled n/m @ <price> ...` at the next login.
//!
//! Those of break orders say `for the break`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use crate::bazaar_cleanup::{self as cleanup, IngameOrder};
use crate::bazaar_gates::{
    decide_buy, expected_profit, is_no_exit, is_skipped, net_margin, BuyDecision, BuyGateConfig,
    Exposure, MAX_UNSTACKABLE_LOT,
};
use crate::bazaar_ledger::{held_names, item_key};
use crate::bazaar_market::{self as market, DayMedians, MarketQuote, Usual};
use crate::bazaar_picker as picker;
use crate::bazaar_tracker::{BazaarOrderTracker, BAZAAR_ORDER_LIMIT, SELL_RESERVED_SLOTS};
use crate::state::CommandQueue;
use crate::types::CommandType;

/// Shorter breaks get no night orders.
pub const MIN_BREAK_SECS: u64 = 3 * 3600;
/// Still shorter ones get no break orders either.
const MIN_SHORT_BREAK_SECS: u64 = 5 * 60;
/// From this length on the open BUY orders come down whatever follows.
const CANCEL_FROM_SECS: u64 = 15 * 60;
/// Prices older than this are fetched anew before a break order goes up. In a
/// replay of 144 moments prices 20 s old made 2.7M a break, a minute old 2.4M.
const BREAK_QUOTES_MAX_AGE: Duration = Duration::from_secs(20);
/// Smallest expected profit of a night order.
const MIN_PROFIT: f64 = 500_000.0;
/// Highest best bid that is joined, as a multiple of its 24 h median (see
/// `bazaar_market::day_medians`). It cost nothing on average in the replay and
/// trimmed the losses.
const MAX_BID_OVER_MEDIAN: f64 = 1.03;
/// Order size as a share of what the slower side of the book trades an hour.
const FLOW_SHARE: f64 = 0.5;
/// Most units per order: two stacks, or two goods that take a slot each. They
/// fill two inventory slots, more only if a good stacks worse than the bot knows
/// (`utils::is_unstackable_item`).
const MAX_UNITS: u64 = 128;
const MAX_UNSTACKABLE: u64 = 2;
/// The orders of a break together use at most this part of the purse.
const PURSE_SHARE: f64 = 1.0 / 3.0;
/// Quotes older than this are not traded on, as in the buy gate.
const QUOTES_MAX_AGE: Duration = Duration::from_secs(300);

/// Longest time for the whole step (an order takes about 6 s).
const STEP_MAX: Duration = Duration::from_secs(90);
/// The queue gives up on a bazaar order after this long. None starts with less
/// left, so none is still in a menu when the step ends.
const ORDER_MAX: Duration = Duration::from_secs(20);
/// The same for a look at the orders window (15 s in the queue).
const LOOK_MAX: Duration = Duration::from_secs(17);
/// Wait for Hypixel's answer after an order, then the orders window is looked
/// at. Of 1,705 buy orders 99% were confirmed within 1.8 s of the last click, the
/// slowest after 6.3 s.
const ANSWER_MAX: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 3_000 });
/// The bot's copy of the inventory follows a claim or an offer after a moment.
const INVENTORY_SETTLES: Duration = Duration::from_secs(1);
/// Tries per order.
const MAX_TRIES: u32 = 2;
/// After this many orders that didn't go up the rest is left.
const MAX_FAILED: usize = 2;

// ── Which goods, and how much (pure) ────────────────────────────────────────

/// An order the rule would put up.
#[derive(Clone, Debug, PartialEq)]
struct Pick {
    tag: String,
    /// The name the bazaar shows, to order it by.
    name: String,
    units: u64,
    price: f64,
    expected_profit: f64,
    /// Net margins after tax, 0.05 = 5%.
    net_now: f64,
    net_median: f64,
    /// A break order's chance to fill and its rank (`bazaar_picker`), None for a
    /// night order.
    ranked: Option<(f64, f64)>,
}

impl Pick {
    fn value(&self) -> f64 {
        self.price * self.units as f64
    }

    /// For the log. The profit is what a complete fill would bring.
    fn text(&self) -> String {
        let order = format!(
            "{} ({}) x{} @ {:.1} ({:.2}M)",
            self.name,
            self.tag,
            self.units,
            self.price,
            self.value() / 1e6
        );
        let profit = self.expected_profit / 1e3;
        match self.ranked {
            None => format!("{order}, expected {profit:+.0}k for all of it"),
            Some((fill, rank)) => format!(
                "{order} for the break, expected {profit:+.0}k at {:.0}% fill, rank {:.0}k",
                fill * 100.0,
                rank / 1e3
            ),
        }
    }
}

/// The live buy gates for a night order: the size comes from the night rule
/// alone, and the expected profit must be at least [`MIN_PROFIT`].
fn night_gates(cfg: &BuyGateConfig) -> BuyGateConfig {
    BuyGateConfig { volume_share: 0.0, min_order_profit: MIN_PROFIT, ..cfg.clone() }
}

/// What the rule says to a product, None when it is not bought. `cfg` as made
/// by [`night_gates`].
fn judge(
    tag: &str,
    name: String,
    q: MarketQuote,
    day: DayMedians,
    cfg: &BuyGateConfig,
) -> Option<Pick> {
    // The replay had no shards at all, so the dragon shards the gate lets
    // through stay out too.
    if tag.starts_with("SHARD_") || q.best_bid > MAX_BID_OVER_MEDIAN * day.bid {
        return None;
    }
    // Sized on the slower side of the book: what is bought must sell too.
    let flow = q.instasells_per_hour().min(q.instabuys_per_hour());
    let wanted = (FLOW_SHARE * flow).floor() as u64;
    if wanted == 0 {
        return None;
    }
    let max_units = if crate::utils::is_unstackable_item(&name, Some(tag)) {
        MAX_UNSTACKABLE
    } else {
        MAX_UNITS
    };
    let decision = decide_buy(
        &name,
        Some(tag),
        q.best_bid + 0.1,
        wanted,
        Some(q),
        Usual { mid: Some(day.mid), spread: Some(day.spread), week: day.week },
        Exposure::default(),
        max_units,
        cfg,
    );
    let BuyDecision::Buy { price_per_unit, amount } = decision else {
        return None;
    };
    let net_now = net_margin(q.spread_ratio()?, cfg.tax_percent);
    let net_median = net_margin(day.spread, cfg.tax_percent);
    Some(Pick {
        tag: tag.to_string(),
        name,
        units: amount,
        price: price_per_unit,
        expected_profit: expected_profit(price_per_unit, amount, net_now, Some(net_median)),
        net_now,
        net_median,
        ranked: None,
    })
}

/// Everything the night rule would order now, the best expected profit first.
/// `day` and `name_of` give a product's medians and its bazaar name; `may_buy`
/// (id, name) keeps goods out whatever their market looks like.
fn pick(
    quotes: &HashMap<String, MarketQuote>,
    day: impl Fn(&str) -> Option<DayMedians>,
    name_of: impl Fn(&str) -> Option<String>,
    may_buy: impl Fn(&str, &str) -> bool,
    cfg: &BuyGateConfig,
) -> Vec<Pick> {
    let mut picks: Vec<Pick> = quotes
        .iter()
        .filter_map(|(tag, q)| {
            let name = name_of(tag)?;
            if !may_buy(tag, &name) {
                return None;
            }
            judge(tag, name, *q, day(tag)?, cfg)
        })
        .collect();
    picks.sort_by(|a, b| {
        b.expected_profit
            .total_cmp(&a.expected_profit)
            .then_with(|| a.tag.cmp(&b.tag))
    });
    picks
}

/// The picks of the live rule that may go up for a break, in their order.
fn break_picks(
    ranked: Vec<picker::Pick>,
    name_of: impl Fn(&str) -> Option<String>,
    may_buy: impl Fn(&str, &str) -> bool,
    cfg: &BuyGateConfig,
) -> Vec<Pick> {
    let pick = |p: picker::Pick| {
        let name = name_of(&p.tag)?;
        // The picker has seen only the id. The skip list can also hold names.
        let skipped = is_skipped(&name, Some(&p.tag), cfg).is_some();
        (!skipped && may_buy(&p.tag, &name)).then_some(Pick {
            tag: p.tag,
            name,
            units: p.amount,
            price: p.price,
            expected_profit: p.expected_profit,
            net_now: p.net_now,
            net_median: p.net_median,
            ranked: Some((p.fill, p.rank)),
        })
    };
    ranked.into_iter().filter_map(pick).collect()
}

/// Most units of a good for a break order. What doesn't stack is capped as in
/// the live path, and to what can be claimed at the login with this many free
/// inventory slots: more would wait in the order for good ([`read_window`]).
fn break_room(tag: &str, free_slots: usize) -> u64 {
    if !crate::utils::is_unstackable_item("", Some(tag)) {
        return u64::MAX;
    }
    (free_slots as u64).saturating_sub(cleanup::REFUND_RESERVE).min(MAX_UNSTACKABLE_LOT)
}

/// What the orders of a break may still use.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Allowance {
    orders: usize,
    coins: f64,
}

impl Allowance {
    /// Of the free order slots `kept` stay free for sell offers. Without a known
    /// purse nothing is bought.
    fn new(wanted: usize, free_slots: usize, kept: usize, purse: Option<u64>) -> Self {
        Self {
            orders: wanted.min(free_slots.saturating_sub(kept)),
            coins: purse.unwrap_or(0) as f64 * PURSE_SHARE,
        }
    }

    fn allows(&self, p: &Pick) -> bool {
        self.orders > 0 && p.value() <= self.coins
    }

    fn take(&mut self, p: &Pick) {
        self.orders = self.orders.saturating_sub(1);
        self.coins -= p.value();
    }
}

/// Key of a good's name. Coflnet leaves the "Ultimate" out of some books.
pub(crate) fn good_key(name: &str) -> String {
    let key = item_key(name);
    key.strip_prefix("ultimate ").map(str::to_string).unwrap_or(key)
}

/// Goods with an open order, unsold units or a stack in the inventory.
#[derive(Default)]
struct Owned {
    tags: HashSet<String>,
    /// [`good_key`]s: a name doesn't always lead to its product id.
    names: HashSet<String>,
}

impl Owned {
    fn has(&self, tag: &str, name: &str) -> bool {
        self.tags.contains(tag) || self.names.contains(&good_key(name))
    }
}

/// Whether nothing speaks against the good itself; the buy gate knows the skip
/// list, essences and attribute shards.
fn may_buy(tag: &str, name: &str, owned: &Owned) -> bool {
    !owned.has(tag, name)
        && !crate::bazaar_pricing::never_sell(name, Some(tag))
        && !crate::bazaar_stock::leaves_alone(name)
        && !is_no_exit(name)
}

// ── One order at a time ─────────────────────────────────────────────────────

/// The one BUY order that may run now.
struct Attempt {
    name: String,
    units: u64,
    price: f64,
    /// Later it would no longer finish in time.
    start_by: Instant,
    heard: Heard,
}

/// What became of an attempt so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Heard {
    /// The queue let it through.
    started: bool,
    /// Hypixel got the last click and works on the order.
    submitted: bool,
    /// true = set up, false = refused.
    answer: Option<bool>,
}

static ATTEMPT: Lazy<Mutex<Option<Attempt>>> = Lazy::new(|| Mutex::new(None));

impl Attempt {
    fn new(o: &NightOrder, start_by: Instant) -> Self {
        Self {
            name: o.name.clone(),
            units: o.units,
            price: o.price,
            start_by,
            heard: Heard::default(),
        }
    }

    /// Whether the command is exactly this order. Only the first one is.
    fn lets_through(&mut self, cmd: &CommandType, now: Instant) -> bool {
        let CommandType::BazaarBuyOrder { item_name, amount, price_per_unit, .. } = cmd else {
            return false;
        };
        let ours = !self.heard.started
            && now <= self.start_by
            && *item_name == self.name
            && *amount == self.units
            && *price_per_unit == self.price;
        self.heard.started |= ours;
        ours
    }

    fn hear(&mut self, line: &str) {
        let heard = &mut self.heard;
        if !heard.started || heard.answer.is_some() || !line.starts_with("[Bazaar] ") {
            return;
        }
        // The escrow line comes at once. "Submitting buy order..." was 4.9 s
        // behind on 2026-12-25 19:15, and the order went up after that.
        if line.contains("Putting goods in escrow") || line.contains("Submitting buy order") {
            heard.submitted = true;
        } else if confirms(line, self.units, self.price) {
            heard.answer = Some(true);
        } else if !heard.submitted && REFUSALS.iter().any(|r| line.contains(r)) {
            heard.answer = Some(false);
        }
    }
}

/// How Hypixel turns an order down. It never says "Putting goods in escrow..."
/// before one of these; before all 1,705 orders that went up it did.
const REFUSALS: [&str; 3] = [
    "Your price isn't competitive enough",
    "You reached your maximum of",
    "You reached the daily limit",
];

/// "[Bazaar] Buy Order Setup! 128x Enchanted Sea Lumies for 3,662,835 coins."
static SETUP_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\[Bazaar\] Buy Order Setup! ([\d,]+)x .+ for ([\d,.]+) coins").expect("valid regex")
});

/// Whether the chat line says that an order of this size and price is up. Only
/// one order runs at a time, so a name spelled differently doesn't matter.
fn confirms(line: &str, units: u64, price: f64) -> bool {
    let Some(c) = SETUP_RE.captures(line) else { return false };
    let number = |i: usize| c[i].replace(',', "").parse::<f64>().ok();
    let total = units as f64 * price;
    number(1) == Some(units as f64)
        && number(2).is_some_and(|coins| (coins - total).abs() <= 1.0 + total * 0.001)
}

/// A chat line (called for every one).
pub fn note_chat(line: &str) {
    if !is_placing() {
        return;
    }
    let mut attempt = ATTEMPT.lock();
    if let Some(a) = attempt.as_mut() {
        a.hear(line);
    }
}

fn heard() -> Heard {
    let attempt = ATTEMPT.lock();
    attempt.as_ref().map(|a| a.heard).unwrap_or_default()
}

/// Whether the queue let the announced order through. If not, it is called off
/// with that: it can't start later.
fn started_or_called_off() -> bool {
    let mut attempt = ATTEMPT.lock();
    let started = attempt.as_ref().is_some_and(|a| a.heard.started);
    if !started {
        *attempt = None;
    }
    started
}

/// Whether the queue must drop a command in the pre-break pass: a BUY order
/// would stay open while the bot is away. Only the one announced right now is
/// meant to, and passes once.
pub fn blocked_before_break(cmd: &CommandType) -> bool {
    let pre_break = cleanup::PRE_BREAK.load(Ordering::Relaxed);
    let mut attempt = ATTEMPT.lock();
    blocked(cmd, pre_break, attempt.as_mut(), Instant::now())
}

fn blocked(cmd: &CommandType, pre_break: bool, attempt: Option<&mut Attempt>, now: Instant) -> bool {
    pre_break
        && matches!(cmd, CommandType::BazaarBuyOrder { .. })
        && !attempt.is_some_and(|a| a.lets_through(cmd, now))
}

/// What a try came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Placed,
    /// It is not up; `again` when a second try makes sense.
    NotPlaced { again: bool },
    /// It may be up: never tried again, the next login shows it.
    Unknown,
}

/// The verdict on an order the queue ran. `shown`: whether the orders window
/// shows it, None when it wasn't read.
fn verdict(heard: Heard, shown: Option<bool>) -> Verdict {
    match (heard.answer, shown) {
        (Some(true), _) | (_, Some(true)) => Verdict::Placed,
        (Some(false), _) => Verdict::NotPlaced { again: false },
        (None, Some(false)) if !heard.submitted => Verdict::NotPlaced { again: true },
        _ => Verdict::Unknown,
    }
}

// ── The list on disk ────────────────────────────────────────────────────────

const LIST_FILE: &str = "bazaar_night_orders.json";

/// A night or break order that is or may be open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct NightOrder {
    tag: String,
    name: String,
    units: u64,
    price: f64,
    expected_profit: f64,
    /// Unix seconds.
    placed_at: u64,
    /// Hypixel confirmed it, or the orders window showed it.
    confirmed: bool,
    /// Its result has been logged.
    reported: bool,
    /// A break order; files from before there were any don't say.
    #[serde(default)]
    for_break: bool,
    /// Something is filled, but the goods don't fit into the inventory right now.
    #[serde(skip)]
    waiting: bool,
    /// All of it is filled.
    #[serde(skip)]
    full: bool,
}

/// A BUY order in the orders window.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownBuy {
    pub slot: usize,
    pub name: String,
    pub price: f64,
    pub units: u64,
    pub filled: u64,
    pub claimable: bool,
}

impl NightOrder {
    fn new(p: &Pick, now: u64) -> Self {
        Self {
            tag: p.tag.clone(),
            name: p.name.clone(),
            units: p.units,
            price: p.price,
            expected_profit: p.expected_profit,
            placed_at: now,
            confirmed: false,
            reported: false,
            for_break: p.ranked.is_some(),
            waiting: false,
            full: false,
        }
    }

    /// Whether an order in the window is this one: the same price to the tenth,
    /// and the same size or name (the window can spell a book differently).
    fn is(&self, name: &str, price: f64, units: u64) -> bool {
        (price - self.price).abs() < 0.06
            && (units == self.units || good_key(name) == good_key(&self.name))
    }

    /// The line for scoring; `filled` is None when the window doesn't show it.
    fn result(&self, filled: Option<u64>, now: u64) -> String {
        let secs = now.saturating_sub(self.placed_at);
        let after = if secs < 2 * 3600 {
            format!("{} min", secs / 60)
        } else {
            format!("{:.1} h", secs as f64 / 3600.0)
        };
        let kind = if self.for_break { " for the break" } else { "" };
        let m = |units: u64| self.price * units as f64 / 1e6;
        match filled {
            Some(n) => format!(
                "RESULT {} ({}) filled {}/{} @ {:.1} ({:.2}M of {:.2}M){} after {}, expected {:+.0}k for all of it",
                self.name, self.tag, n, self.units, self.price, m(n), m(self.units), kind, after,
                self.expected_profit / 1e3
            ),
            None if self.confirmed => format!(
                "RESULT {} ({}) filled ?/{} @ {:.1}{}: no longer in the orders window after {}, claimed or cancelled by someone else",
                self.name, self.tag, self.units, self.price, kind, after
            ),
            None => format!("RESULT {} ({}){} never went up", self.name, self.tag, kind),
        }
    }
}

static LIST: Lazy<Mutex<Vec<NightOrder>>> = Lazy::new(|| Mutex::new(load()));

fn list_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(LIST_FILE))
}

fn load() -> Vec<NightOrder> {
    let Some(path) = list_path() else { return Vec::new() };
    let Ok(json) = std::fs::read(&path) else { return Vec::new() };
    let list: Vec<NightOrder> = serde_json::from_slice(&json).unwrap_or_else(|e| {
        warn!("[BzNight] {} is unreadable ({}), starting empty", LIST_FILE, e);
        let _ = std::fs::rename(&path, path.with_extension("json.bad"));
        Vec::new()
    });
    if !list.is_empty() {
        info!("[BzNight] {} order(s) known from before the restart", list.len());
    }
    list
}

fn save(list: &[NightOrder]) {
    let Some(path) = list_path() else { return };
    let saved = serde_json::to_vec(list)
        .map_err(std::io::Error::other)
        .and_then(|json| crate::utils::write_atomic(&path, &json, false));
    if let Err(e) = saved {
        warn!("[BzNight] Could not save {}: {}", LIST_FILE, e);
    }
}

fn update(change: impl FnOnce(&mut Vec<NightOrder>)) {
    let mut list = LIST.lock();
    change(&mut list);
    save(&list);
}

/// What a read of the orders window came to.
#[derive(Debug, Default, PartialEq)]
struct Reading {
    /// Results to log.
    lines: Vec<String>,
    /// Slots of the orders whose goods don't fit now.
    waiting: Vec<usize>,
    /// The list on disk is out of date.
    changed: bool,
}

fn read_window(
    list: &mut Vec<NightOrder>,
    shown: &[ShownBuy],
    free_slots: usize,
    now: u64,
) -> Reading {
    let mut read = Reading::default();
    list.retain_mut(|o| {
        let buy = shown.iter().find(|b| o.is(&b.name, b.price, b.units));
        if !o.reported {
            read.lines.push(o.result(buy.map(|b| b.filled), now));
            o.reported = true;
            read.changed = true;
        }
        let Some(b) = buy else {
            read.changed = true;
            return false;
        };
        // The room the goods of a cancelled sell offer need, a few slots spare.
        o.waiting = b.claimable
            && cleanup::refund_needs(&o.name, Some(&o.tag), b.filled) > free_slots as u64;
        if o.waiting {
            read.waiting.push(b.slot);
        }
        o.full = b.filled >= o.units;
        true
    });
    read
}

/// The orders window shows these BUY orders (at least one order was shown, an
/// empty read proves nothing). The first read after a restart logs how far each
/// order of the list got; that is before anything is claimed. Returns the slots
/// of the filled ones to leave alone for now: Hypixel hands out what fits and
/// would fill the inventory to the last slot. They are claimed once the goods
/// before them are on offer.
pub fn note_window(shown: &[ShownBuy], free_slots: usize) -> Vec<usize> {
    if is_placing() {
        return Vec::new();
    }
    let read = {
        let mut list = LIST.lock();
        if list.is_empty() {
            return Vec::new();
        }
        let read = read_window(&mut list, shown, free_slots, now_unix());
        if read.changed {
            save(&list);
        }
        read
    };
    for line in &read.lines {
        info!("[BzNight] {}", line);
    }
    read.waiting
}

/// Whether this BUY order is one of the list with goods that wait for inventory
/// room. A cancel would click it, and that click claims them.
pub fn waits_for_room(name: &str, price: f64, units: u64) -> bool {
    LIST.lock().iter().any(|o| o.waiting && o.is(name, price, units))
}

/// The same, and nothing of it is left to cancel. The open rest of a partly
/// filled one must come down before a break like any other buy order.
pub fn filled_and_waiting(name: &str, price: f64, units: u64) -> bool {
    LIST.lock().iter().any(|o| o.waiting && o.full && o.is(name, price, units))
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ── The step before the break ───────────────────────────────────────────────

/// The rule by which the orders of a break are picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Night,
    Break,
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Kind::Night => "night",
            Kind::Break => "break",
        })
    }
}

/// What the pre-break pass does with BUY orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The open ones come down.
    pub cancel: bool,
    /// New ones go up then: which, and how many at most.
    place: Option<(Kind, usize)>,
}

/// The plan for a break of this length, with the numbers of the config.
pub fn plan(break_secs: u64) -> Plan {
    let (night, short) = CONTEXT.get().map_or((0, 0), |c| (c.night_orders, c.break_orders));
    plan_for(break_secs, night, short)
}

fn plan_for(break_secs: u64, night_orders: usize, break_orders: usize) -> Plan {
    let place = match break_secs {
        MIN_BREAK_SECS.. => Some((Kind::Night, night_orders)),
        MIN_SHORT_BREAK_SECS.. => Some((Kind::Break, break_orders)),
        _ => None,
    };
    let place = place.filter(|(_, orders)| *orders > 0);
    // The old orders may stay in a short break, unless fresh ones replace them.
    Plan { cancel: break_secs >= CANCEL_FROM_SECS || place.is_some(), place }
}

/// What the step needs from the running bot.
struct Context {
    /// Config `bazaar_night_orders`.
    night_orders: usize,
    /// Config `bazaar_break_orders`.
    break_orders: usize,
    gates: BuyGateConfig,
    tracker: Arc<BazaarOrderTracker>,
    purse: Box<dyn Fn() -> Option<u64> + Send + Sync>,
    inventory: Box<dyn Fn() -> Option<String> + Send + Sync>,
    buy_block: Box<dyn Fn() -> Option<&'static str> + Send + Sync>,
}

static CONTEXT: OnceLock<Context> = OnceLock::new();

/// The orders of the break are going up. The process restarts right after the
/// pre-break pass, so this is never cleared.
static PLACING: AtomicBool = AtomicBool::new(false);

/// Whether the orders of the break are going up. The orders window is then only
/// read: a claim or a relist would leave goods in the inventory for the whole
/// break.
pub fn is_placing() -> bool {
    PLACING.load(Ordering::Relaxed)
}

/// Set the feature up at startup. 0 orders = off. `purse` and `inventory`
/// give the current purse and inventory JSON, `buy_block` why no buy order may
/// go up right now, if so.
pub fn configure(
    night_orders: usize,
    break_orders: usize,
    gates: BuyGateConfig,
    tracker: Arc<BazaarOrderTracker>,
    purse: impl Fn() -> Option<u64> + Send + Sync + 'static,
    inventory: impl Fn() -> Option<String> + Send + Sync + 'static,
    buy_block: impl Fn() -> Option<&'static str> + Send + Sync + 'static,
) {
    if night_orders == 0 && break_orders == 0 {
        return;
    }
    info!(
        "[BzNight] Own buy orders for breaks: up to {} from {} h on, up to {} for shorter ones from {} min on",
        night_orders,
        MIN_BREAK_SECS / 3600,
        break_orders,
        MIN_SHORT_BREAK_SECS / 60
    );
    let _ = CONTEXT.set(Context {
        night_orders,
        break_orders,
        gates,
        tracker,
        purse: Box::new(purse),
        inventory: Box::new(inventory),
        buy_block: Box::new(buy_block),
    });
}

/// Offer what this pass has claimed, then put the orders of the plan up; `open` =
/// the orders the window last showed. The last step of the pre-break pass: ends
/// within [`STEP_MAX`], and whatever goes wrong, the break goes on.
pub async fn place(queue: &CommandQueue, open: &[IngameOrder], plan: Plan) {
    let (Some(ctx), Some((kind, orders))) = (CONTEXT.get(), plan.place) else { return };
    // Once per process: a second break request must not add another set.
    if PLACING.swap(true, Ordering::Relaxed) {
        return;
    }
    let deadline = Instant::now() + STEP_MAX;
    let step = std::panic::AssertUnwindSafe(place_orders(queue, ctx, kind, orders, open, deadline));
    match tokio::time::timeout(STEP_MAX, futures::FutureExt::catch_unwind(step)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            error!("[BzNight] Panicked, the break goes on: {}", crate::utils::panic_text(&*e))
        }
        Err(_) => warn!("[BzNight] Stopped after {} s, the break goes on", STEP_MAX.as_secs()),
    }
    // From here on every BUY order is dropped again.
    *ATTEMPT.lock() = None;
}

fn current_quotes() -> Option<HashMap<String, MarketQuote>> {
    market::all_quotes().filter(|(at, _)| at.elapsed() < QUOTES_MAX_AGE).map(|(_, quotes)| quotes)
}

async fn place_orders(
    queue: &CommandQueue,
    ctx: &Context,
    kind: Kind,
    orders: usize,
    open: &[IngameOrder],
    deadline: Instant,
) {
    // The last look may just have claimed something.
    tokio::time::sleep(INVENTORY_SETTLES).await;
    let (Some(quotes), Some(inventory)) = (current_quotes(), (ctx.inventory)()) else {
        info!("[BzNight] No {} orders: no current bazaar prices or no inventory", kind);
        return;
    };
    // Goods claimed in this pass have no offer yet. They would lie here unsold
    // until the next login, and six slots of them rule every order out
    // (2026-12-23 02:01: 15 potato books).
    if cleanup::offer_own_goods(queue, &inventory, deadline - ORDER_MAX).await {
        tokio::time::sleep(INVENTORY_SETTLES).await;
    }
    let owned = owned_now(&ctx.tracker, open, &inventory);
    let may_buy = |tag: &str, name: &str| may_buy(tag, name, &owned);
    let free_slots = cleanup::free_inventory_slots(&inventory).unwrap_or(0);
    let for_break = |quotes: &HashMap<String, MarketQuote>, tried: &HashSet<String>| {
        let room = |tag: &str| break_room(tag, free_slots);
        let ranked = picker::pick_for_break(quotes, tried, room, &ctx.gates);
        break_picks(ranked, market::display_name, may_buy, &ctx.gates)
    };
    let picks = match kind {
        Kind::Night => {
            let gates = night_gates(&ctx.gates);
            pick(&quotes, market::day_medians, market::display_name, may_buy, &gates)
        }
        Kind::Break => for_break(&quotes, &HashSet::new()),
    };
    let kept = slots_for_sells(&ctx.tracker);
    let left = Allowance::new(orders, free_order_slots(&ctx.tracker), kept, (ctx.purse)());
    info!(
        "[BzNight] {} good(s) fit the {} rule, room for {} order(s) and {:.0}M",
        picks.len(),
        kind,
        left.orders,
        left.coins / 1e6
    );
    match kind {
        Kind::Night => {
            place_picks(queue, kind, picks.into_iter(), left, &ctx.buy_block, deadline).await
        }
        Kind::Break => {
            // Each one is the best at the newest prices: an order that is outbid
            // from the start misses the minutes that earn most.
            let mut tried = HashSet::new();
            let next = std::iter::from_fn(|| {
                let best = for_break(&current_quotes()?, &tried).into_iter().next()?;
                tried.insert(best.tag.clone());
                Some(best)
            });
            place_picks(queue, kind, next, left, &ctx.buy_block, deadline).await
        }
    }
}

/// Put the picks up one by one as far as `left` allows. `buy_block` says why no
/// buy order may go up right now, if so.
async fn place_picks(
    queue: &CommandQueue,
    kind: Kind,
    mut picks: impl Iterator<Item = Pick>,
    mut left: Allowance,
    buy_block: &impl Fn() -> Option<&'static str>,
    deadline: Instant,
) {
    let began = Instant::now();
    let (mut placed, mut coins, mut failed) = (0, 0.0, 0);
    while left.orders > 0 {
        if kind == Kind::Break {
            // Prices from before this step still have the orders in them that the
            // pass has just cancelled.
            market::refresh(began.max(Instant::now() - BREAK_QUOTES_MAX_AGE)).await;
        }
        // Those before it are too much for the rest of the purse share.
        let Some(p) = picks.find(|p| left.allows(p)) else { break };
        let stop = if failed >= MAX_FAILED {
            Some("too many didn't go up")
        } else if Instant::now() + ORDER_MAX > deadline {
            Some("the time is up")
        } else {
            buy_block()
        };
        if let Some(why) = stop {
            info!("[BzNight] No more {} orders: {}", kind, why);
            break;
        }
        let order = NightOrder::new(&p, now_unix());
        // On disk before it goes out, so a crash in between loses nothing.
        update(|list| list.push(order.clone()));
        match place_one(queue, &order, deadline).await {
            Verdict::Placed => {
                update(|list| {
                    if let Some(o) = list.last_mut() {
                        o.confirmed = true;
                    }
                });
                left.take(&p);
                placed += 1;
                coins += p.value();
                info!(
                    "[BzNight] PLACED {}, net margin {:.1}% now, {:.1}% in 24 h",
                    p.text(),
                    p.net_now * 100.0,
                    p.net_median * 100.0
                );
            }
            Verdict::Unknown => {
                left.take(&p);
                failed += 1;
                warn!("[BzNight] NOT CONFIRMED {}; if it went up, the next login shows it", p.text());
            }
            Verdict::NotPlaced { .. } => {
                update(|list| {
                    list.pop();
                });
                failed += 1;
                warn!("[BzNight] {} x{} @ {:.1} did not go up", p.name, p.units, p.price);
            }
        }
    }
    info!("[BzNight] {} {} order(s) up, {:.1}M in them", placed, kind, coins / 1e6);
}

/// Put one order up, at most [`MAX_TRIES`] times.
async fn place_one(queue: &CommandQueue, order: &NightOrder, deadline: Instant) -> Verdict {
    let mut last = Verdict::NotPlaced { again: true };
    for _ in 0..MAX_TRIES {
        if last != (Verdict::NotPlaced { again: true }) || Instant::now() + ORDER_MAX > deadline {
            break;
        }
        last = try_once(queue, order, deadline).await;
    }
    last
}

/// Send one order through the normal buy command and find out whether it is up.
/// Without an answer in chat the orders window decides.
async fn try_once(queue: &CommandQueue, order: &NightOrder, deadline: Instant) -> Verdict {
    let left = || deadline.saturating_duration_since(Instant::now());
    *ATTEMPT.lock() = Some(Attempt::new(order, deadline - ORDER_MAX));
    let cmd = CommandType::BazaarBuyOrder {
        item_name: order.name.clone(),
        item_tag: Some(order.tag.clone()),
        amount: order.units,
        price_per_unit: order.price,
    };
    cleanup::run_cmd(queue, cmd, left()).await;
    if !started_or_called_off() {
        return Verdict::NotPlaced { again: false };
    }
    let answer_by = Instant::now() + ANSWER_MAX;
    while heard().answer.is_none() && Instant::now() < answer_by {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let mut shown = None;
    if heard().answer.is_none() && left() >= LOOK_MAX {
        shown = cleanup::visit_orders(queue, left())
            .await
            // An empty read (window not filled yet) proves nothing.
            .filter(|(orders, _)| !orders.is_empty())
            .map(|(orders, _)| {
                orders
                    .iter()
                    .any(|(name, is_buy, units, price)| *is_buy && order.is(name, *price, *units))
            });
    }
    // Read again: the line may have come during the look.
    verdict(heard(), shown)
}

fn owned_now(tracker: &BazaarOrderTracker, open: &[IngameOrder], inventory_json: &str) -> Owned {
    let mut names: Vec<String> = tracker.get_orders().into_iter().map(|o| o.item_name).collect();
    names.extend(open.iter().map(|(name, ..)| name.clone()));
    names.extend(held_names());
    let in_inventory = cleanup::bazaar_ids_in_inventory(inventory_json).unwrap_or_default();
    Owned {
        tags: names.iter().filter_map(|n| market::tag_for_name(n)).chain(in_inventory).collect(),
        names: names.iter().map(|n| good_key(n)).collect(),
    }
}

/// Order slots that stay free for sell offers: two at least, whatever the
/// setting is, for what the login cleanup has to offer.
fn slots_for_sells(tracker: &BazaarOrderTracker) -> usize {
    tracker.slots_for_sells().max(SELL_RESERVED_SLOTS)
}

/// Free order slots: the lower of the last look at the window and the tracker.
fn free_order_slots(tracker: &BazaarOrderTracker) -> usize {
    let tracked = BAZAAR_ORDER_LIMIT.load(Ordering::Relaxed).saturating_sub(tracker.order_count());
    crate::bazaar_sell_hold::free_slots().map_or(tracked, |f| f.min(tracked))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_kept_for_a_craft_are_not_bought_for_the_night() {
        let may = || may_buy("WITHER_CATALYST", "Wither Catalyst", &Owned::default());
        assert!(may());
        crate::craft_engine::tests::run_job(9);
        assert!(!may());
    }

    /// `flow` = units an hour on both sides of the book.
    fn q(bid: f64, ask: f64, flow: f64) -> MarketQuote {
        MarketQuote {
            best_bid: bid,
            best_ask: ask,
            sell_moving_week: flow * 168.0,
            buy_moving_week: flow * 168.0,
        }
    }

    /// A day that looked like this quote.
    fn day(q: MarketQuote) -> DayMedians {
        DayMedians { mid: q.mid(), spread: q.spread_ratio().unwrap(), bid: q.best_bid, week: None }
    }

    /// The live settings: 45M per order, 10% of the volume in the daytime.
    fn live() -> BuyGateConfig {
        BuyGateConfig { max_order_value: 45e6, volume_share: 0.1, ..BuyGateConfig::default() }
    }

    fn cfg() -> BuyGateConfig {
        night_gates(&live())
    }

    fn picked(tag: &str, q: MarketQuote, day: DayMedians) -> Option<Pick> {
        judge(tag, tag.to_string(), q, day, &cfg())
    }

    fn order(name: &str, units: u64, price: f64) -> NightOrder {
        NightOrder {
            tag: name.to_uppercase().replace(' ', "_"),
            name: name.to_string(),
            units,
            price,
            expected_profit: 1.2e6,
            placed_at: 1_000,
            confirmed: true,
            reported: false,
            for_break: false,
            waiting: false,
            full: false,
        }
    }

    fn buy(o: &NightOrder) -> CommandType {
        CommandType::BazaarBuyOrder {
            item_name: o.name.clone(),
            item_tag: Some(o.tag.clone()),
            amount: o.units,
            price_per_unit: o.price,
        }
    }

    #[test]
    fn the_best_expected_profit_goes_first_and_the_rule_and_the_gates_apply() {
        let wide = q(99_999.9, 110_000.0, 1_000.0); // 8.8% net, 128 units: 1.12M
        let quotes: HashMap<String, MarketQuote> = [
            ("GOOD", wide),
            ("BEST", q(299_999.9, 330_000.0, 1_000.0)), // 128 units: 3.36M
            // Two books, 1.58M. The gate alone would take ten.
            ("ENCHANTMENT_LEGION_5", q(8_999_999.9, 9_900_000.0, 30.0)),
            // Each fails one part of the rule.
            ("JUMPED", wide),
            ("SPIKED", wide),
            ("HIGH_ALL_DAY", wide),
            ("YOUNG", wide),
            ("NAMELESS", wide),
            ("THIN", q(99_999.9, 102_000.0, 5_000.0)),    // 0.9% net
            ("QUIET", q(99_999.9, 110_000.0, 199.0)),     // 19.9M an hour
            ("SMALL", q(39_999.9, 44_000.0, 1_000.0)),    // 128 units: 449k
            ("USUALLY_THIN", wide),
            ("MANIPULATED", q(99_999.9, 150_000.0, 1_000.0)), // 48% net
            // Never, whatever the market says.
            ("REFINED_TUNGSTEN", wide),
            ("ESSENCE_WITHER", wide),
            ("SHARD_PACKMASTER", wide),
            ("SHARD_POWER_DRAGON", wide),
            ("OWNED", wide),
            ("NIGHT_TEST_KEPT", wide),
            ("NIGHT_TEST_STUCK", wide),
        ]
        .iter()
        .map(|(t, q)| (t.to_string(), *q))
        .collect();
        crate::bazaar_pricing::configure_sell_lists(&[], &["NIGHT_TEST_KEPT".to_string()]);
        crate::bazaar_gates::block_no_exit("night test stuck");
        let owned = Owned { names: [good_key("Owned")].into(), ..Default::default() };
        let picks = pick(
            &quotes,
            |t| {
                let usual = day(quotes[t]);
                match t {
                    "YOUNG" => None,
                    "JUMPED" => Some(DayMedians { bid: usual.bid / 1.04, ..usual }),
                    "SPIKED" => Some(DayMedians { mid: usual.mid / 1.11, ..usual }),
                    "HIGH_ALL_DAY" => Some(DayMedians { week: Some(usual.bid / 1.16), ..usual }),
                    "USUALLY_THIN" => Some(DayMedians { spread: 1.04, ..usual }),
                    _ => Some(usual),
                }
            },
            |t| (t != "NAMELESS").then(|| t.to_lowercase().replace('_', " ")),
            |tag, name| may_buy(tag, name, &owned),
            &cfg(),
        );
        let tags: Vec<&str> = picks.iter().map(|p| p.tag.as_str()).collect();
        assert_eq!(tags, ["BEST", "ENCHANTMENT_LEGION_5", "GOOD"]);
        assert_eq!((picks[0].units, picks[0].price), (128, 300_000.0));
        assert_eq!(picks[1].units, 2);
        assert!((picks[2].expected_profit - 1_121_587.0).abs() < 1.0);
        assert_eq!(picks[2].name, "good", "ordered by the bazaar's name");
        assert_eq!(
            picks[2].text(),
            "good (GOOD) x128 @ 100000.0 (12.80M), expected +1122k for all of it"
        );
        // The profit minimum is the night's own.
        assert_eq!(cfg().min_order_profit, 500_000.0);
    }

    #[test]
    fn the_length_of_the_break_decides_what_happens_to_buy_orders() {
        let plan = |minutes: u64, night, short| {
            let p = plan_for(60 * minutes, night, short);
            (p.cancel, p.place)
        };
        let lengths = [(4, false), (8, false), (14, false), (15, true), (19, true), (200, true)];
        for (minutes, cancel) in lengths {
            assert_eq!(plan(minutes, 0, 0), (cancel, None), "{minutes} min, both off");
        }
        for (minutes, cancel) in [(8, false), (19, true)] {
            assert_eq!(plan(minutes, 4, 0), (cancel, None), "{minutes} min, night orders only");
        }
        let (night, short) = (Some((Kind::Night, 4)), Some((Kind::Break, 8)));
        assert_eq!(plan(200, 4, 0), (true, night));
        // Break orders replace the old ones from 5 min on, and stay out of nights.
        assert_eq!(plan(4, 4, 8), (false, None));
        for minutes in [5, 8, 19, 179] {
            assert_eq!(plan(minutes, 4, 8), (true, short), "{minutes} min");
        }
        assert_eq!(plan(180, 4, 8), (true, night));
        assert_eq!(plan(200, 0, 8), (true, None));
    }

    #[test]
    fn a_short_break_gets_the_live_picks_the_best_rank_first() {
        let wide = q(99_999.9, 110_000.0, 3_000.0); // 128 units, 1.12M at 52% fill
        let quotes: HashMap<String, MarketQuote> = [
            ("BREAK_TEST_BEST", wide),
            // 1.14M, but only 35% fill.
            ("BREAK_TEST_MORE", q(129_999.9, 143_000.0, 1_000.0)),
            // Ten books by the volume. With 8 free slots 5 could be claimed.
            ("ENCHANTMENT_BREAK_TEST_1", q(1_999_999.9, 2_200_000.0, 1_000.0)),
            // The night rule buys none.
            ("SHARD_POWER_DRAGON", q(49_999.9, 55_000.0, 3_000.0)),
            // Never, whatever the market says.
            ("SHARD_PACKMASTER", wide),
            ("BREAK_TEST_HIGH", wide),
            ("BREAK_TEST_NAMELESS", wide),
            ("BREAK_TEST_SKIPPED", wide),
            ("BREAK_TEST_OWNED", wide),
            ("BREAK_TEST_BY_NAME", wide),
            ("BREAK_TEST_LOST", wide),
            ("BREAK_TEST_COLLECTED", wide),
            ("NIGHT_TEST_KEPT", wide),
            ("NIGHT_TEST_STUCK", wide),
            ("WITHER_CATALYST", wide),
        ]
        .iter()
        .map(|(t, q)| (t.to_string(), *q))
        .collect();
        for (tag, q) in &quotes {
            market::tests::note_day(tag, *q);
        }
        market::tests::note_week("BREAK_TEST_BEST", 100_000.0 / 1.14);
        market::tests::note_week("BREAK_TEST_HIGH", 100_000.0 / 1.16);
        // Sent a moment ago: its order has just been cancelled.
        picker::tests::note_sent("BREAK_TEST_BEST", 1);
        picker::tests::note_sent("BREAK_TEST_LOST", 2);
        crate::bazaar_stock::tests::collected("BREAK_TEST_COLLECTED", "break test collected", 1);
        crate::bazaar_pricing::configure_sell_lists(&[], &["NIGHT_TEST_KEPT".to_string()]);
        crate::bazaar_gates::block_no_exit("night test stuck");
        crate::craft_engine::tests::run_job(9);
        let owned = Owned {
            tags: ["BREAK_TEST_OWNED".to_string()].into(),
            names: [good_key("Break Test By Name")].into(),
        };
        let cfg = BuyGateConfig { skip_items: vec!["Break Test Skipped".into()], ..live() };
        let picks = |tried: &[&str]| {
            let tried = tried.iter().map(|t| t.to_string()).collect();
            break_picks(
                picker::pick_for_break(&quotes, &tried, |tag| break_room(tag, 8), &cfg),
                |t| (t != "BREAK_TEST_NAMELESS").then(|| t.to_lowercase().replace('_', " ")),
                |tag, name| may_buy(tag, name, &owned),
                &cfg,
            )
        };
        let all = picks(&[]);
        let tags: Vec<&str> = all.iter().map(|p| p.tag.as_str()).collect();
        let by_rank = [
            "BREAK_TEST_BEST",
            "ENCHANTMENT_BREAK_TEST_1",
            "BREAK_TEST_MORE",
            "SHARD_POWER_DRAGON",
        ];
        assert_eq!(tags, by_rank);
        assert!(all[0].expected_profit < all[2].expected_profit, "rank, not profit");
        assert_eq!((all[0].units, all[0].price), (128, 100_000.0));
        assert_eq!(all[1].units, 5);
        assert_eq!(all[0].name, "break test best", "ordered by the bazaar's name");
        // Each good once: the next one is the best of the others.
        assert_eq!(picks(&["BREAK_TEST_BEST"])[0].tag, "ENCHANTMENT_BREAK_TEST_1");
        // For scoring.
        let p = Pick { ranked: Some((0.524, 441_234.0)), ..all[0].clone() };
        assert_eq!(
            p.text(),
            "break test best (BREAK_TEST_BEST) x128 @ 100000.0 (12.80M) for the break, expected +1122k at 52% fill, rank 441k"
        );
    }

    #[test]
    fn goods_that_do_not_stack_are_bought_as_far_as_they_can_be_claimed() {
        assert_eq!(break_room("ENCHANTMENT_X_1", 8), 5, "three slots stay free");
        assert_eq!(break_room("PRECURSOR_GEAR", 36), 24);
        assert_eq!(break_room("PRECURSOR_GEAR", 3), 0);
        assert_eq!(break_room("ENCHANTED_TITANIUM", 0), u64::MAX);
    }

    #[test]
    fn a_bid_up_to_three_percent_over_its_median_is_joined() {
        let now = q(99_999.9, 110_000.0, 1_000.0);
        let median = |bid: f64| DayMedians { bid, ..day(now) };
        assert!(picked("X", now, median(99_999.9 / 1.03 + 1.0)).is_some());
        assert!(picked("X", now, median(99_999.9 / 1.03 - 1.0)).is_none());
    }

    #[test]
    fn an_order_is_half_an_hours_flow_the_value_cap_or_two_stacks() {
        let units = |tag: &str, bid: f64, flow: f64| {
            let q = q(bid - 0.1, bid * 1.1, flow);
            picked(tag, q, day(q)).map(|p| p.units)
        };
        assert_eq!(units("X", 100_000.0, 2_000.0), Some(128), "two stacks");
        assert_eq!(units("X", 400_000.0, 201.0), Some(100), "half of 201 an hour");
        assert_eq!(units("X", 1_000_000.0, 1_000.0), Some(45), "45M");
        // Goods that take a slot each: two of them, or one.
        assert_eq!(units("ENCHANTMENT_X_1", 9_000_000.0, 100.0), Some(2));
        assert_eq!(units("ENCHANTMENT_X_1", 30_000_000.0, 100.0), Some(1), "45M");
        assert_eq!(units("PRECURSOR_GEAR", 9_000_000.0, 100.0), Some(2));
        // Under one unit in half an hour, or over 45M each: none.
        assert_eq!(units("X", 30_000_000.0, 1.9), None);
        assert_eq!(units("X", 46_000_000.0, 100.0), None);
        // The slower side of the book counts, whichever it is.
        let mut slow = q(399_999.9, 440_000.0, 1_000.0);
        slow.buy_moving_week = 60.0 * 168.0;
        assert_eq!(picked("X", slow, day(slow)).unwrap().units, 30);
        std::mem::swap(&mut slow.buy_moving_week, &mut slow.sell_moving_week);
        assert_eq!(picked("X", slow, day(slow)).unwrap().units, 30);
    }

    #[test]
    fn two_slots_stay_free_and_a_third_of_the_purse_is_the_limit() {
        assert_eq!(Allowance::new(4, 9, 2, Some(900)), Allowance { orders: 4, coins: 300.0 });
        assert_eq!(Allowance::new(8, 9, 2, Some(900)).orders, 7);
        assert_eq!(Allowance::new(4, 2, 2, Some(900)).orders, 0);
        assert_eq!(Allowance::new(4, 0, 2, Some(900)).orders, 0);
        // More only for the lots that wait, fewer never.
        let tracker = BazaarOrderTracker::new_in_memory();
        for (reserved, lots, kept) in [(2, 0, 2), (2, 3, 3), (0, 1, 2), (4, 1, 4)] {
            tracker.reserve_sell_slots(reserved);
            crate::bazaar_sell_hold::tests::WAITING.set(Some(lots));
            assert_eq!(slots_for_sells(&tracker), kept, "{reserved} reserved, {lots} waiting");
        }
        crate::bazaar_sell_hold::tests::WAITING.set(Some(0));
        // 100M of a 300M purse: 45M twice, then only what still fits.
        let q = q(999_999.9, 1_100_000.0, 1_000.0);
        let big = picked("X", q, day(q)).unwrap();
        assert_eq!(big.value(), 45e6);
        let small = Pick { units: 10, ..big.clone() };
        let mut left = Allowance::new(8, 21, 2, Some(300_000_000));
        for _ in 0..2 {
            assert!(left.allows(&big));
            left.take(&big);
        }
        assert!(!left.allows(&big));
        assert!(left.allows(&small));
        left.take(&small);
        assert!(!left.allows(&small));
        assert_eq!(left.orders, 5);
        assert!(!Allowance::new(8, 21, 2, None).allows(&small), "purse unknown");
        assert!(!Allowance::new(0, 21, 2, Some(u64::MAX)).allows(&small));
    }

    #[test]
    fn goods_the_bot_has_are_known_by_name_or_id() {
        let owned = Owned {
            tags: ["ENCHANTED_TITANIUM".to_string()].into(),
            names: [good_key("Ultimate Wise V"), good_key("\u{e003} Fine Jasper Gemstone")].into(),
        };
        assert!(owned.has("ENCHANTED_TITANIUM", "Enchanted Titanium"));
        assert!(owned.has("ENCHANTMENT_ULTIMATE_WISE_5", "Wise V"));
        assert!(owned.has("FINE_JASPER_GEM", "Fine Jasper Gemstone"));
        assert!(!owned.has("ENCHANTMENT_ULTIMATE_WISE_4", "Wise IV"));
    }

    #[test]
    fn before_a_break_only_the_announced_order_passes_and_only_once() {
        let t0 = Instant::now();
        let start_by = t0 + Duration::from_secs(70);
        let night = order("Enchanted Titanium", 128, 17_000.1);
        let blocked = |cmd: &CommandType, a: Option<&mut Attempt>| blocked(cmd, true, a, t0);
        // Nothing announced: every buy is dropped, everything else runs.
        assert!(blocked(&buy(&night), None));
        let sell = CommandType::BazaarSellOrder {
            item_name: night.name.clone(),
            item_tag: None,
            amount: 128,
            price_per_unit: 17_000.1,
        };
        for other in [
            sell,
            CommandType::ClaimSoldItem,
            CommandType::ManageOrders { cancel_open: false, target_item: None },
        ] {
            assert!(!blocked(&other, None));
        }
        // Another good, size or price is another order.
        let mut a = Attempt::new(&night, start_by);
        for wrong in [
            order("Enchanted Mithril", 128, 17_000.1),
            order("Enchanted Titanium", 64, 17_000.1),
            order("Enchanted Titanium", 128, 17_000.2),
        ] {
            assert!(blocked(&buy(&wrong), Some(&mut a)));
        }
        assert!(!a.heard.started);
        assert!(!blocked(&buy(&night), Some(&mut a)));
        assert!(blocked(&buy(&night), Some(&mut a)), "one order, not two");
        // Too late to finish in time.
        let mut a = Attempt::new(&night, start_by);
        let late = start_by + Duration::from_secs(1);
        assert!(super::blocked(&buy(&night), true, Some(&mut a), late));
        // No break ahead: buys run as always.
        assert!(!super::blocked(&buy(&night), false, None, t0));
    }

    #[test]
    fn hypixels_answers_are_understood() {
        let lumies = "[Bazaar] Buy Order Setup! 128x Enchanted Sea Lumies for 3,662,835 coins.";
        assert!(confirms(lumies, 128, 28_615.9));
        assert!(!confirms(lumies, 64, 57_231.8));
        assert!(!confirms(lumies, 128, 29_000.0));
        // Gemstones carry an icon in front of the name.
        let gem = "[Bazaar] Buy Order Setup! 1,024x \u{e003} Fine Jasper Gemstone for 37,889,843 coins.";
        assert!(confirms(gem, 1_024, 37_001.8));
        // Another player quoting the line proves nothing.
        assert!(!confirms(&format!("[MVP+] Someone: {lumies}"), 128, 28_615.9));
        assert!(!confirms("[Bazaar] Sell Offer Setup! 128x X for 3,662,835 coins.", 128, 28_615.9));

        let night = order("Enchanted Sea Lumies", 128, 28_615.9);
        let mut a = Attempt::new(&night, Instant::now());
        a.hear(lumies);
        assert_eq!(a.heard, Heard::default(), "not on its way yet");
        a.heard.started = true;
        a.hear("[Bazaar] Putting goods in escrow...");
        assert!(a.heard.submitted, "\"Submitting buy order...\" can be 5 s behind");
        a.hear("[Bazaar] Submitting buy order...");
        // Another order's refusal: this one is already submitted.
        let full = "[Bazaar] You reached your maximum of 21 Bazaar orders!";
        a.hear(full);
        assert_eq!((a.heard.submitted, a.heard.answer), (true, None));
        a.hear(lumies);
        assert_eq!(a.heard.answer, Some(true));
        let low = "[Bazaar] Your price isn't competitive enough with the best order/offer's price.";
        for refusal in [full, low] {
            let mut a = Attempt::new(&night, Instant::now());
            a.heard.started = true;
            a.hear(&format!("[MVP+] Someone: {refusal}"));
            assert_eq!(a.heard.answer, None);
            a.hear(refusal);
            assert_eq!(a.heard.answer, Some(false));
        }
    }

    #[test]
    fn a_second_try_only_when_the_first_surely_did_not_go_up() {
        let heard = |submitted, answer| Heard { started: true, submitted, answer };
        let no = |again| Verdict::NotPlaced { again };
        // Confirmed in chat, or shown in the window.
        assert_eq!(verdict(heard(true, Some(true)), None), Verdict::Placed);
        assert_eq!(verdict(heard(false, None), Some(true)), Verdict::Placed);
        assert_eq!(verdict(heard(false, Some(false)), None), no(false), "refused");
        // Cut off by an AH buy before the last click.
        assert_eq!(verdict(heard(false, None), Some(false)), no(true));
        // Submitted, or the window could not be read: it may still be up.
        assert_eq!(verdict(heard(true, None), Some(false)), Verdict::Unknown);
        assert_eq!(verdict(heard(false, None), None), Verdict::Unknown);
    }

    /// Stands in for the queue processor and Hypixel, and notes what ran. What
    /// happens to an order depends on its name.
    async fn play_hypixel(queue: CommandQueue, ran: Arc<Mutex<Vec<String>>>) {
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let Some(cmd) = queue.start_current() else { continue };
            let command = &cmd.command_type;
            match command {
                CommandType::BazaarBuyOrder { item_name, .. } if item_name == "Dropped" => {}
                CommandType::BazaarBuyOrder { item_name, amount, price_per_unit, .. } => {
                    assert!(!blocked(command, true, ATTEMPT.lock().as_mut(), Instant::now()));
                    ran.lock().push(format!("bought {item_name}"));
                    let answered = item_name.starts_with("Answered");
                    if answered || item_name == "Slow" {
                        note_chat("[Bazaar] Putting goods in escrow...");
                    }
                    if answered {
                        note_chat("[Bazaar] Submitting buy order...");
                        let coins = *amount as f64 * price_per_unit;
                        note_chat(&format!(
                            "[Bazaar] Buy Order Setup! {amount}x Answered for {coins:.0} coins."
                        ));
                    }
                }
                CommandType::ManageOrders { .. } => {
                    ran.lock().push("looked".into());
                    cleanup::note_snapshot(&[("Shown".into(), true, 128, 17_000.3)], 0);
                }
                _ => {}
            }
            queue.complete_current();
        }
    }

    #[tokio::test]
    async fn an_order_goes_up_once_and_the_list_knows_which_may_be_open() {
        let pick = |name: &str, units: u64, price: f64| Pick {
            tag: name.to_uppercase(),
            name: name.to_string(),
            units,
            price,
            expected_profit: 6e5,
            net_now: 0.05,
            net_median: 0.05,
            ranked: None,
        };
        let picks = [
            pick("Answered", 128, 17_000.1),
            pick("Too much", 6_000, 17_000.2), // 102M
            pick("Shown", 128, 17_000.3),
            // As on 2026-12-25 19:15: the next line came 5 s later.
            pick("Slow", 128, 17_000.4),
            pick("Lost", 128, 17_000.5),
            pick("Never tried", 128, 17_000.6),
        ];
        let left = Allowance { orders: 8, coins: 100e6 };
        let all = || picks.iter().cloned();
        let _window = cleanup::tests::WINDOW.lock().await;
        let (queue, ran) = (CommandQueue::new(), Arc::new(Mutex::new(Vec::new())));
        let hypixel = tokio::spawn(play_hypixel(queue.clone(), ran.clone()));
        PLACING.store(true, Ordering::Relaxed);

        // Too late for an order, today's coins are used up, or the queue drops it.
        let soon = Instant::now() + ORDER_MAX - Duration::from_secs(1);
        place_picks(&queue, Kind::Night, all(), left, &|| None, soon).await;
        let deadline = Instant::now() + STEP_MAX;
        let tracker = BazaarOrderTracker::new_in_memory();
        tracker.note_scan(0);
        let block = || tracker.buy_block_reason(36);
        assert_eq!(block(), None);
        crate::bazaar_limit::tests::USED.set(Some(14e9));
        for kind in [Kind::Night, Kind::Break] {
            place_picks(&queue, kind, all(), left, &block, deadline).await;
        }
        crate::bazaar_limit::tests::USED.set(None);
        let dropped = [pick("Dropped", 128, 17_000.7)].into_iter();
        place_picks(&queue, Kind::Night, dropped, left, &block, deadline).await;
        assert!(ran.lock().is_empty() && LIST.lock().is_empty());
        assert!(ATTEMPT.lock().is_none(), "called off: it can't start later");

        place_picks(&queue, Kind::Night, all(), left, &block, deadline).await;
        // Only the one that surely didn't go up is tried again, and after two
        // that failed the rest is left.
        assert_eq!(
            *ran.lock(),
            [
                "bought Answered",
                "bought Shown",
                "looked",
                "bought Slow",
                "looked",
                "bought Lost",
                "looked",
                "bought Lost",
                "looked"
            ]
        );
        let list: Vec<_> = LIST.lock().iter().map(|o| (o.name.clone(), o.confirmed)).collect();
        assert_eq!(
            list,
            [("Answered".into(), true), ("Shown".into(), true), ("Slow".into(), false)]
        );

        // Before a short break each one is picked right before it goes out. Four
        // free slots are room for two orders, 100M for 33M in them.
        ran.lock().clear();
        LIST.lock().clear();
        let picks = [
            pick("Answered 1", 128, 17_000.1),
            pick("Too much", 2_000, 17_000.2), // 34M
            pick("Answered 2", 128, 17_000.3),
            pick("Answered 3", 128, 17_000.4),
        ];
        let next = picks.into_iter().map(|p| {
            ran.lock().push(format!("picked {}", p.name));
            Pick { ranked: Some((0.5, 3e5)), ..p }
        });
        let left = Allowance::new(8, 4, 2, Some(100_000_000));
        place_picks(&queue, Kind::Break, next, left, &block, deadline).await;
        assert_eq!(
            *ran.lock(),
            [
                "picked Answered 1",
                "bought Answered 1",
                "picked Too much",
                "picked Answered 2",
                "bought Answered 2"
            ]
        );
        assert!(LIST.lock().iter().all(|o| o.for_break && o.confirmed));
        hypixel.abort();
        PLACING.store(false, Ordering::Relaxed);
        LIST.lock().clear();
        *ATTEMPT.lock() = None;
    }

    fn shown(slot: usize, o: &NightOrder, filled: u64) -> ShownBuy {
        ShownBuy {
            slot,
            name: o.name.clone(),
            price: o.price,
            units: o.units,
            filled,
            claimable: filled > 0,
        }
    }

    #[test]
    fn a_restarted_bot_reports_each_night_order_once() {
        let mut list = vec![
            order("Enchanted Titanium", 128, 17_000.1),
            order("Legion V", 2, 9_000_000.1),
            order("Gone", 10, 500_000.1),
            NightOrder { confirmed: false, ..order("Unsure", 10, 600_000.1) },
        ];
        // As it comes back from the file.
        list = serde_json::from_slice(&serde_json::to_vec(&list).unwrap()).unwrap();
        // The window calls the book by its full name; another order of the same
        // price is not ours.
        let window = [
            shown(12, &list[0], 64),
            ShownBuy { name: "Ultimate Legion V".into(), ..shown(13, &list[1], 0) },
            ShownBuy { slot: 14, name: "Other".into(), units: 3, ..shown(14, &list[2], 1) },
        ];
        let read = read_window(&mut list, &window, 30, 1_000 + 8 * 3600);
        assert_eq!(
            read.lines,
            [
                "RESULT Enchanted Titanium (ENCHANTED_TITANIUM) filled 64/128 @ 17000.1 (1.09M of 2.18M) after 8.0 h, expected +1200k for all of it",
                "RESULT Legion V (LEGION_V) filled 0/2 @ 9000000.1 (0.00M of 18.00M) after 8.0 h, expected +1200k for all of it",
                "RESULT Gone (GONE) filled ?/10 @ 500000.1: no longer in the orders window after 8.0 h, claimed or cancelled by someone else",
                "RESULT Unsure (UNSURE) never went up",
            ]
        );
        assert!(read.changed && read.waiting.is_empty());
        assert_eq!(list.len(), 2, "only what the window shows is still open");
        // Nothing new: no line, nothing to save. Then the two are gone.
        assert_eq!(read_window(&mut list, &window, 30, 2_000), Reading::default());
        let read = read_window(&mut list, &[], 30, 2_000);
        assert!(read.changed && read.lines.is_empty() && list.is_empty());
    }

    #[test]
    fn the_result_of_a_break_order_says_so_and_counts_minutes() {
        let o = NightOrder { for_break: true, ..order("Enchanted Titanium", 128, 17_000.1) };
        let after = |min: u64| 1_000 + 60 * min + 59;
        assert_eq!(
            o.result(Some(64), after(19)),
            "RESULT Enchanted Titanium (ENCHANTED_TITANIUM) filled 64/128 @ 17000.1 (1.09M of 2.18M) for the break after 19 min, expected +1200k for all of it"
        );
        assert_eq!(
            o.result(None, after(119)),
            "RESULT Enchanted Titanium (ENCHANTED_TITANIUM) filled ?/128 @ 17000.1 for the break: no longer in the orders window after 119 min, claimed or cancelled by someone else"
        );
        assert!(o.result(Some(0), after(120)).contains(" for the break after 2.0 h, "));
        let lost = NightOrder { confirmed: false, ..o };
        assert_eq!(
            lost.result(None, after(19)),
            "RESULT Enchanted Titanium (ENCHANTED_TITANIUM) for the break never went up"
        );
    }

    #[test]
    fn the_list_can_be_read_by_the_version_before_and_the_other_way_round() {
        // As a version without break orders wrote it.
        let before = r#"[{"tag":"ENCHANTED_TITANIUM","name":"Enchanted Titanium","units":128,"price":17000.1,"expected_profit":1200000.0,"placed_at":1000,"confirmed":true,"reported":false}]"#;
        let list: Vec<NightOrder> = serde_json::from_str(before).unwrap();
        assert_eq!(list, [order("Enchanted Titanium", 128, 17_000.1)]);
        // It had these fields, and serde skips one it doesn't know.
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct Before {
            tag: String,
            name: String,
            units: u64,
            price: f64,
            expected_profit: f64,
            placed_at: u64,
            confirmed: bool,
            reported: bool,
        }
        let now = [NightOrder { for_break: true, ..list[0].clone() }];
        let json = serde_json::to_string(&now).unwrap();
        assert_eq!(serde_json::from_str::<Vec<NightOrder>>(&json).unwrap(), now);
        let read: Vec<Before> = serde_json::from_str(&json).unwrap();
        assert_eq!((read[0].name.as_str(), read[0].units), ("Enchanted Titanium", 128));
    }

    #[test]
    fn filled_orders_are_claimed_only_while_their_goods_fit() {
        // Eight orders of two slots each came in, 12 slots are free.
        let mut list: Vec<NightOrder> = (0..8)
            .map(|i| match i % 2 {
                0 => order(&format!("Stacked {i}"), 128, 17_000.1 + i as f64),
                _ => NightOrder {
                    tag: format!("ENCHANTMENT_X_{i}"),
                    ..order(&format!("Book {i}"), 2, 9_000_000.1 + i as f64)
                },
            })
            .collect();
        let mut window: Vec<ShownBuy> =
            list.iter().enumerate().map(|(i, o)| shown(10 + i, o, o.units)).collect();
        let mut free = 12;
        let mut claimed = 0;
        loop {
            let waiting = read_window(&mut list, &window, free, 2_000).waiting;
            let Some(next) = window.iter().position(|b| !waiting.contains(&b.slot)) else { break };
            window.remove(next);
            free -= 2;
            claimed += 1;
        }
        assert_eq!((claimed, free), (4, 4), "three slots stay free");
        assert!(list.iter().all(|o| o.waiting));
        // The first goods are on offer: the rest is claimed too.
        assert!(read_window(&mut list, &window, 12, 2_000).waiting.is_empty());
        // One stack needs one slot. Nothing to claim, nothing to wait for.
        let mut one = vec![order("Stacked", 128, 17_000.1)];
        for (filled, free, waits) in [(64, 4, false), (64, 3, true), (65, 4, true), (0, 0, false)] {
            let window = [shown(10, &one[0], filled)];
            let waiting = read_window(&mut one, &window, free, 2_000).waiting;
            assert_eq!(!waiting.is_empty(), waits, "{filled} units, {free} free");
            assert!(!one[0].full, "the rest is still open: a break cancels it");
        }
        let window = [shown(10, &one[0], 128)];
        read_window(&mut one, &window, 3, 2_000);
        assert!(one[0].waiting && one[0].full);
    }
}
