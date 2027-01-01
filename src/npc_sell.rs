//! Bazaar buy orders a little under the price an NPC pays, sold to the NPC in the
//! window that `/trades` opens: no tax, no sell offer, so the order slot is free
//! again as soon as the order is claimed (/root/backtest/round3/new/npc-sell.md).
//!
//! `npc_sell` = "log" only logs what it would order and follows it on paper,
//! "one" places a single small order, sells it and logs from then on, "on" does
//! it for real. A pick takes the place of an own pick (`bazaar_picker`) when it
//! brings more per slot-hour.
//!
//! What was bought for the NPC is written down ([`Mark`], [`STATE_FILE`]) before
//! the order goes up. The normal sellers leave a marked good alone while it
//! waits ([`holds`]), [`HOLD_SECS`] at most, then it is an ordinary good again.
//! That is also the way back when anything goes wrong: a sell offer brings at
//! least the price of a buy order less tax.
//!
//! How the wrong thing could be sold, and what is against it:
//! - only units that were claimed from a marked order count, and only stacks of
//!   exactly that product without an item uuid are clicked ([`Engine::next_click`]);
//! - each click is written down before it goes out ([`Pending`]) and has to be
//!   answered by Hypixel's "You sold ..." line with the right name, count and
//!   coins before the next one. A crash or a missing line is settled by counting
//!   the inventory ([`Engine::settle`]);
//! - the clicks themselves are in `src/bot/client/npc_visit.rs`, [`window_refusal`]
//!   and [`stack_refusal`] are checked right before each of them;
//! - whatever isn't expected ends NPC selling until 0:00 UTC ([`Engine::close_day`]).
//!
//! Log lines start with `[NpcSell]`; /root/backtest/npcsell/score.py reads them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

use once_cell::sync::{Lazy, OnceCell};
use parking_lot::{Mutex, RwLock};
use regex::Regex;
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::bazaar_cleanup as cleanup;
use crate::bazaar_gates::{is_no_exit, is_skipped, BuyGateConfig};
use crate::bazaar_ledger::{self, item_key, LedgerChatEvent, SaleReport};
use crate::bazaar_market::{self as market, MarketQuote};
use crate::bazaar_picker::{fill_chance, paper_fill};
use crate::bazaar_tracker::{BazaarOrderTracker, TrackedBazaarOrder};
use crate::state::CommandQueue;
use crate::types::{CommandPriority, CommandType};

/// Next to the program.
const STATE_FILE: &str = "npc_sell_state.json";
const PRICE_FILE: &str = "npc_prices.json";
/// Hypixel's public list of all items; needs no key.
const PRICE_URL: &str = "https://api.hypixel.net/v2/resources/skyblock/items";
/// The list is read once a day, after a failure again in an hour. Without one
/// that is young enough nothing is ordered.
const PRICES_EVERY: u64 = 24 * 3600;
const PRICES_RETRY: u64 = 3600;
const PRICES_MAX_AGE: u64 = 48 * 3600;

const DAY_SECS: u64 = 86_400;
const STACK: u64 = 64;
/// How long the normal sellers leave claimed goods alone, and those of an open
/// order after the loop's last look at it.
const HOLD_SECS: u64 = 600;
/// Coins an hour that must be sold instantly into a good's buy orders, and the
/// gap from which less will do. Of the study's 4 weeks.
const MIN_FLOW: f64 = 100e6;
const WIDE_GAP: f64 = 0.04;
const MIN_FLOW_WIDE_GAP: f64 = 20e6;
/// First order of a good the NPC has not paid for yet.
const FIRST_ORDER_MAX: f64 = 10e6;
/// Stage "one": the most its order may cost, and how many orders may stay empty
/// before it gives up.
const ONE_MAX: f64 = 3e6;
const ONE_TRIES: u32 = 5;
/// Free inventory slots that no NPC order may fill: AH flips need them.
const SLOTS_KEPT: u64 = 8;
/// One order may cost this part of the purse at most.
const PURSE_SHARE: f64 = 0.1;
/// Normal own orders bring about 0.55 of what their pick expected (measured), and
/// their sell offer keeps a slot for about this long (guessed from offers of
/// 12-20 to 12-27).
const OWN_REAL: f64 = 0.55;
const OWN_OFFER_HOURS: f64 = 0.4;
/// An order that waits longer for a quiet moment is dropped: its price is old.
const WANTED_MAX_SECS: u64 = 90;
/// An order that isn't in the order list this long after its command, or gone
/// from it for so long, isn't there.
const MISSING_SECS: u64 = 60;
/// How long a chat line may come after its click before the inventory is counted.
const LINE_LATE_SECS: u64 = 10;
/// How long the count may stay unclear.
const COUNT_MAX_SECS: u64 = 120;
/// Longest a queued command may wait for its start.
const START_MAX: Duration = Duration::from_secs(45);
const STEP: Duration = Duration::from_secs(2);

// ── Settings ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Log,
    One,
    On,
}

fn parse_mode(text: &str) -> Option<Mode> {
    Some(match text.trim().to_lowercase().as_str() {
        "off" | "" => Mode::Off,
        "log" => Mode::Log,
        "one" => Mode::One,
        "on" => Mode::On,
        _ => return None,
    })
}

#[derive(Clone, Debug, Default)]
struct Settings {
    mode: Mode,
    /// Coins of NPC sales a day (`npc_sell_max_coins_per_day`).
    max_day: u64,
    /// 0.025 = the NPC pays 2.5% more than the order (`npc_sell_min_gap_percent`).
    min_gap: f64,
    max_orders: usize,
    /// Least `Plan::rank` of an order (`npc_sell_least_profit`).
    min_profit: f64,
    /// Product ids, empty = all.
    only: HashSet<String>,
}

impl Settings {
    /// Whether goods may be sold to the NPC at all.
    fn real(&self) -> bool {
        matches!(self.mode, Mode::One | Mode::On)
    }
}

// ── What the NPC pays ───────────────────────────────────────────────────────

/// Product id -> coins per unit.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Prices {
    /// Unix seconds.
    fetched: u64,
    goods: BTreeMap<String, u64>,
}

/// The goods of Hypixel's item list that an NPC pays whole coins for and that
/// fill stacks of 64. What is bound to its owner or is a single item with a uuid
/// is left out: such things sell differently or not at all.
fn parse_items(list: &serde_json::Value) -> BTreeMap<String, u64> {
    /// Vanilla items that stack to 16 or not at all, whatever SkyBlock calls them.
    const SMALL_STACKS: [&str; 9] = [
        "ENDER_PEARL",
        "EGG",
        "SNOW_BALL",
        "SIGN",
        "BUCKET",
        "WATER_BUCKET",
        "LAVA_BUCKET",
        "MILK_BUCKET",
        "POTION",
    ];
    let mut goods = BTreeMap::new();
    for item in list
        .get("items")
        .and_then(|i| i.as_array())
        .into_iter()
        .flatten()
    {
        let yes = |key: &str| item.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
        let material = item
            .get("material")
            .and_then(|m| m.as_str())
            .unwrap_or_default();
        let id = item.get("id").and_then(|i| i.as_str());
        let price = item.get("npc_sell_price").and_then(|p| p.as_f64());
        let (Some(id), Some(price)) = (id, price) else {
            continue;
        };
        if price < 1.0
            || price.fract() != 0.0
            || item.get("soulbound").is_some()
            || yes("unstackable")
            || yes("has_uuid")
            || SMALL_STACKS.contains(&material)
        {
            continue;
        }
        goods.insert(id.to_string(), price as u64);
    }
    goods
}

// ── Memory ──────────────────────────────────────────────────────────────────

/// A buy order whose goods are for the NPC.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Mark {
    tag: String,
    /// As the bazaar shows it.
    name: String,
    /// What the NPC pays for one.
    npc: u64,
    price: f64,
    units: u64,
    /// When it was decided, Unix seconds.
    placed: u64,
    /// The command that places the order went out.
    #[serde(default)]
    sent: bool,
    /// The order was in the bot's order list.
    #[serde(default)]
    up: bool,
    /// When it left the list for good.
    #[serde(default)]
    gone: Option<u64>,
    #[serde(default)]
    claimed: u64,
    #[serde(default)]
    sold: u64,
    #[serde(default)]
    coins: u64,
    /// Since when claimed units wait for the NPC. None once it has all of them:
    /// a part that is claimed later has its own [`HOLD_SECS`].
    #[serde(default)]
    waiting: Option<u64>,
    /// The order of stage "one".
    #[serde(default)]
    one: bool,
    /// Since when the list doesn't show it.
    #[serde(skip)]
    missing: Option<u64>,
}

impl Mark {
    fn left(&self) -> u64 {
        self.claimed.saturating_sub(self.sold)
    }

    /// Units the NPC may still have to pay for.
    fn to_come(&self) -> u64 {
        let all = if self.gone.is_some() {
            self.claimed
        } else {
            self.units.max(self.claimed)
        };
        all.saturating_sub(self.sold)
    }

    /// Whether the NPC had its time with the goods.
    fn waited_too_long(&self, now: u64) -> bool {
        self.waiting.is_some_and(|t| now >= t + HOLD_SECS)
    }

    /// When the normal sellers may have the goods. While none wait the loop puts
    /// it off with each look, however late the order comes down.
    fn held_until(&self, now: u64) -> u64 {
        self.waiting.unwrap_or(now) + HOLD_SECS
    }
}

/// A click that has gone out, or is just about to, and has no answer yet.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Pending {
    tag: String,
    name: String,
    npc: u64,
    count: u64,
    /// Paid for one unit, for the profit if the ledger doesn't know it.
    price: f64,
    /// Units of the good in the inventory before the click.
    before: u64,
    at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Day {
    /// UTC days since 1970.
    day: u64,
    /// What the NPC has paid today.
    coins: u64,
    /// Why no more is sold today.
    #[serde(default)]
    closed: Option<String>,
    /// Goods that are out for today.
    #[serde(default)]
    out: BTreeSet<String>,
}

/// Stage "one".
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
struct One {
    /// Orders that nobody sold anything into.
    empty: u32,
    over: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Memory {
    #[serde(default)]
    marks: Vec<Mark>,
    #[serde(default)]
    pending: Option<Pending>,
    #[serde(default)]
    day: Day,
    /// Goods the NPC has paid for as listed, and that price.
    #[serde(default)]
    proven: BTreeMap<String, u64>,
    #[serde(default)]
    one: One,
}

// ── The choice ──────────────────────────────────────────────────────────────

/// An order that could go up now.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    tag: String,
    npc: u64,
    price: f64,
    units: u64,
    fill: f64,
    /// If all of it fills.
    profit: f64,
    /// What it brings on average, less the price of the daily bazaar limit.
    rank: f64,
    /// The same for each hour that it may keep its slot.
    per_hour: f64,
}

impl Plan {
    fn cost(&self) -> f64 {
        self.price * self.units as f64
    }
}

/// The numbers that limit a plan.
struct Limits<'a> {
    cfg: &'a BuyGateConfig,
    min_gap: f64,
    /// Coins one order may cost.
    cost: f64,
    /// Units one order may have.
    units: u64,
    /// What the NPC may still pay today.
    day_left: u64,
    order_hours: f64,
    /// See [`crate::bazaar_limit::price`].
    limit_price: f64,
}

/// Whether `price` leaves this gap to what the NPC pays. Exactly the gap is enough,
/// whatever the last digit of a product says.
fn leaves(gap: f64, npc: u64, price: f64) -> bool {
    price * (1.0 + gap) <= npc as f64 + 1e-6
}

/// `busy` = [`market::recent_trade`]: a quiet hour counts, a rush doesn't.
fn plan(tag: &str, npc: u64, q: MarketQuote, busy: Option<f64>, lim: &Limits) -> Option<Plan> {
    if q.best_bid <= 0.0 {
        return None;
    }
    let price = ((q.best_bid + 0.1) * 10.0).round() / 10.0;
    let flow = q.instasells_per_hour() * q.best_bid;
    let enough = if leaves(WIDE_GAP, npc, price) {
        MIN_FLOW_WIDE_GAP
    } else {
        MIN_FLOW
    };
    if price >= npc as f64 || !leaves(lim.min_gap, npc, price) || flow < enough {
        return None;
    }
    let cost = lim.cost.min(lim.cfg.max_order_value);
    let units = (q.instasells_per_hour() * lim.cfg.volume_share)
        .min(cost / price)
        .min((lim.day_left / npc) as f64)
        .floor() as u64;
    let units = units.min(lim.units);
    let value = price * units as f64;
    if units == 0 || value < lim.cfg.min_order_value {
        return None;
    }
    // The model is for orders of 20 minutes.
    let per_hour = q.instasells_per_hour() * busy.unwrap_or(1.0).clamp(0.25, 1.0);
    let fill = fill_chance(per_hour * lim.order_hours * 3.0, units);
    let profit = (npc as f64 - price) * units as f64;
    // Only the buy counts for the daily bazaar limit.
    let rank = profit * fill - lim.limit_price * value;
    let per_hour = rank / lim.order_hours;
    Some(Plan {
        tag: tag.to_string(),
        npc,
        price,
        units,
        fill,
        profit,
        rank,
        per_hour,
    })
}

/// What an own pick brings per slot-hour, from its rank and its chance to fill:
/// unlike an NPC order it needs a sell offer too.
fn own_per_hour((rank, fill): (f64, f64), order_hours: f64) -> f64 {
    OWN_REAL * rank / (order_hours + fill * OWN_OFFER_HOURS)
}

// ── The window ──────────────────────────────────────────────────────────────

pub const TITLE: &str = "Trades";
/// Slots of the window itself. A click on one of them could trade.
pub const WINDOW_SLOTS: usize = 54;
/// "Sell Item", or what was sold last.
pub const BUTTON_SLOT: usize = 49;
const OWN_SLOTS: usize = 36;

/// What the client has open.
pub struct WindowView<'a> {
    pub title: &'a str,
    /// All slots, the player's own too.
    pub slots: usize,
    pub cursor_empty: bool,
    /// Name and lore in [`BUTTON_SLOT`].
    pub button: Option<(&'a str, &'a [String])>,
    /// Name of what this visit sold last.
    pub sold: Option<&'a str>,
}

/// Why this isn't the window that buys goods, None when it is.
pub fn window_refusal(view: &WindowView) -> Option<String> {
    if view.title != TITLE {
        return Some(format!("the open window is \"{}\"", view.title));
    }
    if view.slots != WINDOW_SLOTS + OWN_SLOTS {
        return Some(format!("the window has {} slots", view.slots));
    }
    if !view.cursor_empty {
        return Some("something is on the cursor".to_string());
    }
    let Some((name, lore)) = view.button else {
        return Some(format!("slot {BUTTON_SLOT} is empty"));
    };
    let lore = lore.join(" ").to_lowercase();
    let sells =
        name.trim() == "Sell Item" && lore.contains("click items in your inventory to sell");
    // After a sale the thing itself is there, to be bought back.
    let sold = lore.contains("buyback") || view.sold.is_some_and(|sold| shows(name, sold));
    (!sells && !sold).then(|| format!("slot {BUTTON_SLOT} shows \"{name}\", not \"Sell Item\""))
}

/// Whether a name, maybe with its count ("Enchanted Glacite x64"), is this good.
fn shows(name: &str, good: &str) -> bool {
    let (name, good) = (item_key(name), item_key(good));
    !good.is_empty() && (name == good || name.starts_with(&format!("{good} x")))
}

/// A stack in the player's own slots.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    /// In the open window, or in the inventory.
    pub slot: usize,
    pub tag: String,
    pub count: u64,
    /// It has an item uuid: a thing of its own, not a bazaar good.
    pub uuid: bool,
}

/// One stack to sell.
#[derive(Clone, Debug, PartialEq)]
pub struct Click {
    pub slot: usize,
    pub tag: String,
    pub count: u64,
    pub coins: u64,
}

/// Why the thing in the slot must not be clicked, None when it is what was
/// chosen.
pub fn stack_refusal(click: &Click, there: Option<&Stack>) -> Option<String> {
    if !(WINDOW_SLOTS..WINDOW_SLOTS + OWN_SLOTS).contains(&click.slot) {
        return Some(format!("slot {} is not our own", click.slot));
    }
    let Some(stack) = there else {
        return Some(format!("slot {} is empty now", click.slot));
    };
    if stack.slot != click.slot
        || stack.tag != click.tag
        || stack.count != click.count
        || stack.uuid
    {
        return Some(format!(
            "slot {} holds {} x{} instead of {} x{}",
            click.slot, stack.tag, stack.count, click.tag, click.count
        ));
    }
    None
}

/// The stacks of a cached inventory. None before SkyBlock has filled it: its
/// menu star is there then.
fn inventory_stacks(json: &str) -> Option<Vec<Stack>> {
    let inventory: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut stacks = Vec::new();
    for (slot, item) in inventory
        .get("slots")?
        .as_array()?
        .iter()
        .enumerate()
        .skip(9)
        .take(OWN_SLOTS)
    {
        let Some(tag) = item.get("tag").and_then(|t| t.as_str()) else {
            continue;
        };
        let data = item.get("nbt").and_then(|n| n.get("minecraft:custom_data"));
        let uuid = data.and_then(|d| {
            let inner = d
                .get("nbt")
                .and_then(crate::listing_guard::uuid_in_custom_data);
            inner.or_else(|| crate::listing_guard::uuid_in_custom_data(d))
        });
        stacks.push(Stack {
            slot,
            tag: tag.to_string(),
            count: item.get("count").and_then(|c| c.as_u64()).unwrap_or(1),
            uuid: uuid.is_some(),
        });
    }
    stacks
        .iter()
        .any(|s| s.tag == "SKYBLOCK_MENU")
        .then_some(stacks)
}

fn units_of(stacks: &[Stack], tag: &str) -> u64 {
    stacks
        .iter()
        .filter(|s| s.tag == tag)
        .map(|s| s.count)
        .sum()
}

// ── Hypixel's lines ─────────────────────────────────────────────────────────

/// `You sold Enchanted Glacite x64 for 122,880 Coins!`: name, count, coins.
fn parse_sold(line: &str) -> Option<(String, u64, f64)> {
    static SOLD: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"^You sold (.+?)(?: x([\d,]+))? for ([\d,]+(?:\.\d+)?) Coins?!$").unwrap()
    });
    let c = SOLD.captures(line.trim())?;
    let number = |s: &str| s.replace(',', "");
    let count = c
        .get(2)
        .map_or(Ok(1), |n| number(n.as_str()).parse())
        .ok()?;
    Some((c[1].to_string(), count, number(&c[3]).parse().ok()?))
}

/// Hypixel pays no more today. No player: their lines have a name before it.
fn is_cap_line(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("You")
        && line.contains("reached the daily limit of coins you may earn from NPC")
}

/// What became of the last click. Whatever else a line says closes the day, see
/// [`stopped`].
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Answer {
    #[default]
    None,
    /// Paid as listed.
    Paid,
    /// Sold for other coins than listed: no more of this good today.
    GoodOut,
}

/// How a visit of the window ended.
#[derive(Clone, Debug, PartialEq)]
pub enum VisitEnd {
    /// An AH buy, another command or a break came first.
    GaveWay,
    /// `/trades` opened nothing. No click was made.
    NoWindow,
    /// Something wasn't as it should be.
    Refused(String),
    Done,
}

// ── The engine ──────────────────────────────────────────────────────────────

/// An order on paper.
struct Paper {
    plan: Plan,
    placed: u64,
    /// The newest quote, and when it was read from Hypixel.
    last: MarketQuote,
    read: u64,
    filled: f64,
}

#[derive(Default)]
struct Engine {
    mem: Memory,
    prices: Prices,
    /// Number of the newest state, see [`save`].
    seq: u64,
    papers: Vec<Paper>,
    /// What the paper orders would have been paid, and on which day.
    paper_coins: (u64, u64),
    /// A visit was allowed and hasn't ended.
    visiting: bool,
    answer: Answer,
    last_sold: Option<String>,
    /// Slot 49 was written to the log during this visit.
    shown: bool,
    /// Visits in a row that opened no window.
    misses: u32,
    /// No visit before this second.
    rest_until: u64,
    /// Until when a sale that isn't ours may still come from the last visit.
    late_until: u64,
    /// Goods whose order stayed empty or didn't go up, and until when they rest.
    resting: HashMap<String, u64>,
    /// Sales for the main program to report.
    booked: Vec<SaleReport>,
}

/// What an order may use right now, from the bot.
#[derive(Clone, Copy, Debug, Default)]
struct Room {
    purse: f64,
    /// Inventory slots that may still hold bazaar goods, and those that are empty.
    stacks: u64,
    empty: u64,
}

impl Engine {
    /// A new day: the coins count from 0 and everything is open again.
    fn roll_day(&mut self, now: u64) {
        let day = now / DAY_SECS;
        if self.mem.day.day != day {
            if let Some(why) = &self.mem.day.closed {
                info!("[NpcSell] A new day: selling to the NPC again (it had stopped: {why})");
            }
            self.mem.day = Day {
                day,
                ..Day::default()
            };
        }
    }

    /// Whether orders may go up for real.
    fn orders_for_real(&self, set: &Settings) -> bool {
        set.mode == Mode::On || (set.mode == Mode::One && !self.mem.one.over)
    }

    fn sells(&self, set: &Settings) -> bool {
        set.real() && self.mem.day.closed.is_none()
    }

    /// Nothing more for the NPC today. The goods and open orders are ordinary ones
    /// from here on.
    fn close_day(&mut self, why: &str, now: u64) {
        self.roll_day(now);
        if self.mem.day.closed.is_none() {
            warn!(
                "[NpcSell] STOPPED until 0:00 UTC: {why}. The goods go to the normal sell offers"
            );
            self.mem.day.closed = Some(why.to_string());
        }
        self.release_all("NPC selling has stopped", now);
    }

    fn good_out(&mut self, tag: &str, why: &str, now: u64) {
        warn!("[NpcSell] OUT {tag} until 0:00 UTC: {why}");
        self.mem.day.out.insert(tag.to_string());
        self.release(why, now, |m| m.tag == tag);
    }

    /// Give the goods of these marks to the normal sellers.
    fn release(&mut self, why: &str, now: u64, which: impl Fn(&Mark) -> bool) {
        let (over, stay) = std::mem::take(&mut self.mem.marks)
            .into_iter()
            .partition(which);
        self.mem.marks = stay;
        for mark in over {
            if !mark.sent {
                info!(
                    "[NpcSell] NOT PLACED {} x{} @ {:.1}: {why}",
                    mark.tag, mark.units, mark.price
                );
                continue;
            }
            if mark.left() > 0 {
                info!(
                    "[NpcSell] LEFTOVER {} x{}: {why}, for the normal sell offers",
                    mark.tag,
                    mark.left()
                );
            }
            self.finish(&mark, now);
        }
    }

    fn release_all(&mut self, why: &str, now: u64) {
        self.release(why, now, |_| true);
    }

    /// The result of an order that is over.
    fn finish(&mut self, m: &Mark, now: u64) {
        info!(
            "[NpcSell] DONE {} filled {}/{}, sold {} to the NPC for {} coins, profit {:.0}, slot {} s",
            m.tag,
            m.claimed,
            m.units,
            m.sold,
            m.coins,
            m.coins as f64 - m.sold as f64 * m.price,
            m.gone.unwrap_or(now).saturating_sub(m.placed)
        );
        if m.claimed == 0 {
            // As own picks do: nobody sells it at this price now.
            self.resting.insert(m.tag.clone(), now + HOLD_SECS);
        }
        self.end_one(m);
    }

    /// Stage "one" is over with the first order that got goods, and when too many
    /// got none.
    fn end_one(&mut self, m: &Mark) {
        let one = &mut self.mem.one;
        if !m.one || one.over {
            return;
        }
        one.empty += u32::from(m.claimed == 0);
        one.over = m.claimed > 0 || one.empty >= ONE_TRIES;
        if one.over {
            info!("[NpcSell] Stage \"one\" is over, from here on only logging. Set npc_sell to \"on\", or to \"log\" and back for another one");
        }
    }

    /// The best order for the NPC now. `skip` = goods the bot has orders or units
    /// of, `busy` = [`market::recent_trade`]. The first limits are for a good the NPC
    /// hasn't paid for yet, the others for the rest.
    #[allow(clippy::too_many_arguments)]
    fn best_plan(
        &self,
        set: &Settings,
        quotes: &HashMap<String, MarketQuote>,
        skip: &HashSet<String>,
        busy: impl Fn(&str) -> Option<f64>,
        name_of: impl Fn(&str) -> Option<String>,
        (new, known): (&Limits, &Limits),
        now: u64,
    ) -> Option<(Plan, String)> {
        self.prices
            .goods
            .iter()
            .filter(|(tag, _)| set.only.is_empty() || set.only.contains(*tag))
            .filter(|(tag, _)| !skip.contains(*tag) && !self.mem.day.out.contains(*tag))
            .filter(|(tag, _)| self.resting.get(*tag).is_none_or(|until| *until <= now))
            .filter(|(tag, _)| !tag.starts_with("ENCHANTMENT_") && !tag.starts_with("SHARD_"))
            .filter_map(|(tag, npc)| {
                let lim = if self.mem.proven.get(tag) == Some(npc) {
                    known
                } else {
                    new
                };
                let q = *quotes.get(tag)?;
                // The cheap checks first: there are 2,000 goods.
                plan(tag, *npc, q, None, lim)?;
                plan(tag, *npc, q, busy(tag), lim)
            })
            // Without a name the bazaar search can't find it.
            .filter_map(|p| name_of(&p.tag).map(|name| (p, name)))
            .filter(|(p, name)| {
                !crate::utils::is_unstackable_item(name, Some(&p.tag))
                    && is_skipped(name, Some(&p.tag), new.cfg).is_none()
                    && !is_no_exit(name)
                    && !needed_elsewhere(name, &p.tag)
            })
            .max_by(|(a, _), (b, _)| a.per_hour.total_cmp(&b.per_hour))
    }

    /// See [`takes_slot`]. `read` = when the quotes were read.
    #[allow(clippy::too_many_arguments)]
    fn takes_slot(
        &mut self,
        set: &Settings,
        quotes: &HashMap<String, MarketQuote>,
        skip: &HashSet<String>,
        busy: impl Fn(&str) -> Option<f64>,
        name_of: impl Fn(&str) -> Option<String>,
        own: Option<(f64, f64)>,
        cfg: &BuyGateConfig,
        room: Room,
        order_secs: u64,
        limit_price: f64,
        (read, now): (u64, u64),
    ) -> bool {
        self.roll_day(now);
        if set.mode == Mode::Off || now.saturating_sub(self.prices.fetched) > PRICES_MAX_AGE {
            return false;
        }
        let real = self.orders_for_real(set);
        let one = real && set.mode == Mode::One;
        if real {
            // The slot is for the order that waits for its moment.
            if self.mem.marks.iter().any(|m| !m.sent) {
                return true;
            }
            if self.mem.day.closed.is_some() || self.mem.pending.is_some() {
                return false;
            }
        }
        let open = if real {
            self.mem.marks.len()
        } else {
            self.papers.len()
        };
        if open >= set.max_orders.min(if one { 1 } else { usize::MAX }) {
            return false;
        }
        let to_come = |m: &Mark| m.to_come();
        let taken = if real {
            self.mem.day.coins
                + self
                    .mem
                    .marks
                    .iter()
                    .map(|m| to_come(m) * m.npc)
                    .sum::<u64>()
        } else {
            let earlier = if self.paper_coins.0 == now / DAY_SECS {
                self.paper_coins.1
            } else {
                0
            };
            earlier
                + self
                    .papers
                    .iter()
                    .map(|p| p.plan.units * p.plan.npc)
                    .sum::<u64>()
        };
        let stacks_to_come: u64 = self
            .mem
            .marks
            .iter()
            .map(|m| to_come(m).div_ceil(STACK))
            .sum();
        let stacks = room
            .stacks
            .min(room.empty.saturating_sub(SLOTS_KEPT + stacks_to_come));
        let limits = |proven: bool| Limits {
            cfg,
            min_gap: set.min_gap,
            cost: (room.purse * PURSE_SHARE)
                .min(if proven { f64::MAX } else { FIRST_ORDER_MAX })
                .min(if one { ONE_MAX } else { f64::MAX }),
            // Stage "one" is one stack: a single click.
            units: STACK * if one { stacks.min(1) } else { stacks },
            day_left: set.max_day.saturating_sub(taken),
            order_hours: order_secs as f64 / 3600.0,
            limit_price,
        };
        let mut skip = skip.clone();
        skip.extend(self.mem.marks.iter().map(|m| m.tag.clone()));
        skip.extend(self.papers.iter().map(|p| p.plan.tag.clone()));
        let both = (&limits(false), &limits(true));
        let Some((best, name)) = self.best_plan(set, quotes, &skip, busy, name_of, both, now)
        else {
            debug!("[NpcSell] Nothing to order");
            return false;
        };
        let own = own.map_or(0.0, |own| own_per_hour(own, order_secs as f64 / 3600.0));
        let line = format!(
            "{} ({}) x{} @ {:.1} ({:.2}M), NPC pays {}: expected {:+.0}k at {:.0}% fill, {:.2}M per slot-hour, own pick {:.2}M",
            best.tag,
            name,
            best.units,
            best.price,
            best.cost() / 1e6,
            best.npc,
            best.profit / 1e3,
            best.fill * 100.0,
            best.per_hour / 1e6,
            own / 1e6,
        );
        // Stage "one" is a test: it needn't be worth more than a normal order.
        if !one && (best.rank < set.min_profit || best.per_hour < own) {
            info!("[NpcSell] PASS {line}");
            return false;
        }
        if !real {
            info!("[NpcSell] WOULD ORDER {line}");
            let last = quotes.get(&best.tag).copied().unwrap_or_default();
            self.papers.push(Paper {
                plan: best,
                placed: now,
                last,
                read,
                filled: 0.0,
            });
            return false;
        }
        if !crate::bazaar_limit::has_room_for(best.cost()) {
            debug!(
                "[NpcSell] No room in the daily bazaar limit for {}",
                best.tag
            );
            return false;
        }
        info!("[NpcSell] ORDER {line}");
        self.mem.marks.push(Mark {
            tag: best.tag,
            name,
            npc: best.npc,
            price: best.price,
            units: best.units,
            placed: now,
            one,
            ..Mark::default()
        });
        true
    }

    /// Paper orders, with the quotes read at `read`: what was sold into their price
    /// since the quote before. Only the part of that time counts in which the order
    /// was up, however late or rarely the prices come.
    fn follow_papers(
        &mut self,
        quote_of: impl Fn(&str) -> Option<MarketQuote>,
        read: u64,
        order_secs: u64,
    ) {
        for mut p in std::mem::take(&mut self.papers) {
            let end = p.placed + order_secs;
            let newer = quote_of(&p.plan.tag).filter(|_| read > p.read);
            if let Some(q) = newer {
                let up = read.min(end).saturating_sub(p.read.max(p.placed));
                let part = up as f64 / (read - p.read) as f64;
                p.filled += paper_fill(p.last, q, p.plan.price) * part;
                (p.last, p.read) = (q, read);
            }
            if p.filled as u64 >= p.plan.units || read >= end {
                self.end_paper(&p, read.clamp(p.placed, end), true);
            } else {
                self.papers.push(p);
            }
        }
    }

    /// A rest break comes: as with the real orders what has filled by now goes to
    /// the normal sellers, and the NPC pays nothing for the time in the slot.
    fn drop_papers(&mut self, order_secs: u64, now: u64) {
        for p in std::mem::take(&mut self.papers) {
            let at = now.clamp(p.placed, p.placed + order_secs);
            self.end_paper(&p, at, false);
        }
    }

    /// The result of a paper order that came down `at`. `paid` = the NPC got what
    /// filled.
    fn end_paper(&mut self, p: &Paper, at: u64, paid: bool) {
        let filled = (p.filled as u64).min(p.plan.units);
        let sold = if paid { filled } else { 0 };
        let coins = sold * p.plan.npc;
        info!(
            "[NpcSell] PAPER RESULT {} filled {}/{} after {} s, {} coins from the NPC, profit {:.0}",
            p.plan.tag,
            filled,
            p.plan.units,
            at - p.placed,
            coins,
            sold as f64 * (p.plan.npc as f64 - p.plan.price)
        );
        let day = at / DAY_SECS;
        if self.paper_coins.0 != day {
            self.paper_coins = (day, 0);
        }
        self.paper_coins.1 += coins;
        if filled == 0 {
            self.resting.insert(p.plan.tag.clone(), at + HOLD_SECS);
        }
    }

    /// The order that waits to be placed, at the price of now. `quote` = of its
    /// good. It is dropped when it waited too long or isn't worth it any more.
    fn place_waiting(
        &mut self,
        set: &Settings,
        quote: Option<MarketQuote>,
        now: u64,
    ) -> Option<Mark> {
        let may = self.orders_for_real(set) && self.mem.day.closed.is_none();
        let at = self.mem.marks.iter().position(|m| !m.sent)?;
        let mark = &mut self.mem.marks[at];
        let price = quote.map_or(mark.price, |q| ((q.best_bid + 0.1) * 10.0).round() / 10.0);
        let why = if !may {
            Some("NPC selling is off")
        } else if now.saturating_sub(mark.placed) > WANTED_MAX_SECS {
            Some("no quiet moment")
        } else if !leaves(set.min_gap, mark.npc, price) || price > mark.price * 1.02 {
            Some("the price went up")
        } else {
            None
        };
        if let Some(why) = why {
            info!(
                "[NpcSell] NOT PLACED {} x{} @ {price:.1}: {why}",
                mark.tag, mark.units
            );
            self.mem.marks.remove(at);
            return None;
        }
        // For the same coins as before, at most.
        mark.units = mark
            .units
            .min((mark.price * mark.units as f64 / price + 1e-6) as u64)
            .max(1);
        mark.price = price;
        mark.sent = true;
        mark.placed = now;
        Some(mark.clone())
    }

    /// What the bot's order list says about the marked orders.
    fn watch(&mut self, orders: &[TrackedBazaarOrder], now: u64) {
        let mut over: Vec<(String, &str)> = Vec::new();
        for m in self.mem.marks.iter_mut().filter(|m| m.sent) {
            let key = item_key(&m.name);
            let there = orders.iter().any(|o| {
                o.is_buy_order
                    && same_price(o.price_per_unit, m.price)
                    && item_key(&o.item_name) == key
            });
            if there {
                m.up = true;
                m.missing = None;
                // It was gone from the list for a while only.
                if m.claimed < m.units {
                    m.gone = None;
                }
            } else if m.gone.is_none() {
                let since = *m.missing.get_or_insert(now);
                if now.saturating_sub(since) >= MISSING_SECS {
                    m.gone = Some(since);
                }
            }
            if m.gone.is_some() && m.left() == 0 {
                over.push((m.tag.clone(), "over"));
            } else if m.waited_too_long(now) {
                over.push((m.tag.clone(), "the NPC didn't get it in time"));
            }
        }
        for (tag, why) in over {
            let never_up = |m: &Mark| m.tag == tag && !m.up && m.claimed == 0;
            if let Some(at) = self.mem.marks.iter().position(never_up) {
                let m = self.mem.marks.remove(at);
                info!(
                    "[NpcSell] NOT PLACED {} x{} @ {:.1}: no such order came up",
                    m.tag, m.units, m.price
                );
                self.end_one(&m);
                self.resting.insert(tag, now + HOLD_SECS);
                continue;
            }
            self.release(why, now, |m| m.tag == tag);
        }
    }

    /// Goods of a marked order were claimed.
    fn note_claim(&mut self, item: &str, count: u64, price_each: f64, now: u64) {
        let key = item_key(item);
        let ours =
            |m: &&mut Mark| m.sent && same_price(price_each, m.price) && item_key(&m.name) == key;
        let Some(m) = self.mem.marks.iter_mut().find(ours) else {
            return;
        };
        m.up = true;
        m.claimed += count;
        m.waiting.get_or_insert(now);
        if m.claimed >= m.units {
            m.gone.get_or_insert(now);
        }
        info!(
            "[NpcSell] FILLED {} +{} ({}/{})",
            m.tag, count, m.claimed, m.units
        );
    }

    /// The next stack for the NPC among these, in the order of their slots.
    /// `elsewhere` = the good is needed for something else.
    fn next_click(
        &self,
        set: &Settings,
        stacks: &[Stack],
        elsewhere: impl Fn(&str, &str) -> bool,
        now: u64,
    ) -> Option<Click> {
        if !self.sells(set) || self.mem.pending.is_some() {
            return None;
        }
        stacks.iter().find_map(|s| {
            let m = self.mem.marks.iter().find(|m| m.tag == s.tag)?;
            let coins = s.count * m.npc;
            let ok = s.count > 0
                && !s.uuid
                // More than we claimed: some of it is someone else's.
                && s.count <= m.left()
                && !m.waited_too_long(now)
                && m.npc as f64 > m.price
                && self.prices.goods.get(&m.tag).is_none_or(|p| *p == m.npc)
                && self.mem.day.day == now / DAY_SECS
                && self.mem.day.coins + coins <= set.max_day
                && !crate::utils::is_unstackable_item(&m.name, Some(&m.tag))
                && !elsewhere(&m.name, &m.tag);
            ok.then(|| Click {
                slot: s.slot,
                tag: s.tag.clone(),
                count: s.count,
                coins,
            })
        })
    }

    /// Write a click down. `before` = units of the good in the inventory.
    fn note_click(&mut self, click: &Click, before: u64, now: u64) -> Result<(), String> {
        if let Some(why) = &self.mem.day.closed {
            return Err(why.clone());
        }
        if self.mem.pending.is_some() {
            return Err("the last click has no answer yet".to_string());
        }
        let m = self.mem.marks.iter().find(|m| m.tag == click.tag);
        let m = m.ok_or("the good is not for the NPC any more")?;
        self.mem.pending = Some(Pending {
            tag: m.tag.clone(),
            name: m.name.clone(),
            npc: m.npc,
            count: click.count,
            price: m.price,
            before,
            at: now,
        });
        self.answer = Answer::None;
        Ok(())
    }

    fn undo_click(&mut self) {
        self.mem.pending = None;
    }

    /// The NPC has `count` units of the pending good and paid `coins`.
    fn book(&mut self, p: &Pending, count: u64, coins: f64) {
        let paid = coins.max(0.0) as u64;
        self.mem.day.coins += paid;
        if let Some(m) = self.mem.marks.iter_mut().find(|m| m.tag == p.tag) {
            m.sold += count;
            m.coins += paid;
            if m.left() == 0 {
                m.waiting = None;
            }
        }
        self.last_sold = Some(p.name.clone());
        let known = bazaar_ledger::record_sale(&p.name, count, coins);
        let profit = known.unwrap_or(coins - p.price * count as f64);
        info!(
            "[NpcSell] SOLD {} x{} for {:.0} coins, profit {:.0} (today {:.1}M)",
            p.tag,
            count,
            coins,
            profit,
            self.mem.day.coins as f64 / 1e6
        );
        self.booked.push(SaleReport {
            item: p.name.clone(),
            count,
            coins,
            cost: coins - profit,
            profit: Some(profit),
        });
    }

    fn note_chat(&mut self, line: &str, now: u64) {
        if is_cap_line(line) {
            // The click that brought it, if any, is settled by the count.
            if self.visiting || self.mem.pending.is_some() || !self.mem.marks.is_empty() {
                self.close_day("Hypixel's daily limit of coins from NPCs is reached", now);
            }
            return;
        }
        let Some((item, count, coins)) = parse_sold(line) else {
            return;
        };
        self.roll_day(now);
        let ours = |p: &mut Pending| item_key(&p.name) == item_key(&item);
        let Some(p) = self.mem.pending.take_if(ours) else {
            // The owner may sell by hand; during a visit nobody else clicks. The
            // line may come after the right one, or after the visit.
            if self.visiting || now < self.late_until {
                self.close_day(&format!("something else was sold: {item} x{count}"), now);
            }
            return;
        };
        self.book(&p, count, coins);
        let listed = p.count * p.npc;
        if count == p.count && coins == listed as f64 {
            self.mem.proven.insert(p.tag, p.npc);
            self.answer = Answer::Paid;
            return;
        }
        let why = format!(
            "the NPC took x{count} for {coins} coins, not x{} for {listed}",
            p.count
        );
        // A price that was right before is a surprise, a first one only tells
        // that the list doesn't hold for this good.
        if self.mem.proven.remove(&p.tag).is_some() || count != p.count {
            self.close_day(&why, now);
        } else {
            self.good_out(&p.tag, &why, now);
            self.answer = Answer::GoodOut;
        }
    }

    /// A click whose line never came: the inventory tells what it did. `stacks` =
    /// the player's, None while they aren't loaded.
    fn settle(&mut self, stacks: Option<&[Stack]>, now: u64) {
        let (Some(p), Some(stacks)) = (self.mem.pending.clone(), stacks) else {
            return;
        };
        let age = now.saturating_sub(p.at);
        if self.visiting || age < LINE_LATE_SECS {
            return;
        }
        let have = units_of(stacks, &p.tag);
        if have + p.count == p.before {
            self.mem.pending = None;
            self.roll_day(now);
            warn!(
                "[NpcSell] No line came for {} x{}, but the stack is gone: booked as listed",
                p.tag, p.count
            );
            self.book(&p, p.count, (p.count * p.npc) as f64);
            self.close_day("a sale had no chat line", now);
        } else if have == p.before {
            self.mem.pending = None;
            self.close_day(
                &format!("the click on {} x{} sold nothing", p.tag, p.count),
                now,
            );
        } else if age >= COUNT_MAX_SECS {
            self.mem.pending = None;
            let why = format!(
                "{} of {} were there before the click, {have} now",
                p.before, p.tag
            );
            self.close_day(&why, now);
        }
    }

    fn visit_over(&mut self, end: VisitEnd, now: u64) {
        self.visiting = false;
        debug!("[NpcSell] Visit over: {end:?}");
        let rest = match end {
            VisitEnd::GaveWay => 10,
            VisitEnd::NoWindow => {
                self.misses += 1;
                if self.misses >= 2 {
                    self.misses = 0;
                    self.close_day("/trades opened no window twice", now);
                }
                60
            }
            VisitEnd::Refused(why) => {
                self.close_day(&why, now);
                0
            }
            VisitEnd::Done => {
                self.misses = 0;
                5
            }
        };
        self.rest_until = now + rest;
        self.late_until = now + LINE_LATE_SECS;
    }

    /// What [`holds`] needs.
    fn shared(&self, set: &Settings, now: u64) -> Shared {
        if !self.sells(set) {
            return Shared::default();
        }
        let held = |m: &Mark| Held {
            tag: m.tag.clone(),
            key: item_key(&m.name),
            until: m.held_until(now),
        };
        Shared {
            goods: self.mem.marks.iter().map(held).collect(),
        }
    }
}

/// Coins per unit as chat and the order list show them, rounded.
fn same_price(a: f64, b: f64) -> bool {
    (a - b).abs() <= (b * 0.001).max(0.11)
}

// ── Shared with the rest of the bot ─────────────────────────────────────────

#[derive(Clone, Debug)]
struct Held {
    tag: String,
    key: String,
    /// Unix seconds.
    until: u64,
}

/// A copy with a lock of its own: the sellers never wait for the engine, and a
/// dead one frees everything by itself.
#[derive(Clone, Default)]
struct Shared {
    goods: Vec<Held>,
}

#[derive(Default)]
struct Globals {
    engine: Mutex<Engine>,
    settings: RwLock<Settings>,
    shared: RwLock<Shared>,
    /// See [`note_inventory_old`].
    inventory_old: AtomicBool,
}

impl Globals {
    fn load() -> Self {
        Self {
            engine: Mutex::new(load()),
            ..Self::default()
        }
    }
}

#[cfg(not(test))]
fn globals() -> &'static Globals {
    static GLOBALS: OnceCell<Globals> = OnceCell::new();
    GLOBALS.get_or_init(Globals::load)
}

/// Tests run side by side, each in its own thread and with its own engine.
#[cfg(test)]
fn globals() -> &'static Globals {
    thread_local!(static GLOBALS: &'static Globals = Box::leak(Box::new(Globals::load())));
    GLOBALS.with(|g| *g)
}

static CONTEXT: OnceCell<Context> = OnceCell::new();
/// Number of the newest state on the disk. Locked while writing, so that the
/// writes land in order.
static WRITTEN: Mutex<u64> = Mutex::new(0);

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The Unix second of a moment in the past.
fn unix_time_of(moment: Instant) -> u64 {
    unix_now().saturating_sub(moment.elapsed().as_secs())
}

/// How long the bot leaves a buy order up. It has to have an end here.
fn order_secs() -> u64 {
    match crate::bazaar_pricing::buy_order_max_secs() {
        0 => 1_200,
        secs => secs,
    }
}

/// None in tests, which touch no files.
fn file(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(name))
}

/// The memory of a file, an empty one if there is none yet.
fn read_memory(json: Result<Vec<u8>, std::io::Error>) -> Result<Memory, String> {
    match json {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Memory::default()),
        Err(e) => Err(e.to_string()),
        Ok(json) => serde_json::from_slice(&json).map_err(|e| e.to_string()),
    }
}

fn load() -> Engine {
    let mut engine = Engine::default();
    if let Some(prices) = file(PRICE_FILE).and_then(|p| std::fs::read(p).ok()) {
        engine.prices = serde_json::from_slice(&prices).unwrap_or_default();
    }
    let Some(path) = file(STATE_FILE) else {
        return engine;
    };
    match read_memory(std::fs::read(&path)) {
        Ok(mem) => engine.mem = mem,
        Err(e) => {
            // It may have held a click without an answer.
            warn!(
                "[NpcSell] {} is unreadable ({e}), set aside",
                path.display()
            );
            let _ = std::fs::rename(&path, path.with_extension("json.bad"));
            engine.close_day("npc_sell_state.json was unreadable", unix_now());
        }
    }
    engine
}

/// Write the memory down. False when that failed.
fn save(mem: &Memory, seq: u64) -> bool {
    let Some(path) = file(STATE_FILE) else {
        return true;
    };
    let mut written = WRITTEN.lock();
    // A newer state is on the disk already.
    if *written >= seq {
        return true;
    }
    let saved = serde_json::to_vec_pretty(mem)
        .map_err(std::io::Error::other)
        .and_then(|json| crate::utils::write_atomic(&path, &json, true));
    match saved {
        Ok(()) => *written = seq,
        Err(e) => warn!("[NpcSell] Could not save {}: {e}", path.display()),
    }
    *written == seq
}

/// Run `f` on the engine, then publish and save what it changed. Files are
/// written on a thread that may block: the bot's tasks don't wait for the disk.
fn with_engine<T>(f: impl FnOnce(&mut Engine) -> T) -> T {
    let set = globals().settings.read().clone();
    let mut engine = globals().engine.lock();
    let before = engine.mem.clone();
    let result = f(&mut engine);
    *globals().shared.write() = engine.shared(&set, unix_now());
    if engine.mem == before {
        return result;
    }
    engine.seq += 1;
    let (mem, seq) = (engine.mem.clone(), engine.seq);
    drop(engine);
    let write = move || {
        save(&mem, seq);
    };
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn_blocking(write)),
        Err(_) => write(),
    }
    result
}

/// The state is on the disk once this is true.
async fn saved_now() -> bool {
    let (mem, seq) = {
        let engine = globals().engine.lock();
        (engine.mem.clone(), engine.seq)
    };
    #[cfg(test)]
    if tests::DISK_FULL.get() {
        return false;
    }
    tokio::task::spawn_blocking(move || save(&mem, seq))
        .await
        .unwrap_or(false)
}

/// Take over the config, also when the panel saves it.
pub fn configure(config: &crate::config::Config) {
    let mode = parse_mode(&config.npc_sell).unwrap_or_else(|| {
        warn!("[NpcSell] Unknown npc_sell {:?}: off", config.npc_sell);
        Mode::Off
    });
    let old = std::mem::replace(
        &mut *globals().settings.write(),
        Settings {
            mode,
            max_day: config.npc_sell_max_coins_per_day,
            // At a gap of 0 the order would only cost work.
            min_gap: (config.npc_sell_min_gap_percent / 100.0).max(0.005),
            max_orders: config.npc_sell_max_orders,
            min_profit: config.npc_sell_least_profit as f64,
            only: config
                .npc_sell_only
                .iter()
                .map(|id| id.trim().to_uppercase())
                .collect(),
        },
    );
    if old.mode != mode {
        info!("[NpcSell] npc_sell is now {mode:?}");
    }
    with_engine(|e| {
        if !matches!(mode, Mode::One | Mode::On) {
            e.release_all("npc_sell was turned off", unix_now());
        }
        // Its single order counts until the setting was something else.
        if mode != Mode::One {
            e.mem.one = One::default();
        }
        if mode != old.mode {
            e.papers.clear();
        }
    });
}

/// Whether a good waits for the NPC, so that nobody else may sell it.
pub fn holds(name: &str, tag: Option<&str>) -> bool {
    let shared = globals().shared.read();
    if shared.goods.is_empty() {
        return false;
    }
    let (key, now) = (item_key(name), unix_now());
    shared
        .goods
        .iter()
        .any(|g| now < g.until && (g.key == key || tag == Some(g.tag.as_str())))
}

/// Whether any does: "Sell Inventory Now" knows no lists.
pub fn holds_anything() -> bool {
    let now = unix_now();
    globals().shared.read().goods.iter().any(|g| now < g.until)
}

/// What the bazaar ledger read from a chat line.
pub fn note_ledger_event(event: &LedgerChatEvent) {
    if let LedgerChatEvent::BuyClaim {
        item,
        count,
        price_each,
    } = event
    {
        with_engine(|e| e.note_claim(item, *count, *price_each, unix_now()));
    }
}

/// Every chat line, without colour codes, as soon as it comes.
pub fn note_chat(line: &str) {
    if is_cap_line(line) || line.trim_start().starts_with("You sold ") {
        with_engine(|e| e.note_chat(line, unix_now()));
    }
}

/// The bot leaves this server, for another one or because it was kicked, or its
/// inventory can't be read: the one it remembers may be from before the answer to
/// a click.
pub fn note_inventory_old() {
    globals().inventory_old.store(true, Relaxed);
}

/// The inventory was read again, which only works in the game.
pub fn note_inventory_read() {
    globals().inventory_old.store(false, Relaxed);
}

/// The stacks of the inventory the bot remembers, None while nobody knows them.
fn known_stacks(inventory: Option<&str>) -> Option<Vec<Stack>> {
    if globals().inventory_old.load(Relaxed) {
        return None;
    }
    inventory.and_then(inventory_stacks)
}

/// The sales that nobody has reported yet.
pub fn take_booked() -> Vec<SaleReport> {
    std::mem::take(&mut globals().engine.lock().booked)
}

/// Asked by the own picks when a slot is free: whether an order for the NPC takes
/// it. `read` = when the quotes were read, `own` = rank and chance to fill of the
/// best own pick, `skip` = goods the bot has orders or units of.
pub fn takes_slot(
    (read, quotes): (Instant, &HashMap<String, MarketQuote>),
    skip: &HashSet<String>,
    own: Option<(f64, f64)>,
    cfg: &BuyGateConfig,
) -> bool {
    let set = globals().settings.read().clone();
    let Some(ctx) = CONTEXT.get().filter(|_| set.mode != Mode::Off) else {
        return false;
    };
    let inventory = (ctx.inventory)();
    let Some(stacks) = known_stacks(inventory.as_deref()) else {
        return false;
    };
    // Not into units that came from somewhere else.
    let skip: HashSet<String> = skip
        .iter()
        .cloned()
        .chain(stacks.into_iter().map(|s| s.tag))
        .collect();
    let room = Room {
        purse: (ctx.purse)().unwrap_or(0) as f64,
        stacks: cleanup::stacks_left(inventory.as_deref()),
        empty: (ctx.empty_slots)(),
    };
    let price = crate::bazaar_limit::price();
    with_engine(|e| {
        e.takes_slot(
            &set,
            quotes,
            &skip,
            market::recent_trade,
            market::display_name,
            own,
            cfg,
            room,
            order_secs(),
            price,
            (unix_time_of(read), unix_now()),
        )
    })
}

// For the visit in src/bot/client/npc_visit.rs, in this order.

/// A menu was open, so the visit didn't begin.
pub fn not_begun() {
    globals().engine.lock().rest_until = unix_now() + 15;
}

/// Whether a visit that was queued may still run.
pub fn permit() -> bool {
    let set = globals().settings.read().clone();
    with_engine(|e| {
        let may = e.sells(&set)
            && !e.visiting
            && e.mem.pending.is_none()
            && e.mem.marks.iter().any(|m| m.left() > 0);
        if may {
            (e.visiting, e.shown, e.last_sold) = (true, false, None);
        }
        may
    })
}

pub fn next_click(stacks: &[Stack]) -> Option<Click> {
    let set = globals().settings.read().clone();
    globals()
        .engine
        .lock()
        .next_click(&set, stacks, needed_elsewhere, unix_now())
}

/// Not the bot's to give away: on the owner's list, for a craft or for a plan.
fn needed_elsewhere(name: &str, tag: &str) -> bool {
    crate::bazaar_pricing::kept_for_others(name, Some(tag)) || crate::bazaar_stock::holds(tag)
}

/// The click may only go out once this is on the disk: after a crash the count
/// then tells what it did.
pub async fn about_to_click(click: &Click, before: u64) -> Result<(), String> {
    with_engine(|e| e.note_click(click, before, unix_now()))?;
    if saved_now().await {
        return Ok(());
    }
    not_clicked();
    Err("the state could not be saved".to_string())
}

/// It didn't go out after all.
pub fn not_clicked() {
    with_engine(Engine::undo_click);
}

/// Name of what this visit sold last.
pub fn last_sold() -> Option<String> {
    globals().engine.lock().last_sold.clone()
}

pub fn answer() -> Answer {
    globals().engine.lock().answer.clone()
}

/// Why nothing more is sold today. Set by a line nobody expected too, whenever it
/// comes, so the visit asks until its end.
pub fn stopped() -> Option<String> {
    globals().engine.lock().mem.day.closed.clone()
}

/// Once per visit: how the window shows a sale isn't known for sure.
pub fn show_button(name: &str, lore: &[String]) {
    let mut engine = globals().engine.lock();
    if !std::mem::replace(&mut engine.shown, true) {
        info!(
            "[NpcSell] Slot {BUTTON_SLOT} after a sale: \"{name}\" | {}",
            lore.join(" / ")
        );
    }
}

pub fn visit_over(end: VisitEnd) {
    with_engine(|e| e.visit_over(end, unix_now()));
}

// ── The loop ────────────────────────────────────────────────────────────────

type Ask<T> = Box<dyn Fn() -> T + Send + Sync>;

/// What the loop needs from the bot.
pub struct Context {
    pub queue: CommandQueue,
    pub tracker: Arc<BazaarOrderTracker>,
    pub purse: Ask<Option<u64>>,
    pub inventory: Ask<Option<String>>,
    pub empty_slots: Ask<u64>,
    /// On SkyBlock and past the steps after the login, not in Limbo.
    pub on_skyblock: Ask<bool>,
    /// The bazaar is paused for AH flips: the queue would drop a buy.
    pub in_ah_window: Ask<bool>,
    /// A limit Hypixel has named in chat keeps every buy from going up.
    pub at_limit: Ask<bool>,
}

pub fn start(ctx: Context) {
    if CONTEXT.set(ctx).is_ok() {
        tokio::spawn(run());
    }
}

/// Hypixel's list, also written to [`PRICE_FILE`].
async fn fetch_prices() -> Option<Prices> {
    let client = reqwest::Client::builder()
        .user_agent("frikadellen-baf")
        .timeout(Duration::from_secs(30))
        .build()
        .ok()?;
    let body = client
        .get(PRICE_URL)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .bytes()
        .await
        .ok()?;
    // 8 MB of JSON.
    tokio::task::spawn_blocking(move || {
        let list: serde_json::Value = serde_json::from_slice(&body).ok()?;
        let prices = Prices {
            fetched: unix_now(),
            goods: parse_items(&list),
        };
        // The list has 2,000 such goods; a handful means that it changed.
        if prices.goods.len() < 100 {
            return None;
        }
        if let (Some(path), Ok(json)) = (file(PRICE_FILE), serde_json::to_vec(&prices)) {
            if let Err(e) = crate::utils::write_atomic(&path, &json, false) {
                warn!("[NpcSell] Could not save {}: {e}", path.display());
            }
        }
        Some(prices)
    })
    .await
    .ok()?
}

/// The paper orders are followed here and not when the picker asks: it does that
/// only while a slot is free. `fetched` = when the newest prices were read, once a
/// minute. `followed` = the same of the last look.
fn look_at_papers(
    followed: &mut Option<Instant>,
    fetched: Option<Instant>,
    break_comes: bool,
    quotes: impl FnOnce() -> Option<(Instant, HashMap<String, MarketQuote>)>,
) {
    if globals().engine.lock().papers.is_empty() {
        return;
    }
    if break_comes {
        with_engine(|e| e.drop_papers(order_secs(), unix_now()));
        return;
    }
    if fetched == *followed {
        return;
    }
    let Some((at, quotes)) = quotes() else { return };
    *followed = Some(at);
    with_engine(|e| {
        let quote_of = |tag: &str| quotes.get(tag).copied();
        e.follow_papers(quote_of, unix_time_of(at), order_secs());
    });
}

async fn run() {
    let Some(ctx) = CONTEXT.get() else { return };
    let mut asked: Option<Instant> = None;
    let mut followed = None;
    loop {
        tokio::time::sleep(STEP).await;
        let set = globals().settings.read().clone();
        let (idle, old) = {
            let e = globals().engine.lock();
            let idle = e.mem.marks.is_empty() && e.mem.pending.is_none();
            (
                idle,
                unix_now().saturating_sub(e.prices.fetched) >= PRICES_EVERY,
            )
        };
        if set.mode == Mode::Off && idle {
            continue;
        }
        look_at_papers(
            &mut followed,
            market::fetched_at(),
            cleanup::PRE_BREAK.load(Relaxed),
            market::all_quotes,
        );
        let due = asked.is_none_or(|t| t.elapsed().as_secs() >= PRICES_RETRY);
        if old && due && set.mode != Mode::Off && !(ctx.in_ah_window)() {
            asked = Some(Instant::now());
            match fetch_prices().await {
                Some(prices) => {
                    info!("[NpcSell] NPC prices of {} goods", prices.goods.len());
                    globals().engine.lock().prices = prices;
                }
                None => {
                    warn!("[NpcSell] Hypixel's item list could not be read, next try in an hour")
                }
            }
        }
        // Set for good by the first login.
        if !cleanup::IN_GAME.load(Relaxed) || idle {
            continue;
        }
        let now = unix_now();
        let stacks = known_stacks((ctx.inventory)().as_deref());
        if cleanup::PRE_BREAK.load(Relaxed) {
            // The pass before a break puts everything up for sale.
            with_engine(|e| {
                e.settle(stacks.as_deref(), now);
                e.release_all("a break comes", now);
            });
            continue;
        }
        let Some(stacks) = stacks.filter(|_| (ctx.on_skyblock)()) else {
            continue;
        };
        let orders = ctx.tracker.get_orders();
        let sellable = with_engine(|e| {
            e.roll_day(now);
            e.settle(Some(&stacks), now);
            e.watch(&orders, now);
            if !cleanup::BAZAAR_FLIPS_ON.load(Relaxed) {
                e.release("bazaar flips are off", now, |m| !m.sent);
            }
            now >= e.rest_until
                && !e.visiting
                && e.next_click(&set, &stacks, needed_elsewhere, now).is_some()
        });
        // Started now, a command must not run into the AH flip window.
        if cleanup::is_active()
            || crate::stealth::micro_pause_active()
            || crate::stealth::countdown_due_now()
            || (ctx.in_ah_window)()
            || ctx.queue.critical_queued()
        {
            continue;
        }
        if sellable {
            run_or_drop(&ctx.queue, CommandType::NpcSell, false).await;
            continue;
        }
        if !ctx.queue.is_empty() || (ctx.at_limit)() {
            continue;
        }
        let wanted = globals()
            .engine
            .lock()
            .mem
            .marks
            .iter()
            .find(|m| !m.sent)
            .map(|m| m.tag.clone());
        let Some(tag) = wanted else { continue };
        let quote = market::quote_by_tag(&tag);
        let Some(mark) = with_engine(|e| e.place_waiting(&set, quote, now)) else {
            continue;
        };
        // A restart must know the order: its goods would be sold as others are.
        if !saved_now().await {
            with_engine(|e| e.close_day("the state could not be saved", now));
            continue;
        }
        let cmd = CommandType::BazaarBuyOrder {
            item_name: mark.name,
            item_tag: Some(mark.tag),
            amount: mark.units,
            price_per_unit: mark.price,
        };
        run_or_drop(&ctx.queue, cmd, true).await;
    }
}

/// Queue a command and wait for its end. One that can't start in time is taken
/// back. The visit is not `interruptible`: it gives way to an AH buy by itself,
/// between its clicks.
async fn run_or_drop(queue: &CommandQueue, cmd: CommandType, interruptible: bool) {
    let id = queue.enqueue(cmd, CommandPriority::High, interruptible);
    let deadline = Instant::now() + START_MAX;
    while queue.contains_command_id(&id) {
        if Instant::now() >= deadline && queue.remove_queued(&id) {
            debug!("[NpcSell] A command could not start in time: dropped");
            return;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    thread_local!(
        /// The state can't be written down.
        pub(crate) static DISK_FULL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }
    );

    /// 2026-12-27 12:00 UTC.
    const NOON: u64 = 20_814 * DAY_SECS + 43_200;
    const FISH: &str = "ENCHANTED_COOKED_FISH";
    const FISH_NAME: &str = "Enchanted Cooked Fish";

    /// For the web server's test.
    pub(crate) fn mode_set() -> Mode {
        globals().settings.read().mode
    }

    // For the tests of the window, in this thread's own engine.

    /// Goods that were claimed from orders for the NPC: id, name, what the NPC
    /// pays, units.
    pub(crate) fn bought(goods: &[(&str, &str, u64, u64)]) {
        *globals().settings.write() = settings(Mode::On);
        *globals().engine.lock() = Engine::default();
        with_engine(|e| {
            let now = unix_now();
            e.roll_day(now);
            for (tag, name, npc, units) in goods {
                let mut m = mark(tag, name, *npc, *units, now);
                (m.sent, m.up, m.gone) = (true, true, Some(now));
                (m.claimed, m.waiting) = (*units, Some(now));
                e.mem.marks.push(m);
            }
        });
    }

    /// Coins from the NPC today, whether a click waits for its answer, and why
    /// nothing more is sold today.
    pub(crate) fn told() -> (u64, bool, Option<String>) {
        let e = globals().engine.lock();
        (
            e.mem.day.coins,
            e.mem.pending.is_some(),
            e.mem.day.closed.clone(),
        )
    }

    pub(crate) fn sold(tag: &str) -> Option<u64> {
        globals()
            .engine
            .lock()
            .mem
            .marks
            .iter()
            .find(|m| m.tag == tag)
            .map(|m| m.sold)
    }

    pub(crate) fn visiting() -> bool {
        globals().engine.lock().visiting
    }

    /// What the loop makes of a click without an answer, `later` seconds from now.
    pub(crate) fn settled_by(inventory: Option<&str>, later: u64) {
        let stacks = known_stacks(inventory);
        with_engine(|e| e.settle(stacks.as_deref(), unix_now() + later));
    }

    pub(crate) fn is_out(tag: &str) -> bool {
        globals().engine.lock().mem.day.out.contains(tag)
    }

    // ── Helpers ─────────────────────────────────────────────────────────────

    fn settings(mode: Mode) -> Settings {
        Settings {
            mode,
            max_day: 100_000_000,
            min_gap: 0.025,
            max_orders: 3,
            min_profit: 150_000.0,
            only: HashSet::new(),
        }
    }

    fn mark(tag: &str, name: &str, npc: u64, units: u64, placed: u64) -> Mark {
        Mark {
            tag: tag.into(),
            name: name.into(),
            npc,
            price: npc as f64 * 0.95,
            units,
            placed,
            ..Mark::default()
        }
    }

    /// Bid, and instant sells in units an hour.
    fn quote(bid: f64, per_hour: f64) -> MarketQuote {
        MarketQuote {
            best_bid: bid,
            best_ask: bid * 1.1,
            sell_moving_week: per_hour * 168.0,
            buy_moving_week: per_hour * 168.0,
        }
    }

    /// The live settings.
    fn gates() -> BuyGateConfig {
        BuyGateConfig {
            volume_share: 0.1,
            max_order_value: 45e6,
            ..BuyGateConfig::default()
        }
    }

    const ROOM: Room = Room {
        purse: 3.3e9,
        stacks: 6,
        empty: 30,
    };

    /// An engine that knows what the NPC pays for the fish, and has paid it.
    fn engine() -> Engine {
        let mut e = Engine {
            prices: Prices {
                fetched: NOON - 60,
                goods: BTreeMap::from([(FISH.to_string(), 150_000)]),
            },
            ..Engine::default()
        };
        e.mem.proven.insert(FISH.to_string(), 150_000);
        e.roll_day(NOON);
        e
    }

    /// 5% under the NPC, 280M sold an hour.
    fn fish() -> HashMap<String, MarketQuote> {
        HashMap::from([(FISH.to_string(), quote(142_747.0, 1_962.0))])
    }

    struct Asked<'a> {
        set: &'a Settings,
        quotes: &'a HashMap<String, MarketQuote>,
        skip: &'a [&'a str],
        own: Option<(f64, f64)>,
        room: Room,
        now: u64,
    }

    /// With quotes from 15 seconds ago, and an order that stays for 12 minutes.
    fn ask(e: &mut Engine, a: Asked) -> bool {
        let skip = a.skip.iter().map(|s| s.to_string()).collect();
        let name = |tag: &str| Some(tag.replace('_', " "));
        e.takes_slot(
            a.set,
            a.quotes,
            &skip,
            |_| None,
            name,
            a.own,
            &gates(),
            a.room,
            720,
            0.0,
            (a.now - 15, a.now),
        )
    }

    fn asked(e: &mut Engine, mode: Mode) -> bool {
        let (set, quotes) = (settings(mode), fish());
        ask(
            e,
            Asked {
                set: &set,
                quotes: &quotes,
                skip: &[],
                own: None,
                room: ROOM,
                now: NOON,
            },
        )
    }

    fn stack(slot: usize, tag: &str, count: u64) -> Stack {
        Stack {
            slot,
            tag: tag.into(),
            count,
            uuid: false,
        }
    }

    /// An engine with claimed fish that wait for the NPC.
    fn waiting(units: u64) -> Engine {
        let mut e = engine();
        e.mem.marks.push(Mark {
            sent: true,
            price: 142_747.1,
            ..mark(FISH, FISH_NAME, 150_000, units, NOON - 300)
        });
        e.note_claim(FISH_NAME, units, 142_747.1, NOON);
        e
    }

    fn next(e: &Engine, stacks: &[Stack], now: u64) -> Option<Click> {
        e.next_click(&settings(Mode::On), stacks, |_, _| false, now)
    }

    /// The same with a click on 64 of them under way in an open window.
    fn clicked() -> Engine {
        let mut e = waiting(100);
        e.visiting = true;
        let click = next(&e, &[stack(54, FISH, 64), stack(55, FISH, 36)], NOON).unwrap();
        e.note_click(&click, 100, NOON).unwrap();
        e
    }

    const PAID: &str = "You sold Enchanted Cooked Fish x64 for 9,600,000 Coins!";

    fn closed(e: &Engine) -> Option<&str> {
        e.mem.day.closed.as_deref()
    }

    // ── Prices and lines ────────────────────────────────────────────────────

    #[test]
    fn the_mode_is_one_of_four_words() {
        assert_eq!(parse_mode(" ON "), Some(Mode::On));
        assert_eq!(parse_mode("one"), Some(Mode::One));
        assert_eq!(parse_mode("log"), Some(Mode::Log));
        assert_eq!(
            (parse_mode("off"), parse_mode("")),
            (Some(Mode::Off), Some(Mode::Off))
        );
        assert_eq!(parse_mode("yes"), None);
    }

    #[test]
    fn only_plain_goods_with_a_whole_npc_price_are_taken_from_the_list() {
        let list = json!({"success": true, "items": [
            {"id": "HELIXIS", "material": "PAPER", "npc_sell_price": 512000},
            {"id": "HALF", "material": "WOOD", "npc_sell_price": 0.5},
            {"id": "FRACTION", "material": "WOOD", "npc_sell_price": 3.5},
            {"id": "FREE", "material": "WOOD"},
            {"id": "BOUND", "material": "PAPER", "npc_sell_price": 5000, "soulbound": "COOP"},
            {"id": "SINGLE", "material": "PAPER", "npc_sell_price": 5000, "unstackable": true},
            {"id": "OWN_ID", "material": "PAPER", "npc_sell_price": 5000, "has_uuid": true},
            {"id": "ENCHANTED_ENDER_PEARL", "material": "ENDER_PEARL", "npc_sell_price": 200},
        ]});
        assert_eq!(
            parse_items(&list),
            BTreeMap::from([("HELIXIS".to_string(), 512_000)])
        );
        assert!(parse_items(&json!({"success": false})).is_empty());
    }

    #[test]
    fn hypixels_sale_line_is_read_and_a_players_is_not() {
        let sold = |line| parse_sold(line);
        assert_eq!(
            sold("You sold Enchanted Glacite x64 for 122,880 Coins!"),
            Some(("Enchanted Glacite".into(), 64, 122_880.0))
        );
        assert_eq!(
            sold("You sold Jaderald for 1,000,000 Coins!"),
            Some(("Jaderald".into(), 1, 1e6))
        );
        assert_eq!(sold("You sold Torch x1 for 0.3 Coins!").unwrap().2, 0.3);
        for line in [
            "[MVP+] Someone: You sold Enchanted Glacite x64 for 122,880 Coins!",
            "You sold Enchanted Glacite x64!",
            "[Bazaar] Sold 15x Packmaster Shard for 34,500,207 coins!",
        ] {
            assert_eq!(sold(line), None, "{line}");
        }
        let cap = "You've reached the daily limit of coins you may earn from NPC shops.";
        assert!(is_cap_line(cap));
        assert!(!is_cap_line(&format!("[VIP] Someone: {cap}")));
    }

    // ── What is ordered ─────────────────────────────────────────────────────

    #[test]
    fn an_order_needs_the_gap_and_enough_instant_sells() {
        let cfg = gates();
        let lim = Limits {
            cfg: &cfg,
            min_gap: 0.025,
            cost: 1e9,
            units: 384,
            day_left: 1 << 40,
            order_hours: 0.2,
            limit_price: 0.0,
        };
        let plan = |npc, bid, per_hour| plan("X", npc, quote(bid, per_hour), None, &lim);
        // 102,500 / 1.025 = 100,000.
        assert!(plan(102_500, 99_999.9, 1_200.0).is_some());
        assert!(plan(102_500, 100_000.0, 1_200.0).is_none(), "one tick less");
        assert!(
            plan(102_500, 99_999.9, 990.0).is_none(),
            "under 100M an hour"
        );
        // From 4% on 20M an hour are enough.
        assert!(plan(105_000, 99_999.9, 210.0).is_some());
        assert!(plan(105_000, 99_999.9, 190.0).is_none());
        // Over the NPC's price, and a good nobody bids for.
        assert!(plan(90_000, 99_999.9, 9_999.0).is_none());
        assert!(plan(90_000, 0.0, 9_999.0).is_none());
    }

    #[test]
    fn an_order_keeps_to_volume_cost_stacks_and_the_day() {
        let cfg = gates();
        let base = Limits {
            cfg: &cfg,
            min_gap: 0.025,
            cost: 1e9,
            units: 384,
            day_left: 1 << 40,
            order_hours: 0.2,
            limit_price: 0.0,
        };
        let units = |per_hour, lim: &Limits| {
            plan("X", 105_000, quote(99_999.9, per_hour), None, lim).map(|p| p.units)
        };
        assert_eq!(units(1_500.0, &base), Some(150), "10% of the hour");
        assert_eq!(units(90_000.0, &base), Some(384), "6 stacks");
        assert_eq!(
            units(
                90_000.0,
                &Limits {
                    units: 9_999,
                    ..base
                }
            ),
            Some(450),
            "45M"
        );
        assert_eq!(units(90_000.0, &Limits { cost: 3e6, ..base }), Some(30));
        assert_eq!(
            units(
                90_000.0,
                &Limits {
                    day_left: 1_050_000,
                    ..base
                }
            ),
            Some(10)
        );
        assert_eq!(
            units(
                90_000.0,
                &Limits {
                    day_left: 104_999,
                    ..base
                }
            ),
            None
        );
        // Not for next to nothing.
        assert_eq!(units(90_000.0, &Limits { units: 2, ..base }), None);
    }

    #[test]
    fn the_limit_price_and_a_quiet_hour_count_against_an_order() {
        let cfg = gates();
        let lim = Limits {
            cfg: &cfg,
            min_gap: 0.025,
            cost: 1e9,
            units: 384,
            day_left: 1 << 40,
            order_hours: 0.2,
            limit_price: 0.0,
        };
        let rank = |busy, limit_price| {
            plan(
                "X",
                105_000,
                quote(99_999.9, 1_500.0),
                busy,
                &Limits { limit_price, ..lim },
            )
            .unwrap()
            .rank
        };
        // 15M of buying at 0.005 a coin.
        assert!((rank(None, 0.0) - rank(None, 0.005) - 75_000.0).abs() < 1.0);
        assert!(rank(Some(0.3), 0.0) < rank(None, 0.0));
        assert_eq!(rank(Some(3.0), 0.0), rank(None, 0.0));
    }

    #[test]
    fn off_and_log_order_nothing() {
        let mut e = engine();
        assert!(!asked(&mut e, Mode::Off));
        assert!(e.papers.is_empty());
        assert!(!asked(&mut e, Mode::Log), "the own pick goes ahead");
        assert!(e.mem.marks.is_empty());
        // 10% of 1,962 an hour, once.
        assert_eq!(e.papers[0].plan.units, 196);
        asked(&mut e, Mode::Log);
        assert_eq!(e.papers.len(), 1);
    }

    #[test]
    fn a_good_without_a_bazaar_name_makes_way_for_the_next() {
        let mut e = engine();
        e.prices.goods.insert("NAMELESS".into(), 200_000);
        let quotes = HashMap::from([
            ("NAMELESS".to_string(), quote(142_747.0, 1_962.0)),
            (FISH.to_string(), quote(142_747.0, 1_962.0)),
        ]);
        let named = |tag: &str| (tag == FISH).then(|| FISH_NAME.to_string());
        let on = settings(Mode::On);
        assert!(e.takes_slot(
            &on,
            &quotes,
            &HashSet::new(),
            |_| None,
            named,
            None,
            &gates(),
            ROOM,
            720,
            0.0,
            (NOON, NOON)
        ));
        assert_eq!(e.mem.marks[0].tag, FISH);
    }

    #[test]
    fn a_paper_order_is_followed_and_counts_for_the_day() {
        let mut e = engine();
        asked(&mut e, Mode::Log);
        let mut quotes = fish();
        let mut follow = |e: &mut Engine, secs: u64, traded: f64| {
            quotes.get_mut(FISH).unwrap().sell_moving_week += traded;
            e.follow_papers(|tag| quotes.get(tag).copied(), NOON + secs, 720);
            e.papers.first().map(|p| p.filled as u64)
        };
        // 100 units were sold since the quote it was decided on, 60% of them ours.
        // That was 15 s before the order: it gets 45 s of the 60.
        assert_eq!(follow(&mut e, 45, 100.1), Some(45));
        // The same prices again.
        assert_eq!(follow(&mut e, 45, 0.0), Some(45));
        assert_eq!(follow(&mut e, 105, 100.1), Some(105));
        // The oldest half hour leaves the 7-day counter.
        assert_eq!(follow(&mut e, 165, -900.0), Some(105));
        // A price read without the good: the next one covers both minutes.
        e.follow_papers(|_| None, NOON + 225, 720);
        assert_eq!(follow(&mut e, 285, 50.1), Some(135));
        assert_eq!(follow(&mut e, 719, 0.0), Some(135));
        assert_eq!(follow(&mut e, 720, 0.0), None);
        assert_eq!(e.paper_coins, (NOON / DAY_SECS, 135 * 150_000));
        // That much of the day is used up.
        let left = |e: &mut Engine, max_day| {
            let set = Settings {
                max_day,
                ..settings(Mode::Log)
            };
            ask(
                e,
                Asked {
                    set: &set,
                    quotes: &fish(),
                    skip: &[],
                    own: None,
                    room: ROOM,
                    now: NOON + 780,
                },
            );
            e.papers.first().map(|p| p.plan.units)
        };
        assert_eq!(left(&mut e, 135 * 150_000), None);
        assert_eq!(left(&mut e, 235 * 150_000), Some(100));
    }

    #[test]
    fn a_paper_order_that_is_full_makes_room_at_once() {
        let mut e = engine();
        asked(&mut e, Mode::Log);
        let now = quote(142_747.0, 1_962.0 + 1_000.0);
        e.follow_papers(|_| Some(now), NOON + 105, 720);
        assert!(e.papers.is_empty());
        assert_eq!(e.paper_coins.1, 196 * 150_000, "no more than it ordered");
    }

    /// The prices may come late, in an AH flip window for example: what was sold
    /// after the order's time is not on paper either.
    #[test]
    fn a_paper_order_gets_no_more_than_its_twelve_minutes() {
        let after = |secs: u64, bid: f64| {
            let mut e = engine();
            asked(&mut e, Mode::Log);
            // 1,001 an hour, 60% of them ours while the bid is the best.
            let traded = 1_001.0 * (secs + 15) as f64 / 3600.0;
            let now = MarketQuote {
                sell_moving_week: 1_962.0 * 168.0 + traded,
                ..quote(bid, 0.0)
            };
            e.follow_papers(|_| Some(now), NOON + secs, 720);
            (e.papers.len(), e.paper_coins.1 / 150_000)
        };
        assert_eq!(after(660, 142_747.0), (1, 0), "still open");
        assert_eq!(after(720, 142_747.0), (0, 120));
        assert_eq!(after(1_980, 142_747.0), (0, 120));
        // Outbid somewhere in between: half of it.
        assert_eq!(after(1_980, 142_900.0), (0, 60));
    }

    /// All 21 slots are taken most of the time, and then the picker asks nobody.
    #[test]
    fn paper_orders_are_followed_without_a_free_slot() {
        let start = || {
            let mut e = engine();
            asked(&mut e, Mode::Log);
            let now = unix_now();
            (e.papers[0].placed, e.papers[0].read) = (now - 30, now - 45);
            *globals().engine.lock() = e;
        };
        let on_paper = || {
            let e = globals().engine.lock();
            (e.papers.len(), e.paper_coins.1 / 150_000)
        };
        let traded = quote(142_747.0, 1_962.0 + 1.0);
        let prices = |at| move || Some((at, HashMap::from([(FISH.to_string(), traded)])));
        let (mut followed, at) = (None, Instant::now());
        start();
        // Nothing has been read yet.
        look_at_papers(&mut followed, None, false, || None);
        assert_eq!((followed, on_paper()), (None, (1, 0)));
        look_at_papers(&mut followed, Some(at), false, prices(at));
        assert_eq!(followed, Some(at));
        // 168 units were sold in 45 s, 60% of those of the last 30 s are ours.
        let filled = globals().engine.lock().papers[0].filled;
        assert!((65.0..70.0).contains(&filled), "{filled}");
        // Each price counts once.
        look_at_papers(&mut followed, Some(at), false, || panic!("nothing new"));
        // Its time is over at the next one.
        globals().engine.lock().papers[0].placed -= 3_600;
        let at = Instant::now();
        look_at_papers(&mut followed, Some(at), false, prices(at));
        assert!(matches!(on_paper(), (0, 65..70)));
        // A rest break: the normal sellers get what has filled.
        start();
        globals().engine.lock().papers[0].filled = 50.0;
        look_at_papers(&mut followed, Some(at), true, prices(at));
        assert_eq!(on_paper(), (0, 0));
    }

    #[test]
    fn a_real_order_is_marked_and_waits_for_its_moment() {
        let mut e = engine();
        assert!(asked(&mut e, Mode::On));
        let m = e.mem.marks[0].clone();
        assert_eq!(
            (m.tag.as_str(), m.units, m.npc, m.price),
            (FISH, 196, 150_000, 142_747.1)
        );
        assert!(!m.sent && !m.one);
        // The slot stays its own until it is placed.
        assert!(asked(&mut e, Mode::On));
        assert_eq!(e.mem.marks.len(), 1);
        let placed = e
            .place_waiting(&settings(Mode::On), fish().get(FISH).copied(), NOON + 20)
            .unwrap();
        assert!(placed.sent && placed.placed == NOON + 20);
        assert_eq!((placed.price, placed.units), (142_747.1, 196));
        // Up, it is no reason for a second one.
        assert!(!asked(&mut e, Mode::On));
        assert_eq!(e.mem.marks.len(), 1);
    }

    #[test]
    fn an_own_pick_that_brings_more_goes_first() {
        let own = |own| {
            let (mut e, set, quotes) = (engine(), settings(Mode::On), fish());
            ask(
                &mut e,
                Asked {
                    set: &set,
                    quotes: &quotes,
                    skip: &[],
                    own,
                    room: ROOM,
                    now: NOON,
                },
            )
        };
        assert!(own(None));
        // The usual: 1M expected, 40% fill.
        assert!(own(Some((400_000.0, 0.4))));
        assert!(!own(Some((4_000_000.0, 0.4))));
    }

    #[test]
    fn a_small_gain_is_not_worth_the_clicks() {
        let (mut e, set) = (engine(), settings(Mode::On));
        // A single stack: 464k if it fills.
        let quotes = HashMap::from([(FISH.to_string(), quote(145_900.0, 1_000.0))]);
        let room = Room { stacks: 1, ..ROOM };
        assert!(!ask(
            &mut e,
            Asked {
                set: &set,
                quotes: &quotes,
                skip: &[],
                own: None,
                room,
                now: NOON
            }
        ));
    }

    #[test]
    fn no_order_without_a_young_price_list() {
        let mut e = engine();
        e.prices.fetched = NOON - PRICES_MAX_AGE - 1;
        assert!(!asked(&mut e, Mode::On));
        e.prices = Prices::default();
        assert!(!asked(&mut e, Mode::On));
        assert!(e.mem.marks.is_empty());
    }

    #[test]
    fn goods_with_another_use_are_never_ordered() {
        let on = settings(Mode::On);
        let try_with = |tag: &str, set: &Settings, skip: &[&str], prepare: &dyn Fn(&mut Engine)| {
            let mut e = engine();
            e.prices.goods = BTreeMap::from([(tag.to_string(), 150_000)]);
            prepare(&mut e);
            let quotes = HashMap::from([(tag.to_string(), quote(142_747.0, 1_962.0))]);
            ask(
                &mut e,
                Asked {
                    set,
                    quotes: &quotes,
                    skip,
                    own: None,
                    room: ROOM,
                    now: NOON,
                },
            )
        };
        let nothing = |_: &mut Engine| {};
        assert!(try_with("NPC_TEST_PLAIN", &on, &[], &nothing));
        // Orders or units of it are there already.
        assert!(!try_with(
            "NPC_TEST_PLAIN",
            &on,
            &["NPC_TEST_PLAIN"],
            &nothing
        ));
        // Out for the day, or its order never came up a moment ago.
        assert!(!try_with("NPC_TEST_PLAIN", &on, &[], &|e| {
            e.mem.day.out.insert("NPC_TEST_PLAIN".into());
        }));
        assert!(!try_with("NPC_TEST_PLAIN", &on, &[], &|e| {
            e.resting.insert("NPC_TEST_PLAIN".into(), NOON + 1);
        }));
        // Only what the owner named.
        let only = Settings {
            only: HashSet::from(["HELIXIS".to_string()]),
            ..on.clone()
        };
        assert!(!try_with("NPC_TEST_PLAIN", &only, &[], &nothing));
        assert!(try_with("HELIXIS", &only, &[], &nothing));
        // Shards, essences, books, what doesn't stack, the owner's skip list.
        for tag in [
            "SHARD_POWER_DRAGON",
            "ESSENCE_WITHER",
            "ENCHANTMENT_GROWTH_6",
            "FLAWLESS_ONYX_GEM",
            "REFINED_TUNGSTEN",
        ] {
            assert!(!try_with(tag, &on, &[], &nothing), "{tag}");
        }
        // Collected for a plan.
        crate::bazaar_stock::tests::collected("NPC_TEST_PLAN", "Npc Test Plan", 1);
        assert!(!try_with("NPC_TEST_PLAN", &on, &[], &nothing));
    }

    #[test]
    fn orders_keep_to_their_number_the_day_and_the_inventory() {
        let quotes = |tags: &[&str]| -> HashMap<String, MarketQuote> {
            tags.iter()
                .map(|t| (t.to_string(), quote(142_747.0, 1_962.0)))
                .collect()
        };
        let try_with = |set: &Settings, room: Room, marks: &[(&str, u64)]| {
            let mut e = engine();
            for (tag, units) in marks {
                e.mem.marks.push(Mark {
                    sent: true,
                    ..mark(tag, tag, 150_000, *units, NOON)
                });
            }
            let took = ask(
                &mut e,
                Asked {
                    set,
                    quotes: &quotes(&[FISH]),
                    skip: &[],
                    own: None,
                    room,
                    now: NOON,
                },
            );
            took.then(|| e.mem.marks.last().unwrap().units)
        };
        let on = settings(Mode::On);
        assert_eq!(try_with(&on, ROOM, &[("A", 64), ("B", 64)]), Some(196));
        assert_eq!(
            try_with(&on, ROOM, &[("A", 64), ("B", 64), ("C", 64)]),
            None
        );
        assert_eq!(
            try_with(
                &Settings {
                    max_orders: 0,
                    ..on.clone()
                },
                ROOM,
                &[]
            ),
            None
        );
        // The open order may still bring 76.8M: 23.2M are left of the day.
        assert_eq!(try_with(&on, ROOM, &[("A", 512)]), Some(154));
        assert_eq!(try_with(&on, ROOM, &[("A", 666)]), None);
        // 12 free slots: 8 stay free, 2 are for the open order.
        assert_eq!(
            try_with(&on, Room { empty: 12, ..ROOM }, &[("A", 100)]),
            Some(128)
        );
        assert_eq!(try_with(&on, Room { stacks: 2, ..ROOM }, &[]), Some(128));
        assert_eq!(try_with(&on, Room { stacks: 0, ..ROOM }, &[]), None);
        // 10% of the purse: 10M.
        assert_eq!(
            try_with(
                &on,
                Room {
                    purse: 100e6,
                    ..ROOM
                },
                &[]
            ),
            Some(70)
        );
        crate::bazaar_limit::tests::USED.set(Some(15e9));
        assert_eq!(
            try_with(&on, ROOM, &[]),
            None,
            "Hypixel's bazaar limit is used up"
        );
        crate::bazaar_limit::tests::USED.set(None);
    }

    #[test]
    fn the_first_order_of_a_good_is_small() {
        let mut e = engine();
        e.mem.proven.clear();
        assert!(asked(&mut e, Mode::On));
        assert_eq!(e.mem.marks[0].units, 70, "10M");
        // Another price than the one that was paid counts as new.
        let mut e = engine();
        e.mem.proven.insert(FISH.into(), 149_000);
        assert!(asked(&mut e, Mode::On));
        assert_eq!(e.mem.marks[0].units, 70);
    }

    #[test]
    fn stage_one_is_one_small_order_and_ends_with_its_sale() {
        let mut e = engine();
        let set = settings(Mode::One);
        // Not even an own pick of 10M an hour comes before the test.
        let quotes = fish();
        let one = |e: &mut Engine, now| {
            ask(
                e,
                Asked {
                    set: &set,
                    quotes: &quotes,
                    skip: &[],
                    own: Some((4e6, 0.4)),
                    room: ROOM,
                    now,
                },
            )
        };
        assert!(one(&mut e, NOON));
        assert_eq!(e.mem.marks[0].units, 21, "3M");
        assert!(
            e.place_waiting(&set, quotes.get(FISH).copied(), NOON)
                .unwrap()
                .one
        );
        assert!(!one(&mut e, NOON + 60), "no second one while it is up");
        e.note_claim(FISH_NAME, 21, 142_747.1, NOON + 90);
        let click = e
            .next_click(&set, &[stack(60, FISH, 21)], |_, _| false, NOON + 91)
            .unwrap();
        e.note_click(&click, 21, NOON + 91).unwrap();
        e.note_chat(
            "You sold Enchanted Cooked Fish x21 for 3,150,000 Coins!",
            NOON + 92,
        );
        e.watch(&[], NOON + 95);
        assert!(e.mem.marks.is_empty() && e.mem.one.over);
        // Back to log by itself, for days if need be.
        assert!(!e.orders_for_real(&set));
        assert!(!one(&mut e, NOON + 100_000 - 40_000));
        assert!(e.mem.marks.is_empty());
        assert!(e.orders_for_real(&settings(Mode::On)));
    }

    #[test]
    fn a_limit_of_no_orders_holds_in_every_stage() {
        for mode in [Mode::Log, Mode::One, Mode::On] {
            let mut e = engine();
            let set = Settings {
                max_orders: 0,
                ..settings(mode)
            };
            let took = ask(
                &mut e,
                Asked {
                    set: &set,
                    quotes: &fish(),
                    skip: &[],
                    own: None,
                    room: ROOM,
                    now: NOON,
                },
            );
            assert!(
                !took && e.mem.marks.is_empty() && e.papers.is_empty(),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn an_order_below_the_least_profit_is_left_out_except_in_stage_one() {
        for (mode, min_profit, wanted) in [
            (Mode::Log, 1e9, false),
            (Mode::Log, 50_000.0, true),
            (Mode::On, 1e9, false),
            (Mode::On, 50_000.0, true),
            (Mode::One, 1e9, true),
        ] {
            let mut e = engine();
            let set = Settings {
                min_profit,
                ..settings(mode)
            };
            ask(
                &mut e,
                Asked {
                    set: &set,
                    quotes: &fish(),
                    skip: &[],
                    own: None,
                    room: ROOM,
                    now: NOON,
                },
            );
            let ordered = !e.mem.marks.is_empty() || !e.papers.is_empty();
            assert_eq!(ordered, wanted, "{mode:?} {min_profit}");
        }
    }

    #[test]
    fn stage_one_gives_up_after_five_orders_that_stay_empty() {
        let mut e = engine();
        for i in 0..5 {
            assert!(!e.mem.one.over, "{i}");
            let at = NOON + i * 1_200;
            e.mem.marks.push(Mark {
                sent: true,
                up: true,
                one: true,
                ..mark(FISH, FISH_NAME, 150_000, 21, at)
            });
            e.watch(&[], at + 720);
            e.watch(&[], at + 720 + MISSING_SECS);
            assert!(e.mem.marks.is_empty());
        }
        assert!(e.mem.one.over);
    }

    #[test]
    fn an_order_whose_moment_passed_is_dropped() {
        let on = settings(Mode::On);
        let wanted = || {
            let mut e = engine();
            assert!(asked(&mut e, Mode::On));
            e
        };
        let at = |bid| Some(quote(bid, 1_962.0));
        assert!(
            wanted()
                .place_waiting(&on, at(142_747.0), NOON + 91)
                .is_none(),
            "too late"
        );
        // Outbid meanwhile: at the price of now, as long as the gap holds.
        let dearer = wanted()
            .place_waiting(&on, at(143_000.0), NOON + 9)
            .unwrap();
        assert_eq!(
            (dearer.price, dearer.units),
            (143_000.1, 195),
            "for the same coins"
        );
        assert!(
            wanted()
                .place_waiting(&on, at(147_000.0), NOON + 9)
                .is_none(),
            "2% over the NPC's only"
        );
        assert!(wanted()
            .place_waiting(&settings(Mode::Log), at(142_747.0), NOON + 9)
            .is_none());
        let mut e = wanted();
        e.close_day("a test", NOON);
        assert!(e.place_waiting(&on, at(142_747.0), NOON + 9).is_none());
        assert!(e.mem.marks.is_empty());
    }

    // ── The order's life ────────────────────────────────────────────────────

    fn tracked(name: &str, price: f64) -> TrackedBazaarOrder {
        TrackedBazaarOrder {
            item_name: name.into(),
            amount: 100,
            price_per_unit: price,
            is_buy_order: true,
            status: "open".into(),
            placed_at: NOON,
        }
    }

    #[test]
    fn an_order_that_never_came_up_is_forgotten_and_rests() {
        let mut e = engine();
        e.mem.marks.push(Mark {
            sent: true,
            ..mark(FISH, FISH_NAME, 150_000, 100, NOON)
        });
        // Orders of the same good at another price are not it.
        e.watch(&[tracked(FISH_NAME, 100_000.0)], NOON + 5);
        assert_eq!(e.mem.marks.len(), 1);
        e.watch(&[], NOON + 5 + MISSING_SECS);
        assert!(e.mem.marks.is_empty());
        assert!(!asked(&mut e, Mode::On));
    }

    #[test]
    fn an_order_that_came_down_empty_is_over() {
        let mut e = engine();
        let m = Mark {
            sent: true,
            ..mark(FISH, FISH_NAME, 150_000, 100, NOON)
        };
        let order = tracked("§aEnchanted Cooked Fish", m.price);
        e.mem.marks.push(m);
        e.watch(std::slice::from_ref(&order), NOON + 30);
        // Gone from the list for a moment only.
        e.watch(&[], NOON + 60);
        e.watch(std::slice::from_ref(&order), NOON + 70);
        e.watch(&[], NOON + 740);
        assert_eq!(e.mem.marks.len(), 1);
        e.watch(&[], NOON + 740 + MISSING_SECS);
        assert!(e.mem.marks.is_empty());
        assert!(
            !asked(&mut e, Mode::On),
            "not the same good again right away"
        );
    }

    /// Compacted Sunflower on 12-27 was claimed at 67 s and at 719 s; 6 of 122
    /// orders of that day came down after 17 minutes or more.
    #[test]
    fn a_part_that_is_claimed_late_goes_to_the_npc_too() {
        let mut e = engine();
        let m = Mark {
            sent: true,
            price: 142_747.1,
            ..mark(FISH, FISH_NAME, 150_000, 196, NOON)
        };
        let up = [tracked(FISH_NAME, m.price)];
        e.mem.marks.push(m);
        let left = |e: &mut Engine, up: &[TrackedBazaarOrder], secs: u64| {
            e.watch(up, NOON + secs);
            e.mem.marks.first().map(Mark::left)
        };
        for (at, count) in [(67, 64), (719, 64), (1_500, 5)] {
            assert_eq!(left(&mut e, &up, at - 1), Some(0));
            e.note_claim(FISH_NAME, count, 142_747.1, NOON + at);
            let stack = [stack(54, FISH, count)];
            // Each part has its ten minutes.
            assert!(next(&e, &stack, NOON + at + HOLD_SECS - 1).is_some());
            assert!(next(&e, &stack, NOON + at + HOLD_SECS).is_none());
            let click = next(&e, &stack, NOON + at + 5).unwrap();
            e.note_click(&click, count, NOON + at + 5).unwrap();
            let line = format!("You sold {FISH_NAME} x{count} for {} Coins!", click.coins);
            e.note_chat(&line, NOON + at + 6);
        }
        // Down at last.
        assert_eq!(left(&mut e, &[], 1_510), Some(0));
        assert_eq!(left(&mut e, &[], 1_510 + MISSING_SECS), None);
        assert_eq!(e.mem.day.coins, 133 * 150_000);
        // A part that the NPC doesn't get in time ends it, order or not.
        let mut e = waiting(64);
        e.mem.marks[0].units = 196;
        assert_eq!(left(&mut e, &up, HOLD_SECS - 1), Some(64));
        assert_eq!(left(&mut e, &up, HOLD_SECS), None);
    }

    #[test]
    fn an_order_that_was_missing_for_a_while_goes_on() {
        let mut e = waiting(64);
        e.mem.marks[0].units = 196;
        let up = [tracked(FISH_NAME, 142_747.1)];
        e.watch(&[], NOON);
        e.watch(&[], NOON + MISSING_SECS);
        assert!(e.mem.marks[0].gone.is_some());
        e.watch(&up, NOON + 70);
        assert!(e.mem.marks[0].gone.is_none());
        // All of it is claimed, the list just doesn't know yet.
        e.note_claim(FISH_NAME, 132, 142_747.1, NOON + 80);
        e.watch(&up, NOON + 82);
        assert!(e.mem.marks[0].gone.is_some());
    }

    #[test]
    fn only_units_from_the_marked_order_count() {
        let mut e = engine();
        e.mem.marks.push(Mark {
            sent: true,
            price: 142_747.1,
            ..mark(FISH, FISH_NAME, 150_000, 196, NOON)
        });
        // Another good, and an order at another price (a night order).
        e.note_claim("Enchanted Raw Fish", 64, 142_747.1, NOON);
        e.note_claim(FISH_NAME, 64, 141_000.0, NOON);
        assert_eq!(e.mem.marks[0].claimed, 0);
        e.note_claim("§9Enchanted Cooked Fish", 64, 142_747.09, NOON);
        assert_eq!(e.mem.marks[0].left(), 64);
        // An order that never went out can't have filled.
        e.mem.marks[0] = mark(FISH, FISH_NAME, 150_000, 196, NOON);
        e.note_claim(FISH_NAME, 64, e.mem.marks[0].price, NOON);
        assert_eq!(e.mem.marks[0].claimed, 0);
    }

    // ── Which stack ─────────────────────────────────────────────────────────

    #[test]
    fn the_npc_gets_the_marked_good_and_nothing_else() {
        let e = waiting(100);
        let near = [
            stack(54, "ENCHANTED_RAW_FISH", 64),
            stack(55, "SKYBLOCK_MENU", 1),
            Stack {
                uuid: true,
                ..stack(56, FISH, 1)
            },
            stack(57, "enchanted_cooked_fish", 64),
        ];
        assert_eq!(next(&e, &near, NOON), None);
        let mut own = near.to_vec();
        own.push(stack(60, FISH, 64));
        let click = Click {
            slot: 60,
            tag: FISH.into(),
            count: 64,
            coins: 9_600_000,
        };
        assert_eq!(next(&e, &own, NOON), Some(click));
    }

    #[test]
    fn never_more_than_was_claimed_for_the_npc() {
        let mut e = waiting(100);
        // Units of an older lot lie on the same stack.
        assert_eq!(next(&e, &[stack(54, FISH, 101)], NOON), None);
        e.mem.marks[0].sold = 64;
        assert_eq!(next(&e, &[stack(54, FISH, 64)], NOON), None);
        assert_eq!(
            next(&e, &[stack(54, FISH, 64), stack(55, FISH, 36)], NOON)
                .unwrap()
                .slot,
            55
        );
    }

    #[test]
    fn no_click_while_something_speaks_against_it() {
        let own = [stack(54, FISH, 64)];
        assert!(next(&waiting(64), &own, NOON).is_some());
        for mode in [Mode::Off, Mode::Log] {
            assert_eq!(
                waiting(64).next_click(&settings(mode), &own, |_, _| false, NOON),
                None
            );
        }
        // A plan, a craft or the owner's list needs the good.
        assert_eq!(
            waiting(64).next_click(&settings(Mode::On), &own, |_, tag| tag == FISH, NOON),
            None
        );
        // The normal sellers may have it by now.
        assert_eq!(next(&waiting(64), &own, NOON + HOLD_SECS), None);
        let with = |change: &dyn Fn(&mut Engine)| {
            let mut e = waiting(64);
            change(&mut e);
            next(&e, &own, NOON)
        };
        assert_eq!(with(&|e| e.mem.day.closed = Some("x".into())), None);
        assert_eq!(
            with(&|e| e.mem.day.coins = 95_000_000),
            None,
            "over the day's coins"
        );
        assert_eq!(with(&|e| e.mem.pending = Some(Pending::default())), None);
        assert_eq!(with(&|e| e.mem.marks[0].npc = 142_000), None, "a loss");
        // The NPC's price has changed since the order.
        assert_eq!(
            with(&|e| {
                e.prices.goods.insert(FISH.into(), 100_000);
            }),
            None
        );
    }

    // ── The guards of a click ───────────────────────────────────────────────

    #[test]
    fn only_the_shop_window_passes() {
        let lore: Vec<String> = [
            "Click items in your inventory to sell",
            "them to this Shop!",
        ]
        .map(String::from)
        .to_vec();
        let shop = || WindowView {
            title: "Trades",
            slots: 90,
            cursor_empty: true,
            button: Some(("Sell Item", &lore)),
            sold: None,
        };
        assert_eq!(window_refusal(&shop()), None);
        let refused = |view: WindowView| assert!(window_refusal(&view).is_some());
        refused(WindowView {
            title: "Trade",
            ..shop()
        });
        refused(WindowView {
            title: "You    Someone",
            ..shop()
        });
        refused(WindowView {
            slots: 81,
            ..shop()
        });
        refused(WindowView {
            cursor_empty: false,
            ..shop()
        });
        // Without the cookie, or when Hypixel rebuilds the menu.
        refused(WindowView {
            button: None,
            ..shop()
        });
        refused(WindowView {
            button: Some(("Sell Item", &[])),
            ..shop()
        });
        refused(WindowView {
            button: Some(("Close", &lore)),
            ..shop()
        });
        // After a sale: the thing sold, to be bought back.
        let back = vec!["Click to buyback!".to_string()];
        assert_eq!(
            window_refusal(&WindowView {
                button: Some(("Enchanted Cooked Fish x64", &back)),
                ..shop()
            }),
            None
        );
        let named = |sold| WindowView {
            button: Some(("Enchanted Cooked Fish x64", &[])),
            sold,
            ..shop()
        };
        assert_eq!(window_refusal(&named(Some(FISH_NAME))), None);
        refused(named(None));
        refused(named(Some("Enchanted Cooked")));
    }

    #[test]
    fn a_trade_or_a_changed_stack_is_never_clicked() {
        let click = |slot| Click {
            slot,
            tag: FISH.into(),
            count: 64,
            coins: 9_600_000,
        };
        // The same stack, wherever it lies in the window's own part.
        for slot in (0..WINDOW_SLOTS).chain([90, 200]) {
            assert!(
                stack_refusal(&click(slot), Some(&stack(slot, FISH, 64))).is_some(),
                "{slot}"
            );
        }
        for slot in WINDOW_SLOTS..90 {
            assert_eq!(
                stack_refusal(&click(slot), Some(&stack(slot, FISH, 64))),
                None,
                "{slot}"
            );
        }
        for there in [
            None,
            Some(stack(60, FISH, 63)),
            Some(stack(61, FISH, 64)),
            Some(stack(60, "HYPERION", 64)),
            Some(Stack {
                uuid: true,
                ..stack(60, FISH, 64)
            }),
        ] {
            assert!(
                stack_refusal(&click(60), there.as_ref()).is_some(),
                "{there:?}"
            );
        }
    }

    // ── The answer ──────────────────────────────────────────────────────────

    #[test]
    fn a_sale_is_booked_once_and_without_tax() {
        let mut e = clicked();
        // The ledger is one for all tests: a name of its own.
        const NAME: &str = "Npc Ledger Fish";
        e.mem.marks[0].name = NAME.into();
        e.mem.pending.as_mut().unwrap().name = NAME.into();
        bazaar_ledger::record_buy_claim(NAME, 100, 142_747.1);
        let paid = PAID.replace(FISH_NAME, NAME);
        // One click at a time.
        assert!(e
            .note_click(
                &Click {
                    slot: 55,
                    tag: FISH.into(),
                    count: 36,
                    coins: 1
                },
                100,
                NOON
            )
            .is_err());
        e.note_chat(&paid, NOON + 1);
        assert_eq!(
            (e.answer.clone(), e.mem.day.coins),
            (Answer::Paid, 9_600_000)
        );
        assert_eq!((e.mem.marks[0].sold, e.mem.marks[0].left()), (64, 36));
        let sale = &e.booked[0];
        assert_eq!(
            (sale.item.as_str(), sale.count, sale.coins),
            (NAME, 64, 9.6e6)
        );
        assert_eq!(
            sale.profit.unwrap().round(),
            (64.0 * (150_000.0 - 142_747.1f64)).round()
        );
        // The same line again is not our sale.
        e.visiting = false;
        e.note_chat(&paid, NOON + 2);
        e.settle(Some(&[stack(9, FISH, 36)]), NOON + 60);
        assert_eq!((e.mem.day.coins, e.booked.len()), (9_600_000, 1));
        assert_eq!(closed(&e), None);
        // On with the rest.
        assert_eq!(next(&e, &[stack(55, FISH, 36)], NOON + 3).unwrap().slot, 55);
    }

    #[test]
    fn other_coins_than_listed_end_it() {
        // Never paid before: the good is out until tomorrow, the others go on.
        let mut e = clicked();
        e.mem.proven.clear();
        e.note_chat("You sold Enchanted Cooked Fish x64 for 64 Coins!", NOON + 1);
        assert_eq!((e.answer.clone(), closed(&e)), (Answer::GoodOut, None));
        assert!(e.mem.day.out.contains(FISH) && e.mem.marks.is_empty() && e.mem.proven.is_empty());
        assert_eq!(e.mem.day.coins, 64, "what was paid is booked");
        e.roll_day(NOON + DAY_SECS);
        assert!(e.mem.day.out.is_empty());
        // Paid before at this price: a surprise.
        let mut e = clicked();
        e.note_chat(
            "You sold Enchanted Cooked Fish x64 for 9,600,001 Coins!",
            NOON + 1,
        );
        assert!(closed(&e).unwrap().contains("9600001"));
        // Another count than the stack had.
        let mut e = clicked();
        e.mem.proven.clear();
        e.note_chat(
            "You sold Enchanted Cooked Fish x36 for 5,400,000 Coins!",
            NOON + 1,
        );
        assert!(closed(&e).unwrap().contains("x36"));
        assert_eq!((e.mem.day.coins, e.booked[0].count), (5_400_000, 36));
        // The visit had gone for an AH buy when the line came.
        let mut e = clicked();
        e.visit_over(VisitEnd::GaveWay, NOON + 1);
        e.note_chat("You sold Enchanted Cooked Fish x64 for 5 Coins!", NOON + 2);
        assert!(closed(&e).is_some() && e.mem.marks.is_empty());
    }

    #[test]
    fn the_first_right_payment_proves_a_good() {
        let mut e = clicked();
        e.mem.proven.clear();
        e.note_chat(PAID, NOON + 1);
        assert_eq!(e.mem.proven.get(FISH), Some(&150_000));
    }

    #[test]
    fn something_else_sold_during_a_visit_is_a_surprise() {
        const OTHER: &str = "You sold Hyperion for 100 Coins!";
        let mut e = clicked();
        e.note_chat(OTHER, NOON + 1);
        assert!(closed(&e).unwrap().contains("Hyperion"));
        assert!(e.booked.is_empty() && e.mem.pending.is_some());
        // After the right line: the next click must not go out.
        let mut e = clicked();
        e.note_chat(PAID, NOON + 1);
        let second = next(&e, &[stack(55, FISH, 36)], NOON + 1).unwrap();
        e.note_chat(OTHER, NOON + 1);
        assert!(e
            .note_click(&second, 36, NOON + 1)
            .unwrap_err()
            .contains("Hyperion"));
        assert!(e.mem.pending.is_none());
        // Right after the visit.
        for (secs, day_over) in [(LINE_LATE_SECS - 1, true), (LINE_LATE_SECS, false)] {
            let mut e = clicked();
            e.note_chat(PAID, NOON + 1);
            e.visit_over(VisitEnd::Done, NOON + 2);
            e.note_chat(OTHER, NOON + 2 + secs);
            assert_eq!(closed(&e).is_some(), day_over, "{secs}");
        }
        // The owner sells by hand between the visits.
        let mut e = waiting(100);
        e.note_chat(OTHER, NOON + 1);
        assert_eq!((closed(&e), e.mem.day.coins), (None, 0));
    }

    #[test]
    fn hypixels_daily_limit_closes_the_day() {
        let mut e = clicked();
        e.note_chat(
            "You've reached the daily limit of coins you may earn from NPC shops.",
            NOON + 1,
        );
        assert!(closed(&e).unwrap().contains("daily limit"));
        assert!(e.mem.marks.is_empty());
        assert!(!asked(&mut e, Mode::On));
        // Nothing was sold: found by the count, not booked.
        e.visit_over(VisitEnd::Refused("the limit".into()), NOON + 2);
        e.settle(Some(&[stack(9, FISH, 100)]), NOON + 20);
        assert_eq!((e.mem.pending.is_none(), e.mem.day.coins), (true, 0));
        // Open again at 0:00 UTC.
        e.roll_day(NOON + 43_200);
        assert_eq!(closed(&e), None);
    }

    #[test]
    fn a_click_without_a_line_is_settled_by_the_count() {
        let left = |units: u64| vec![stack(9, FISH, units)];
        let over = || {
            let mut e = clicked();
            e.visit_over(VisitEnd::GaveWay, NOON + 1);
            e
        };
        // Not during the visit, not before the line had its time, not on an
        // inventory that isn't loaded.
        let mut e = clicked();
        e.settle(Some(&left(36)), NOON + 60);
        assert!(e.mem.pending.is_some());
        let mut e = over();
        e.settle(Some(&left(36)), NOON + 9);
        e.settle(None, NOON + 60);
        assert!(e.mem.pending.is_some() && next(&e, &left(36), NOON + 60).is_none());
        // The stack is gone: sold as listed, but no more today.
        e.settle(Some(&left(36)), NOON + 60);
        assert_eq!(
            (e.mem.day.coins, e.booked.len(), e.mem.pending.is_none()),
            (9_600_000, 1, true)
        );
        assert!(closed(&e).is_some());
        // It is still there: nothing was sold.
        let mut e = over();
        e.settle(Some(&left(100)), NOON + 60);
        assert_eq!(
            (e.mem.day.coins, e.booked.len(), e.mem.pending.is_none()),
            (0, 0, true)
        );
        assert!(closed(&e).is_some());
        // Neither: after two minutes it stays unknown, and nothing is booked.
        let mut e = over();
        e.settle(Some(&left(50)), NOON + 60);
        assert!(e.mem.pending.is_some() && closed(&e).is_none());
        e.settle(Some(&left(50)), NOON + COUNT_MAX_SECS);
        assert_eq!((e.mem.day.coins, e.mem.pending.is_none()), (0, true));
        assert!(closed(&e).is_some());
        // A late line comes first.
        let mut e = over();
        e.note_chat(PAID, NOON + 5);
        e.settle(Some(&left(36)), NOON + 60);
        assert_eq!(
            (e.mem.day.coins, e.booked.len(), closed(&e)),
            (9_600_000, 1, None)
        );
    }

    #[test]
    fn a_window_that_never_opens_is_tried_twice() {
        let mut e = waiting(100);
        e.visit_over(VisitEnd::NoWindow, NOON);
        assert_eq!((closed(&e), e.rest_until), (None, NOON + 60));
        e.visit_over(VisitEnd::GaveWay, NOON + 60);
        e.visit_over(VisitEnd::NoWindow, NOON + 120);
        assert!(closed(&e).is_some());
        // Anything odd ends it at once.
        let mut e = waiting(100);
        e.visit_over(
            VisitEnd::Refused("the open window is \"Bazaar\"".into()),
            NOON,
        );
        assert_eq!(closed(&e), Some("the open window is \"Bazaar\""));
        assert!(e.mem.marks.is_empty());
    }

    // ── The other sellers ───────────────────────────────────────────────────

    #[test]
    fn marked_goods_are_held_for_ten_minutes_at_most() {
        bought(&[("NPC_HOLD_A", "Npc Hold A", 1_000, 64)]);
        assert!(holds("§aNpc Hold A", None) && holds("?", Some("NPC_HOLD_A")) && holds_anything());
        assert!(crate::bazaar_pricing::never_sell("Npc Hold A", None));
        // Or the visit would find it needed elsewhere.
        assert!(!needed_elsewhere("Npc Hold A", "NPC_HOLD_A"));
        assert!(!holds("Npc Hold B", Some("NPC_HOLD_B")));
        with_engine(|e| e.mem.marks[0].waiting = Some(unix_now() - HOLD_SECS));
        assert!(!holds("Npc Hold A", None) && !holds_anything());
        assert!(!crate::bazaar_pricing::never_sell("Npc Hold A", None));
        with_engine(|e| e.watch(&[], unix_now()));
        assert_eq!(sold("NPC_HOLD_A"), None, "forgotten");
        // From the order on, so nobody lists the goods as they are claimed.
        with_engine(|e| {
            e.mem.marks.push(Mark {
                sent: true,
                ..mark("NPC_HOLD_A", "Npc Hold A", 1_000, 64, unix_now())
            })
        });
        assert!(holds("Npc Hold A", None));
        // For as long as somebody looks after an order that comes down late.
        with_engine(|e| {
            e.mem.marks[0].placed -= 3_000;
            let at = |now| e.shared(&settings(Mode::On), now).goods[0].until;
            assert_eq!((at(NOON), at(NOON + 9)), (NOON + 600, NOON + 609));
        });
        with_engine(|e| e.close_day("a test", unix_now()));
        assert!(!holds("Npc Hold A", None));
    }

    #[test]
    fn turning_it_off_frees_the_goods_and_ends_stage_one() {
        let config = |mode: &str| crate::config::Config {
            npc_sell: mode.into(),
            ..Default::default()
        };
        bought(&[("NPC_OFF", "Npc Off", 1_000, 64)]);
        configure(&config("on"));
        assert!(holds("Npc Off", None));
        configure(&config("log"));
        assert!(!holds("Npc Off", None) && sold("NPC_OFF").is_none());
        configure(&config("one"));
        with_engine(|e| e.mem.one.over = true);
        // The panel saves other settings too.
        configure(&config("one"));
        assert!(globals().engine.lock().mem.one.over);
        configure(&config("log"));
        configure(&config("one"));
        assert!(!globals().engine.lock().mem.one.over);
        configure(&config("maybe"));
        assert_eq!(mode_set(), Mode::Off);
    }

    #[test]
    fn a_gap_of_nothing_is_not_allowed() {
        let gap = |percent| {
            configure(&crate::config::Config {
                npc_sell_min_gap_percent: percent,
                ..Default::default()
            });
            globals().settings.read().min_gap
        };
        assert_eq!((gap(2.5), gap(0.0), gap(-4.0)), (0.025, 0.005, 0.005));
    }

    // ── The files ───────────────────────────────────────────────────────────

    #[test]
    fn the_memory_survives_a_restart() {
        let mut e = clicked();
        e.good_out("OTHER", "a test", NOON);
        let json = serde_json::to_vec(&e.mem).unwrap();
        assert_eq!(read_memory(Ok(json)), Ok(e.mem.clone()));
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert_eq!(read_memory(Err(missing)), Ok(Memory::default()));
        assert!(read_memory(Ok(b"{\"marks\": [".to_vec())).is_err());
    }

    #[test]
    fn a_click_that_cannot_be_written_down_is_not_made() {
        bought(&[("NPC_DISK", "Npc Disk", 1_000, 64)]);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let click = next_click(&[stack(54, "NPC_DISK", 64)]).unwrap();
        DISK_FULL.set(true);
        assert!(runtime.block_on(about_to_click(&click, 64)).is_err());
        assert!(!told().1, "no click is on record");
        DISK_FULL.set(false);
        assert_eq!(runtime.block_on(about_to_click(&click, 64)), Ok(()));
        assert!(told().1);
    }

    #[test]
    fn an_inventory_that_is_not_loaded_is_not_read() {
        let mut slots = vec![serde_json::Value::Null; 46];
        slots[5] = json!({"tag": FISH, "count": 64}); // armor
        slots[9] = json!({"tag": FISH, "count": 64});
        slots[10] = json!({"tag": FISH, "count": 1, "nbt": {"minecraft:custom_data": {"nbt": {"uuid": "a-b"}}}});
        slots[11] = json!({"tag": FISH, "count": 1, "nbt": {"minecraft:custom_data": {"ExtraAttributes": {"uuid": "a-b"}}}});
        assert_eq!(inventory_stacks(&json!({"slots": slots}).to_string()), None);
        slots[44] = json!({"tag": "SKYBLOCK_MENU", "count": 1});
        let stacks = inventory_stacks(&json!({"slots": slots}).to_string()).unwrap();
        assert_eq!(stacks[0], stack(9, FISH, 64));
        assert!(stacks[1].uuid && stacks[2].uuid && stacks.len() == 4);
        assert_eq!(inventory_stacks("nonsense"), None);
        // From before the bot left the server, until it is read again.
        let json = json!({"slots": slots}).to_string();
        assert!(known_stacks(Some(&json)).is_some());
        note_inventory_old();
        assert_eq!(known_stacks(Some(&json)), None);
        note_inventory_read();
        assert!(known_stacks(Some(&json)).is_some() && known_stacks(None).is_none());
    }
}
