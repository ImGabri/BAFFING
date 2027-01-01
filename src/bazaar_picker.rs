//! Our own bazaar picks, next to what Coflnet recommends.
//!
//! `bazaar_own_picks = "on"` buys them: a pick goes in as if it were a
//! recommendation (the channel of `bazaar_defer`), so every BUY gate, the AH
//! flip window and the order sizing apply to it too. It takes any order slot
//! not kept for sell offers. `"log"` places nothing: it follows each pick on
//! paper against the 60 s quotes, so a day of logs can be scored. The orders for
//! a short rest break (`bazaar_night`) are picked by the same rule.
//!
//! Rule ([`pick`]): every product that passes the live BUY gates
//! (`bazaar_gates`: skip list, margin, turnover, spike, weekly level, order
//! size), without an open order or unsold units; the best by [`rank`] wins, at
//! most one per [`PICK_EVERY`]. Expected profit is the order value times the
//! lower of the margin now and the 24 h median. Ranked by that alone the paper
//! picks were single expensive units that trade once an hour: 38 of 307 filled.
//!
//! Log lines, all `[BzPicker]`:
//! - `OWN BUY <id> ...` a pick sent on to be bought (`"on"`);
//! - `WOULD BUY <id> ...` the pick, its size, price, expected profit, how it
//!   ranked, and whether an order slot was free;
//! - `BUY RESULT <id> filled n/m after ...` with the net margin at that moment;
//! - `SELL RESULT <id> sold n/m ...` for what filled.
//!
//! How fills are judged ([`Paper::step`]): Hypixel's 7-day volume counters go
//! up with every trade, so their rise between two quotes is what really traded.
//! While our price is the best (half when it was at only one end of the
//! interval) all of it counts for us; while someone has a better price nothing
//! does. Every half hour the counter drops as its oldest half hour leaves; that
//! minute counts as no trade. Not modelled: how others would react to our order, so
//! real fills will be somewhat worse.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use tracing::{debug, info, warn};

use crate::bazaar_gates::{decide_buy, expected_profit, net_margin, BuyDecision, BuyGateConfig, Exposure};
use crate::bazaar_market::{self as market, MarketQuote, Usual};
use crate::bazaar_tracker::BazaarOrderTracker;
use crate::types::BazaarFlipRecommendation;

/// One pick per this long. The prices are read once a minute; with the slots
/// full it is the free slots that set the pace.
const PICK_EVERY: Duration = Duration::from_secs(60);
/// An unfilled order is given up after this long (the rule's 20 min).
const BUY_FOR_SECS: u64 = 20 * 60;
/// How long the sell offer for the bought units is followed.
const SELL_FOR_SECS: u64 = 2 * 3600;
/// An undercut sell offer goes back to the top after this long.
const RELIST_SECS: u64 = 30 * 60;
/// Part of the flow an order gets while it is on top, fitted to our real orders
/// (2026-12-22): others share the price and outbid between two quotes.
const BUY_FLOW_SHARE: f64 = 0.6;
const SELL_FLOW_SHARE: f64 = 0.4;
/// Own picks must expect at least this much, more than Coflnet's tips
/// (`bazaar_min_order_profit`): the replay needed it to beat them.
const MIN_PICK_PROFIT: f64 = 500_000.0;
/// Smallest [`rank`] of a pick. Coflnet's tips need none: in a replay with
/// every tip as it came (12-22 to 12-26) they made more per slot-hour than our
/// picks, and turning the low-ranked ones away gained nothing.
pub(crate) const MIN_RANK: f64 = 150_000.0;
/// Coins of sell offers put up per coin bought (a relist counts again).
const OFFERED_PER_BOUGHT: f64 = 1.5;
/// The same item is not picked again within this long.
const REPICK_AFTER: Duration = Duration::from_secs(600);
/// After this many own buys of an item in a row that never became an order (a
/// gate refused it, or the bazaar search doesn't know the name) it is left
/// alone for [`MISSED_REST`].
const MAX_MISSES: u32 = 2;
const MISSED_REST: Duration = Duration::from_secs(3 * 3600);
/// Most units per order: two stacks, or ten books (one slot each). Real orders
/// of 6-10 books made 930k each (n=10), of 11 and more 411k (n=12).
const MAX_UNITS: u64 = 128;
const MAX_BOOKS: u64 = 10;
/// Price differences under this are float noise.
const EPS: f64 = 0.05;

/// Config `bazaar_own_picks`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Log,
    On,
}

/// The mode for a config value, and what to tell the user about it.
pub fn parse_mode(value: &str) -> (Mode, Option<&'static str>) {
    match value.trim().to_lowercase().as_str() {
        "off" | "false" => (Mode::Off, None),
        "log" => (Mode::Log, None),
        "on" | "true" => (Mode::On, None),
        _ => (
            Mode::Off,
            Some("bazaar_own_picks must be \"off\", \"log\" or \"on\" — own picks are off"),
        ),
    }
}

/// An order the rule would place.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub tag: String,
    pub price: f64,
    pub amount: u64,
    pub expected_profit: f64,
    /// Part of the order that should fill in time, see [`fill_chance`].
    pub fill: f64,
    /// Net margins after tax, 0.05 = 5%.
    pub net_now: f64,
    pub net_median: f64,
    /// Trade of the last 2 h against the usual, see [`market::recent_trade`].
    pub busy: f64,
    /// See [`rank`].
    pub rank: f64,
}

/// How good a buy order worth `value` is next to others, in coins: the expected
/// profit times the chance to fill, more for goods that traded well in the last
/// 2 hours, less for wide margins (they are outbid sooner and sell slower),
/// minus what it takes of the daily bazaar limit, a coin of which costs
/// `limit_price` ([`crate::bazaar_limit::price`]).
///
/// Tuned on four days of prices of 300 goods. On an evening after them it made
/// as much an hour at 0.005 a coin as expected profit times fill while using 15%
/// less of the daily limit (15% more where that limit is what stops us). On
/// 1,004 real orders (12-22 to 12-25) the best fifth by this rank made 597k per
/// slot-hour, by the old one 455k.
pub fn rank(
    value: f64,
    expected_profit: f64,
    fill: f64,
    net: f64,
    busy: f64,
    limit_price: f64,
) -> f64 {
    let profit =
        expected_profit * fill * busy.clamp(0.25, 2.0).sqrt() * (0.05 / net.max(0.01)).powf(0.25);
    profit - limit_price * value * (1.0 + OFFERED_PER_BOUGHT * fill)
}

/// Part of a buy order for `amount` units that fills within [`BUY_FOR_SECS`]
/// when `instasells_per_hour` units are sold into buy orders. The shape is a
/// random arrival model, corrected with 1,037 real orders (12-22 to 12-25):
/// where it says 99 / 90 / 82 / 71 / 48%, 54 / 49 / 43 / 30 / 20% filled.
pub fn fill_chance(instasells_per_hour: f64, amount: u64) -> f64 {
    let flow = instasells_per_hour * BUY_FOR_SECS as f64 / 3600.0 * 0.48;
    let p = 1.0 - (-flow / amount.max(1) as f64).exp();
    0.55 * p * p
}

/// What a buy order looks like when it is placed. An order that is tried again
/// after an AH buy is judged and logged again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outlook {
    pub expected_profit: f64,
    pub fill: f64,
    /// Net margins after tax, 0.05 = 5%; the 24 h median is unknown for goods
    /// without an hour of history.
    pub net_now: f64,
    pub net_median: Option<f64>,
    /// See [`market::recent_trade`], 1.0 when unknown.
    pub busy: f64,
    /// See [`rank`].
    pub rank: f64,
}

/// None without an offer to undercut.
pub fn outlook(
    q: MarketQuote,
    median_spread: Option<f64>,
    busy: Option<f64>,
    price: f64,
    amount: u64,
    tax_percent: f64,
    limit_price: f64,
) -> Option<Outlook> {
    if q.best_ask <= 0.1 || price <= 0.0 {
        return None;
    }
    // As in the buy gate: from this order's own price, which may be over the
    // top bid.
    let net_now = (q.best_ask - 0.1) * (1.0 - tax_percent / 100.0) / price - 1.0;
    let net_median = median_spread.map(|m| net_margin(m, tax_percent));
    let expected_profit = expected_profit(price, amount, net_now, net_median);
    let fill = fill_chance(q.instasells_per_hour(), amount);
    let busy = busy.unwrap_or(1.0);
    let net = net_median.map_or(net_now, |m| m.min(net_now));
    let rank = rank(price * amount as f64, expected_profit, fill, net, busy, limit_price);
    Some(Outlook { expected_profit, fill, net_now, net_median, busy, rank })
}

impl std::fmt::Display for Outlook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "expected {:+.0}k at {:.0}% fill, net margin {:.1}% now, {} in 24 h, trade {:.1}x, rank {:.0}k",
            self.expected_profit / 1e3,
            self.fill * 100.0,
            self.net_now * 100.0,
            self.net_median.map_or_else(|| "?".to_string(), |m| format!("{:.1}%", m * 100.0)),
            self.busy,
            self.rank / 1e3,
        )
    }
}

/// What the live gates and the rule say to a product, None when it is not
/// bought. The product needs a day's median margin (at least an hour of
/// history): without it one wide minute would win. `room` = the most units of it
/// that may be bought.
fn judge(
    tag: &str,
    q: MarketQuote,
    usual: Usual,
    busy: Option<f64>,
    room: u64,
    limit_price: f64,
    cfg: &BuyGateConfig,
) -> Option<Pick> {
    if room == 0 {
        return None;
    }
    let median_spread = usual.spread?;
    let bid = q.best_bid + 0.1;
    let book = tag.starts_with("ENCHANTMENT_");
    // Sized on the slower side of the book: what is bought must sell too.
    let by_flow = (q.instasells_per_hour().min(q.instabuys_per_hour()) * cfg.volume_share).floor();
    let max_units = (by_flow as u64).clamp(1, if book { MAX_BOOKS } else { MAX_UNITS }).min(room);
    let decision = decide_buy(
        tag,
        Some(tag),
        bid,
        1,
        Some(q),
        usual,
        Exposure::default(),
        max_units,
        cfg,
    );
    let BuyDecision::Buy { price_per_unit, amount } = decision else {
        return None;
    };
    let net_now = net_margin(q.spread_ratio()?, cfg.tax_percent);
    let net_median = net_margin(median_spread, cfg.tax_percent);
    let expected_profit = expected_profit(price_per_unit, amount, net_now, Some(net_median));
    let fill = fill_chance(q.instasells_per_hour(), amount);
    let busy = busy.unwrap_or(1.0);
    let value = price_per_unit * amount as f64;
    Some(Pick {
        tag: tag.to_string(),
        price: price_per_unit,
        amount,
        expected_profit,
        fill,
        net_now,
        net_median,
        busy,
        rank: rank(value, expected_profit, fill, net_now.min(net_median), busy, limit_price),
    })
}

/// Everything the rule would order now, best first. `history` gives what is
/// usual for a product and its [`market::recent_trade`]; it is only asked for
/// products that pass the cheap checks. `room` = the most units of a product
/// that may be bought.
pub fn pick(
    quotes: &HashMap<String, MarketQuote>,
    history: impl Fn(&str) -> (Usual, Option<f64>),
    excluded: &HashSet<String>,
    room: impl Fn(&str) -> u64,
    limit_price: f64,
    cfg: &BuyGateConfig,
) -> Vec<Pick> {
    let mut picks: Vec<Pick> = quotes
        .iter()
        .filter(|(tag, q)| {
            q.turnover_per_hour() >= cfg.min_turnover_per_hour
                && q.spread_ratio()
                    .is_some_and(|r| net_margin(r, cfg.tax_percent) * 100.0 >= cfg.min_margin_percent)
                && !excluded.contains(*tag)
        })
        .filter_map(|(tag, q)| {
            let (usual, busy) = history(tag);
            judge(tag, *q, usual, busy, room(tag), limit_price, cfg)
        })
        .filter(|p| p.expected_profit >= MIN_PICK_PROFIT && p.rank >= MIN_RANK)
        .collect();
    picks.sort_by(|a, b| {
        b.rank
            .total_cmp(&a.rank)
            .then_with(|| a.tag.cmp(&b.tag))
    });
    picks
}

/// Units traded between two reads of a 7-day counter.
fn traded(before: f64, now: f64) -> f64 {
    (now - before).max(0.0)
}

/// Units of a buy order at `price` that filled between two quotes: our part of
/// what was sold instantly while it was the best bid.
pub fn paper_fill(last: MarketQuote, now: MarketQuote, price: f64) -> f64 {
    let top = |q: MarketQuote| f64::from(q.best_bid <= price + EPS);
    BUY_FLOW_SHARE * (top(last) + top(now)) / 2.0 * traded(last.sell_moving_week, now.sell_moving_week)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Buying,
    /// Sell offer at this price since this second.
    Selling { price: f64, since: u64 },
}

/// One order on paper.
#[derive(Clone, Debug)]
pub struct Paper {
    pick: Pick,
    placed: u64,
    phase: Phase,
    /// Quote of the last step.
    last: MarketQuote,
    /// Units that would have filled in this phase.
    filled: f64,
    /// Coins before tax for the units sold (a relist changes the price).
    proceeds: f64,
    /// Quotes seen in this phase, and those with our price on top.
    seen: u32,
    on_top: u32,
    bought: u64,
}

/// What a step decided.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The buy is over. `net` = margin at the lowest offer then.
    Buy { filled: u64, secs: u64, on_top: f64, net: f64 },
    /// The sell is over: sold out, or given up after [`SELL_FOR_SECS`].
    Sell { sold: u64, of: u64, secs: u64, net: f64, profit: f64 },
}

impl Paper {
    pub fn new(pick: Pick, quote: MarketQuote, now: u64) -> Self {
        Self { pick, placed: now, phase: Phase::Buying, last: quote, filled: 0.0, proceeds: 0.0, seen: 0, on_top: 0, bought: 0 }
    }

    /// Finished, nothing more to follow.
    fn done(&self, o: &Outcome) -> bool {
        matches!(o, Outcome::Sell { .. } | Outcome::Buy { filled: 0, .. })
    }

    /// Take in the next quote.
    pub fn step(&mut self, q: MarketQuote, now: u64, tax_percent: f64) -> Option<Outcome> {
        let last = std::mem::replace(&mut self.last, q);
        let keep = 1.0 - tax_percent / 100.0;
        let ask = (q.best_ask - 0.1).max(0.0);
        self.seen += 1;
        match self.phase {
            Phase::Buying => {
                self.on_top += u32::from(q.best_bid <= self.pick.price + EPS);
                self.filled += paper_fill(last, q, self.pick.price);
                let secs = now.saturating_sub(self.placed);
                let filled = ((self.filled + 1e-6) as u64).min(self.pick.amount);
                if filled < self.pick.amount && secs < BUY_FOR_SECS {
                    return None;
                }
                let out = Outcome::Buy {
                    filled,
                    secs,
                    on_top: f64::from(self.on_top) / f64::from(self.seen),
                    net: ask * keep / self.pick.price - 1.0,
                };
                self.bought = filled;
                self.phase = Phase::Selling { price: ask.max(self.floor(keep)), since: now };
                (self.filled, self.seen, self.on_top) = (0.0, 0, 0);
                Some(out)
            }
            Phase::Selling { price, since } => {
                let top = |q: &MarketQuote| q.best_ask <= 0.0 || q.best_ask >= price - EPS;
                let share = (f64::from(top(&last)) + f64::from(top(&q))) / 2.0;
                let units = (SELL_FLOW_SHARE * share * traded(last.buy_moving_week, q.buy_moving_week))
                    .min(self.bought as f64 - self.filled);
                self.filled += units;
                self.proceeds += units * price;
                let sold = (self.filled + 1e-6) as u64;
                let secs = now.saturating_sub(self.placed);
                if sold < self.bought && secs < SELL_FOR_SECS {
                    if !top(&q) && now.saturating_sub(since) >= RELIST_SECS {
                        self.phase = Phase::Selling { price: ask.max(self.floor(keep)), since: now };
                    }
                    return None;
                }
                let each = if self.filled > 0.0 { self.proceeds / self.filled } else { price };
                let net = each * keep / self.pick.price - 1.0;
                Some(Outcome::Sell {
                    sold,
                    of: self.bought,
                    secs,
                    net,
                    // What didn't sell is worth the best bid, so losers show too.
                    profit: (self.proceeds
                        + (self.bought as f64 - self.filled).max(0.0) * q.best_bid)
                        * keep
                        - self.pick.price * self.bought as f64,
                })
            }
        }
    }

    /// Break-even after tax, the live sell floor of a young lot.
    fn floor(&self, keep: f64) -> f64 {
        self.pick.price / keep
    }
}

fn describe(o: &Outcome, p: &Pick) -> String {
    match o {
        Outcome::Buy { filled, secs, on_top, net } => format!(
            "BUY RESULT {} filled {}/{} @ {:.1} after {} min (top bid {:.0}% of the time), net margin then {:.1}%",
            p.tag, filled, p.amount, p.price, secs / 60, on_top * 100.0, net * 100.0
        ),
        Outcome::Sell { sold, of, secs, net, profit } => format!(
            "SELL RESULT {} sold {}/{} within {} min of the buy order, net margin {:.1}%, {:+.0}k (expected {:+.0}k)",
            p.tag, sold, of, secs / 60, net * 100.0, profit / 1e3, p.expected_profit / 1e3
        ),
    }
}

/// Products the bot has an order or unsold units of.
fn exposed_tags(tracker: &BazaarOrderTracker) -> HashSet<String> {
    let names = tracker.get_orders().into_iter().map(|o| o.item_name);
    names
        .chain(crate::bazaar_ledger::held_names())
        .filter_map(|n| market::tag_for_name(&n))
        .collect()
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Items bought on our own account: when they were last sent, and how often
/// in a row that never showed up as an order or as goods.
#[derive(Default)]
struct Sent {
    items: HashMap<String, (Instant, u32)>,
}

impl Sent {
    fn note(&mut self, tag: &str, now: Instant) {
        let misses = self.items.get(tag).map_or(0, |(_, m)| *m);
        self.items.insert(tag.to_string(), (now, misses + 1));
    }

    /// `exposed` = products with an open order or unsold units.
    fn seen(&mut self, exposed: &HashSet<String>) {
        for (tag, (_, misses)) in self.items.iter_mut() {
            if exposed.contains(tag) {
                *misses = 0;
            }
        }
    }

    /// What not to buy now: an item that was just sent for `repick_after`, one
    /// that never becomes an order longer.
    fn resting(&self, now: Instant, repick_after: Duration) -> impl Iterator<Item = &String> {
        self.items
            .iter()
            .filter(move |(_, (at, misses))| {
                let rest = if *misses >= MAX_MISSES { MISSED_REST } else { repick_after };
                now.saturating_duration_since(*at) < rest
            })
            .map(|(tag, _)| tag)
    }
}

/// Written by the live loop ([`run`]).
static SENT: Lazy<Mutex<Sent>> = Lazy::new(Mutex::default);

/// [`pick`] with the price history and the price of the daily limit, without the
/// goods that are collected for later (`bazaar_stock`).
fn pick_now(
    quotes: &HashMap<String, MarketQuote>,
    mut excluded: HashSet<String>,
    room: impl Fn(&str) -> u64,
    cfg: &BuyGateConfig,
) -> Vec<Pick> {
    excluded.extend(crate::bazaar_stock::tags());
    pick(
        quotes,
        |t| (market::usual(t), market::recent_trade(t)),
        &excluded,
        room,
        crate::bazaar_limit::price(),
        cfg,
    )
}

/// What the rule would order for a break (`bazaar_night`), without the goods in
/// `tried` and those that never become an order. An item that was just sent may
/// go up again: its order has been cancelled for the break.
pub(crate) fn pick_for_break(
    quotes: &HashMap<String, MarketQuote>,
    tried: &HashSet<String>,
    room: impl Fn(&str) -> u64,
    cfg: &BuyGateConfig,
) -> Vec<Pick> {
    let given_up = SENT.lock().resting(Instant::now(), Duration::ZERO).cloned().collect();
    pick_now(quotes, tried | &given_up, room, cfg)
}

/// The recommendation a pick is bought as.
fn recommendation(p: &Pick, name: String) -> BazaarFlipRecommendation {
    BazaarFlipRecommendation {
        item_name: name,
        item_tag: Some(p.tag.clone()),
        amount: p.amount,
        price_per_unit: p.price,
        total_price: None,
        is_buy_order: true,
        is_sell: Some(false),
        own_pick: true,
        craft_max: None,
    }
}

/// The session's clicks, read once a minute over the last hour.
pub(crate) struct ClickPace(VecDeque<(Instant, u64)>);

impl ClickPace {
    pub(crate) fn new(start: Instant) -> Self {
        Self(VecDeque::from([(start, 0)]))
    }

    /// Clicks made in the last hour, with `clicks` in the session so far. Never
    /// scaled up from less: a login makes 250 in its first 20 minutes.
    pub(crate) fn last_hour(&mut self, now: Instant, clicks: u64) -> u64 {
        while self.0.front().is_some_and(|(t, _)| now.saturating_duration_since(*t).as_secs() > 3600) {
            self.0.pop_front();
        }
        self.0.push_back((now, clicks));
        self.0.front().map_or(0, |(_, before)| clicks.saturating_sub(*before))
    }
}

/// Background loop: after each market refresh (once a minute, never inside the
/// AH flip window) follow the paper orders, and once per [`PICK_EVERY`] log a new
/// pick, or with `buy` send it there to be bought. `buy_block` = why the bot
/// could not place a buy right now, if so; a pick to be bought then waits for
/// the next refresh. `ign` = the account whose nights the bot keeps, if it
/// does. The paper orders are lost with a restart; those lines are then missing.
pub async fn run(
    max_clicks: u64,
    cfg: BuyGateConfig,
    tracker: std::sync::Arc<BazaarOrderTracker>,
    ign: Option<String>,
    buy_block: impl Fn() -> Option<&'static str>,
    buy: Option<BuySender>,
) {
    use crate::bazaar_cleanup as cleanup;
    use std::sync::atomic::Ordering;
    let mut papers: Vec<Paper> = Vec::new();
    let mut last_fetch: Option<Instant> = None;
    let mut last_pick: Option<Instant> = None;
    let mut pace = ClickPace::new(Instant::now());
    let mut too_many_clicks = false;
    loop {
        tokio::time::sleep(Duration::from_secs(15)).await;
        if !cleanup::IN_GAME.load(Ordering::Relaxed)
            || !cleanup::BAZAAR_FLIPS_ON.load(Ordering::Relaxed)
            || cleanup::PRE_BREAK.load(Ordering::Relaxed)
            || market::fetched_at() == last_fetch
        {
            continue;
        }
        let Some((at, quotes)) = market::all_quotes() else { continue };
        last_fetch = Some(at);
        let now = unix_now();
        crate::bazaar_limit::tick(crate::stealth::play_hours_today(ign.as_deref(), now));
        let clicks = pace.last_hour(Instant::now(), crate::bot::click_fingerprint().0);
        if (clicks > max_clicks) != too_many_clicks {
            too_many_clicks = !too_many_clicks;
            info!(
                "[BzPicker] {} clicks in the last hour: own picks {}",
                clicks,
                if too_many_clicks { "wait" } else { "go on" }
            );
        }
        papers.retain_mut(|p| {
            let Some(q) = quotes.get(&p.pick.tag) else { return true };
            let Some(o) = p.step(*q, now, cfg.tax_percent) else { return true };
            info!("[BzPicker] {}", describe(&o, &p.pick));
            !p.done(&o)
        });
        if too_many_clicks || last_pick.is_some_and(|t| t.elapsed() < PICK_EVERY) {
            continue;
        }
        let mut excluded = exposed_tags(&tracker);
        SENT.lock().seen(&excluded);
        if buy.is_some() {
            if let Some(why) = buy_block() {
                debug!("[BzPicker] No own buy now: {}", why);
                continue;
            }
            excluded.extend(SENT.lock().resting(Instant::now(), REPICK_AFTER).cloned());
        }
        excluded.extend(papers.iter().map(|p| p.pick.tag.clone()));
        let picks = pick_now(&quotes, excluded.clone(), |_| MAX_UNITS, &cfg);
        if let Some(tx) = &buy {
            // Only what the bazaar search will find under its name, and not
            // what the gate blocks for a day for lack of a way out.
            let best = picks.iter().find_map(|p| {
                let name = market::display_name(&p.tag)?;
                (!crate::bazaar_gates::is_no_exit(&name)).then_some((p, name))
            });
            // Goods for the NPC may bring more in this slot.
            let own = best.as_ref().map(|(p, _)| (p.rank, p.fill));
            if crate::npc_sell::takes_slot((at, &quotes), &excluded, own, &cfg) {
                last_pick = Some(Instant::now());
                continue;
            }
            let Some((best, name)) = best else {
                debug!("[BzPicker] Nothing to pick");
                continue;
            };
            last_pick = Some(Instant::now());
            SENT.lock().note(&best.tag, Instant::now());
            info!(
                "[BzPicker] OWN BUY {} ({}) x{} @ {:.1} ({:.2}M): expected {:+.0}k at {:.0}% fill, net margin {:.1}% now, {:.1}% in 24 h, trade {:.1}x, rank {:.0}k; best of {}",
                best.tag,
                name,
                best.amount,
                best.price,
                best.price * best.amount as f64 / 1e6,
                best.expected_profit / 1e3,
                best.fill * 100.0,
                best.net_now * 100.0,
                best.net_median * 100.0,
                best.busy,
                best.rank / 1e3,
                picks.len(),
            );
            if tx.send((Instant::now(), recommendation(best, name))).is_err() {
                return;
            }
            continue;
        }
        let Some(best) = picks.first() else {
            debug!("[BzPicker] Nothing to pick");
            continue;
        };
        last_pick = Some(Instant::now());
        info!(
            "[BzPicker] WOULD BUY {} x{} @ {:.1} ({:.2}M): expected {:+.0}k, net margin {:.1}% now, {:.1}% in 24 h; best of {}{}; {}",
            best.tag,
            best.amount,
            best.price,
            best.price * best.amount as f64 / 1e6,
            best.expected_profit / 1e3,
            best.net_now * 100.0,
            best.net_median * 100.0,
            picks.len(),
            picks
                .get(1)
                .map(|p| format!(", next {} {:+.0}k", p.tag, p.expected_profit / 1e3))
                .unwrap_or_default(),
            buy_block().map_or("a buy could be placed".to_string(), |why| format!("blocked now: {why}"))
        );
        if let Some(q) = quotes.get(&best.tag) {
            papers.push(Paper::new(best.clone(), *q, now));
        }
    }
}

/// Where picks to be bought go: the replay channel of `bazaar_defer`.
pub type BuySender = tokio::sync::mpsc::UnboundedSender<(Instant, BazaarFlipRecommendation)>;

/// Start [`run`] once per process if the config says so.
/// `max_clicks` is `bazaar_max_clicks_per_hour`.
pub fn start(
    own_picks: &str,
    max_clicks: u64,
    cfg: BuyGateConfig,
    tracker: std::sync::Arc<BazaarOrderTracker>,
    ign: Option<String>,
    buy_block: impl Fn() -> Option<&'static str> + Send + Sync + 'static,
    buy: BuySender,
) {
    let (mode, note) = parse_mode(own_picks);
    if let Some(note) = note {
        warn!("[BzPicker] {}", note);
    }
    match mode {
        Mode::Off => {}
        Mode::Log => {
            info!("[BzPicker] Own bazaar picks: log only, no orders are placed");
            tokio::spawn(run(max_clicks, cfg, tracker, ign, buy_block, None));
        }
        Mode::On => {
            info!(
                "[BzPicker] Own bazaar picks: on, one buy order per {} min while order slots are free",
                PICK_EVERY.as_secs() / 60
            );
            tokio::spawn(run(max_clicks, cfg, tracker, ign, buy_block, Some(buy)));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// For the tests of other modules: the live loop bought this item `times`
    /// times, and it never became an order.
    pub(crate) fn note_sent(tag: &str, times: u32) {
        for _ in 0..times {
            SENT.lock().note(tag, Instant::now());
        }
    }

    fn q(bid: f64, ask: f64, sells: f64, buys: f64) -> MarketQuote {
        MarketQuote { best_bid: bid, best_ask: ask, sell_moving_week: sells, buy_moving_week: buys }
    }

    /// The medians of a day.
    fn usual(mid: f64, spread: f64) -> Usual {
        Usual { mid: Some(mid), spread: Some(spread), week: None }
    }

    #[test]
    fn best_expected_profit_wins_and_the_live_gates_apply() {
        let cfg = BuyGateConfig::default();
        let wide = 110_000.0;
        let quotes: HashMap<String, MarketQuote> = [
            // 2000/h: 5% = 100 units, 10M at 8.8% = 875k.
            ("GOOD", q(99_999.9, wide, 336_000.0, 336_000.0)),
            // Same book, but usually only 5% wide.
            ("SPIKE", q(99_999.9, wide, 336_000.0, 336_000.0)),
            ("QUIET", q(99_999.9, wide, 336_000.0, 336_000.0)),
            // 3000/h, capped at 128 units: 1.1M.
            ("BEST", q(99_999.9, wide, 504_000.0, 504_000.0)),
            // Sells slowly: 1000/h on that side, 50 units, 438k.
            ("SLOW", q(99_999.9, wide, 504_000.0, 168_000.0)),
            ("SHARD_PACKMASTER", q(99_999.9, wide, 504_000.0, 504_000.0)),
            ("HELD", q(99_999.9, wide, 504_000.0, 504_000.0)),
            ("NEW", q(99_999.9, wide, 504_000.0, 504_000.0)),
            // Two books at most: 2 x 9M at 8.8% = 1.6M... over the 15M cap: 1.
            ("ENCHANTMENT_ULTIMATE_LEGION_5", q(8_999_999.9, 9_900_000.0, 16_800.0, 16_800.0)),
            // The most profit of all, but only 1.5 are sold an hour.
            ("RARE", q(13_999_999.9, 16_000_000.0, 252.0, 252.0)),
        ]
        .into_iter()
        .map(|(t, q)| (t.to_string(), q))
        .collect();
        let medians = |t: &str| match t {
            "NEW" => (Usual::default(), None), // under an hour of history
            "SPIKE" => (usual(105_000.0, 1.05), None),
            t if t.starts_with("ENCH") => (usual(9_450_000.0, 1.1), None),
            "RARE" => (usual(15_000_000.0, 1.14), None),
            // The same as GOOD, but it hardly traded in the last 2 hours.
            "QUIET" => (usual(105_000.0, 1.1), Some(0.4)),
            _ => (usual(105_000.0, 1.1), Some(1.0)),
        };
        let excluded: HashSet<String> = ["HELD".to_string()].into_iter().collect();
        let picks = pick(&quotes, medians, &excluded, |_| MAX_UNITS, 0.005, &cfg);
        let got: Vec<(&str, u64)> = picks.iter().map(|p| (p.tag.as_str(), p.amount)).collect();
        // The book sells 100 times an hour: 55% fill against 50% for the stacks.
        assert_eq!(
            got,
            vec![("BEST", 128), ("GOOD", 100), ("ENCHANTMENT_ULTIMATE_LEGION_5", 1), ("QUIET", 100)],
            "RARE: 1.8M x 2.5% fill is under the minimum score"
        );
        assert!((picks[1].expected_profit - 876_250.0).abs() < 100.0, "{}", picks[1].expected_profit);
        assert_eq!(picks[1].price, 100_000.0);
    }

    #[test]
    fn a_good_far_above_its_weekly_level_makes_way_for_the_next() {
        let quotes: HashMap<String, MarketQuote> = [("HIGH", 504_000.0), ("NEXT", 336_000.0)]
            .into_iter()
            .map(|(t, week)| (t.to_string(), q(99_999.9, 110_000.0, week, week)))
            .collect();
        let picks = |level: Option<f64>| {
            let history = |t: &str| {
                let week = level.filter(|_| t == "HIGH");
                (Usual { week, ..usual(105_000.0, 1.1) }, Some(1.0))
            };
            pick(&quotes, history, &HashSet::new(), |_| MAX_UNITS, 0.005, &BuyGateConfig::default())
                .into_iter()
                .map(|p| p.tag)
                .collect::<Vec<_>>()
        };
        assert_eq!(picks(None), ["HIGH", "NEXT"]);
        // Bought at 100,000: 14% and 16% above.
        assert_eq!(picks(Some(100_000.0 / 1.14)), ["HIGH", "NEXT"]);
        assert_eq!(picks(Some(100_000.0 / 1.16)), ["NEXT"]);
    }

    fn paper(amount: u64) -> Paper {
        let pick = Pick { tag: "X".into(), price: 100_000.0, amount, expected_profit: 1e6, fill: 0.5, net_now: 0.0876, net_median: 0.0876, busy: 1.0, rank: 5e5 };
        Paper::new(pick, q(99_999.9, 110_000.1, 1_000.0, 5_000.0), 0)
    }

    #[test]
    fn a_paper_buy_fills_from_real_trades_while_on_top() {
        let mut p = paper(60);
        // 40 units traded while we were on top: 60% of them ours, 24.
        assert_eq!(p.step(q(99_999.9, 110_000.1, 1_040.0, 5_000.0), 60, 1.125), None);
        // Outbid at the end of the minute: 60% of half of 60 = 18.
        assert_eq!(p.step(q(100_500.0, 110_000.1, 1_100.0, 5_000.0), 120, 1.125), None);
        // Outbid throughout, and the hourly drop of the counter: nothing.
        assert_eq!(p.step(q(100_500.0, 110_000.1, 1_300.0, 5_000.0), 180, 1.125), None);
        assert_eq!(p.step(q(99_000.0, 110_000.1, 900.0, 5_000.0), 240, 1.125), None);
        // On top again: 18 more, full.
        let out = p.step(q(99_000.0, 108_000.1, 930.0, 5_000.0), 300, 1.125).unwrap();
        let Outcome::Buy { filled, secs, on_top, net } = out.clone() else { panic!("{out:?}") };
        assert_eq!((filled, secs), (60, 300));
        assert!((on_top - 0.6).abs() < 1e-9, "3 of 5 quotes");
        assert!((net - (1.08 * 0.98875 - 1.0)).abs() < 1e-9);
        assert!(!p.done(&out));
        // Offered at 108,000; 150 units instabought while it is the lowest, 40% ours.
        assert_eq!(p.step(q(99_000.0, 108_000.0, 930.0, 5_149.0), 360, 1.125), None);
        let out = p.step(q(99_000.0, 108_000.0, 930.0, 5_150.0), 420, 1.125).unwrap();
        assert!(matches!(out, Outcome::Sell { sold: 60, of: 60, secs: 420, .. }), "{out:?}");
        assert!(p.done(&out));
        assert!(describe(&out, &p.pick).starts_with("SELL RESULT X sold 60/60"));
    }

    #[test]
    fn an_unfilled_paper_buy_ends_and_an_undercut_offer_is_relisted() {
        let mut p = paper(10);
        assert_eq!(p.step(q(100_500.0, 110_000.1, 1_000.0, 5_000.0), 600, 1.125), None);
        let out = p.step(q(100_500.0, 110_000.1, 9_000.0, 5_000.0), 1_200, 1.125).unwrap();
        assert!(matches!(out, Outcome::Buy { filled: 0, .. }));
        assert!(p.done(&out));

        let mut p = paper(10);
        assert!(p.step(q(99_999.9, 110_000.1, 1_020.0, 5_000.0), 60, 1.125).is_some());
        // Undercut: the 500 sales are not ours, relisted lower after 30 min.
        assert_eq!(p.step(q(99_999.9, 105_000.0, 1_020.0, 5_000.0), 600, 1.125), None);
        assert_eq!(p.step(q(99_999.9, 105_000.0, 1_020.0, 5_500.0), 1_900, 1.125), None);
        assert_eq!(p.phase, Phase::Selling { price: 104_999.9, since: 1_900 });
        // Never under break-even after tax.
        assert_eq!(p.step(q(90_000.0, 95_000.0, 1_020.0, 5_500.0), 3_800, 1.125), None);
        let Phase::Selling { price, .. } = p.phase else { panic!() };
        assert!((price * 0.98875 - 100_000.0).abs() < 1.0);
        // Two hours after the buy order: given up.
        let out = p.step(q(90_000.0, 95_000.0, 1_020.0, 5_700.0), 7_200, 1.125).unwrap();
        let Outcome::Sell { sold: 0, of: 10, profit, .. } = out else { panic!("{out:?}") };
        // Unsold units count at the best bid: 10 x 90,000 less tax, cost 1M.
        assert!((profit + 110_125.0).abs() < 1.0, "{profit}");
    }

    #[test]
    fn fill_chance_matches_the_real_orders() {
        // 54% where the model says ~99%, 30% at 71%, 20% at 48% (a bit under).
        assert!((fill_chance(1e6, 10) - 0.55).abs() < 1e-6);
        assert!((fill_chance(1.237 / 0.16 * 10.0, 10) - 0.28).abs() < 0.02);
        assert!(fill_chance(0.65 / 0.16, 1) < 0.15);
        assert!(fill_chance(10.0, 1) > fill_chance(10.0, 2));
        assert_eq!(fill_chance(0.0, 1), 0.0);
    }

    #[test]
    fn busy_goods_rank_higher_and_wide_margins_and_big_orders_lower() {
        let r = |value, net, busy| rank(value, 1e6, 0.4, net, busy, 0.005);
        // A 5% margin with the usual trade counts as it is.
        assert!((r(0.0, 0.05, 1.0) - 400_000.0).abs() < 1.0);
        assert!((r(0.0, 0.05, 1.44) - 480_000.0).abs() < 1.0);
        assert!((r(0.0, 0.80, 1.0) - 200_000.0).abs() < 1.0);
        // 20M bought and 40% of it offered 1.5 times: 32M of the daily limit.
        assert!((r(20e6, 0.05, 1.0) - 240_000.0).abs() < 1.0);
        // Free while there is enough of it.
        assert!((rank(20e6, 1e6, 0.4, 0.05, 1.0, 0.0) - 400_000.0).abs() < 1.0);
        // Neither a dead hour nor a rush counts without limit, nor a sliver of margin.
        assert_eq!(r(0.0, 0.05, 0.0), r(0.0, 0.05, 0.25));
        assert_eq!(r(0.0, 0.05, 9.0), r(0.0, 0.05, 2.0));
        assert_eq!(r(0.0, -0.01, 1.0), r(0.0, 0.01, 1.0));
    }

    #[test]
    fn clicks_are_counted_over_the_last_hour_of_play() {
        let t0 = Instant::now();
        let mut pace = ClickPace::new(t0);
        // The orders go up again after a login: 12 clicks a minute, then 5.
        let mut at = |min: u64| {
            let clicks = 12 * min.min(20) + 5 * min.saturating_sub(20);
            pace.last_hour(t0 + Duration::from_secs(60 * min), clicks)
        };
        assert_eq!((1..=20).map(&mut at).last(), Some(240));
        assert_eq!((21..=60).map(&mut at).max(), Some(440));
        assert_eq!((61..=120).map(&mut at).last(), Some(300));
    }

    #[test]
    fn own_buys_rest_and_unknown_names_are_left_alone() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let resting = |s: &Sent, t| s.resting(t, REPICK_AFTER).cloned().collect::<Vec<_>>();
        let mut s = Sent::default();
        s.note("A", t0);
        assert_eq!(resting(&s, at(599)), ["A"]);
        s.seen(&HashSet::from(["A".to_string()]));
        assert!(resting(&s, at(601)).is_empty());
        // Sent twice more without ever becoming an order.
        s.note("A", at(700));
        assert!(resting(&s, at(1_400)).is_empty());
        // Before a break only what never becomes an order rests.
        assert_eq!(s.resting(at(700), Duration::ZERO).count(), 0);
        s.note("A", at(1_400));
        assert_eq!(s.resting(at(1_400), Duration::ZERO).count(), 1);
        assert_eq!(resting(&s, at(1_400 + 10_799)), ["A"]);
        assert!(resting(&s, at(1_400 + 10_801)).is_empty());
    }

    #[test]
    fn a_pick_is_bought_like_a_recommendation() {
        let r = recommendation(&paper(3).pick, "Legion V".into());
        assert!(r.effective_is_buy_order() && r.own_pick);
        assert_eq!((r.item_name.as_str(), r.item_tag.as_deref(), r.amount), ("Legion V", Some("X"), 3));
    }

    #[test]
    fn the_outlook_names_profit_fill_and_margins() {
        // Bought at 1,000, 1,100 asked: 8.8% after 1.125% tax.
        let q = q(1_000.0, 1_100.0, 168_000.0, 168_000.0);
        let o = outlook(q, Some(1.05), Some(1.44), 1_000.0, 100, 1.125, 0.005).unwrap();
        let line = o.to_string();
        assert!(line.starts_with("expected +4k at "), "{line}");
        assert!(line.contains("net margin 8.8% now, 3.8% in 24 h, trade 1.4x, rank "), "{line}");
        let net = 1.05 * 0.98875 - 1.0;
        assert!((o.rank - rank(100_000.0, o.expected_profit, o.fill, net, 1.44, 0.005)).abs() < 1e-6);
        let unknown = outlook(q, None, None, 1_000.0, 100, 1.125, 0.005).unwrap();
        assert!(unknown.busy == 1.0 && unknown.to_string().contains("? in 24 h"));
        assert_eq!(outlook(MarketQuote { best_ask: 0.0, ..q }, None, None, 1_000.0, 100, 1.125, 0.005), None);
    }

    #[test]
    fn modes() {
        assert_eq!(parse_mode("log"), (Mode::Log, None));
        assert_eq!(parse_mode(" OFF "), (Mode::Off, None));
        assert_eq!(parse_mode("on"), (Mode::On, None));
        assert!(matches!(parse_mode("yes please"), (Mode::Off, Some(_))));
    }
}
