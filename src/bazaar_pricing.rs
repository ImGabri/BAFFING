//! Bazaar repricing rules: when an open order is cancelled for age, when a
//! sell offer is put back lower, and the lowest price a sell offer may have.
//!
//! Used by the order manager (`bot/client.rs`: ManageOrders and the sell
//! command) and meant for the login cleanup (`bazaar_cleanup.rs`), so every
//! sell path follows the same floor. Evidence (/root/backtest/bazaar,
//! 2026-12-21): penny-undercut relists (76% of relists, <0.1% lower) filled 19%
//! of the time against 49% for real price cuts; offers were relisted 2.0× per
//! fill (up to 31×); every loss came from holds across offline gaps and from
//! sells under cost. So: buys wait 30 min, sells are relisted only after
//! 30 min and only when the market really moved, never under break-even while
//! the lot is young, never above the best offer, and never instasold.
//!
//! The decisions are pure functions of ages, prices and costs (unit-tested
//! below). Live inputs: `crate::bazaar_market` for the book and
//! `crate::bazaar_ledger` for the cost basis; when either is unknown the rule
//! that needs it is skipped and the old behaviour applies.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use tracing::{info, warn};

use crate::bazaar_market::MarketQuote;

/// Bazaar prices move in 0.1-coin steps.
pub const TICK: f64 = 0.1;
/// Price differences below this are float noise.
const EPS: f64 = 0.05;
/// No order is age-cancelled before it is this old.
pub const MIN_CANCEL_AGE_SECS: u64 = 300;
/// While the oldest held lot is younger than this, a sell offer is never
/// placed under break-even after tax.
pub const BREAK_EVEN_HOLD_SECS: u64 = 2 * 3600;
/// After [`BREAK_EVEN_HOLD_SECS`] the floor allows at most this loss on cost.
pub const MAX_LOSS_AFTER_HOLD: f64 = 0.05;
/// A Coflnet recommendation counts as a market move only this far under our
/// price (a 0.1-coin undercut is not one).
pub const MIN_RECOMMENDATION_DROP: f64 = 0.005;
/// Market-move relists allowed per offer lot; after that only the stale rule.
/// 3 until 2026-12-25: offers past it then sat undercut for up to 2 h, 42 of
/// 521 slot-hours in 3 days, while a 4th relist still sold out in 53% of cases.
/// 12 instead of 6 with a relist every 20 min: +0.2 to +0.4M/h in simulation.
pub const MAX_MARKET_RELISTS: u32 = 12;
/// Prices of one offer, as we typed it and as the orders window shows it,
/// differ by at most this.
const SAME_PRICE: f64 = 0.15;
/// After a cancel, the refund chat of the same offer may still come in for
/// this long.
const CANCEL_ECHO_SECS: u64 = 10;
/// A cancelled offer waits this long for the other offers of its item, to go
/// back up with them as one lot.
const MERGE_WINDOW_SECS: u64 = 120;
/// With this many free bazaar order slots or fewer, several sell offers of one
/// item are merged when one of them is due.
const SLOTS_SHORT: usize = 4;
/// A sell offer this old may be relisted even when no move was seen (a lower
/// recommendation may have been missed), still never under the floor and
/// never while it holds the best offer.
pub const SELL_STALE_SECS: u64 = 2 * 3600;
/// Market quotes older than this are ignored (the refresher runs every 60 s
/// but pauses during the AH flip window).
pub const MAX_QUOTE_AGE: Duration = Duration::from_secs(180);
/// A cancelled sell offer that is put back within this long counts as a
/// relist of the same lot.
pub const RELIST_LINK_SECS: u64 = 2 * 3600;

// ── Configuration (set once at startup from the config) ─────────────────────

static BUY_ORDER_MAX_MINUTES: AtomicU64 = AtomicU64::new(30);
static SELL_RELIST_MINUTES: AtomicU64 = AtomicU64::new(30);
static TAX_RATE_BITS: AtomicU64 = AtomicU64::new(1.125f64.to_bits());

/// Apply `bazaar_buy_order_max_minutes`, `bazaar_sell_relist_minutes` and
/// `bazaar_tax_rate` (percent).
pub fn configure(buy_order_max_minutes: u64, sell_relist_minutes: u64, tax_rate_percent: f64) {
    BUY_ORDER_MAX_MINUTES.store(buy_order_max_minutes, Ordering::Relaxed);
    SELL_RELIST_MINUTES.store(sell_relist_minutes, Ordering::Relaxed);
    if tax_rate_percent.is_finite() && (0.0..100.0).contains(&tax_rate_percent) {
        TAX_RATE_BITS.store(tax_rate_percent.to_bits(), Ordering::Relaxed);
    }
}

/// `bazaar_sell_at_market_items` and `bazaar_never_sell_items` as item keys.
static AT_MARKET: Lazy<Mutex<Vec<String>>> = Lazy::new(|| Mutex::new(Vec::new()));
static NEVER_SELL: Lazy<Mutex<Vec<String>>> = Lazy::new(|| Mutex::new(Vec::new()));

/// Apply `bazaar_sell_at_market_items` and `bazaar_never_sell_items`.
pub fn configure_sell_lists(at_market: &[String], never_sell: &[String]) {
    *AT_MARKET.lock() = list_keys(at_market);
    *NEVER_SELL.lock() = list_keys(never_sell);
}

fn list_keys(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|i| crate::bazaar_ledger::item_key(i))
        .filter(|k| !k.is_empty())
        .collect()
}

/// Whether a list (see [`list_keys`]) names the item by name or product id.
fn listed(keys: &[String], name: &str, tag: Option<&str>) -> bool {
    !keys.is_empty()
        && [Some(name), tag]
            .into_iter()
            .flatten()
            .any(|n| keys.contains(&crate::bazaar_ledger::item_key(n)))
}

/// On `bazaar_never_sell_items`, kept for a craft or a set of books, or bought to
/// be sold later or to an NPC: no sell path may offer it.
pub fn never_sell(item_name: &str, item_tag: Option<&str>) -> bool {
    kept_for_others(item_name, item_tag) || crate::npc_sell::holds(item_name, item_tag)
}

/// The same without the goods that wait for the NPC (`npc_sell`).
pub(crate) fn kept_for_others(item_name: &str, item_tag: Option<&str>) -> bool {
    listed(&NEVER_SELL.lock(), item_name, item_tag)
        || crate::craft_engine::reserved(item_name, item_tag)
        || crate::book_combine::reserved(item_name, item_tag)
        || crate::bazaar_stock::for_later(item_name, item_tag)
}

/// Configured bazaar sell tax in percent (1.125 on this account).
pub fn tax_rate_percent() -> f64 {
    f64::from_bits(TAX_RATE_BITS.load(Ordering::Relaxed))
}

/// Unfilled buy orders are cancelled after this many seconds; 0 = never.
pub fn buy_order_max_secs() -> u64 {
    BUY_ORDER_MAX_MINUTES.load(Ordering::Relaxed) * 60
}

/// Sell offers may be relisted on a market move after this many seconds;
/// 0 = only the 2 h stale rule.
pub fn sell_relist_secs() -> u64 {
    SELL_RELIST_MINUTES.load(Ordering::Relaxed) * 60
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn round_tick(p: f64) -> f64 {
    (p * 10.0).round() / 10.0
}

/// Up to the next 0.1 step, so a floor is never undershot by rounding.
fn ceil_tick(p: f64) -> f64 {
    ((p * 10.0) - 1e-6).ceil() / 10.0
}

// ── Floor ───────────────────────────────────────────────────────────────────

/// Lowest price per unit for a sell offer on a lot that cost `avg_cost` per
/// unit and was bought `lot_age_secs` ago: break-even after tax
/// (`avg_cost / (1 − tax)`) for the first [`BREAK_EVEN_HOLD_SECS`], then up to
/// [`MAX_LOSS_AFTER_HOLD`] under cost. Rounded up to the 0.1 step.
pub fn floor_price(avg_cost: f64, lot_age_secs: u64, tax_rate_percent: f64) -> f64 {
    let keep = 1.0 - tax_rate_percent / 100.0;
    let cost = if lot_age_secs < BREAK_EVEN_HOLD_SECS {
        avg_cost
    } else {
        avg_cost * (1.0 - MAX_LOSS_AFTER_HOLD)
    };
    ceil_tick(cost / keep)
}

/// The user's crash rule (2026-12-21): "The 5% rule can be overridden when an
/// item lbin drops under 20% of buy price so an item that drops bc of an
/// update or similar stuff can still be sold". When the live best offer has
/// been under this share of what the bot paid for [`CRASH_LASTS`], no floor
/// applies.
pub const CRASH_ASK_RATIO: f64 = 0.80;

/// Whether the market crashed under the lot's cost: the best offer (a fresh
/// quote, see [`MAX_QUOTE_AGE`]) is more than 20% under `avg_cost`.
pub fn crashed_under_cost(avg_cost: f64, best_ask: Option<f64>) -> bool {
    avg_cost > 0.0 && best_ask.is_some_and(|a| a > 0.0 && a < avg_cost * CRASH_ASK_RATIO)
}

/// [`floor_price`], or None when the market crashed under the cost
/// ([`crashed_under_cost`]): the offer then goes at best ask − 0.1 like any
/// other instead of waiting above a market that is not coming back.
pub fn floor_with_market(
    avg_cost: f64,
    lot_age_secs: u64,
    tax_rate_percent: f64,
    best_ask: Option<f64>,
) -> Option<f64> {
    if crashed_under_cost(avg_cost, best_ask) {
        return None;
    }
    Some(floor_price(avg_cost, lot_age_secs, tax_rate_percent))
}

/// The best offer has to stay that low for this long before the floor goes: on
/// 2026-12-25 one small offer lifted it for a whole lot whose market was fine
/// ten minutes later.
const CRASH_LASTS: Duration = Duration::from_secs(15 * 60);
/// Two looks further apart than this don't make one crash.
const CRASH_LOOK_GAP: Duration = Duration::from_secs(10 * 60);

/// Items under the crash line: since when, and when that was last seen.
static CRASHED_SINCE: Lazy<Mutex<HashMap<String, (std::time::Instant, std::time::Instant)>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Whether an item now `under` the crash line has been there for
/// [`CRASH_LASTS`] without a break.
fn crash_lasts(
    seen: &mut HashMap<String, (std::time::Instant, std::time::Instant)>,
    key: &str,
    under: bool,
    now: std::time::Instant,
) -> bool {
    if !under {
        seen.remove(key);
        return false;
    }
    let (since, last) = seen.entry(key.to_string()).or_insert((now, now));
    if now.saturating_duration_since(*last) > CRASH_LOOK_GAP {
        *since = now;
    }
    *last = now;
    now.saturating_duration_since(*since) >= CRASH_LASTS
}

/// Items whose "crashed" line was logged, and when (one line per item per
/// 10 minutes: the floor is asked for on every order check).
static CRASH_LOGGED: Lazy<Mutex<HashMap<String, std::time::Instant>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// The sell floor for an item from the ledger's cost basis, or None when the
/// cost is unknown (then no floor applies, as before) or the market has been
/// more than 20% under the cost for [`CRASH_LASTS`]. The lot age is the
/// oldest held lot's; when the ledger knows the cost but not the time, the
/// lot counts as young (break-even floor).
///
/// For every sell path, the login cleanup's re-offers included: offer at
/// `price.max(floor)`, and don't cancel an offer to relist it when the new
/// price would not be lower than the current one after the floor.
///
/// Items on `bazaar_sell_at_market_items` have no floor. Goods collected for
/// later (`bazaar_stock`) skip the break-even hours: they are claimed bit by bit,
/// and every claim would start those hours anew while the price falls.
pub fn sell_floor(item_name: &str, tax_rate_percent: f64) -> Option<f64> {
    if listed(&AT_MARKET.lock(), item_name, None) {
        return None;
    }
    let cost = crate::bazaar_ledger::avg_cost(item_name)?;
    if !(cost.is_finite() && cost > 0.0) {
        return None;
    }
    let age = if crate::bazaar_stock::sells_now(item_name) {
        BREAK_EVEN_HOLD_SECS
    } else {
        crate::bazaar_ledger::oldest_lot_unix(item_name)
            .map(|t| now_secs().saturating_sub(t))
            .unwrap_or(0)
    };
    let ask = fresh_quote(item_name, None).map(|q| q.best_ask);
    let key = crate::bazaar_ledger::item_key(item_name);
    // Without a quote nothing is known: a crash under way stays under way.
    let (mut begins, mut lasts) = (false, false);
    if ask.is_some() {
        let under = crashed_under_cost(cost, ask);
        let mut seen = CRASHED_SINCE.lock();
        begins = under && !seen.contains_key(&key);
        lasts = crash_lasts(&mut seen, &key, under, std::time::Instant::now());
    }
    if begins {
        info!(
            "[BzPricing] {}: best offer {:.1} is more than 20% under the cost {:.1}, no floor if that lasts {} min",
            item_name,
            ask.unwrap_or(0.0),
            cost,
            CRASH_LASTS.as_secs() / 60
        );
    }
    let floor = floor_with_market(cost, age, tax_rate_percent, ask.filter(|_| lasts));
    if floor.is_none() {
        let mut logged = CRASH_LOGGED.lock();
        logged.retain(|_, t| t.elapsed() < Duration::from_secs(600));
        if !logged.contains_key(&key) {
            logged.insert(key, std::time::Instant::now());
            let ask = ask.unwrap_or(0.0);
            info!(
                "[BzPricing] {} crashed {:.0}% under cost — 5% loss limit lifted (best offer {:.1}, cost {:.1}): selling at the market",
                item_name.trim(),
                (1.0 - ask / cost) * 100.0,
                ask,
                cost
            );
        }
    }
    floor
}

/// [`sell_floor`] with the configured tax rate.
pub fn sell_floor_now(item_name: &str) -> Option<f64> {
    sell_floor(item_name, tax_rate_percent())
}

// ── Market ceiling ──────────────────────────────────────────────────────────

/// Market quote for an item if the market data is fresh (by tag when known).
pub fn fresh_quote(item_name: &str, item_tag: Option<&str>) -> Option<MarketQuote> {
    if crate::bazaar_market::age()? > MAX_QUOTE_AGE {
        return None;
    }
    item_tag
        .and_then(crate::bazaar_market::quote_by_tag)
        .or_else(|| crate::bazaar_market::quote_by_name(item_name))
}

/// Highest price a sell offer should have: one tick under the best offer, or
/// level with it when one tick under would reach the best buy order. None
/// when nobody sells (no reference).
pub fn market_ceiling(best_ask: f64, best_bid: f64) -> Option<f64> {
    if !(best_ask > 0.0) {
        return None;
    }
    let p = round_tick(best_ask - TICK);
    if best_bid > 0.0 && p <= best_bid + EPS {
        Some(best_ask)
    } else {
        Some(p)
    }
}

/// Price to put a new sell offer up at: the requested (Coflnet / cleanup)
/// price, lowered to the market ceiling when above it (stale-price offers
/// above the market never filled), then raised to the floor. The floor wins:
/// a young lot waits at break-even for the market to come back rather than
/// being sold at a loss (no instasell stop-loss anywhere).
pub fn placement_price(requested: f64, ceiling: Option<f64>, floor: Option<f64>) -> f64 {
    let mut p = requested;
    if let Some(c) = ceiling {
        if p > c + EPS {
            p = c;
        }
    }
    if let Some(f) = floor {
        if p < f - EPS {
            p = f;
        }
    }
    p
}

/// The price of a new sell offer, whether the goods are put up with "Create Sell
/// Offer" or their buy order is flipped (`bazaar_flip`). Without a `requested`
/// price it is the market's, and None when nobody sells.
pub fn new_offer_price(
    requested: Option<f64>,
    quote: Option<MarketQuote>,
    floor: Option<f64>,
) -> Option<f64> {
    let ceiling = quote.and_then(|q| market_ceiling(q.best_ask, q.best_bid));
    Some(placement_price(requested.or(ceiling)?, ceiling, floor))
}

/// The sell floor of a lot that is bought right now at `cost`, None for items
/// that are sold at the market. Not [`sell_floor`]: that one takes the average
/// of all lots, and moves the crash clock of the others.
pub fn new_lot_floor(item_name: &str, cost: f64) -> Option<f64> {
    (!listed(&AT_MARKET.lock(), item_name, None)).then(|| floor_price(cost, 0, tax_rate_percent()))
}

// ── Age-cancel decisions ────────────────────────────────────────────────────

/// Whether an open buy order is old enough to cancel. Being outbid alone is
/// no reason (relisting a buy only raises our price); a partly filled order
/// is collected and the rest stays open until this age.
pub fn buy_order_cancel_due(age_secs: u64, max_secs: u64) -> bool {
    max_secs > 0 && age_secs >= max_secs.max(MIN_CANCEL_AGE_SECS)
}

/// What is known about one live sell offer when deciding to relist it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SellRelistInput {
    pub age_secs: u64,
    /// Our price per unit.
    pub listed: f64,
    /// Relists of this lot so far.
    pub relists: u32,
    /// Fresh market book, None when unknown.
    pub best_ask: Option<f64>,
    pub best_bid: Option<f64>,
    /// Lowest Coflnet sell recommendation since the offer went up.
    pub lowest_recommendation: Option<f64>,
    /// [`sell_floor`], None when the cost is unknown.
    pub floor: Option<f64>,
    /// [`sell_relist_secs`].
    pub relist_after_secs: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelistReason {
    /// The market book shows a lower offer than ours.
    Undercut,
    /// No fresh book; Coflnet recommended ≥ 0.5% under our price.
    LowerRecommendation,
    /// 2 h old with no fresh book: a lower price may have been missed.
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relist {
    /// Price the offer should come back at (after the floor), None when only
    /// "lower than now, not under the floor" is known (stale, no book).
    pub target: Option<f64>,
    pub reason: RelistReason,
}

/// Whether a live sell offer should be cancelled so it can be put back lower.
///
/// - Nothing before [`SELL_STALE_SECS`] unless the offer is at least
///   `relist_after_secs` old (and that is not 0) and has had fewer than
///   [`MAX_MARKET_RELISTS`] relists.
/// - With a fresh book: only when someone offers lower than us; the new price
///   is best ask − 0.1. Holding the best offer is never a reason to relist,
///   however old (cancelling only loses the place in the queue).
/// - Without one: a Coflnet recommendation ≥ 0.5% under our price, or at
///   [`SELL_STALE_SECS`] the old "lower price may have been missed" cancel.
/// - Never when the floor leaves no room under the current price.
pub fn sell_relist(i: &SellRelistInput) -> Option<Relist> {
    if i.age_secs < MIN_CANCEL_AGE_SECS || !(i.listed > 0.0) {
        return None;
    }
    let stale = i.age_secs >= SELL_STALE_SECS;
    let market_due = i.relist_after_secs > 0
        && i.age_secs >= i.relist_after_secs
        && i.relists < MAX_MARKET_RELISTS;
    if !stale && !market_due {
        return None;
    }
    let (target, reason) = match i.best_ask.filter(|a| *a > 0.0) {
        Some(ask) => {
            if ask >= i.listed - EPS {
                return None; // we hold (or share) the best offer
            }
            let ceiling = market_ceiling(ask, i.best_bid.unwrap_or(0.0))?;
            (Some(ceiling), RelistReason::Undercut)
        }
        None => match i.lowest_recommendation {
            Some(rec) if rec > 0.0 && rec <= i.listed * (1.0 - MIN_RECOMMENDATION_DROP) => {
                (Some(rec), RelistReason::LowerRecommendation)
            }
            _ if stale => (None, RelistReason::Stale),
            _ => return None,
        },
    };
    // The lowest price the relist could have: the target raised to the floor
    // (stale without a book: just the floor). Nothing lower → keep the offer.
    let lowest = match (target, i.floor) {
        (Some(t), Some(f)) => Some(t.max(f)),
        (t, f) => t.or(f),
    };
    if lowest.is_some_and(|p| p >= i.listed - EPS) {
        return None;
    }
    Some(Relist {
        target: target.and(lowest),
        reason,
    })
}

/// The best sell offer as `this` offer should see it: when that is another live
/// offer of ours, nobody undercut us. Our own cheaper part just sells first;
/// without this, two parts of one lot kept stepping under each other.
pub fn best_ask_for(offers: &[SellOffer], this: &SellOffer, best_ask: f64) -> f64 {
    let ours = offers
        .iter()
        .any(|o| o != this && o.cancelled_unix.is_none() && (o.listed - best_ask).abs() <= EPS);
    if ours {
        best_ask.max(this.listed)
    } else {
        best_ask
    }
}

// ── Live sell offers (persisted) ────────────────────────────────────────────

/// One of our sell offers: what it was listed at and how often this lot has
/// been relisted. Kept next to the executable so a rest-break restart (every
/// break restarts the process) does not forget it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SellOffer {
    /// Price per unit.
    pub listed: f64,
    /// Lowest Coflnet sell recommendation since the offer went up.
    #[serde(default)]
    pub recommended: Option<f64>,
    pub placed_unix: u64,
    /// Relists of this lot so far (cancel followed by a new offer).
    #[serde(default)]
    pub relists: u32,
    /// Set when the offer was cancelled and its items refunded; the next
    /// offer for the item within [`RELIST_LINK_SECS`] is a relist.
    #[serde(default)]
    pub cancelled_unix: Option<u64>,
}

/// Our sell offers per normalised item name (the caller's key), oldest first.
/// One item can have several: every part of a buy order that fills separately
/// may go up on its own. (One record per item until 2026-12-25: each new offer
/// restarted the relist clock of the older ones.)
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SellBook {
    #[serde(deserialize_with = "one_or_many")]
    pub offers: HashMap<String, Vec<SellOffer>>,
}

/// Files written before 2026-12-26 hold a single offer per item.
fn one_or_many<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<HashMap<String, Vec<SellOffer>>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Entry {
        One(SellOffer),
        Many(Vec<SellOffer>),
    }
    let raw: HashMap<String, Entry> = serde::Deserialize::deserialize(d)?;
    Ok(raw
        .into_iter()
        .map(|(key, entry)| match entry {
            Entry::One(offer) => (key, vec![offer]),
            Entry::Many(offers) => (key, offers),
        })
        .collect())
}

/// The live offer listed closest to `unit_price`; with an unknown price
/// (0 or less) the oldest one.
fn live_position(offers: &[SellOffer], unit_price: f64) -> Option<usize> {
    let live = offers.iter().enumerate().filter(|(_, o)| o.cancelled_unix.is_none());
    if unit_price > 0.0 {
        live.min_by(|(_, a), (_, b)| {
            (a.listed - unit_price).abs().total_cmp(&(b.listed - unit_price).abs())
        })
        .map(|(i, _)| i)
    } else {
        live.map(|(i, _)| i).next()
    }
}

impl SellBook {
    /// The live offer of an item closest to `unit_price`.
    pub fn live_offer(&self, key: &str, unit_price: f64) -> Option<SellOffer> {
        let offers = self.offers.get(key)?;
        live_position(offers, unit_price).map(|i| offers[i])
    }

    /// A sell offer went up. Returns its relist count: one more than the
    /// cancelled offers it replaces (a sell offer takes every unit in the
    /// inventory, so all of them come back as this one), 0 for a new lot.
    pub fn placed(&mut self, key: &str, price_per_unit: f64, now: u64) -> u32 {
        let offers = self.offers.entry(key.to_string()).or_default();
        let relists = offers
            .iter()
            .filter(|o| {
                o.cancelled_unix
                    .is_some_and(|c| now.saturating_sub(c) < RELIST_LINK_SECS)
            })
            .map(|o| o.relists + 1)
            .max()
            .unwrap_or(0);
        offers.retain(|o| o.cancelled_unix.is_none());
        offers.push(SellOffer {
            listed: price_per_unit,
            recommended: None,
            placed_unix: now,
            relists,
            cancelled_unix: None,
        });
        relists
    }

    /// Lowest recommendation so far, for every live offer of the item; true
    /// when it changed.
    pub fn recommended(&mut self, key: &str, price_per_unit: f64) -> bool {
        let mut changed = false;
        for o in self.offers.get_mut(key).into_iter().flatten() {
            if o.cancelled_unix.is_none() {
                let new = o.recommended.map_or(price_per_unit, |p| p.min(price_per_unit));
                changed |= o.recommended != Some(new);
                o.recommended = Some(new);
            }
        }
        changed
    }

    /// The offer listed at about `unit_price` was cancelled (items refunded).
    /// True when it changed.
    pub fn cancelled(&mut self, key: &str, unit_price: f64, now: u64) -> bool {
        let Some(offers) = self.offers.get_mut(key) else { return false };
        let Some(i) = live_position(offers, unit_price) else { return false };
        offers[i].cancelled_unix = Some(now);
        true
    }

    /// The refund chat names the item, not the price: it counts only when a
    /// single offer can be meant and its cancel was not noted already.
    pub fn refunded(&mut self, key: &str, now: u64) -> bool {
        let offers = self.offers.get(key).map_or(&[][..], |o| o);
        let noted = offers.iter().any(|o| {
            o.cancelled_unix
                .is_some_and(|c| now.saturating_sub(c) <= CANCEL_ECHO_SECS)
        });
        let live = offers.iter().filter(|o| o.cancelled_unix.is_none()).count();
        live == 1 && !noted && self.cancelled(key, 0.0, now)
    }

    /// The offer listed at about `unit_price` is gone for good (filled and
    /// claimed).
    pub fn forget(&mut self, key: &str, unit_price: f64) -> bool {
        let Some(offers) = self.offers.get_mut(key) else { return false };
        let Some(i) = live_position(offers, unit_price) else { return false };
        offers.remove(i);
        if offers.is_empty() {
            self.offers.remove(key);
        }
        true
    }

    /// Bring the book in line with the orders window: offers it no longer
    /// shows are dropped (filled and claimed elsewhere), offers it shows that
    /// we have no record of are added at the window's unit price with 0
    /// relists, but only when `placed_hint(key)` knows when we placed one
    /// (bazaar_orders.log; a co-op member's offer has no entry and is left
    /// alone, as before). Offers are matched by price first, the closest pairs
    /// before the others; what is left over on both sides is paired up, oldest
    /// first, and takes the window's price. Cancelled records wait for their
    /// relist until [`RELIST_LINK_SECS`]. True when anything changed.
    pub fn sync_with_window(
        &mut self,
        live: &[(String, f64)],
        now: u64,
        placed_hint: impl Fn(&str) -> Option<u64>,
    ) -> bool {
        let before = self.offers.clone();
        let mut shown: HashMap<&str, Vec<f64>> = HashMap::new();
        for (key, unit_price) in live {
            shown.entry(key).or_default().push(*unit_price);
        }
        for (key, offers) in self.offers.iter_mut() {
            let mut none = Vec::new();
            let prices = shown.get_mut(key.as_str()).unwrap_or(&mut none);
            let live: Vec<usize> = (0..offers.len())
                .filter(|i| offers[*i].cancelled_unix.is_none())
                .collect();
            // Two offers of ours are often only 0.1 apart: closest pairs first.
            let mut pairs: Vec<(f64, usize, usize)> = live
                .iter()
                .flat_map(|i| {
                    let listed = offers[*i].listed;
                    prices.iter().enumerate().map(move |(at, p)| ((p - listed).abs(), *i, at))
                })
                .filter(|(apart, _, _)| *apart <= SAME_PRICE)
                .collect();
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut matched, mut taken) = (Vec::new(), Vec::new());
            for (_, i, at) in pairs {
                if !matched.contains(&i) && !taken.contains(&at) {
                    matched.push(i);
                    taken.push(at);
                }
            }
            let mut at = 0;
            prices.retain(|_| {
                at += 1;
                !taken.contains(&(at - 1))
            });
            let mut gone = Vec::new();
            for i in live.into_iter().filter(|i| !matched.contains(i)) {
                if prices.is_empty() {
                    gone.push(i);
                } else {
                    let price = prices.remove(0);
                    if price > 0.0 {
                        offers[i].listed = price;
                    }
                }
            }
            let mut i = 0;
            offers.retain(|o| {
                i += 1;
                !gone.contains(&(i - 1))
                    && o.cancelled_unix
                        .is_none_or(|c| now.saturating_sub(c) < RELIST_LINK_SECS)
            });
        }
        for (key, prices) in shown {
            for unit_price in prices.into_iter().filter(|p| *p > 0.0) {
                let Some(placed) = placed_hint(key) else { continue };
                self.offers.entry(key.to_string()).or_default().push(SellOffer {
                    listed: unit_price,
                    recommended: None,
                    placed_unix: placed.min(now),
                    relists: 0,
                    cancelled_unix: None,
                });
            }
        }
        self.offers.retain(|_, offers| !offers.is_empty());
        self.offers != before
    }
}

/// Whether a sell offer that is not due itself should come down to go back up
/// with the rest of its item as one lot: another offer of the item is due
/// (`due`), or was cancelled just now and is not back yet. That frees an order
/// slot, so it is done only while slots are short (the ones the item's own
/// offers just freed don't count as spare), and not past
/// [`MAX_MARKET_RELISTS`]: the due one may be stuck, e.g. because its goods
/// don't fit into the inventory.
pub fn joins_relist(
    offers: &[SellOffer],
    this: &SellOffer,
    now: u64,
    free_slots: Option<usize>,
    due: impl Fn(&SellOffer) -> bool,
) -> bool {
    let just_down = |o: &SellOffer| {
        o.cancelled_unix
            .is_some_and(|c| now.saturating_sub(c) < MERGE_WINDOW_SECS)
    };
    let freed = offers.iter().filter(|o| just_down(o)).count();
    free_slots.is_some_and(|free| free <= SLOTS_SHORT + freed)
        && this.relists < MAX_MARKET_RELISTS
        && now.saturating_sub(this.placed_unix) >= MIN_CANCEL_AGE_SECS
        && offers
            .iter()
            .filter(|o| *o != this)
            .any(|o| just_down(o) || (o.cancelled_unix.is_none() && due(o)))
}

fn sell_book_path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("bazaar_sell_offers.json")))
        .unwrap_or_else(|| std::path::PathBuf::from("bazaar_sell_offers.json"))
}

/// Read a saved book; missing or unreadable files give an empty one.
pub fn load_sell_book(path: &std::path::Path) -> SellBook {
    match std::fs::read_to_string(path) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            warn!(
                "[BazaarPricing] Ignoring unreadable {}: {}",
                path.display(),
                e
            );
            SellBook::default()
        }),
        Err(_) => SellBook::default(),
    }
}

/// Write the book atomically (temp file + rename).
pub fn save_sell_book(path: &std::path::Path, book: &SellBook) -> std::io::Result<()> {
    crate::utils::write_atomic(path, &serde_json::to_vec(book)?, false)
}

static SELL_BOOK: Lazy<Mutex<SellBook>> = Lazy::new(|| {
    if cfg!(test) {
        Mutex::new(SellBook::default())
    } else {
        Mutex::new(load_sell_book(&sell_book_path()))
    }
});

/// Run `f` on the live sell book; saves it when `f` returns true. Tests never
/// touch the file.
pub fn with_sell_book<R>(f: impl FnOnce(&mut SellBook) -> (R, bool)) -> R {
    let mut book = SELL_BOOK.lock();
    let (r, changed) = f(&mut book);
    if changed && !cfg!(test) {
        if let Err(e) = save_sell_book(&sell_book_path(), &book) {
            warn!("[BazaarPricing] Could not save sell offers: {}", e);
        }
    }
    r
}

/// Our live sell offer for a key listed closest to `unit_price`, if any (not
/// cancelled ones).
pub fn sell_offer(key: &str, unit_price: f64) -> Option<SellOffer> {
    SELL_BOOK.lock().live_offer(key, unit_price)
}

/// Whether an item (its key passes `is_item`) has a cancelled sell offer that
/// is not back up yet.
pub fn awaits_relist(is_item: impl Fn(&str) -> bool) -> bool {
    SELL_BOOK
        .lock()
        .offers
        .iter()
        .any(|(key, offers)| is_item(key) && offers.iter().any(|o| o.cancelled_unix.is_some()))
}

/// All records of an item: live offers and cancelled ones not back yet.
pub fn sell_offers(key: &str) -> Vec<SellOffer> {
    SELL_BOOK.lock().offers.get(key).cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAX: f64 = 1.125;

    fn input() -> SellRelistInput {
        SellRelistInput {
            age_secs: 1800,
            listed: 100.0,
            relists: 0,
            best_ask: None,
            best_bid: None,
            lowest_recommendation: None,
            floor: None,
            relist_after_secs: 1800,
        }
    }

    #[test]
    fn sell_lists_match_by_name_or_product_id() {
        let keys = list_keys(&["First Master Star".into(), "RECOMBOBULATOR_3000".into(), " ".into()]);
        assert_eq!(keys.len(), 2, "blank entries are dropped");
        assert!(listed(&keys, "§5First Master Star", None));
        assert!(listed(&keys, "Recombobulator 3000", None));
        assert!(listed(&keys, "Enchanted Book", Some("RECOMBOBULATOR_3000")));
        assert!(!listed(&keys, "Second Master Star", Some("SECOND_MASTER_STAR")));
        assert!(!listed(&[], "", None), "an empty list matches nothing");
    }

    #[test]
    fn floor_is_break_even_then_five_percent_under_cost() {
        // 3,001,328.4 cost (Refined Tungsten): break-even after 1.125% tax.
        let f = floor_price(3_001_328.4, 0, TAX);
        assert!(
            f * (1.0 - TAX / 100.0) >= 3_001_328.4,
            "covers the cost: {f}"
        );
        assert!(f - 3_001_328.4 / (1.0 - TAX / 100.0) < 0.1 + 1e-6, "{f}");
        assert_eq!(f, 3_035_477.6);
        assert_eq!(floor_price(100.0, BREAK_EVEN_HOLD_SECS - 1, TAX), 101.2);
        // After 2 h: up to 5% loss.
        assert_eq!(floor_price(100.0, BREAK_EVEN_HOLD_SECS, TAX), 96.1);
        // Already on the 0.1 grid stays.
        assert_eq!(floor_price(98.875, 0, TAX), 100.0);
    }

    #[test]
    fn a_flip_and_a_new_offer_get_the_same_price() {
        // Glistening Scale, paid 35,926.9.
        let floor = Some(floor_price(35_926.9, 0, TAX));
        let quote = |best_ask: f64| {
            Some(MarketQuote {
                best_bid: 33_000.0,
                best_ask,
                ..Default::default()
            })
        };
        for (ask, price) in [(36_900.0, 36_899.9), (36_000.0, 36_335.7)] {
            assert_eq!(
                new_offer_price(None, quote(ask), floor),
                Some(price),
                "{ask}"
            );
            // Put up at the market's price, or at one that is too high.
            for requested in [ask - TICK, ask * 1.1] {
                let offer = new_offer_price(Some(requested), quote(ask), floor);
                assert_eq!(offer, Some(price), "{requested}");
            }
        }
        // Nobody sells, or nothing is known: only a requested price remains.
        for quote in [quote(0.0), None] {
            assert_eq!(new_offer_price(None, quote, floor), None);
            assert_eq!(
                new_offer_price(Some(40_000.0), quote, floor),
                Some(40_000.0)
            );
        }
    }

    #[test]
    fn a_new_lots_floor_leaves_the_crash_clock_alone() {
        // Other lots of the item are under the crash line.
        let since = std::time::Instant::now();
        CRASHED_SINCE
            .lock()
            .insert("new lot test".into(), (since, since));
        assert_eq!(new_lot_floor("New Lot Test", 35_926.9), Some(36_335.7));
        assert_eq!(
            CRASHED_SINCE.lock().remove("new lot test"),
            Some((since, since))
        );
        AT_MARKET.lock().push("new lot at market test".into());
        assert_eq!(new_lot_floor("New Lot At Market Test", 35_926.9), None);
    }

    #[test]
    fn a_crash_counts_only_when_it_lasts() {
        let t0 = std::time::Instant::now();
        let at = |min: u64| t0 + Duration::from_secs(min * 60);
        let mut seen = HashMap::new();
        assert!(!crash_lasts(&mut seen, "a", true, at(0)));
        assert!(!crash_lasts(&mut seen, "a", true, at(9)));
        assert!(crash_lasts(&mut seen, "a", true, at(15)));
        assert!(!crash_lasts(&mut seen, "b", true, at(15)), "each item on its own");
        // Back over the line for one look: it starts anew.
        assert!(!crash_lasts(&mut seen, "a", false, at(16)));
        assert!(!crash_lasts(&mut seen, "a", true, at(17)));
        assert!(!crash_lasts(&mut seen, "a", true, at(26)));
        assert!(crash_lasts(&mut seen, "a", true, at(32)));
        // Nobody looked over the night: that isn't one long crash.
        assert!(!crash_lasts(&mut seen, "a", true, at(600)));
    }

    #[test]
    fn crash_over_20_percent_under_cost_lifts_the_floor() {
        // Bought at 100: best offer 79.9 is more than 20% under, 80 is not.
        assert!(crashed_under_cost(100.0, Some(79.9)));
        assert!(!crashed_under_cost(100.0, Some(80.0)));
        assert!(!crashed_under_cost(100.0, Some(95.0)));
        // No fresh book (or nobody selling): the floor stays.
        assert!(!crashed_under_cost(100.0, None));
        assert!(!crashed_under_cost(100.0, Some(0.0)));
        assert!(!crashed_under_cost(0.0, Some(10.0)));
        // Young lot: break-even normally, nothing after a crash.
        assert_eq!(floor_with_market(100.0, 0, TAX, Some(95.0)), Some(101.2));
        assert_eq!(floor_with_market(100.0, 0, TAX, None), Some(101.2));
        assert_eq!(floor_with_market(100.0, 0, TAX, Some(70.0)), None);
        // Old lot: at most 5% under cost normally, nothing after a crash.
        assert_eq!(floor_with_market(100.0, BREAK_EVEN_HOLD_SECS, TAX, Some(90.0)), Some(96.1));
        assert_eq!(floor_with_market(100.0, BREAK_EVEN_HOLD_SECS, TAX, Some(60.0)), None);
        // The offer then goes at best ask − 0.1 like any other.
        let ceiling = market_ceiling(70.0, 60.0);
        let floor = floor_with_market(100.0, 0, TAX, Some(70.0));
        assert_eq!(placement_price(101.2, ceiling, floor), 69.9);
        // ...and a listed offer is relisted down to it.
        let r = sell_relist(&SellRelistInput {
            listed: 101.2,
            best_ask: Some(70.0),
            best_bid: Some(60.0),
            floor,
            ..input()
        });
        assert_eq!(r, Some(Relist { target: Some(69.9), reason: RelistReason::Undercut }));
        // Without the crash the floor keeps it where it is.
        let r = sell_relist(&SellRelistInput {
            listed: 101.2,
            best_ask: Some(90.0),
            best_bid: Some(85.0),
            floor: floor_with_market(100.0, 0, TAX, Some(90.0)),
            ..input()
        });
        assert_eq!(r, None);
    }

    #[test]
    fn unknown_cost_has_no_floor() {
        // The ledger is a stub (None) until its implementation lands.
        assert_eq!(sell_floor("Test Pricing Unknown Item", TAX), None);
    }

    #[test]
    fn ceiling_is_one_tick_under_the_best_offer() {
        assert_eq!(market_ceiling(120.0, 100.0), Some(119.9));
        assert_eq!(
            market_ceiling(100.1, 100.0),
            Some(100.1),
            "no gap: join the ask"
        );
        assert_eq!(market_ceiling(0.0, 100.0), None);
        assert_eq!(market_ceiling(50.0, 0.0), Some(49.9));
    }

    #[test]
    fn placement_never_above_the_ask_and_never_under_the_floor() {
        // Stale Coflnet price above the market: capped.
        assert_eq!(placement_price(24_718.0, Some(18_724.6), None), 18_724.6);
        // Under the ask: kept as is.
        assert_eq!(placement_price(100.0, Some(119.9), None), 100.0);
        // Floor raises it; the floor wins over the ceiling.
        assert_eq!(
            placement_price(2_726_208.3, Some(2_705_557.0), Some(3_035_476.2)),
            3_035_476.2
        );
        assert_eq!(placement_price(100.0, None, Some(90.0)), 100.0);
        // Nothing known: unchanged.
        assert_eq!(placement_price(123.4, None, None), 123.4);
    }

    #[test]
    fn buy_orders_wait_for_the_max_age() {
        assert!(!buy_order_cancel_due(299, 1800));
        assert!(!buy_order_cancel_due(1799, 1800));
        assert!(buy_order_cancel_due(1800, 1800));
        // Never under 5 min, and 0 disables.
        assert!(!buy_order_cancel_due(299, 60));
        assert!(buy_order_cancel_due(300, 60));
        assert!(!buy_order_cancel_due(100_000, 0));
    }

    #[test]
    fn young_offers_are_never_relisted() {
        let i = SellRelistInput {
            age_secs: 1799,
            best_ask: Some(90.0),
            lowest_recommendation: Some(80.0),
            ..input()
        };
        assert_eq!(sell_relist(&i), None);
        // relist minutes 0: only the stale rule.
        let i = SellRelistInput {
            age_secs: 7199,
            relist_after_secs: 0,
            best_ask: Some(90.0),
            ..input()
        };
        assert_eq!(sell_relist(&i), None);
    }

    #[test]
    fn undercut_relists_one_tick_under_the_new_best_offer() {
        let i = SellRelistInput {
            best_ask: Some(95.0),
            best_bid: Some(90.0),
            ..input()
        };
        assert_eq!(
            sell_relist(&i),
            Some(Relist {
                target: Some(94.9),
                reason: RelistReason::Undercut
            })
        );
        // Penny undercut after 30 min still counts (we are not first).
        let i = SellRelistInput {
            best_ask: Some(99.9),
            ..input()
        };
        assert_eq!(sell_relist(&i).unwrap().target, Some(99.8));
    }

    #[test]
    fn holding_the_best_offer_is_never_a_reason_to_relist() {
        for age in [1800, 7200, 100_000] {
            let i = SellRelistInput {
                age_secs: age,
                best_ask: Some(100.0),
                best_bid: Some(90.0),
                lowest_recommendation: Some(50.0),
                ..input()
            };
            assert_eq!(sell_relist(&i), None, "age {age}");
        }
    }

    #[test]
    fn without_a_book_only_a_real_lower_recommendation_counts() {
        // 0.1% lower: a penny undercut, ignored.
        let i = SellRelistInput {
            lowest_recommendation: Some(99.9),
            ..input()
        };
        assert_eq!(sell_relist(&i), None);
        // 0.5% lower: relist at the recommendation.
        let i = SellRelistInput {
            lowest_recommendation: Some(99.5),
            ..input()
        };
        assert_eq!(
            sell_relist(&i),
            Some(Relist {
                target: Some(99.5),
                reason: RelistReason::LowerRecommendation
            })
        );
        // No information at all: wait for the stale age.
        assert_eq!(sell_relist(&input()), None);
        let i = SellRelistInput {
            age_secs: SELL_STALE_SECS,
            ..input()
        };
        assert_eq!(
            sell_relist(&i),
            Some(Relist {
                target: None,
                reason: RelistReason::Stale
            })
        );
    }

    #[test]
    fn floor_blocks_relists_that_cannot_go_lower() {
        // Market fell under break-even: hold instead of chasing.
        let i = SellRelistInput {
            listed: 101.2,
            best_ask: Some(95.0),
            floor: Some(101.2),
            ..input()
        };
        assert_eq!(sell_relist(&i), None);
        // Some room: relist at the floor, not under it.
        let i = SellRelistInput {
            listed: 105.0,
            best_ask: Some(95.0),
            floor: Some(101.2),
            ..input()
        };
        assert_eq!(sell_relist(&i).unwrap().target, Some(101.2));
        // Stale with no book: only if the floor leaves room.
        let i = SellRelistInput {
            age_secs: SELL_STALE_SECS,
            listed: 101.2,
            floor: Some(101.2),
            ..input()
        };
        assert_eq!(sell_relist(&i), None);
        let i = SellRelistInput {
            age_secs: SELL_STALE_SECS,
            listed: 110.0,
            floor: Some(101.2),
            ..input()
        };
        assert_eq!(sell_relist(&i).unwrap().reason, RelistReason::Stale);
    }

    #[test]
    fn with_its_relists_used_up_only_the_stale_rule_applies() {
        let i = SellRelistInput {
            relists: MAX_MARKET_RELISTS,
            best_ask: Some(95.0),
            ..input()
        };
        assert_eq!(sell_relist(&i), None);
        let i = SellRelistInput {
            age_secs: SELL_STALE_SECS,
            ..i
        };
        assert_eq!(sell_relist(&i).unwrap().target, Some(94.9));
        // At stale the floor still applies.
        let i = SellRelistInput {
            floor: Some(98.0),
            ..i
        };
        assert_eq!(sell_relist(&i).unwrap().target, Some(98.0));
    }

    #[test]
    fn relists_are_counted_per_lot() {
        let mut b = SellBook::default();
        assert_eq!(b.placed("fish", 100.0, 1_000), 0);
        assert!(b.recommended("fish", 99.0));
        assert!(!b.recommended("fish", 99.5), "higher rec keeps the minimum");
        assert_eq!(b.live_offer("fish", 100.0).unwrap().recommended, Some(99.0));
        // Cancel + new offer = relist.
        assert!(b.cancelled("fish", 100.0, 2_000));
        assert!(!b.cancelled("fish", 100.0, 2_001), "already cancelled");
        assert!(!b.recommended("fish", 1.0), "cancelled offers take no recs");
        assert_eq!(b.placed("fish", 98.0, 2_100), 1);
        assert_eq!(b.live_offer("fish", 98.0).unwrap().recommended, None);
        b.cancelled("fish", 98.0, 3_000);
        assert_eq!(b.placed("fish", 97.0, 3_100), 2);
        // Cancelled long ago: a new lot.
        b.cancelled("fish", 97.0, 4_000);
        assert_eq!(b.placed("fish", 97.0, 4_000 + RELIST_LINK_SECS), 0);
        // Sold out and claimed: a new lot too.
        assert!(b.forget("fish", 97.0));
        assert!(!b.offers.contains_key("fish"));
        assert_eq!(b.placed("fish", 97.0, 20_000), 0);
    }

    #[test]
    fn a_second_offer_of_an_item_leaves_the_clock_of_the_first_alone() {
        let mut b = SellBook::default();
        b.placed("jewel", 90_000.0, 1_000);
        b.placed("jewel", 89_617.4, 2_500);
        assert_eq!(b.live_offer("jewel", 90_000.0).unwrap().placed_unix, 1_000);
        assert_eq!(b.live_offer("jewel", 89_617.4).unwrap().placed_unix, 2_500);
        assert_eq!(b.live_offer("jewel", 0.0).unwrap().placed_unix, 1_000, "no price: the oldest");
        // The refund chat names no price: with two offers it decides nothing.
        assert!(!b.refunded("jewel", 3_000));
        assert!(b.cancelled("jewel", 89_617.4, 3_000));
        assert!(!b.refunded("jewel", 3_005), "the same cancel, heard twice");
        assert!(b.live_offer("jewel", 0.0).is_some());
        assert!(b.refunded("jewel", 3_020), "a later refund can only be the other one");
        // Both go back up as one lot.
        assert_eq!(b.placed("jewel", 89_000.0, 3_060), 1);
        assert_eq!(b.offers["jewel"].len(), 1);
    }

    #[test]
    fn offers_of_one_item_go_back_up_together_while_slots_are_short() {
        let offer = |listed, placed_unix| SellOffer {
            listed,
            recommended: None,
            placed_unix,
            relists: 0,
            cancelled_unix: None,
        };
        let now = 10_000;
        let (old, new) = (offer(100.0, now - 2_000), offer(99.0, now - 400));
        let due = |o: &SellOffer| o.listed == 100.0;
        assert!(joins_relist(&[old, new], &new, now, Some(4), due));
        assert!(!joins_relist(&[old, new], &new, now, Some(5), due), "slots to spare");
        assert!(!joins_relist(&[old, new], &new, now, None, due), "slots unknown");
        assert!(!joins_relist(&[old, new], &new, now, Some(4), |_| false), "nothing is due");
        assert!(!joins_relist(&[new], &new, now, Some(4), |_| true), "itself doesn't count");
        let fresh = offer(99.0, now - 200);
        assert!(!joins_relist(&[old, fresh], &fresh, now, Some(4), due), "too young");
        // The due one may never come down: this lot doesn't follow it forever.
        let often = SellOffer { relists: MAX_MARKET_RELISTS, ..new };
        assert!(!joins_relist(&[old, often], &often, now, Some(4), due), "relisted often enough");
        // The due one is down already and not back yet. The slot it freed is
        // the one it goes back up in.
        let down = SellOffer { cancelled_unix: Some(now - 20), ..old };
        assert!(joins_relist(&[down, new], &new, now, Some(5), |_| false));
        assert!(!joins_relist(&[down, new], &new, now, Some(6), |_| false));
        let long_down = SellOffer { cancelled_unix: Some(now - 600), ..old };
        assert!(!joins_relist(&[long_down, new], &new, now, Some(4), |_| false));
    }

    #[test]
    fn our_own_cheaper_offer_is_no_undercut() {
        let offer = |listed| SellOffer {
            listed,
            recommended: None,
            placed_unix: 1_000,
            relists: 0,
            cancelled_unix: None,
        };
        // Swarm I, 2026-12-24: two parts 0.2 apart, nobody else lower.
        let (first, second) = (offer(763_419.0), offer(763_418.8));
        let both = [first, second];
        let relist = |this: &SellOffer, ask: f64| {
            sell_relist(&SellRelistInput {
                listed: this.listed,
                best_ask: Some(best_ask_for(&both, this, ask)),
                ..input()
            })
        };
        assert_eq!(relist(&first, 763_418.8), None);
        assert_eq!(relist(&second, 763_418.8), None, "holds the best offer");
        // Somebody else is lower than both.
        assert!(relist(&first, 763_000.0).is_some());
        assert!(relist(&second, 763_000.0).is_some());
        // Our other part came down: the price in the book is somebody else's.
        let gone = SellOffer { cancelled_unix: Some(2_000), ..second };
        assert_eq!(best_ask_for(&[first, gone], &first, 763_418.8), 763_418.8);
    }

    #[test]
    fn window_sync_drops_gone_offers_and_adopts_unknown_ones() {
        let mut b = SellBook::default();
        b.placed("gone", 10.0, 100);
        b.placed("kept", 20.0, 100);
        b.placed("refunded", 30.0, 100);
        b.cancelled("refunded", 30.0, 500);
        let live = vec![
            ("kept".to_string(), 20.0),
            ("adopted".to_string(), 40.0),
            ("co-op".to_string(), 50.0),
            ("no price".to_string(), 0.0),
        ];
        let hint = |k: &str| (k == "adopted" || k == "no price").then_some(900);
        assert!(b.sync_with_window(&live, 1_000, hint));
        assert!(!b.offers.contains_key("gone"));
        assert_eq!(b.offers["kept"][0].placed_unix, 100);
        assert!(b.offers.contains_key("refunded"), "waits for its relist");
        assert_eq!(b.offers["adopted"][0].listed, 40.0);
        assert_eq!(b.offers["adopted"][0].placed_unix, 900);
        assert!(!b.offers.contains_key("co-op"), "never placed by us");
        assert!(!b.offers.contains_key("no price"));
        assert!(!b.sync_with_window(&live, 1_001, hint), "no change");
        // The refunded record expires if nothing was put back.
        b.sync_with_window(&live, 500 + RELIST_LINK_SECS, |_| None);
        assert!(!b.offers.contains_key("refunded"));
    }

    #[test]
    fn window_sync_tells_offers_of_one_item_apart() {
        let mut b = SellBook::default();
        b.placed("jewel", 90_000.0, 100);
        b.placed("jewel", 89_617.4, 200);
        b.placed("jewel", 88_000.0, 300);
        let window = |prices: &[f64]| -> Vec<(String, f64)> {
            prices.iter().map(|p| ("jewel".to_string(), *p)).collect()
        };
        // Any order; the middle one sold out.
        b.sync_with_window(&window(&[88_000.0, 90_000.0]), 1_000, |_| None);
        let placed: Vec<u64> = b.offers["jewel"].iter().map(|o| o.placed_unix).collect();
        assert_eq!(placed, [100, 300]);
        // A price that matches no record: the one left over is meant.
        assert!(b.sync_with_window(&window(&[88_000.0, 90_500.0]), 1_001, |_| None));
        assert_eq!(b.live_offer("jewel", 90_500.0).unwrap().placed_unix, 100);
        assert_eq!(b.offers["jewel"].len(), 2);
        // An unreadable price keeps the record as it is.
        assert!(!b.sync_with_window(&window(&[88_000.0, 0.0]), 1_002, |_| None));
        // Two offers at one price are two offers.
        b.sync_with_window(&window(&[88_000.0, 88_000.0]), 1_003, |_| None);
        assert_eq!(b.offers["jewel"].len(), 2);
    }

    #[test]
    fn window_sync_keeps_the_record_with_the_exact_price() {
        let mut b = SellBook::default();
        b.placed("jewel", 100.0, 100);
        b.placed("jewel", 99.9, 200);
        // The older one was cancelled without the bot noticing.
        b.sync_with_window(&[("jewel".to_string(), 99.9)], 1_000, |_| None);
        assert_eq!(b.offers["jewel"].len(), 1);
        assert_eq!(b.offers["jewel"][0].placed_unix, 200);
    }

    #[test]
    fn a_book_with_one_record_per_item_still_loads() {
        let old = r#"{"offers":{"fish":{"listed":100.0,"recommended":99.0,"placed_unix":5,"relists":2,"cancelled_unix":null}}}"#;
        let b: SellBook = serde_json::from_str(old).unwrap();
        assert_eq!(b.offers["fish"].len(), 1);
        assert_eq!(b.live_offer("fish", 100.0).unwrap().relists, 2);
        let again: SellBook = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(again, b);
    }

    #[test]
    fn sell_book_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!(
            "baf-sellbook-{}-{}",
            std::process::id(),
            now_secs()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bazaar_sell_offers.json");
        assert_eq!(load_sell_book(&path), SellBook::default(), "missing file");
        let mut b = SellBook::default();
        b.placed("fine jasper gemstone", 1_234_567.8, 1_700_000_000);
        b.recommended("fine jasper gemstone", 1_230_000.0);
        b.cancelled("fine jasper gemstone", 1_234_567.8, 1_700_000_100);
        b.placed("fine jasper gemstone", 1_229_999.9, 1_700_000_200);
        save_sell_book(&path, &b).unwrap();
        let loaded = load_sell_book(&path);
        assert_eq!(loaded, b);
        assert_eq!(loaded.offers["fine jasper gemstone"][0].relists, 1);
        // Garbage gives an empty book rather than a crash.
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(load_sell_book(&path), SellBook::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
