//! Goods the bot collects in its own buy orders and sells later.
//!
//! Some goods get dearer at a known time: dungeon loot rose within hours of every
//! start of the mayor Aatrox in 2026 (n=7, /root/backtest/mayor1226/PLAN.md). The
//! file `bazaar_stock.json` next to the program lists such goods; it is read again
//! whenever it changes, so a plan needs no restart. Without the file, or with an
//! empty list, nothing here does anything.
//!
//! - **Buying** (`buy_from` to `buy_until`): big buy orders at the top of the book,
//!   right over the best bid or, with `under_offer`, right under the lowest offer
//!   ([`next_step`]). What fills stays in the order: an order holds up to 256
//!   units of goods that don't stack, takes one order slot and no inventory room,
//!   and goes on filling in rest breaks. One that was outbid while nearly empty
//!   (under `keep_from` units) comes down and goes back up on top. Its few units
//!   wait in the inventory ([`for_later`]); what doesn't stack is sold at once.
//! - **Holding** (until `sell_from`): nobody claims or cancels these orders, not the
//!   order visits, not the login cleanup, not the pass before a break
//!   ([`leaves_order`], [`note_window`]). Other buys of the good are refused.
//! - **Selling** (from `sell_from` on): the orders are claimed bit by bit, the
//!   emptiest first, because its open rest can only be cancelled then. A claim
//!   hands out what fits into the inventory, the rest stays in the order (4 of 4
//!   claims without enough room, December 2026). That part goes on offer like any
//!   other goods in the inventory, and the next claim waits until fewer than
//!   `offers` sell offers of the good are open and an order slot is free: other
//!   buys leave one ([`to_claim`]).
//!
//! What is open and filled comes from the orders window alone, so a restart loses
//! nothing. All log lines start with `[BzStock]`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Utc};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use serde::Deserialize;
use tracing::{info, warn};

use crate::bazaar_cleanup as cleanup;
use crate::bazaar_market as market;
use crate::bazaar_night::{good_key, ShownBuy};
use crate::bazaar_tracker::{BazaarOrderTracker, BAZAAR_BUY_MIN_FREE_SLOTS, BAZAAR_ORDER_LIMIT};
use crate::state::CommandQueue;
use crate::types::CommandType;

const PLAN_FILE: &str = "bazaar_stock.json";
/// Copy of the last plan that could be read, for a restart after a typo.
const LAST_GOOD: &str = "bazaar_stock.last.json";
/// The bot looks at the plan this often.
const STEP: Duration = Duration::from_secs(10);
/// The next order goes up once the best one of ours has been outbid for this
/// long. Orders in front are small and mostly gone within minutes.
const REBID_AFTER: Duration = Duration::from_secs(10 * 60);
/// Default of [`Good::keep_from`]. On the quotes of 12-22 to 12-26 it brought 150
/// instead of 35 Swarm I in two orders (mayor1226/PLAN.md).
const KEEP_FROM: u64 = 20;
/// Quotes older than this are not traded on, as in the buy gate.
const QUOTES_MAX_AGE: Duration = Duration::from_secs(300);
/// Nothing is ordered on a read of the orders window older than this.
const READ_MAX_AGE: Duration = Duration::from_secs(300);
/// No order comes down on a read older than this: it may have filled since.
const TAKE_DOWN_READ_AGE: Duration = Duration::from_secs(30);
/// An order can go up this long after its command is done ("Submitting buy
/// order..." was once 6.3 s behind). Only a later read of the window counts.
const ORDER_SETTLES: Duration = Duration::from_secs(12);
/// An order that could not start within this time is not sent any more.
const ORDER_MAX: Duration = Duration::from_secs(45);
/// Visits to take one order down: the first only claims what it holds, one may
/// be cut short by an AH buy.
const TAKE_DOWN_TRIES: usize = 3;
/// After this many orders in a row that didn't go up the good rests.
const MAX_FAILED: u32 = 3;
const REST_AFTER_FAILED: Duration = Duration::from_secs(30 * 60);
/// The good rests this long when an order could not be taken down.
const REST_AFTER_TAKE_DOWN: Duration = Duration::from_secs(120);
/// Price differences under this are float noise.
const EPS: f64 = 0.05;

// ── The plan ────────────────────────────────────────────────────────────────

/// One good of the plan.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Good {
    /// Product id.
    pub tag: String,
    /// The name exactly as the bazaar shows it ("Swarm I"): it is searched by.
    pub name: String,
    /// Units to collect. Orders still open can fill beyond that, up to `orders`
    /// times `order_units` in all.
    pub units: u64,
    /// Units per order: 256 is Hypixel's limit for goods that don't stack.
    pub order_units: u64,
    /// Most orders at the same time, each takes an order slot.
    #[serde(default = "default_orders")]
    pub orders: usize,
    /// No order above this price per unit.
    pub max_price: f64,
    /// Bid right under the lowest offer instead of right over the best bid: for a
    /// good with a small spread whose best bid is passed within a minute. Swarm I
    /// got 2 of the 750 units sold in two hours that way (2026-12-26).
    #[serde(default)]
    pub under_offer: bool,
    pub buy_from: DateTime<Utc>,
    pub buy_until: DateTime<Utc>,
    pub sell_from: DateTime<Utc>,
    /// Sell offers open at the same time.
    #[serde(default = "default_offers")]
    pub offers: usize,
    /// An outbid order with fewer units than this is replaced, one with more stays
    /// and the next one opens. 1 for dear goods: each new order counts in full
    /// against the daily limit (30 Magma Urchins are 0.4B; replayed on 2026-12-26
    /// two orders of them took 0.8B of it instead of 3.3B).
    #[serde(default = "default_keep_from")]
    pub keep_from: u64,
}

fn default_orders() -> usize {
    3
}

fn default_offers() -> usize {
    2
}

fn default_keep_from() -> u64 {
    KEEP_FROM
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// The first ones are served first.
    pub goods: Vec<Good>,
    /// Coins that stay in the purse.
    #[serde(default = "default_keep_purse")]
    pub keep_purse: u64,
}

fn default_keep_purse() -> u64 {
    1_000_000_000
}

impl Plan {
    const EMPTY: Plan = Plan { goods: Vec::new(), keep_purse: 0 };

    fn parse(json: &str) -> Result<Self, String> {
        let mut plan: Plan = serde_json::from_str(json).map_err(|e| e.to_string())?;
        for g in &mut plan.goods {
            if g.tag.is_empty() || good_key(&g.name).is_empty() {
                return Err("a good without a tag or name".into());
            }
            if [g.order_units, g.orders as u64, g.offers as u64, g.keep_from].contains(&0) || !(g.max_price > 0.0) {
                return Err(format!("{}: order_units, orders, offers, keep_from, max_price must be above 0", g.tag));
            }
            // "Sell now" with only sell_from changed: the buying ends then too.
            g.buy_until = g.buy_until.min(g.sell_from);
            if g.buy_from > g.buy_until {
                return Err(format!("{}: buy_from must come before buy_until and sell_from", g.tag));
            }
        }
        Ok(plan)
    }

    /// The good with this bazaar name once its time has begun.
    fn active(&self, name: &str, now: DateTime<Utc>) -> Option<&Good> {
        let key = good_key(name);
        self.goods.iter().find(|g| now >= g.buy_from && good_key(&g.name) == key)
    }

    /// See the function of this name.
    fn for_later(&self, name: &str, tag: Option<&str>, now: DateTime<Utc>) -> bool {
        self.active(name, now).is_some_and(|g| {
            now < g.sell_from && !crate::utils::is_unstackable_item(&g.name, tag.or(Some(&g.tag)))
        })
    }
}

static PLAN: Lazy<RwLock<Plan>> = Lazy::new(|| RwLock::new(Plan::EMPTY));

fn plan_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(PLAN_FILE))
}

/// Read the plan if the file has changed. No file means no plan. One that can't
/// be read keeps the plan before it, after a restart the copy of that: a typo
/// must not sell everything.
pub fn reload() {
    static READ: Lazy<Mutex<Option<SystemTime>>> = Lazy::new(|| Mutex::new(None));
    let Some(path) = plan_path() else { return };
    let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let mut read = READ.lock();
    if *read == changed {
        return;
    }
    *read = changed;
    let copy = path.with_file_name(LAST_GOOD);
    if changed.is_none() {
        info!("[BzStock] {} is gone: no goods are held any more", PLAN_FILE);
        // Withdrawn: a typo in the next plan must not bring it back.
        let _ = std::fs::remove_file(&copy);
        *PLAN.write() = Plan::EMPTY;
        return;
    }
    let load = |path: &std::path::Path| -> Result<(String, Plan), String> {
        let json = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let plan = Plan::parse(&json)?;
        Ok((json, plan))
    };
    let plan = match load(&path) {
        Ok((json, plan)) => {
            if let Err(e) = std::fs::write(&copy, json) {
                warn!("[BzStock] Could not write {}: {}", LAST_GOOD, e);
            }
            plan
        }
        Err(e) if PLAN.read().goods.is_empty() => {
            warn!("[BzStock] {} is unreadable ({}), using the last good copy", PLAN_FILE, e);
            load(&copy).map_or(Plan::EMPTY, |(_, plan)| plan)
        }
        Err(e) => {
            warn!("[BzStock] {} is unreadable ({}), the plan before it stays", PLAN_FILE, e);
            return;
        }
    };
    for g in &plan.goods {
        info!(
            "[BzStock] Plan: {} ({}) {} units in up to {} orders at {:.1} at most, buy {} to {}, sell from {}",
            g.name,
            g.tag,
            g.units,
            g.orders,
            g.max_price,
            g.buy_from.format("%m-%d %H:%M"),
            g.buy_until.format("%m-%d %H:%M"),
            g.sell_from.format("%m-%d %H:%M"),
        );
    }
    *PLAN.write() = plan;
}

// ── What the orders window shows ────────────────────────────────────────────

/// The last read of the orders window.
#[derive(Default)]
struct Seen {
    at: Option<Instant>,
    buys: Vec<ShownBuy>,
    /// Free inventory slots at that time.
    free_slots: usize,
}

static SEEN: Lazy<Mutex<Seen>> = Lazy::new(Default::default);

impl Seen {
    fn of(&self, g: &Good) -> Vec<ShownBuy> {
        let key = good_key(&g.name);
        self.buys.iter().filter(|b| good_key(&b.name) == key).cloned().collect()
    }
}

/// Whether an order of the good stays as it is. Empty after the buying time it
/// is an ordinary order, cancelled like any other.
fn stays(g: &Good, claimable: bool, now: DateTime<Utc>) -> bool {
    now < g.buy_until || claimable
}

/// The slots of the BUY orders nobody may touch in this visit of the window.
/// `room` = a claim is possible now: its goods fill the inventory and must find
/// a free order slot for their offer.
fn untouchable(
    plan: &Plan,
    buys: &[ShownBuy],
    sells: &[String],
    room: bool,
    now: DateTime<Utc>,
) -> Vec<usize> {
    let held = |b: &&ShownBuy| {
        plan.active(&b.name, now).is_some_and(|g| stays(g, b.claimable, now))
    };
    let mut slots: Vec<usize> = buys.iter().filter(held).map(|b| b.slot).collect();
    for g in plan.goods.iter().filter(|g| room && now >= g.sell_from) {
        let key = good_key(&g.name);
        if sells.iter().filter(|s| good_key(s) == key).count() >= g.offers {
            continue;
        }
        // The emptiest first: once it holds nothing its open rest is cancelled.
        // Until then that rest would fill if the price falls.
        let of_good = buys.iter().filter(|b| b.claimable && good_key(&b.name) == key);
        if let Some(b) = of_good.min_by_key(|b| (b.filled >= b.units, b.filled)) {
            slots.retain(|slot| *slot != b.slot);
        }
    }
    slots
}

/// The orders window shows these orders (called for every read that shows any).
/// Returns the slots of the BUY orders to leave alone: neither claimed nor
/// cancelled.
pub fn note_window(buys: &[ShownBuy], sells: &[(String, f64)], free_slots: usize) -> Vec<usize> {
    *SEEN.lock() = Seen { at: Some(Instant::now()), buys: buys.to_vec(), free_slots };
    let plan = PLAN.read();
    if plan.goods.is_empty() {
        return Vec::new();
    }
    let sells: Vec<String> = sells.iter().map(|(name, _)| name.clone()).collect();
    // The login cleanup and the pass before a break have no time for goods that
    // wait safely in their order.
    let room = !cleanup::is_active()
        && !cleanup::PRE_BREAK.load(Ordering::Relaxed)
        && free_slots >= usize::from(BAZAAR_BUY_MIN_FREE_SLOTS)
        && buys.len() + sells.len() < BAZAAR_ORDER_LIMIT.load(Ordering::Relaxed);
    untouchable(&plan, buys, &sells, room, Utc::now())
}

/// Whether a good is being collected, or some of it still waits in its orders.
fn unfinished(g: &Good, seen: &Seen, now: DateTime<Utc>) -> bool {
    now >= g.buy_from && (now < g.sell_from || seen.of(g).iter().any(|b| b.claimable))
}

/// Whether nobody else buys this good and its BUY orders are not for others to
/// cancel: it is being collected, or its goods wait in the orders to be sold bit
/// by bit.
pub fn leaves_alone(name: &str) -> bool {
    let plan = PLAN.read();
    let now = Utc::now();
    plan.active(name, now).is_some_and(|g| unfinished(g, &SEEN.lock(), now))
}

/// Whether this very BUY order stays up (before a break, in the login cleanup).
pub fn leaves_order(name: &str, price: f64, units: u64) -> bool {
    let plan = PLAN.read();
    let now = Utc::now();
    plan.active(name, now).is_some_and(|g| {
        let claimable = SEEN
            .lock()
            .of(g)
            .iter()
            .any(|b| b.claimable && b.units == units && (b.price - price).abs() < EPS);
        stays(g, claimable, now)
    })
}

/// Whether the good's time to be sold has come: also a partly filled order is
/// then claimed without the usual wait for more of it.
pub fn sells_now(name: &str) -> bool {
    let now = Utc::now();
    PLAN.read().active(name, now).is_some_and(|g| now >= g.sell_from)
}

/// Goods to be sold now that still lie in their orders, by `good_key`. They are
/// claimed only while an order slot is free for their offer ([`note_window`]), so
/// buys leave one (`bazaar_sell_hold::lots_waiting`). `offered` = the goods of our
/// sell offers, one entry each.
pub fn to_claim(offered: &[String]) -> Vec<String> {
    let (plan, seen, now) = (PLAN.read(), SEEN.lock(), Utc::now());
    let mut keys = Vec::new();
    for g in plan.goods.iter().filter(|g| now >= g.sell_from) {
        let key = good_key(&g.name);
        let offers = offered.iter().filter(|o| **o == key).count();
        if offers < g.offers && seen.of(g).iter().any(|b| b.claimable) {
            keys.push(key);
        }
    }
    keys
}

/// Whether units of this good in the inventory stay there because it is being
/// collected and its time to be sold has not come: what an order handed out when
/// it came down. In the dip after a festival they went back on offer at the low
/// price they were bought for. Goods that don't stack are sold like any others,
/// each would take an inventory slot.
pub fn for_later(name: &str, tag: Option<&str>) -> bool {
    PLAN.read().for_later(name, tag, Utc::now())
}

/// Whether the plan has this product id. Its goods are never sold instantly.
pub fn holds(tag: &str) -> bool {
    PLAN.read().goods.iter().any(|g| g.tag == tag)
}

/// Product ids of all goods that [`leaves_alone`] speaks for.
pub fn tags() -> Vec<String> {
    let (plan, seen, now) = (PLAN.read(), SEEN.lock(), Utc::now());
    plan.goods.iter().filter(|g| unfinished(g, &seen, now)).map(|g| g.tag.clone()).collect()
}

// ── Buying ──────────────────────────────────────────────────────────────────

/// Goods that need an order slot now. Other buys leave that many free
/// (`BazaarOrderTracker::buy_block_reason`).
static SLOTS_WANTED: AtomicUsize = AtomicUsize::new(0);

pub fn slots_wanted() -> usize {
    SLOTS_WANTED.load(Ordering::Relaxed)
}

/// Whether one of these orders can still fill and is the best bid.
fn on_top(orders: &[ShownBuy], best_bid: f64) -> bool {
    orders.iter().any(|o| o.filled < o.units && o.price >= best_bid - EPS)
}

/// What a good needs now.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// One more order: units and price.
    Order(u64, f64),
    /// This one comes down, so that it can go back up on top.
    TakeDown(ShownBuy),
}

/// Whether the coins above the plan's floor (`purse`) and what is left of the
/// daily bazaar limit are enough for a step.
fn affordable(step: &Step, purse: f64) -> bool {
    let (coins, purse) = match step {
        Step::Order(units, price) => (*units as f64 * price, purse),
        // What comes back pays for the next order; the limit counts both.
        Step::TakeDown(o) => (o.units as f64 * o.price, f64::MAX),
    };
    purse >= coins && crate::bazaar_limit::has_room_for(coins)
}

/// Units of a good that are out of their order and not sold yet. They wait too
/// ([`for_later`]), so they count towards the planned ones.
fn held_back(g: &Good) -> u64 {
    if crate::utils::is_unstackable_item(&g.name, Some(&g.tag)) {
        return 0;
    }
    crate::bazaar_ledger::held_units(&g.name)
}

/// The next step for a good, if any. `orders` are its orders in the window, `held`
/// its units outside of them ([`held_back`]), `outbid_for` how long none of the
/// orders has been the best bid.
fn next_step(
    g: &Good,
    orders: &[ShownBuy],
    held: u64,
    (best_bid, best_ask): (f64, f64),
    outbid_for: Duration,
) -> Option<Step> {
    let tick = |price: f64| (price * 10.0).round() / 10.0;
    let (mut price, mut step) = (tick(best_bid + 0.1), 0.1);
    // Who wants to pass a bid right under the lowest offer has to buy the offers.
    let under = tick((best_ask - 0.1).min(g.max_price));
    if g.under_offer && under > price {
        (price, step) = (under, -0.1);
    }
    // Never at the price of another own order, for example a full one: a click
    // meant for one of them would empty the other.
    while orders.iter().any(|o| (o.price - price).abs() < EPS) {
        price = tick(price + step);
    }
    let filled: u64 = orders.iter().map(|o| o.filled).sum();
    let units = g.units.saturating_sub(filled + held).min(g.order_units);
    if best_bid <= 0.0 || price > g.max_price || units == 0 || on_top(orders, best_bid) {
        return None;
    }
    let mut open = orders.iter().filter(|o| o.filled < o.units).peekable();
    if open.peek().is_some() && outbid_for < REBID_AFTER {
        return None;
    }
    if let Some(o) = open.find(|o| o.filled < g.keep_from) {
        return Some(Step::TakeDown(o.clone()));
    }
    (orders.len() < g.orders).then_some(Step::Order(units, price))
}

/// What the loop remembers of a good.
#[derive(Default)]
struct Progress {
    outbid_since: Option<Instant>,
    /// When the last order command ended, and how many orders there were before.
    tried: Option<(Instant, usize)>,
    failed: u32,
    rest_until: Option<Instant>,
}

impl Progress {
    /// Whether the window has been read since the last try, so that an order
    /// that went up is known. Counts the tries that came to nothing.
    fn caught_up(&mut self, read_at: Instant, orders: usize) -> bool {
        let Some((tried_at, before)) = self.tried else { return true };
        if read_at < tried_at + ORDER_SETTLES {
            return false;
        }
        self.tried = None;
        if orders > before {
            self.failed = 0;
            // The new one may have been outbid before this read: its time counts
            // from now, not from when the one before it was outbid.
            self.outbid_since = self.outbid_since.map(|t| t.max(tried_at));
        } else {
            self.failed += 1;
            if self.failed >= MAX_FAILED {
                self.failed = 0;
                self.rest_until = Some(Instant::now() + REST_AFTER_FAILED);
            }
        }
        true
    }

    fn resting(&self) -> bool {
        self.rest_until.is_some_and(|t| Instant::now() < t)
    }
}

/// What the loop needs from the running bot.
pub struct Context {
    pub queue: CommandQueue,
    pub tracker: Arc<BazaarOrderTracker>,
    pub purse: Box<dyn Fn() -> Option<u64> + Send + Sync>,
    /// The bazaar is paused for AH flips: the queue would drop a buy.
    pub in_ah_window: Box<dyn Fn() -> bool + Send + Sync>,
    /// A limit Hypixel has named in chat keeps every buy from going up.
    pub at_limit: Box<dyn Fn() -> bool + Send + Sync>,
}

/// Background loop for the plan, started once per process.
pub async fn run(ctx: Context) {
    let mut progress: HashMap<String, Progress> = HashMap::new();
    let mut last_report: Option<Instant> = None;
    loop {
        tokio::time::sleep(STEP).await;
        reload();
        let plan = PLAN.read().clone();
        if plan.goods.is_empty() {
            SLOTS_WANTED.store(0, Ordering::Relaxed);
            continue;
        }
        if !cleanup::IN_GAME.load(Ordering::Relaxed)
            || !cleanup::BAZAAR_FLIPS_ON.load(Ordering::Relaxed)
            || cleanup::PRE_BREAK.load(Ordering::Relaxed)
        {
            continue;
        }
        let now = Utc::now();
        if last_report.is_none_or(|t| t.elapsed() > Duration::from_secs(600)) && report(&plan, now) {
            last_report = Some(Instant::now());
        }
        let mut steps = next_steps(&plan, &mut progress, now);
        let purse = (ctx.purse)().unwrap_or(0) as f64 - plan.keep_purse as f64;
        steps.retain(|(_, step)| affordable(step, purse));
        SLOTS_WANTED.store(steps.len(), Ordering::Relaxed);
        // Started now, a command must not run into the AH flip window: the queue
        // drops it there.
        if cleanup::is_active()
            || crate::stealth::micro_pause_active()
            || crate::stealth::countdown_due_now()
            || (ctx.in_ah_window)()
            || !ctx.queue.is_empty()
            || (ctx.at_limit)()
        {
            continue;
        }
        let limit = BAZAAR_ORDER_LIMIT.load(Ordering::Relaxed);
        let free_slot = ctx.tracker.order_count() + ctx.tracker.slots_for_sells() < limit;
        // One at a time, the next one with fresh numbers.
        let next = steps.into_iter().find(|(_, s)| free_slot || matches!(s, Step::TakeDown(_)));
        let Some((g, step)) = next else { continue };
        let p = progress.entry(g.tag.clone()).or_default();
        match step {
            Step::Order(units, price) => {
                let before = SEEN.lock().of(g).len();
                info!(
                    "[BzStock] ORDER {} ({}) x{} @ {:.1} ({:.1}M), order {} of the good",
                    g.name,
                    g.tag,
                    units,
                    price,
                    units as f64 * price / 1e6,
                    before + 1
                );
                let cmd = CommandType::BazaarBuyOrder {
                    item_name: g.name.clone(),
                    item_tag: Some(g.tag.clone()),
                    amount: units,
                    price_per_unit: price,
                };
                cleanup::run_cmd_or_drop(&ctx.queue, cmd, ORDER_MAX).await;
                p.tried = Some((Instant::now(), before));
            }
            Step::TakeDown(order) => {
                info!(
                    "[BzStock] {} x{} @ {:.1} was outbid with {} unit(s) in it: down and back up on top",
                    g.name, order.units, order.price, order.filled
                );
                if take_down(&ctx, &order).await {
                    SEEN.lock().buys.retain(|b| !same_order(b, &order));
                } else {
                    warn!("[BzStock] {} was not cancelled, next try in 2 min", g.name);
                    p.rest_until = Some(Instant::now() + REST_AFTER_TAKE_DOWN);
                }
            }
        }
    }
}

fn same_order(a: &ShownBuy, b: &ShownBuy) -> bool {
    good_key(&a.name) == good_key(&b.name) && a.units == b.units && (a.price - b.price).abs() < EPS
}

/// Claim what an order holds and cancel it. True once Hypixel has confirmed it.
async fn take_down(ctx: &Context, order: &ShownBuy) -> bool {
    for _ in 0..TAKE_DOWN_TRIES {
        if (ctx.in_ah_window)() || cleanup::PRE_BREAK.load(Ordering::Relaxed) {
            break;
        }
        ctx.tracker.mark_cancelling(&order.name, true);
        if cleanup::cancel_order(&ctx.queue, &order.name, true, order.price, ORDER_MAX).await {
            return true;
        }
    }
    false
}

/// The steps the plan needs now, in the plan's order.
fn next_steps<'a>(
    plan: &'a Plan,
    progress: &mut HashMap<String, Progress>,
    now: DateTime<Utc>,
) -> Vec<(&'a Good, Step)> {
    let seen = SEEN.lock();
    let Some(read_at) = seen.at.filter(|t| t.elapsed() < READ_MAX_AGE) else {
        return Vec::new();
    };
    if market::age().is_none_or(|a| a > QUOTES_MAX_AGE) {
        return Vec::new();
    }
    let mut steps = Vec::new();
    for g in plan.goods.iter().filter(|g| now >= g.buy_from && now < g.buy_until) {
        let Some(q) = market::quote_by_tag(&g.tag) else { continue };
        let orders = seen.of(g);
        let p = progress.entry(g.tag.clone()).or_default();
        if on_top(&orders, q.best_bid) {
            p.outbid_since = None;
        } else {
            p.outbid_since.get_or_insert_with(Instant::now);
        }
        let was_resting = p.resting();
        if !p.caught_up(read_at, orders.len()) || p.resting() {
            if p.resting() && !was_resting {
                warn!("[BzStock] {} orders for {} in a row did not go up, next try in 30 min", MAX_FAILED, g.name);
            }
            continue;
        }
        let outbid_for = p.outbid_since.map(|t| t.elapsed()).unwrap_or_default();
        let quotes = (q.best_bid, q.best_ask);
        let Some(step) = next_step(g, &orders, held_back(g), quotes, outbid_for) else { continue };
        if let Step::TakeDown(o) = &step {
            // The click hands out what the order holds.
            let room = cleanup::refund_needs(&g.name, Some(&g.tag), o.filled);
            if room > seen.free_slots as u64 || read_at.elapsed() > TAKE_DOWN_READ_AGE {
                continue;
            }
        }
        steps.push((g, step));
    }
    steps
}

/// Log how far each good is. False when the window has not been read yet.
fn report(plan: &Plan, now: DateTime<Utc>) -> bool {
    let seen = SEEN.lock();
    if seen.at.is_none() {
        return false;
    }
    for g in plan.goods.iter().filter(|g| now >= g.buy_from) {
        let orders = seen.of(g);
        let filled: u64 = orders.iter().map(|o| o.filled).sum();
        let coins: f64 = orders.iter().map(|o| o.filled as f64 * o.price).sum();
        let (bid, ask) = market::quote_by_tag(&g.tag).map_or((0.0, 0.0), |q| (q.best_bid, q.best_ask));
        let held = match held_back(g) {
            0 => String::new(),
            n => format!(", {n} more waiting outside"),
        };
        info!(
            "[BzStock] {}: {} of {} ordered units filled in {} order(s), {:.1}M paid{}; market {:.1} / {:.1}",
            g.name,
            filled,
            orders.iter().map(|o| o.units).sum::<u64>(),
            orders.len(),
            coins / 1e6,
            held,
            bid,
            ask
        );
    }
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// For the tests of other modules: this good has been collected, 100 units lie
    /// in an order. It is sold from `hours` after now on, two offers at a time.
    pub(crate) fn collected(tag: &str, name: &str, hours: i64) {
        let at = |h: i64| Utc::now() + chrono::Duration::hours(h);
        PLAN.write().goods.push(Good {
            tag: tag.into(),
            name: name.into(),
            buy_from: at(hours - 3),
            buy_until: at(hours - 2),
            sell_from: at(hours),
            ..Plan::parse(BOOKS).unwrap().goods.remove(0)
        });
        SEEN.lock().buys.push(shown(9, name, 1_000.0, 100, 256));
    }

    const BOOKS: &str = r#"{"goods": [
        {"tag": "FUMING_POTATO_BOOK", "name": "Fuming Potato Book", "units": 600, "order_units": 256,
         "orders": 4, "max_price": 1400000, "buy_from": "2026-12-26T10:00:00Z", "buy_until": "2026-12-26T19:30:00Z",
         "sell_from": "2026-12-26T21:00:00Z"},
        {"tag": "ENCHANTMENT_ULTIMATE_SWARM_1", "name": "Ultimate Swarm I", "units": 256, "order_units": 256,
         "max_price": 850000, "buy_from": "2026-12-26T10:00:00Z", "buy_until": "2026-12-26T19:30:00Z",
         "sell_from": "2026-12-27T10:00:00Z", "offers": 1}
    ]}"#;

    fn at(hhmm: &str) -> DateTime<Utc> {
        format!("2026-12-26T{hhmm}:00Z").parse().unwrap()
    }

    fn shown(slot: usize, name: &str, price: f64, filled: u64, units: u64) -> ShownBuy {
        ShownBuy { slot, name: name.into(), price, units, filled, claimable: filled > 0 }
    }

    #[test]
    fn a_plan_is_read_and_checked() {
        let plan = Plan::parse(BOOKS).unwrap();
        assert_eq!(plan.keep_purse, 1_000_000_000);
        assert_eq!((plan.goods[0].offers, plan.goods[0].orders), (2, 4));
        assert_eq!((plan.goods[1].offers, plan.goods[1].orders), (1, 3));
        assert_eq!(Plan::parse(r#"{"goods": []}"#).unwrap().goods, []);
        // The window and Coflnet leave out "Ultimate".
        assert_eq!(plan.active("Swarm I", at("12:00")).unwrap().tag, "ENCHANTMENT_ULTIMATE_SWARM_1");
        assert!(plan.active("Fuming Potato Book", at("09:59")).is_none(), "not its time yet");
        assert!(plan.active("Hot Potato Book", at("12:00")).is_none());
        // Sold earlier than planned: the buying ends then too.
        let early = Plan::parse(&BOOKS.replace("2026-12-26T21:00:00Z", "2026-12-26T19:16:00Z")).unwrap();
        assert_eq!(early.goods[0].buy_until, at("19:16"));
        for bad in [
            "{",
            r#"{"goods": [], "keep": 1}"#,
            &BOOKS.replace("\"order_units\": 256", "\"order_units\": 0"),
            &BOOKS.replace("2026-12-26T21:00:00Z", "2026-12-26T09:00:00Z"),
            &BOOKS.replace("\"max_price\": 1400000, ", ""),
        ] {
            assert!(Plan::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn orders_follow_the_top_of_the_book_up_to_the_planned_units() {
        let g = &Plan::parse(BOOKS).unwrap().goods[0];
        let next = |orders: &[ShownBuy], bid: f64, outbid_min: u64| {
            next_step(g, orders, 0, (bid, bid * 1.03), Duration::from_secs(60 * outbid_min))
        };
        let book = |price: f64, filled: u64, units: u64| shown(9, "Fuming Potato Book", price, filled, units);
        let order = |units: u64, price: f64| Some(Step::Order(units, price));
        // The first one at once, 0.1 over the best bid, never over the limit.
        assert_eq!(next(&[], 1_325_000.0, 0), order(256, 1_325_000.1));
        assert_eq!(next(&[], 1_400_000.0, 0), None);
        assert_eq!(next(&[], 0.0, 0), None);
        // Ours is the best bid: wait, also when it is partly filled.
        let first = book(1_325_000.1, 40, 256);
        assert_eq!(next(&[first.clone()], 1_325_000.1, 0), None);
        // Outbid: another one after 10 min.
        assert_eq!(next(&[first.clone()], 1_325_100.0, 9), None);
        assert_eq!(next(&[first.clone()], 1_325_100.0, 10), order(256, 1_325_100.1));
        // A full one is followed at once, the last one only takes what is missing.
        let full = book(1_325_000.1, 256, 256);
        // Never at the same price as an order that is still there.
        assert_eq!(next(&[full.clone()], 1_325_000.0, 0), order(256, 1_325_000.2));
        let next_to_it = [full.clone(), book(1_325_000.2, 256, 256)];
        assert_eq!(next(&next_to_it, 1_325_000.0, 0), order(88, 1_325_000.3));
        assert_eq!(next(&[book(1_400_000.0, 256, 256)], 1_399_999.9, 0), None, "over the limit");
        assert_eq!(next(&[full.clone()], 1_325_100.0, 0), order(256, 1_325_100.1));
        assert_eq!(next(&[full.clone(), full.clone()], 1_325_100.0, 0), order(88, 1_325_100.1));
        assert_eq!(next(&[full.clone(), full.clone(), book(1_326_000.1, 88, 88)], 1_327_000.0, 99), None);
        // Four orders at most, however little of them has filled.
        assert_eq!(next(&vec![first.clone(); 3], 1_326_000.0, 30), order(256, 1_326_000.1));
        assert_eq!(next(&vec![first.clone(); 4], 1_326_000.0, 30), None);
        // Nearly empty and outbid: that one comes down instead of a second one
        // going up. Not above the price limit, nothing could go up after it.
        let empty = book(1_325_500.1, 19, 256);
        assert_eq!(next(&[first.clone(), empty.clone()], 1_326_000.0, 9), None);
        assert_eq!(next(&[first.clone(), empty.clone()], 1_326_000.0, 10), Some(Step::TakeDown(empty.clone())));
        assert_eq!(next(&[empty.clone()], 1_400_000.0, 99), None);
        // Down: the next one goes up right away, also with the first still open.
        assert_eq!(next(&[first], 1_326_000.0, 10), order(256, 1_326_000.1));
    }

    #[test]
    fn a_dear_good_keeps_an_order_with_a_single_unit() {
        let json = BOOKS.replace("\"max_price\": 1400000,", "\"max_price\": 1400000, \"keep_from\": 1,");
        let plan = Plan::parse(&json).unwrap();
        assert_eq!((plan.goods[0].keep_from, plan.goods[1].keep_from), (1, 20));
        assert!(Plan::parse(&json.replace("\"keep_from\": 1", "\"keep_from\": 0")).is_err());
        let next = |orders: &[ShownBuy]| {
            next_step(&plan.goods[0], orders, 0, (1_326_000.0, 1_366_000.0), REBID_AFTER)
        };
        // Outbid with one unit in it: it stays and the next one opens. Only an
        // empty one comes down.
        let one = shown(9, "Fuming Potato Book", 1_325_000.1, 1, 256);
        let empty = shown(10, "Fuming Potato Book", 1_325_500.1, 0, 256);
        assert_eq!(next(&[one.clone()]), Some(Step::Order(256, 1_326_000.1)));
        assert_eq!(next(&[one, empty.clone()]), Some(Step::TakeDown(empty)));
    }

    #[test]
    fn units_that_wait_in_the_inventory_count_towards_the_planned_ones() {
        let plan = Plan::parse(BOOKS).unwrap();
        let next = |orders: &[ShownBuy], held: u64| {
            next_step(&plan.goods[0], orders, held, (1_325_000.0, 1_365_000.0), REBID_AFTER)
        };
        assert_eq!(next(&[], 500), Some(Step::Order(100, 1_325_000.1)));
        assert_eq!(next(&[], 600), None);
        let full = shown(9, "Fuming Potato Book", 1_324_000.0, 256, 256);
        assert_eq!(next(&[full], 300), Some(Step::Order(44, 1_325_000.1)));

        // Goods that don't stack were sold at once: they are bought again.
        for (tag, name) in [("UNITS_TEST_GOOD", "Units Test Good"), ("ENCHANTMENT_UNITS_TEST_1", "Units Test I")] {
            collected(tag, name, 1);
            crate::bazaar_ledger::record_buy_claim(name, 12, 1_000.0);
        }
        let held = |name: &str| held_back(PLAN.read().active(name, Utc::now()).unwrap());
        assert_eq!((held("Units Test Good"), held("Units Test I")), (12, 0));
    }

    #[test]
    fn units_handed_out_early_wait_in_the_inventory() {
        let json = BOOKS.replace("FUMING_POTATO_BOOK", "PUMPKIN_GUTS").replace("Fuming Potato Book", "Pumpkin Guts");
        let plan = Plan::parse(&json).unwrap();
        let waits = |name: &str, tag: Option<&str>, now: &str| plan.for_later(name, tag, at(now));
        assert!(!waits("Pumpkin Guts", Some("PUMPKIN_GUTS"), "09:59"), "still a good like any other");
        assert!(waits("Pumpkin Guts", None, "10:00"));
        assert!(waits("§5Pumpkin Guts", Some("PUMPKIN_GUTS"), "20:59"));
        assert!(!waits("Pumpkin Guts", Some("PUMPKIN_GUTS"), "21:00"), "its time has come");
        // Every book would take an inventory slot of its own.
        assert!(!waits("Swarm I", Some("ENCHANTMENT_ULTIMATE_SWARM_1"), "15:00"));
        assert!(!waits("Kismet Feather", Some("KISMET_FEATHER"), "15:00"));

        // No sell path offers them.
        use crate::bazaar_pricing::never_sell;
        collected("HAND_TEST_LATER", "Hand Test Later", 1);
        collected("HAND_TEST_NOW", "Hand Test Now", 0);
        assert!(never_sell("Hand Test Later", None) && never_sell("Hand Test Later", Some("HAND_TEST_LATER")));
        assert!(!never_sell("Hand Test Now", Some("HAND_TEST_NOW")));
    }

    #[test]
    fn a_step_fits_into_the_purse_and_the_daily_limit() {
        let order = Step::Order(200, 1e6);
        let down = Step::TakeDown(shown(9, "Fuming Potato Book", 1e6, 3, 200));
        let fits = |used: f64, purse: f64| {
            crate::bazaar_limit::tests::USED.set(Some(used));
            (affordable(&order, purse), affordable(&down, purse))
        };
        assert_eq!(fits(5e9, 200e6), (true, true));
        // Its coins come back when it comes down, what it took of the limit not.
        assert_eq!(fits(5e9, 199e6), (false, true));
        assert_eq!(fits(13.9e9, 500e6), (false, false));
    }

    #[test]
    fn a_good_can_bid_right_under_the_lowest_offer() {
        let json = BOOKS.replace("\"max_price\": 1400000,", "\"max_price\": 1400000, \"under_offer\": true,");
        let plan = Plan::parse(&json).unwrap();
        assert!(plan.goods[0].under_offer && !plan.goods[1].under_offer);
        let g = &plan.goods[0];
        let next = |orders: &[ShownBuy], bid: f64, ask: f64, outbid_min: u64| {
            next_step(g, orders, 0, (bid, ask), Duration::from_secs(60 * outbid_min))
        };
        let book = |price: f64, filled: u64, units: u64| shown(9, "Fuming Potato Book", price, filled, units);
        let order = |units: u64, price: f64| Some(Step::Order(units, price));
        assert_eq!(next(&[], 1_325_000.0, 1_330_000.0, 0), order(256, 1_329_999.9));
        // Never over the limit, never below the best bid, never at an offer's price.
        assert_eq!(next(&[], 1_325_000.0, 1_500_000.0, 0), order(256, 1_400_000.0));
        assert_eq!(next(&[], 1_400_000.0, 1_500_000.0, 0), None);
        assert_eq!(next(&[], 1_325_000.0, 1_325_000.2, 0), order(256, 1_325_000.1));
        // Nobody sells: right over the best bid.
        assert_eq!(next(&[], 1_325_000.0, 0.0, 0), order(256, 1_325_000.1));
        // On top it stays, whatever the offers do; outbid as always.
        let mine = book(1_329_999.9, 3, 256);
        assert_eq!(next(&[mine.clone()], 1_329_999.9, 1_335_000.0, 0), None);
        assert_eq!(next(&[mine.clone()], 1_330_000.1, 1_335_000.0, 9), None);
        assert_eq!(next(&[mine.clone()], 1_330_000.1, 1_335_000.0, 10), Some(Step::TakeDown(mine)));
        // Next to a full one at the same price: one step lower, not at the offer.
        let full = book(1_329_999.9, 256, 256);
        assert_eq!(next(&[full], 1_325_000.0, 1_330_000.0, 0), order(256, 1_329_999.8));
    }

    #[test]
    fn nobody_touches_the_orders_until_the_goods_are_to_be_sold() {
        let plan = Plan::parse(BOOKS).unwrap();
        let buys = [
            shown(10, "Fuming Potato Book", 1_326_000.1, 30, 256),
            shown(11, "Fuming Potato Book", 1_325_000.1, 256, 256),
            shown(12, "Fuming Potato Book", 1_327_000.1, 0, 88),
            shown(13, "Swarm I", 768_000.1, 256, 256),
            shown(14, "Kismet Feather", 1_500_000.0, 30, 30),
        ];
        let books = |n: usize| vec!["Fuming Potato Book".to_string(); n];
        let left = |sells: &[String], room: bool, now: &str| untouchable(&plan, &buys, sells, room, at(now));
        assert_eq!(left(&[], true, "09:00"), [] as [usize; 0], "before its time");
        // All of the planned goods, whatever has filled, never anything else.
        assert_eq!(left(&[], true, "15:00"), [10, 11, 12, 13]);
        // After the buying time the empty one is an ordinary order.
        assert_eq!(left(&[], true, "19:30"), [10, 11, 13]);
        assert_eq!(left(&[], true, "20:59"), [10, 11, 13]);
        // Then one claim at a time, the emptiest order first.
        assert_eq!(left(&[], true, "21:00"), [11, 13]);
        assert_eq!(left(&books(1), true, "21:00"), [11, 13]);
        assert_eq!(left(&books(2), true, "21:00"), [10, 11, 13], "two offers are open");
        assert_eq!(left(&[], false, "21:00"), [10, 11, 13], "no room for the goods");
    }

    #[test]
    fn a_new_order_waits_for_a_read_that_would_show_the_last_one() {
        let now = Instant::now();
        let mut p = Progress::default();
        assert!(p.caught_up(now, 0));
        // The one before it was outbid long ago, the new one just now.
        p.outbid_since = now.checked_sub(REBID_AFTER);
        p.tried = Some((now, 1));
        assert!(!p.caught_up(now + Duration::from_secs(5), 1), "it can still go up");
        assert!(p.caught_up(now + Duration::from_secs(20), 2));
        assert_eq!((p.failed, p.outbid_since), (0, Some(now)));
        for n in 1..=MAX_FAILED {
            assert!(!p.resting(), "try {n}");
            p.tried = Some((now, 2));
            assert!(p.caught_up(now + Duration::from_secs(20), 2));
        }
        assert!(p.resting(), "three orders in a row did not go up");
    }
}
