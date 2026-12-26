//! Our own bazaar picks, next to what Coflnet recommends.
//!
//! `bazaar_own_picks = "on"` buys them: a pick goes in as if it were a
//! recommendation (the channel of `bazaar_defer`), so every BUY gate, the AH
//! flip window and the order sizing apply to it too, and it only takes order
//! slots that neither sell offers nor Coflnet's next tips need
//! ([`SPARE_SLOTS`]). `"log"` places nothing: it follows each pick on paper
//! against the 60 s quotes, so a day of logs can be scored.
//!
//! Rule ([`pick`]): every product that passes the live BUY gates
//! (`bazaar_gates`: skip list, margin, turnover, spike, order size), without
//! an open order or unsold units; the best expected profit (order value times
//! the lower of the margin now and the 24 h median) times the chance to fill
//! ([`fill_chance`]) wins, one per 5 minutes. Without that chance the paper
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
//! does. About once an hour the counter drops as its oldest hour leaves; that
//! minute counts as no trade. Not modelled: how others would react to our order, so
//! real fills will be somewhat worse.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use tracing::{debug, info, warn};

use crate::bazaar_gates::{decide_buy, expected_profit, net_margin, BuyDecision, BuyGateConfig, Exposure};
use crate::bazaar_market::{self as market, MarketQuote};
use crate::bazaar_tracker::BazaarOrderTracker;
use crate::types::BazaarFlipRecommendation;

/// One pick per this long.
const PICK_EVERY: Duration = Duration::from_secs(300);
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
/// Smallest expected profit times [`fill_chance`].
const MIN_PICK_SCORE: f64 = 150_000.0;
/// Buy slots own picks leave free for Coflnet's recommendations, on top of
/// those reserved for sell offers.
pub const SPARE_SLOTS: usize = 2;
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
}

impl Pick {
    /// What the pick is ranked by.
    fn score(&self) -> f64 {
        self.expected_profit * self.fill
    }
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

/// What an order looks like when it is placed, for the log: expected profit,
/// chance to fill, net margins. Empty without an offer to undercut. An order
/// that is tried again after an AH buy logs it again.
pub fn outlook(q: MarketQuote, median_spread: Option<f64>, price: f64, amount: u64, tax_percent: f64) -> String {
    if q.best_ask <= 0.1 || price <= 0.0 {
        return String::new();
    }
    // As in the buy gate: from this order's own price, which may be over the
    // top bid.
    let now = (q.best_ask - 0.1) * (1.0 - tax_percent / 100.0) / price - 1.0;
    let median = median_spread.map(|m| net_margin(m, tax_percent));
    format!(
        ": expected {:+.0}k at {:.0}% fill, net margin {:.1}% now, {} in 24 h",
        expected_profit(price, amount, now, median) / 1e3,
        fill_chance(q.instasells_per_hour(), amount) * 100.0,
        now * 100.0,
        median.map_or_else(|| "?".to_string(), |m| format!("{:.1}%", m * 100.0)),
    )
}

/// What the live gates and the rule say to a product, None when it is not
/// bought. The product needs a day's median margin (at least an hour of
/// history): without it one wide minute would win.
fn judge(
    tag: &str,
    q: MarketQuote,
    median_mid: Option<f64>,
    median_spread: f64,
    cfg: &BuyGateConfig,
) -> Option<Pick> {
    let bid = q.best_bid + 0.1;
    let book = tag.starts_with("ENCHANTMENT_");
    // Sized on the slower side of the book: what is bought must sell too.
    let by_flow = (q.instasells_per_hour().min(q.instabuys_per_hour()) * cfg.volume_share).floor();
    let max_units = (by_flow as u64).clamp(1, if book { MAX_BOOKS } else { MAX_UNITS });
    let decision = decide_buy(
        tag,
        Some(tag),
        bid,
        1,
        Some(q),
        median_mid,
        Some(median_spread),
        Exposure::default(),
        max_units,
        cfg,
    );
    let BuyDecision::Buy { price_per_unit, amount } = decision else {
        return None;
    };
    let net_now = net_margin(q.spread_ratio()?, cfg.tax_percent);
    let net_median = net_margin(median_spread, cfg.tax_percent);
    Some(Pick {
        tag: tag.to_string(),
        price: price_per_unit,
        amount,
        expected_profit: expected_profit(price_per_unit, amount, net_now, Some(net_median)),
        fill: fill_chance(q.instasells_per_hour(), amount),
        net_now,
        net_median,
    })
}

/// Everything the rule would order now, best first. `medians` gives a
/// product's 24 h median mid and spread; it is only asked for products that
/// pass the cheap checks.
pub fn pick(
    quotes: &HashMap<String, MarketQuote>,
    medians: impl Fn(&str) -> (Option<f64>, Option<f64>),
    excluded: &HashSet<String>,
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
            let (mid, spread) = medians(tag);
            judge(tag, *q, mid, spread?, cfg)
        })
        .filter(|p| p.expected_profit >= MIN_PICK_PROFIT && p.score() >= MIN_PICK_SCORE)
        .collect();
    picks.sort_by(|a, b| {
        b.score()
            .total_cmp(&a.score())
            .then_with(|| a.tag.cmp(&b.tag))
    });
    picks
}

/// Units traded between two reads of a 7-day counter.
fn traded(before: f64, now: f64) -> f64 {
    (now - before).max(0.0)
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
                let top = |q: &MarketQuote| q.best_bid <= self.pick.price + EPS;
                let share = (f64::from(top(&last)) + f64::from(top(&q))) / 2.0;
                self.on_top += u32::from(top(&q));
                self.filled += BUY_FLOW_SHARE * share * traded(last.sell_moving_week, q.sell_moving_week);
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

    fn resting(&self, now: Instant) -> impl Iterator<Item = &String> {
        self.items
            .iter()
            .filter(move |(_, (at, misses))| {
                let rest = if *misses >= MAX_MISSES { MISSED_REST } else { REPICK_AFTER };
                now.saturating_duration_since(*at) < rest
            })
            .map(|(tag, _)| tag)
    }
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
    }
}

/// Background loop: after each market refresh (once a minute, never inside the
/// AH flip window) follow the paper orders, and every 5 minutes log a new
/// pick, or with `buy` send it there to be bought. `buy_block` = why the bot
/// could not place a buy right now, if so; a pick to be bought then waits for
/// the next refresh. The paper orders are lost with a restart; those lines
/// are then missing.
pub async fn run(
    cfg: BuyGateConfig,
    tracker: std::sync::Arc<BazaarOrderTracker>,
    buy_block: impl Fn() -> Option<&'static str>,
    buy: Option<BuySender>,
) {
    use crate::bazaar_cleanup as cleanup;
    use std::sync::atomic::Ordering;
    let mut papers: Vec<Paper> = Vec::new();
    let mut last_fetch: Option<Instant> = None;
    let mut last_pick: Option<Instant> = None;
    let mut sent = Sent::default();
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
        papers.retain_mut(|p| {
            let Some(q) = quotes.get(&p.pick.tag) else { return true };
            let Some(o) = p.step(*q, now, cfg.tax_percent) else { return true };
            info!("[BzPicker] {}", describe(&o, &p.pick));
            !p.done(&o)
        });
        if last_pick.is_some_and(|t| t.elapsed() < PICK_EVERY) {
            continue;
        }
        let mut excluded = exposed_tags(&tracker);
        sent.seen(&excluded);
        if buy.is_some() {
            if let Some(why) = buy_block() {
                debug!("[BzPicker] No own buy now: {}", why);
                continue;
            }
            excluded.extend(sent.resting(Instant::now()).cloned());
        }
        excluded.extend(papers.iter().map(|p| p.pick.tag.clone()));
        let picks = pick(
            &quotes,
            |t| (market::median_mid_24h(t), market::median_spread_24h(t)),
            &excluded,
            &cfg,
        );
        if let Some(tx) = &buy {
            // Only what the bazaar search will find under its name, and not
            // what the gate blocks for a day for lack of a way out.
            let Some((best, name)) = picks.iter().find_map(|p| {
                let name = market::display_name(&p.tag)?;
                (!crate::bazaar_gates::is_no_exit(&name)).then_some((p, name))
            }) else {
                debug!("[BzPicker] Nothing to pick");
                continue;
            };
            last_pick = Some(Instant::now());
            sent.note(&best.tag, Instant::now());
            info!(
                "[BzPicker] OWN BUY {} ({}) x{} @ {:.1} ({:.2}M): expected {:+.0}k at {:.0}% fill, net margin {:.1}% now, {:.1}% in 24 h; best of {}",
                best.tag,
                name,
                best.amount,
                best.price,
                best.price * best.amount as f64 / 1e6,
                best.expected_profit / 1e3,
                best.fill * 100.0,
                best.net_now * 100.0,
                best.net_median * 100.0,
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
pub fn start(
    own_picks: &str,
    cfg: BuyGateConfig,
    tracker: std::sync::Arc<BazaarOrderTracker>,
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
            tokio::spawn(run(cfg, tracker, buy_block, None));
        }
        Mode::On => {
            info!("[BzPicker] Own bazaar picks: on, one buy order per 5 min while order slots are free");
            tokio::spawn(run(cfg, tracker, buy_block, Some(buy)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(bid: f64, ask: f64, sells: f64, buys: f64) -> MarketQuote {
        MarketQuote { best_bid: bid, best_ask: ask, sell_moving_week: sells, buy_moving_week: buys }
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
            "NEW" => (None, None), // under an hour of history
            "SPIKE" => (Some(105_000.0), Some(1.05)),
            t if t.starts_with("ENCH") => (Some(9_450_000.0), Some(1.1)),
            "RARE" => (Some(15_000_000.0), Some(1.14)),
            _ => (Some(105_000.0), Some(1.1)),
        };
        let excluded: HashSet<String> = ["HELD".to_string()].into_iter().collect();
        let picks = pick(&quotes, medians, &excluded, &cfg);
        let got: Vec<(&str, u64)> = picks.iter().map(|p| (p.tag.as_str(), p.amount)).collect();
        // The book sells 100 times an hour: 55% fill against 50% for the stacks.
        assert_eq!(
            got,
            vec![("BEST", 128), ("GOOD", 100), ("ENCHANTMENT_ULTIMATE_LEGION_5", 1)],
            "RARE: 1.8M x 2.5% fill is under the minimum score"
        );
        assert!((picks[1].expected_profit - 876_250.0).abs() < 100.0, "{}", picks[1].expected_profit);
        assert_eq!(picks[1].price, 100_000.0);
    }

    fn paper(amount: u64) -> Paper {
        let pick = Pick { tag: "X".into(), price: 100_000.0, amount, expected_profit: 1e6, fill: 0.5, net_now: 0.0876, net_median: 0.0876 };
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
    fn own_buys_rest_and_unknown_names_are_left_alone() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let resting = |s: &Sent, t| s.resting(t).cloned().collect::<Vec<_>>();
        let mut s = Sent::default();
        s.note("A", t0);
        assert_eq!(resting(&s, at(599)), ["A"]);
        s.seen(&HashSet::from(["A".to_string()]));
        assert!(resting(&s, at(601)).is_empty());
        // Sent twice more without ever becoming an order.
        s.note("A", at(700));
        assert!(resting(&s, at(1_400)).is_empty());
        s.note("A", at(1_400));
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
        let line = outlook(q, Some(1.05), 1_000.0, 100, 1.125);
        assert!(line.starts_with(": expected +4k at "), "{line}");
        assert!(line.contains("net margin 8.8% now, 3.8% in 24 h"), "{line}");
        assert!(outlook(q, None, 1_000.0, 100, 1.125).ends_with("? in 24 h"));
    }

    #[test]
    fn modes() {
        assert_eq!(parse_mode("log"), (Mode::Log, None));
        assert_eq!(parse_mode(" OFF "), (Mode::Off, None));
        assert_eq!(parse_mode("on"), (Mode::On, None));
        assert!(matches!(parse_mode("yes please"), (Mode::Off, Some(_))));
    }
}
