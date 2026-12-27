//! The craft engine: buys the parts of a recipe on the bazaar, crafts with one
//! guarded click on the recipe page (src/craft_page.rs) and sells the result.
//!
//! One job at a time. Every 15 s everything is counted anew and [`next_step`]
//! names the one thing to do. A job is in one of three phases ([`Phase`]):
//! parts are gathered, the click is sent and settled by counting, or an auction
//! result waits for its listing. The memory lies in `craft_state.json` next to
//! the program, because every rest break ends the process. Whatever goes wrong
//! ends the same way: the parts go back to the normal sellers and the recipe
//! rests.
//!
//! Config `craft_mode`: `off`; `log` decides and buys on paper only; `read`
//! also reads recipe pages without a click; `one` makes one real craft and
//! then only reads; `on`. Switched off, a job is still brought to its end.
//!
//! The recipes come from `craft_recipes.json`; the page the game shows wins
//! over it. Log lines start with `[Craft]`.
//!
//! No lock is held over a file write or an `.await`. What the selling and
//! buying code asks for ([`reserved`], [`reserves_anything`], [`lists_itself`],
//! [`slots_kept`], [`keeps_order`]) is a small copy with a lock of its own.
//!
//! Specification: /root/backtest/craftforge/design/SPEC.md.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use once_cell::sync::OnceCell;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::ah_ledger::{self, CollectReport};
use crate::bazaar_cleanup::norm;
use crate::bazaar_ledger::{self, LedgerChatEvent};
use crate::bazaar_market::{self as market, MarketQuote};
use crate::bazaar_picker::{self as picker, BuySender};
use crate::bazaar_tracker::{self, BazaarOrderTracker, TrackedBazaarOrder};
use crate::bot::BotClient;
use crate::craft_page::{self, Counts, Page};
use crate::listing_guard::{self, HeldItem};
use crate::new_item_pricing::{self as pricing, PlainSales};
use crate::state::CommandQueue;
use crate::types::{BazaarFlipRecommendation, CommandPriority, CommandType};

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
const WEEK: u64 = 7 * DAY;

const TICK: Duration = Duration::from_secs(15);
/// Reservations and the kept order slot end this long after the last tick, so
/// a dead engine frees everything by itself.
const LEASE: Duration = Duration::from_secs(600);
/// Older bazaar quotes start and click nothing.
const MAX_QUOTE_AGE: u64 = 120;
/// Auction prices may be this old at START and CLICK, and between them.
const FRESH: u64 = 300;
const SALES_AGE: u64 = 1800;
/// Offers of a week, and yesterday's hourly lows, are asked for this rarely.
const HISTORY_AGE: u64 = 6 * HOUR;
/// A request that failed is tried again after this long.
const RETRY: u64 = 300;
/// Auction results whose real sales are followed at the same time.
const SEATS: usize = 5;
/// START rules that a rough price already decides.
const ROUGH_RULES: [u8; 6] = [1, 2, 3, 4, 6, 8];

/// A part is cheap when one craft needs at most this share of the whole cost:
/// it is bought ahead for several crafts.
const CHEAP_SHARE: f64 = 0.01;
/// First order of a part nobody has seen stacked.
const FIRST_ORDER: u64 = 2;
/// Parts in more inventory slots than this are too many.
const MAX_PART_SLOTS: u64 = 4;
const AUCTION_SLOTS: u64 = 20;

/// The inventory needs this long after a click to show what happened.
const SETTLE_AFTER: u64 = 20;
/// Counts that fit neither a craft nor none are watched this long.
const UNCLEAR_FOR: u64 = 600;
/// A part order counts as open this long before the order list shows it.
const ORDER_SHOWS_AFTER: u64 = 60;
/// No listing event after this long is a miss.
const LISTING_ANSWER: u64 = 180;
/// A page or click that never got an answer was not run.
const VISIT_ANSWER: u64 = 120;
const PERMIT_SECS: u64 = 60;
const READS_PER_HOUR: usize = 2;
/// The bot leaves a buy order up for this long, then it is ordered anew.
const ORDER_FOR: u64 = 1200;
/// A part whose orders got lost three times rests this long.
const LOST_REST: u64 = 1800;
/// A stock order stays up while it is the best bid, but not longer than this.
const STOCK_ORDER_FOR: u64 = 3 * HOUR;
/// Stock nobody used or ordered for this long is sold.
const STOCK_FOR: u64 = 3 * DAY;
/// Goods kept in stock for other recipes than the one bought for. Each fills a
/// slot, and with six slots of bazaar goods the bot buys nothing at all.
const MAX_OTHER_STOCK: usize = 2;

/// Plain auctions that must have sold within 24 h.
const MIN_SALES: u32 = 12;
const MAX_RESULTS: usize = 50;
/// Finished results of 24 h that halt the engine.
const MAX_DAY_LOSS: f64 = -5e6;

const STATE_FILE: &str = "craft_state.json";
const RECIPE_FILE: &str = "craft_recipes.json";
const PAGES_DIR: &str = "craft_pages";
const MAX_PAGES: usize = 20;
/// The whole chat line; players can't write it without their name in front.
const LOCKED_LINE: &str = "You haven't unlocked this recipe!";

// ── Mode and recipes ────────────────────────────────────────────────────────

/// Config `craft_mode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Log,
    Read,
    One,
    On,
}

impl Mode {
    /// Whether real jobs may start.
    fn crafts(self) -> bool {
        matches!(self, Mode::One | Mode::On)
    }
}

/// An unknown word switches the engine off.
pub fn parse_mode(value: &str) -> Mode {
    match value.trim().to_lowercase().as_str() {
        "log" => Mode::Log,
        "read" => Mode::Read,
        "one" => Mode::One,
        "on" => Mode::On,
        _ => Mode::Off,
    }
}

fn mode_word(mode: Mode) -> &'static str {
    match mode {
        Mode::Off => "off",
        Mode::Log => "log",
        Mode::Read => "read",
        Mode::One => "one",
        Mode::On => "on",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SoldOn {
    #[default]
    Auction,
    Bazaar,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    /// Units one craft makes.
    pub out: u64,
    pub parts: Counts,
    pub sold_on: SoldOn,
    /// What unlocks it, in words for the log.
    #[serde(default)]
    pub needs: String,
}

/// `craft_recipes.json`.
#[derive(Clone, Debug, Default, Deserialize)]
struct RecipeFile {
    meta: Meta,
    recipes: Vec<Recipe>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Meta {
    /// Button lines that were read and found harmless, digits as "#".
    button_ok: Vec<String>,
    /// Parts known to stack.
    stacks: BTreeSet<String>,
}

fn parse_recipes(json: &str) -> Result<RecipeFile, serde_json::Error> {
    let mut file: RecipeFile = serde_json::from_str(json)?;
    // The id is typed into the chat.
    let is_id = |id: &str| {
        !id.is_empty()
            && id.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    };
    file.recipes.retain(|r| {
        is_id(&r.id) && r.out > 0 && !r.parts.is_empty() && r.parts.values().all(|n| *n > 0)
    });
    Ok(file)
}

// ── Prices and the verdict on a recipe ──────────────────────────────────────

/// Units of a part that are ours, and what those for one craft cost.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub units: u64,
    pub cost: f64,
}

/// Units of a part here that the bot bought and doesn't offer. The owner's own
/// are never planned in. An offer counts in full until its last unit is claimed,
/// so units `claimed` for the job are ours in any case.
fn ours(inventory: u64, bought: u64, on_offer: u64, claimed: u64) -> u64 {
    inventory.min(bought.saturating_sub(on_offer).max(claimed))
}

/// A part on the bazaar now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartPrice {
    pub bid: f64,
    pub ask: f64,
    /// Units instantly sold per hour: they fill our order.
    pub sells_h: f64,
    /// Its price over the last 24 h is known.
    pub known: bool,
    /// Takes one inventory slot per unit.
    pub single: bool,
}

/// What one unit of a result brings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ResultPrice {
    pub s: f64,
    /// The careful price.
    pub s_low: f64,
    /// `s` of an auction without yesterday's cap: the price to list at.
    pub list: f64,
    /// Units others buy per hour.
    pub per_hour: f64,
    /// Plain auctions sold in the last 24 h.
    pub last_24h: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prices {
    pub parts: BTreeMap<String, PartPrice>,
    pub result: ResultPrice,
}

/// `medians` = its offers over 24 h and 7 days. Without them only a rough
/// price: a spike of today would count in full.
fn bazaar_result(q: MarketQuote, medians: Option<(f64, f64)>) -> Option<ResultPrice> {
    if q.best_ask <= 0.1 {
        return None;
    }
    let (day, week) = medians.unwrap_or((f64::MAX, f64::MAX));
    let s = (q.best_ask - 0.1).min(day).min(week);
    Some(ResultPrice { s, s_low: 0.95 * s, list: s, per_hour: q.instabuys_per_hour(), last_24h: 0 })
}

/// `day` = median of the hourly lows since yesterday: a spike of the last
/// hours is no reason to craft. The listing follows the market of now.
fn auction_result(sales: &PlainSales, day: u64) -> ResultPrice {
    let low = sales.lowest_bin.unwrap_or(sales.median).saturating_sub(10_000);
    let list = low.min(sales.median) as f64;
    let s = list.min(day as f64);
    ResultPrice {
        s,
        s_low: (sales.p10 as f64).min(0.97 * s),
        list,
        per_hour: sales.per_hour,
        last_24h: sales.last_24h,
    }
}

/// From Coflnet's bulk price, about 5% off. How fast it sells isn't known yet.
fn rough_auction(bulk: u64) -> ResultPrice {
    let s = 1.05 * bulk as f64;
    ResultPrice { s, s_low: 0.97 * s, list: s, per_hour: f64::INFINITY, last_24h: u32::MAX }
}

/// Coins that come in for an auction sold at `price`. Mayor Derpy multiplies
/// the claim tax like the bazaar's.
fn auction_money(price: f64, tax_percent: f64) -> f64 {
    let claim = if price > 1e6 { 0.01 * (tax_percent / 1.125).max(1.0) } else { 0.0 };
    price - ah_ledger::listing_fee(price as u64) as f64 - claim * price
}

/// Part of an order that fills within 20 minutes. Goods that hardly trade are
/// sold in rare lots, so their average says little.
fn fill(sells_h: f64, units: u64) -> f64 {
    picker::fill_chance(sells_h, units) * if sells_h < 60.0 { 0.3 } else { 1.0 }
}

/// A part of a recipe in a [`Verdict`].
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub tag: String,
    pub need: u64,
    /// Units of ours, those beyond the need too.
    pub here: u64,
    pub bid: f64,
    /// Bought ahead, see [`CHEAP_SHARE`].
    pub cheap: bool,
    /// Takes one inventory slot per unit.
    pub single: bool,
    /// See [`fill`], for what is missing.
    pub fill: f64,
}

/// A recipe worked through at the prices of now, in coins per craft.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub result: ResultPrice,
    /// Money received, likely and careful.
    pub r: f64,
    pub r_low: f64,
    /// Cost of the parts, and what of it is paid already.
    pub c: f64,
    pub here_cost: f64,
    /// What the parts would bring by themselves.
    pub p: f64,
    /// Hours until the parts are here, and until the result is sold.
    pub buy_h: f64,
    pub sell_h: f64,
    pub parts: Vec<Part>,
    /// Inventory slots the parts take.
    pub slots: u64,
    /// A part that costs a lot and has no 24 h price.
    pub unpriced: Option<String>,
    pub out: u64,
    pub auction: bool,
}

/// `held` = our units per part, `unsold` = units of the result that we still
/// have to sell. None when a price is missing.
pub fn verdict(
    recipe: &Recipe,
    prices: &Prices,
    held: &BTreeMap<String, Held>,
    unsold: u64,
    tax_percent: f64,
) -> Option<Verdict> {
    let result = prices.result;
    if result.s <= 0.0 || result.s_low <= 0.0 {
        return None;
    }
    let keep = 1.0 - tax_percent / 100.0;
    let auction = recipe.sold_on == SoldOn::Auction;
    let money = |s: f64| match auction {
        true => auction_money(s, tax_percent),
        false => s * recipe.out as f64 * keep,
    };
    let mut lines = Vec::new();
    let (mut c, mut here_cost, mut p) = (0.0, 0.0, 0.0);
    for (tag, need) in &recipe.parts {
        let price = *prices.parts.get(tag).filter(|p| p.bid > 0.0 && p.ask > 0.1)?;
        let held = held.get(tag).copied().unwrap_or_default();
        let missing = need - held.units.min(*need);
        here_cost += held.cost;
        c += held.cost + missing as f64 * (price.bid + 0.1);
        p += *need as f64 * (price.ask - 0.1) * keep;
        lines.push((tag, *need, held.units, missing, price));
    }
    let share = |need: u64, price: &PartPrice| need as f64 * (price.bid + 0.1) / c;
    let hours = |units: u64, price: &PartPrice| {
        if units == 0 { 0.0 } else { 1.0 / 3.0 / fill(price.sells_h, units) }
    };
    let (mut buy_h, mut slots, mut unpriced, mut parts) = (0.0, 0, None, Vec::new());
    for (tag, need, here, missing, price) in lines {
        let cheap = share(need, &price) <= CHEAP_SHARE;
        buy_h += if cheap { hours(need, &price) / 5.0 } else { hours(missing, &price) };
        let single = price.single;
        slots += if single { need } else { need.div_ceil(64) };
        if !price.known && !cheap {
            unpriced = Some(tag.clone());
        }
        let fill = fill(price.sells_h, missing.max(1));
        parts.push(Part { tag: tag.clone(), need, here, bid: price.bid, cheap, single, fill });
    }
    Some(Verdict {
        result,
        r: money(result.s),
        r_low: money(result.s_low),
        c,
        here_cost,
        p,
        buy_h,
        sell_h: (recipe.out + unsold) as f64 / (0.10 * result.per_hour),
        parts,
        slots,
        unpriced,
        out: recipe.out,
        auction,
    })
}

/// What START looks at besides the recipe itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    pub max_coins: f64,
    pub max_per_day: u64,
    pub purse: f64,
    pub free_auctions: u64,
    /// Crafts of this recipe that aren't sold yet.
    pub unsold: u64,
    pub crafts_today: u64,
    pub free_slots: u8,
    pub mins_to_night: u64,
    pub buying_stopped: bool,
}

impl Verdict {
    pub fn gain(&self) -> f64 {
        self.r - self.c
    }

    /// What the craft adds to simply selling the parts.
    pub fn extra(&self) -> f64 {
        self.r - self.c.max(self.p)
    }

    /// Never 0: a rough price has no selling time, and all parts may be here.
    pub fn hours(&self) -> f64 {
        (self.buy_h + self.sell_h).max(0.01)
    }

    /// Parts still to be bought, the one that takes longest first.
    pub fn missing(&self) -> Vec<&Part> {
        let mut missing: Vec<&Part> = self.parts.iter().filter(|p| p.here < p.need).collect();
        missing.sort_by(|a, b| a.fill.total_cmp(&b.fill));
        missing
    }

    /// The START rules that fail, with their numbers in the specification. None
    /// = START, only 12 = buy the cheap parts first. `k` = see [`learned`];
    /// `only` = the owner named this recipe, so it need not be worth the time.
    pub fn failing(&self, k: f64, only: bool, l: &Limits) -> Vec<(u8, String)> {
        let (gain, per_hour) = (k * self.gain(), k * self.gain() / self.hours());
        let mut fails = Vec::new();
        let mut fail = |rule: u8, why: String| fails.push((rule, why));
        if self.r_low < 1.02 * self.c {
            fail(1, format!("carefully priced it brings {} for {}", m(self.r_low), m(self.c)));
        }
        if self.r < 1.02 * self.p {
            fail(2, format!("it brings {}, its parts alone {}", m(self.r), m(self.p)));
        }
        if !only && gain < 400_000.0 {
            fail(3, format!("gain {}", m(gain)));
        }
        if !only && per_hour < 500_000.0 {
            fail(4, format!("{} per hour", m(per_hour)));
        }
        if self.c > l.max_coins {
            fail(5, format!("one set costs {}, craft_max_job_coins is {}", m(self.c), m(l.max_coins)));
        }
        if self.slots > MAX_PART_SLOTS {
            fail(6, format!("its parts take {} slots", self.slots));
        }
        if l.purse - (self.c - self.here_cost) < 50e6 {
            fail(7, format!("the purse holds {}", m(l.purse)));
        }
        if let Some(tag) = &self.unpriced {
            fail(8, format!("no 24 h price for {tag}"));
        }
        if l.unsold >= 2 {
            fail(9, format!("{} unsold already", l.unsold));
        } else if self.auction {
            let free = if l.unsold > 0 { 6 } else { 3 };
            if self.out != 1 {
                fail(9, format!("an auction of {} pieces", self.out));
            } else if self.result.last_24h < MIN_SALES {
                fail(9, format!("only {} sold in 24 h", self.result.last_24h));
            } else if l.free_auctions < free {
                fail(9, format!("{} free auction slots, needs {free}", l.free_auctions));
            }
        }
        if l.crafts_today >= l.max_per_day {
            fail(10, format!("{} crafts in 24 h", l.crafts_today));
        }
        if l.mins_to_night < 60 {
            fail(11, format!("the night begins in {} min", l.mins_to_night));
        } else if l.free_slots < 10 {
            fail(11, format!("{} free inventory slots", l.free_slots));
        } else if l.buying_stopped {
            fail(11, "the bot buys nothing now".to_string());
        }
        if let Some(p) = self.parts.iter().find(|p| p.cheap && p.here < p.need) {
            fail(12, format!("{}/{} {} in stock", p.here, p.need, p.tag));
        }
        fails
    }

    /// GO ON: what has to hold at every tick while parts are gathered.
    pub fn may_go_on(&self) -> Result<(), String> {
        if self.r_low < self.c {
            return Err(format!("carefully priced it brings {} for {}", m(self.r_low), m(self.c)));
        }
        if self.r < self.p {
            return Err(format!("it brings {}, its parts alone {}", m(self.r), m(self.p)));
        }
        // A part that turned out not to stack.
        if self.slots > MAX_PART_SLOTS {
            return Err(format!("its parts take {} slots", self.slots));
        }
        Ok(())
    }

    /// CLICK: with all parts here `c` is what they really cost.
    pub fn may_click(&self, free_auctions: u64) -> Result<(), String> {
        self.may_go_on()?;
        if let Some(tag) = &self.unpriced {
            return Err(format!("no 24 h price for {tag}"));
        }
        if self.auction && free_auctions == 0 {
            return Err("no free auction slot".to_string());
        }
        Ok(())
    }
}

/// Most a missing part may cost per unit: 3% over the top bid, and never so
/// much that the careful price no longer pays for the whole set.
pub fn max_price(top_bid: f64, v: &Verdict) -> f64 {
    let missing = v.c - v.here_cost;
    let budget = if missing > 0.0 { (v.r_low - v.here_cost) / missing } else { 1.0 };
    (top_bid + 0.1) * budget.min(1.03)
}

/// Auction slots left, from the bot's last look at Manage Auctions. Sold and
/// expired auctions hold their slot until they are claimed. No look = none.
fn free_auction_slots(my_auctions_json: Option<&str>) -> u64 {
    my_auctions_json
        .and_then(|json| serde_json::from_str::<Vec<serde_json::Value>>(json).ok())
        .map_or(0, |all| AUCTION_SLOTS.saturating_sub(all.len() as u64))
}

/// Coins in M, for the log.
fn m(coins: f64) -> String {
    let digits = if coins.abs() < 1e6 { 3 } else { 2 };
    format!("{:.*}M", digits, coins / 1e6)
}

/// A recipe at the prices of now.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub recipe: Recipe,
    pub verdict: Verdict,
    /// See [`learned`].
    pub k: f64,
    pub fails: Vec<(u8, String)>,
    /// When its oldest price was read, those kept for hours aside.
    pub at: u64,
}

impl Look {
    /// New enough to start or click on.
    fn fresh(&self, now: u64) -> bool {
        now.saturating_sub(self.at) <= FRESH
    }

    fn per_hour(&self) -> f64 {
        self.k * self.verdict.gain() / self.verdict.hours()
    }

    /// Passes START, at most its cheap parts are missing.
    fn ready(&self) -> bool {
        self.fails.iter().all(|(rule, _)| *rule == 12)
    }

    fn fails_roughly(&self) -> bool {
        self.fails.iter().any(|(rule, _)| ROUGH_RULES.contains(rule))
    }
}

impl std::fmt::Display for Look {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let v = &self.verdict;
        write!(
            f,
            "{}: S {} C {} gain {}, over resale {}, per hour {}",
            self.recipe.id,
            m(v.result.s),
            m(v.c),
            m(v.gain()),
            m(v.extra()),
            m(self.per_hour())
        )
    }
}

// ── The memory (craft_state.json) ───────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Parts are reserved, missing ones are ordered.
    #[default]
    Gather,
    /// Saved before the click is sent, settled by counting.
    Clicked,
    /// The auction result is booked and waits for its listing.
    Made,
}

/// What was here before a click.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
    /// Units of the product and of every part. Parts claimed later are added.
    pub units: Counts,
    /// Copies of the product that were here already.
    pub uuids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Job {
    /// Unix time of its START.
    pub id: u64,
    /// As the game showed it.
    pub recipe: Recipe,
    pub phase: Phase,
    /// [`Memory::online`] at START, and when the result was made.
    pub online0: u64,
    pub made_online: u64,
    /// Refused visits so far, then failed listings. The third ends the job.
    pub tries: u32,
    /// Clicks that made nothing. The second ends it.
    pub empty_clicks: u32,
    pub planned: f64,
    pub extra: f64,
    pub s: f64,
    pub clicked_at: Option<u64>,
    /// Stays after a click that made nothing: the craft may still show up.
    pub before: Option<Before>,
    pub cost: Option<f64>,
    /// Price of the last listing sent.
    pub asked: Option<u64>,
    /// Units of its parts claimed since its START.
    pub claimed: Counts,
    /// GO ON fails since this time.
    pub missed_at: Option<u64>,
    /// Why the next tick has to end it.
    pub over: Option<String>,
}

/// What the game said about a recipe.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    /// Its page opened; false = locked.
    pub open: bool,
    pub at: u64,
    /// Parts of which the owner has none in sacks or chests.
    pub clean: BTreeSet<String>,
    pub page: Option<Shown>,
    /// Why it is never crafted, until the owner deletes the answer.
    pub off: Option<String>,
    /// Stamp of the recipe file that doesn't know a line of the button: no
    /// visit until the file changes.
    pub unknown_line: Option<u64>,
    /// Visits in a row that opened nothing.
    pub missed: u32,
    /// Not read again before this time.
    pub again: u64,
}

/// The recipe as its page shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shown {
    pub name: String,
    pub rarity: Option<String>,
    pub out: u64,
    pub parts: Counts,
}

/// One craft, or the parts of a released job once they are sold.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CraftResult {
    pub id: u64,
    pub recipe: String,
    pub name: String,
    pub at: u64,
    pub units: u64,
    pub sold: u64,
    pub cost: f64,
    pub planned: f64,
    pub extra: f64,
    /// Coins received, after all fees.
    pub got: f64,
    pub online0: u64,
    /// Online hours from START to the sale.
    pub hours: f64,
    pub release: bool,
    /// When all of it was sold, 0 = not yet.
    pub done: u64,
}

impl CraftResult {
    fn gain(&self) -> f64 {
        self.got - self.cost
    }
}

/// Parts of a released job that aren't sold yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Released {
    pub id: u64,
    pub recipe: String,
    pub at: u64,
    pub left: Counts,
    /// Parts whose buy order was still open: what it brings counts as well.
    pub open: BTreeSet<String>,
    pub cost: f64,
    pub got: f64,
}

/// Times are unix seconds; `online`, `online0` and `reads` count the seconds in
/// the game.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    pub job: Option<Job>,
    pub online: u64,
    /// Cheap parts bought ahead, and when they were last ordered or used.
    pub stock: BTreeMap<String, u64>,
    pub answers: BTreeMap<String, Answer>,
    /// Until when a recipe rests, "*" = all of them.
    pub rest: BTreeMap<String, u64>,
    /// Parts seen with two units in one slot.
    pub stacks: BTreeSet<String>,
    pub surprises: Vec<u64>,
    /// Recipes whose page looked different, and when.
    pub odd_pages: BTreeMap<String, u64>,
    pub reads: Vec<u64>,
    /// No page is opened before this time.
    pub next_visit: u64,
    /// Names of the parts in here, as the bazaar's chat lines write them.
    pub names: BTreeMap<String, String>,
    pub results: Vec<CraftResult>,
    pub released: Vec<Released>,
    pub mode_seen: String,
    pub one_used: bool,
    pub halted: bool,
    /// When the owner was last told that only `craft_max_job_coins` is in the way.
    pub too_dear_at: u64,
    pub paper: Option<Box<Paper>>,
}

impl Memory {
    fn resting(&self, recipe: &str, now: u64) -> bool {
        ["*", recipe].iter().any(|who| self.rest.get(*who).is_some_and(|until| *until > now))
    }

    fn rest(&mut self, who: &str, secs: u64, now: u64) {
        let until = self.rest.entry(who.to_string()).or_default();
        *until = (*until).max(now + secs);
    }

    /// Locked less than a week ago, or off for good.
    fn barred(&self, recipe: &str, now: u64) -> bool {
        self.answers.get(recipe).is_some_and(|a| {
            a.off.is_some() || (!a.open && now.saturating_sub(a.at) < WEEK)
        })
    }

    /// The recipe as the game showed it, the file's until then.
    fn shown(&self, recipe: &Recipe) -> Recipe {
        let mut recipe = recipe.clone();
        if let Some(page) = self.answers.get(&recipe.id).and_then(|a| a.page.as_ref()) {
            recipe.name = page.name.clone();
            recipe.out = page.out;
            recipe.parts = page.parts.clone();
        }
        recipe
    }

    /// Unlocked by its own page, at most a week ago, and none of its parts lies
    /// in the owner's sacks or chests. Without that not a coin is spent.
    fn valid(&self, recipe: &Recipe, w: &World) -> bool {
        !self.barred(&recipe.id, w.now)
            && self.answers.get(&recipe.id).is_some_and(|a| {
                a.page.is_some()
                    && w.now.saturating_sub(a.at) <= WEEK
                    && a.unknown_line != Some(w.recipes_stamp)
                    && recipe.parts.keys().all(|tag| a.clean.contains(tag))
            })
    }

    /// A cheap part is bought ahead for the recipe that comes next. Of the other
    /// goods in stock only those used last stay, the rest is sold.
    fn stock_up(&mut self, tag: &str, w: &World) {
        self.stock.insert(tag.to_string(), w.now);
        let Some(look) = w.job.as_ref().or_else(|| self.best(w)) else { return };
        let other = |(tag, _): &(&String, &u64)| !look.recipe.parts.contains_key(*tag);
        let mut others: Vec<(u64, String)> =
            self.stock.iter().filter(other).map(|(tag, at)| (*at, tag.clone())).collect();
        others.sort();
        for (_, tag) in others.iter().rev().skip(MAX_OTHER_STOCK) {
            self.stock.remove(tag);
        }
    }

    fn time_to_read(&self, w: &World) -> bool {
        self.reads.len() < READS_PER_HOUR && w.now >= self.next_visit && w.time_for_visit
    }

    fn may_read(&self, recipe: &str, w: &World) -> bool {
        self.time_to_read(w)
            && self.answers.get(recipe).is_none_or(|a| {
                w.now >= a.again && a.unknown_line != Some(w.recipes_stamp)
            })
    }

    /// Mode `read`: the five best recipes in turn, those with parts in the
    /// inventory first. Their pages show how the game counts what is here.
    fn page_in_turn(&self, w: &World) -> Option<String> {
        if !self.time_to_read(w) {
            return None;
        }
        let key = |look: &&Look| {
            let read = self.answers.get(&look.recipe.id).map_or(0, |a| a.at);
            let units = w.units.as_ref();
            let some_here = look.recipe.parts.keys().any(|t| units.is_some_and(|u| u.contains_key(t)));
            (w.now.saturating_sub(read) < 3 * HOUR, !some_here, read)
        };
        w.ranking
            .iter()
            .filter(|l| !self.resting(&l.recipe.id, w.now) && self.may_read(&l.recipe.id, w))
            .take(SEATS)
            .min_by_key(key)
            .map(|l| l.recipe.id.clone())
    }

    /// The best recipe that passes START rules 1-11.
    fn best<'a>(&self, w: &'a World) -> Option<&'a Look> {
        w.ranking.iter().find(|l| l.ready() && !self.resting(&l.recipe.id, w.now))
    }

    fn unsold(&self, recipe: &str) -> impl Iterator<Item = &CraftResult> + use<'_> {
        let recipe = recipe.to_string();
        self.results.iter().filter(move |r| !r.release && r.done == 0 && r.recipe == recipe)
    }

    fn crafts_today(&self, now: u64) -> u64 {
        let today = |r: &&CraftResult| !r.release && now.saturating_sub(r.at) < DAY;
        self.results.iter().filter(today).count() as u64
    }

    /// Nothing is left to do with the engine switched off.
    fn idle(&self) -> bool {
        self.job.is_none()
            && self.stock.is_empty()
            && self.paper.is_none()
            && ["", "off"].contains(&self.mode_seen.as_str())
    }
}

/// What a recipe really earned against its plan: 1 = as planned, or nothing
/// known yet. Only crafts sold in the last 7 days count, the newest ten.
pub fn learned(results: &[CraftResult], recipe: &str, now: u64) -> f64 {
    let mut crafts: Vec<&CraftResult> = results
        .iter()
        .filter(|r| !r.release && r.recipe == recipe)
        .filter(|r| r.done > 0 && now.saturating_sub(r.done) <= WEEK)
        .collect();
    crafts.sort_by_key(|r| std::cmp::Reverse(r.done));
    crafts.truncate(10);
    let sum: f64 =
        crafts.iter().map(|r| (r.gain() / r.planned.max(1.0)).clamp(-1.0, 1.5)).sum();
    (1.0 + sum) / (1.0 + crafts.len() as f64)
}

// ── What a click did ────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    /// One click can make two sets.
    Done { sets: u64 },
    /// No part is gone. A product that came back from the auction house is no
    /// craft.
    NotDone,
    Unclear,
}

/// Whole sets that came as product, whole sets that went with every part, and
/// whether any part went at all.
fn moved(before: &Before, now: &Counts, recipe: &Recipe) -> (u64, u64, bool) {
    let units = |counts: &Counts, tag: &str| counts.get(tag).copied().unwrap_or(0);
    let came = units(now, &recipe.id).saturating_sub(units(&before.units, &recipe.id));
    let went = |tag: &str| units(&before.units, tag).saturating_sub(units(now, tag));
    let sets = recipe.parts.iter().map(|(tag, need)| went(tag) / (*need).max(1)).min();
    let any = recipe.parts.keys().any(|tag| went(tag) > 0);
    (came / recipe.out.max(1), sets.unwrap_or(0), any)
}

/// Compare the counts before a click with those of now.
pub fn settle(before: &Before, now: &Counts, recipe: &Recipe) -> Settled {
    match moved(before, now, recipe) {
        (came, went, _) if came > 0 && went > 0 => Settled::Done { sets: came.min(went) },
        (_, _, false) => Settled::NotDone,
        _ => Settled::Unclear,
    }
}

// ── The one thing to do now ─────────────────────────────────────────────────

/// Everything a tick looks at besides the memory.
#[derive(Clone, Debug, Default)]
pub struct World {
    pub now: u64,
    pub mode: Mode,
    /// Decide on paper: no menu, no order, no page to be read first.
    pub paper: bool,
    /// The inventory, None until it has loaded.
    pub units: Option<Counts>,
    pub free_slots: u8,
    pub mins_to_night: u64,
    /// Nothing may be sent now.
    pub busy: bool,
    /// Not right after the login or before the next break.
    pub time_for_visit: bool,
    /// The panel has just cancelled an auction of the product.
    pub relisting: bool,
    /// The job's recipe now, None while a price is missing.
    pub job: Option<Look>,
    /// Our units of the job's parts.
    pub held: BTreeMap<String, Held>,
    /// Recipes with real prices, the best first.
    pub ranking: Vec<Look>,
    /// The best of those that a rough price already refuses, for the log.
    pub nearest: Option<Look>,
    /// Price updates in a row at which the same recipe was the best.
    pub first_for: u32,
    pub free_auctions: u64,
    /// Every order slot is taken, except those for sell offers.
    pub slots_full: bool,
    /// No buy order can go out for another reason.
    pub no_buys: bool,
    /// Parts with an open or queued buy order.
    pub ordered: BTreeSet<String>,
    /// Parts known to stack.
    pub stacks: BTreeSet<String>,
    /// The product to list.
    pub product: Option<HeldItem>,
    /// A listing is under way or waits in the queue.
    pub listing: bool,
    /// See [`Answer::unknown_line`].
    pub recipes_stamp: u64,
    /// Prices to ask for, the most urgent first.
    asks: Vec<Request>,
    /// Auction recipes whose real sales refuse them.
    refused: Vec<String>,
}

/// A buy order for a part.
#[derive(Clone, Debug, PartialEq)]
pub struct Buy {
    pub tag: String,
    pub units: u64,
    pub price: f64,
    /// Most one unit may cost.
    pub max: f64,
    pub here: u64,
    pub need: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait,
    /// Count what the click did.
    Settle,
    /// Give everything back to the normal sellers. `rest` = who rests then, and
    /// how many seconds.
    Release { why: String, rest: Option<(String, u64)> },
    /// List the auction result.
    List,
    /// Open the page and craft.
    Visit,
    Order(Buy),
    /// Buy a cheap part ahead.
    Stock(Buy),
    /// No order slot is free: the next one is ours.
    KeepSlot,
    ReadPage(String),
    Start(String),
}

fn release(why: impl Into<String>, rest: Option<(&str, u64)>) -> Step {
    Step::Release { why: why.into(), rest: rest.map(|(who, secs)| (who.to_string(), secs)) }
}

/// Section 6 of the specification: the first line that applies is done, the
/// rest waits for the next tick.
pub fn next_step(mem: &Memory, w: &World) -> Step {
    let crafts = w.paper || w.mode.crafts();
    if let Some(job) = &mem.job {
        if let Some(step) = ends_or_settles(job, mem, w, crafts) {
            return step;
        }
    }
    if w.busy {
        return Step::Wait;
    }
    if let Some(job) = mem.job.as_ref().filter(|j| j.phase == Phase::Made) {
        return list_step(job, mem, w);
    }
    if !crafts {
        let page = (w.mode == Mode::Read).then(|| mem.page_in_turn(w)).flatten();
        return page.map_or(Step::Wait, Step::ReadPage);
    }
    if let Some(job) = &mem.job {
        if let Some(step) = gather_step(job, mem, w) {
            return step;
        }
    }
    let look = if mem.job.is_some() { w.job.as_ref() } else { mem.best(w) };
    if let Some(look) = look {
        if !w.paper && !mem.valid(&look.recipe, w) {
            let id = &look.recipe.id;
            if (mem.job.is_some() || w.first_for >= 3) && mem.may_read(id, w) {
                return Step::ReadPage(id.clone());
            }
        } else if let Some(buy) = stock_due(look, w).filter(|_| !w.no_buys) {
            return if w.slots_full { Step::KeepSlot } else { Step::Stock(buy) };
        }
    }
    match startable(mem, w) {
        Some(look) if mem.job.is_none() && look.fresh(w.now) => Step::Start(look.recipe.id.clone()),
        _ => Step::Wait,
    }
}

/// The best recipe that passes START and may be bought for.
fn startable<'a>(mem: &Memory, w: &'a World) -> Option<&'a Look> {
    w.ranking.iter().find(|l| {
        l.fails.is_empty()
            && !mem.resting(&l.recipe.id, w.now)
            && (w.paper || mem.valid(&l.recipe, w))
    })
}

/// What a job has to do even while the bot is busy or the mode forbids jobs.
fn ends_or_settles(job: &Job, mem: &Memory, w: &World, crafts: bool) -> Option<Step> {
    match job.phase {
        Phase::Clicked => {
            let due = w.units.is_some() && w.now >= job.clicked_at.unwrap_or(0) + SETTLE_AFTER;
            Some(if due { Step::Settle } else { Step::Wait })
        }
        Phase::Made => None,
        Phase::Gather => {
            // An earlier click shows its effect only now.
            let late = job.before.as_ref().zip(w.units.as_ref());
            if late.is_some_and(|(b, u)| matches!(settle(b, u, &job.recipe), Settled::Done { .. })) {
                return Some(Step::Settle);
            }
            if let Some(why) = &job.over {
                return Some(release(why, None));
            }
            if !crafts {
                return Some(release("crafting is switched off", None));
            }
            if mem.online.saturating_sub(job.online0) >= 3 * HOUR {
                return Some(release("3 online hours are over", Some((&job.recipe.id, 3 * HOUR))));
            }
            if w.mins_to_night < 20 {
                return Some(release("the night begins", None));
            }
            // Everything rests, or the same reason would end the next job too.
            (w.units.is_some() && w.free_slots < 5)
                .then(|| release("the inventory is full", Some(("*", HOUR / 2))))
        }
    }
}

fn list_step(job: &Job, mem: &Memory, w: &World) -> Step {
    if w.listing {
        return Step::Wait;
    }
    // From here on it is sold like a bought flip: its cost is in the ledger.
    if let Some(why) = &job.over {
        return release(why, None);
    }
    if job.tries >= 3 {
        return release("three listings failed", None);
    }
    if mem.online.saturating_sub(job.made_online) >= HOUR / 2 {
        return release("not listed within 30 min", None);
    }
    if w.product.is_some() && w.free_auctions > 0 && w.job.is_some() {
        Step::List
    } else {
        Step::Wait
    }
}

/// The job while its parts are gathered. None = nothing to do for it.
fn gather_step(job: &Job, mem: &Memory, w: &World) -> Option<Step> {
    // Unknown prices: the job waits, its three hours run on.
    let look = w.job.as_ref()?;
    let v = &look.verdict;
    let missing = v.missing();
    // On paper the answer to CLICK is what we want to know, a no as well.
    let asks_click = w.paper && missing.is_empty();
    if let Err(why) = v.may_go_on() {
        // It counts once prices read since then say the same.
        if job.missed_at.is_none_or(|since| look.at <= since) {
            return Some(Step::Wait);
        }
        if !asks_click {
            return Some(release(why, Some((look.recipe.id.as_str(), HOUR))));
        }
    }
    if !w.paper && !mem.valid(&look.recipe, w) {
        return None;
    }
    if missing.is_empty() {
        let click = asks_click || v.may_click(w.free_auctions).is_ok();
        let ready = look.fresh(w.now)
            && w.now >= mem.next_visit
            && w.time_for_visit
            && !w.relisting
            && w.free_slots >= craft_page::MIN_FREE_SLOTS;
        return (click && ready).then_some(Step::Visit);
    }
    let part = missing.into_iter().find(|p| !w.ordered.contains(&p.tag))?;
    if w.no_buys {
        return None;
    }
    if w.slots_full {
        return Some(Step::KeepSlot);
    }
    Some(Step::Order(Buy {
        tag: part.tag.clone(),
        units: if stacks(part, w) { part.need - part.here } else { FIRST_ORDER.min(part.need - part.here) },
        price: part.bid + 0.1,
        max: max_price(part.bid, v),
        here: part.here,
        need: part.need,
    }))
}

/// Whether more than [`FIRST_ORDER`] units may be ordered at once: how much
/// room they take is known.
fn stacks(part: &Part, w: &World) -> bool {
    w.paper || part.single || w.stacks.contains(&part.tag)
}

/// The next order for a cheap part. Such parts are sold in rare lots: ordered
/// per craft, the dear parts would wait for them. So they are bought for ten
/// crafts, at most one slot full, again once fewer than two crafts' worth are
/// left.
fn stock_due(look: &Look, w: &World) -> Option<Buy> {
    let v = &look.verdict;
    v.parts.iter().filter(|p| p.cheap && !w.ordered.contains(&p.tag)).find_map(|p| {
        let target = if p.single {
            p.need
        } else if stacks(p, w) {
            (10 * p.need).min(64).max(p.need)
        } else {
            FIRST_ORDER
        };
        (p.here < target && p.here < 2 * p.need).then(|| Buy {
            tag: p.tag.clone(),
            units: target - p.here,
            price: p.bid + 0.1,
            max: max_price(p.bid, v).min(CHEAP_SHARE * v.c / p.need as f64),
            here: p.here,
            need: p.need,
        })
    })
}

// ── On paper ────────────────────────────────────────────────────────────────

/// Modes `log` and `read`: the same decisions with goods that exist only here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paper {
    /// Only its job, stock, rests and next visit are used.
    pub mem: Memory,
    pub goods: BTreeMap<String, PaperGoods>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaperGoods {
    pub units: u64,
    pub cost: f64,
    /// Part of a unit that the last order left. Goods sold one at a time would
    /// never come in without it.
    pub begun: f64,
    pub order: Option<PaperOrder>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaperOrder {
    pub price: f64,
    pub units: u64,
    pub filled: f64,
    pub placed: u64,
}

impl Paper {
    fn held(&self, tag: &str, need: u64) -> Held {
        let goods = self.goods.get(tag).copied().unwrap_or_default();
        let used = goods.units.min(need) as f64;
        Held { units: goods.units, cost: goods.cost * used / goods.units.max(1) as f64 }
    }

    /// What came in between two price updates. An order ends when it is full or
    /// after 20 minutes, like the bot's own; the rest is then ordered at the
    /// price of that time.
    fn fill(&mut self, last: &Book, book: &Book, now: u64) {
        for (tag, goods) in &mut self.goods {
            let Some(mut order) = goods.order else { continue };
            if let (Some(a), Some(b)) = (last.quotes.get(tag), book.quotes.get(tag)) {
                order.filled += picker::paper_fill(*a, *b, order.price);
            }
            goods.order = Some(order);
            let units = ((order.filled + 1e-6) as u64).min(order.units);
            if units == order.units || now.saturating_sub(order.placed) >= ORDER_FOR {
                goods.units += units;
                goods.cost += units as f64 * order.price;
                goods.begun = if units < order.units { order.filled - units as f64 } else { 0.0 };
                goods.order = None;
            }
        }
    }

    /// A craft uses up its parts, a release sells them. The stock stays.
    fn end_job(&mut self, crafted: bool, now: u64) {
        let Some(job) = self.mem.job.take() else { return };
        for (tag, need) in &job.recipe.parts {
            let used = self.held(tag, *need);
            let Some(last_used) = self.mem.stock.get_mut(tag) else {
                self.goods.remove(tag);
                continue;
            };
            if let Some(goods) = self.goods.get_mut(tag).filter(|_| crafted) {
                goods.units -= used.units.min(*need);
                goods.cost -= used.cost;
                *last_used = now;
            }
        }
    }
}

// ── Prices from outside ─────────────────────────────────────────────────────

/// Something Coflnet is asked for.
#[derive(Clone, Debug, PartialEq)]
enum Request {
    /// Rough prices of everything.
    Bulk,
    /// Offers of a bazaar good over 24 h and 7 days.
    Offers(String),
    /// Yesterday's hourly lows of an auction item.
    Day(String),
    Sales { tag: String, name: String, rarity: Option<String> },
}

/// The last answer to a [`Request`].
#[derive(Clone, Debug, Default)]
struct Price<T> {
    tried: u64,
    at: u64,
    value: Option<T>,
}

impl<T> Price<T> {
    fn note(&mut self, answer: Option<T>, now: u64) {
        self.tried = now;
        if answer.is_some() {
            self.at = now;
            self.value = answer;
        }
    }

    fn get(&self, max_age: u64, now: u64) -> Option<&T> {
        self.value.as_ref().filter(|_| now.saturating_sub(self.at) <= max_age)
    }

    /// Whether to ask again for something not older than `age`.
    fn due(&self, age: u64, now: u64) -> bool {
        let just_failed = self.tried > self.at && now.saturating_sub(self.tried) < RETRY;
        now.saturating_sub(self.at) >= age && !just_failed
    }
}

/// Everything read so far. Lost with a restart.
#[derive(Default)]
struct Outside {
    bulk: Price<HashMap<String, u64>>,
    offers: HashMap<String, Price<(f64, f64)>>,
    days: HashMap<String, Price<u64>>,
    sales: HashMap<String, Price<PlainSales>>,
    /// Auction recipes that lost their seat, and when.
    unseated: HashMap<String, u64>,
}

fn due_in<T>(answers: &HashMap<String, Price<T>>, tag: &str, age: u64, now: u64) -> bool {
    answers.get(tag).is_none_or(|read| read.due(age, now))
}

/// Ask for all of them in turn, at most one request a second.
async fn read_prices(asks: Vec<Request>, ign: String) {
    for ask in asks {
        match ask {
            Request::Bulk => {
                let answer = pricing::bulk_prices().await;
                globals().engine.lock().outside.bulk.note(answer, unix_now());
            }
            Request::Offers(tag) => {
                let answer = pricing::offer_medians(&tag).await;
                globals().engine.lock().outside.offers.entry(tag).or_default().note(answer, unix_now());
            }
            Request::Day(tag) => {
                let answer = pricing::day_low(&tag).await;
                globals().engine.lock().outside.days.entry(tag).or_default().note(answer, unix_now());
            }
            Request::Sales { tag, name, rarity } => {
                let answer = pricing::plain_sales(&tag, &name, rarity.as_deref(), &ign).await;
                globals().engine.lock().outside.sales.entry(tag).or_default().note(answer, unix_now());
            }
        }
    }
}

/// The bazaar at one refresh, for the goods of all recipes.
#[derive(Clone, Debug, Default)]
struct Book {
    at: u64,
    quotes: HashMap<String, MarketQuote>,
    /// Goods whose price of the last 24 h is known.
    known: HashSet<String>,
    /// As the bazaar and its chat lines write them.
    names: HashMap<String, String>,
}

impl Book {
    /// A good without a name it can be ordered by is left out.
    fn read(tags: &BTreeSet<String>) -> Option<Self> {
        let (at, quotes) = market::all_quotes()?;
        let mut book = Self { at: unix_now().saturating_sub(at.elapsed().as_secs()), ..Self::default() };
        for tag in tags {
            let (Some(quote), Some(name)) = (quotes.get(tag), market::display_name(tag)) else {
                continue;
            };
            if market::median_mid_24h(tag).is_some() {
                book.known.insert(tag.clone());
            }
            book.quotes.insert(tag.clone(), *quote);
            book.names.insert(tag.clone(), name);
        }
        Some(book)
    }

    fn part_price(&self, tag: &str) -> Option<PartPrice> {
        let quote = self.quotes.get(tag)?;
        let name = self.names.get(tag).map_or("", String::as_str);
        Some(PartPrice {
            bid: quote.best_bid,
            ask: quote.best_ask,
            sells_h: quote.instasells_per_hour(),
            known: self.known.contains(tag),
            single: crate::utils::is_unstackable_item(name, Some(tag)),
        })
    }
}

// ── The engine ──────────────────────────────────────────────────────────────

/// What it needs of the config.
#[derive(Clone, Debug, Default)]
struct Settings {
    mode: Mode,
    max_coins: f64,
    max_per_day: u64,
    /// `bazaar_max_clicks_per_hour`: over it no part is ordered.
    max_clicks: u64,
    only: Vec<String>,
    webhook: Option<String>,
    list_hours: u64,
}

/// What a tick reads from the bot, its queue and its order list before the
/// engine is locked.
#[derive(Clone, Default)]
struct Facts {
    now: u64,
    settings: Settings,
    in_game: bool,
    busy: bool,
    inventory: Option<String>,
    /// Counted from `inventory`, None until it has loaded.
    units: Option<Counts>,
    free_slots: u8,
    free_auctions: u64,
    purse: f64,
    orders: Vec<TrackedBazaarOrder>,
    queue: CommandQueue,
    slots_full: bool,
    no_buys: bool,
    buying_stopped: bool,
    mins_to_night: u64,
    /// Seconds until the next rest break.
    session_left: u64,
    ledger: bazaar_ledger::Ledger,
    tax: f64,
    book: Arc<Book>,
}

/// A page visit that is queued or running. Its permit lies in `since`.
struct Visit {
    recipe: String,
    click: bool,
    /// When it was queued, then when the permit was last asked for.
    since: u64,
    /// The recipe in numbers, for the log.
    about: String,
    /// Its page was read.
    read: bool,
    clicked: bool,
    /// Title of another window that opened after the click.
    other: Option<String>,
}

/// A craft to be booked in the ledgers.
struct Booking {
    job: u64,
    recipe: Recipe,
    /// The result as the bazaar or the auction house names it.
    name: String,
    /// Names and units of the parts of all sets.
    parts: Vec<(String, u64)>,
    sets: u64,
    target: u64,
    /// False after ten minutes of counts that make no sense: the job then ends.
    sure: bool,
}

/// What a tick wants done, carried out without the engine's lock.
enum Act {
    Send(CommandType),
    Buy(BazaarFlipRecommendation),
    Book(Booking),
}

/// How a page visit ended.
#[derive(Clone, Debug, PartialEq)]
pub enum VisitEnd {
    /// Dropped from the queue, or its permit was too old.
    NotRun,
    /// An AH buy came first.
    GaveWay,
    /// Chat said that the recipe isn't unlocked.
    Locked,
    /// No window of this recipe, or one that never filled.
    NoPage,
    /// The page differs, didn't prove itself, or the guard refused the click.
    Refused(String),
    Read,
    Clicked,
}

#[derive(Default)]
struct Engine {
    mem: Memory,
    recipes: Vec<Recipe>,
    meta: Meta,
    /// When the recipe file was changed, None before the first look.
    recipes_stamp: Option<u64>,
    outside: Outside,
    /// Prices of the last tick.
    book: Arc<Book>,
    last_tick: u64,
    /// In the game since.
    since: Option<u64>,
    visit: Option<Visit>,
    /// `clicked_at` and `before` of the click before the last one.
    earlier: (Option<u64>, Option<Before>),
    /// The last page as the game sent it.
    page: String,
    /// When the listing was sent whose event is still out.
    listing: Option<u64>,
    /// Buy orders sent that no list shows yet.
    sent: BTreeMap<String, u64>,
    /// Orders in a row that never showed up, and when the last was sent.
    lost: BTreeMap<String, (u32, u64)>,
    /// When parts were last claimed: the inventory may not show them yet.
    claimed: u64,
    last_look: Option<Settled>,
    unclear_since: Option<u64>,
    /// The best recipe, and how many price updates in a row it has been.
    first: (String, u32),
    /// The next free order slot is ours.
    kept: bool,
    /// Stock orders that stay open.
    standing: HashSet<String>,
    lease: Option<Instant>,
    /// When the log last said why no job starts.
    said: u64,
    alarms: Vec<String>,
    odd_pages: Vec<(String, String)>,
    /// Number of the last state handed over to be written.
    seq: u64,
    saved_online: u64,
}

impl Engine {
    /// Halted, or after the one craft of mode `one`, it only reads.
    fn mode(&self, set: Mode) -> Mode {
        let over = self.mem.halted || (set == Mode::One && self.mem.one_used);
        if set.crafts() && over { Mode::Read } else { set }
    }

    /// One tick: count, decide, and say what is to be done and asked for.
    fn tick(&mut self, f: &Facts) -> (Vec<Act>, Vec<Request>) {
        let now = f.now;
        let word = mode_word(f.settings.mode);
        if self.mem.mode_seen != word {
            info!("[Craft] craft_mode is \"{word}\"");
            self.mem.mode_seen = word.to_string();
            self.mem.halted = false;
            self.mem.one_used = false;
        }
        let mode = self.mode(f.settings.mode);
        self.tidy(f, mode);
        let news = f.book.at != self.book.at;

        let mut w = self.world(f, mode, None);
        note_go_on(&mut self.mem, &w);
        let best = self.mem.best(&w).map_or(String::new(), |l| l.recipe.id.clone());
        if best != self.first.0 {
            self.first = (best, 0);
        }
        self.first.1 += u32::from(news);
        w.first_for = self.first.1;
        let step = next_step(&self.mem, &w);
        let keep = step == Step::KeepSlot || (w.busy && self.kept && mode.crafts());
        if keep && !self.kept {
            info!("[Craft] Keeping one order slot");
        }
        self.kept = keep;
        self.standing = self.standing_orders(f);
        if mode.crafts() && self.mem.job.is_none() {
            self.say_why(&w);
        }
        let acts = self.carry_out(step, &w, f).into_iter().collect();
        let mut asks = self.unseat(w, now);

        if let Some(mut paper) = self.mem.paper.take() {
            paper.mem.online = self.mem.online;
            if news {
                paper.fill(&self.book, &f.book, now);
            }
            let w = self.world(f, mode, Some(&paper));
            note_go_on(&mut paper.mem, &w);
            let step = next_step(&paper.mem, &w);
            on_paper(&mut paper, step, &w);
            if paper.mem.job.is_none() {
                self.say_why(&w);
            }
            for ask in self.unseat(w, now) {
                if !asks.contains(&ask) {
                    asks.push(ask);
                }
            }
            self.mem.paper = Some(paper);
        }
        self.book = f.book.clone();
        self.lease = Some(Instant::now() + LEASE);
        (acts, asks)
    }

    /// Everything that only time changes.
    fn tidy(&mut self, f: &Facts, mode: Mode) {
        let now = f.now;
        let passed = if self.last_tick == 0 { 0 } else { now.saturating_sub(self.last_tick).min(60) };
        self.last_tick = now;
        if f.in_game {
            self.mem.online += passed;
            self.since.get_or_insert(now);
        } else {
            self.since = None;
        }

        // Answers that never came.
        if let Some(v) = self.visit.as_ref().filter(|v| now.saturating_sub(v.since) > VISIT_ANSWER) {
            let recipe = v.recipe.clone();
            self.visit_over(&recipe, VisitEnd::NotRun, now);
        }
        if self.listing.is_some_and(|at| now.saturating_sub(at) >= LISTING_ANSWER) {
            self.listing = None;
            if let Some(job) = &mut self.mem.job {
                job.tries += 1;
                warn!("[Craft] No listing of {} within {} s", job.recipe.name, LISTING_ANSWER);
            }
        }
        for (tag, at) in std::mem::take(&mut self.sent) {
            if self.has_order(&tag, f) {
                self.lost.remove(&tag);
            } else if now.saturating_sub(at) < ORDER_SHOWS_AFTER {
                self.sent.insert(tag, at);
            } else {
                let (times, last) = self.lost.entry(tag).or_default();
                (*times, *last) = (*times + 1, now);
            }
        }
        self.lost.retain(|_, (_, last)| now.saturating_sub(*last) < LOST_REST);

        let mem = &mut self.mem;
        let young = |at: u64, secs: u64| now.saturating_sub(at) < secs;
        let online = mem.online;
        mem.reads.retain(|read| online.saturating_sub(*read) < HOUR);
        mem.surprises.retain(|at| young(*at, WEEK));
        mem.odd_pages.retain(|_, at| young(*at, DAY));
        mem.results.retain(|r| r.done > 0 || young(r.at, WEEK));
        mem.results.drain(..mem.results.len().saturating_sub(MAX_RESULTS));
        mem.released.retain(|r| young(r.at, WEEK));
        self.outside.unseated.retain(|_, at| young(*at, HISTORY_AGE));
        if matches!(mode, Mode::Log | Mode::Read) {
            mem.paper.get_or_insert_default();
        } else {
            mem.paper = None;
        }
        // While anything is reserved, the last way out of a full inventory
        // stays shut.
        if !mode.crafts() || (f.units.is_some() && f.free_slots < 2) {
            mem.stock.clear();
        }
        mem.rest.retain(|_, until| *until > now);
        mem.stock.retain(|_, at| young(*at, STOCK_FOR));
        if let Some(paper) = &mut mem.paper {
            paper.mem.rest.retain(|_, until| *until > now);
            paper.mem.stock.retain(|_, at| young(*at, STOCK_FOR));
        }

        let stacked = f.inventory.as_deref().map(craft_page::stacked).unwrap_or_default();
        let is_part = |tag: &String| self.recipes.iter().any(|r| r.parts.contains_key(tag));
        mem.stacks.extend(stacked.into_iter().filter(is_part));
    }

    /// Every good whose price is needed.
    fn goods(&self) -> BTreeSet<String> {
        let recipes = self.recipes.iter().map(|r| self.mem.shown(r));
        recipes
            .chain(self.mem.job.iter().map(|j| j.recipe.clone()))
            .flat_map(|r| r.parts.into_keys().chain([r.id]))
            .chain(self.mem.stock.keys().cloned())
            .collect()
    }

    fn name(&self, tag: &str, book: &Book) -> String {
        let name = book.names.get(tag).or_else(|| self.mem.names.get(tag));
        name.cloned().unwrap_or_else(|| tag.to_string())
    }

    /// Whether a buy order for this part is open or queued.
    fn has_order(&self, tag: &str, f: &Facts) -> bool {
        let name = self.name(tag, &f.book);
        f.queue.has_bazaar_buy(&name) || own_orders(f, &name).any(|o| o.is_buy_order)
    }

    /// Our units of a part, see [`ours`].
    fn here(&self, tag: &str, need: u64, f: &Facts) -> Held {
        let inventory = f.units.as_ref().and_then(|u| u.get(tag)).copied().unwrap_or(0);
        if inventory == 0 {
            return Held::default();
        }
        let name = self.name(tag, &f.book);
        let on_offer = own_orders(f, &name).filter(|o| !o.is_buy_order).map(|o| o.amount).sum();
        let claimed = self.mem.job.as_ref().and_then(|j| j.claimed.get(tag)).copied().unwrap_or(0);
        let units = ours(inventory, f.ledger.held_units(&name), on_offer, claimed);
        Held { units, cost: f.ledger.peek_cost(&name, units.min(need)) }
    }

    /// The result's price from real sales or offers, and when it was read.
    fn real_price(&self, recipe: &Recipe, book: &Book, now: u64) -> Option<(ResultPrice, u64)> {
        let id = &recipe.id;
        if recipe.sold_on == SoldOn::Bazaar {
            let medians = *self.outside.offers.get(id)?.get(HISTORY_AGE, now)?;
            return Some((bazaar_result(*book.quotes.get(id)?, Some(medians))?, book.at));
        }
        let day = *self.outside.days.get(id)?.get(HISTORY_AGE, now)?;
        let sales = self.outside.sales.get(id)?;
        Some((auction_result(sales.get(SALES_AGE, now)?, day), sales.at.min(book.at)))
    }

    fn rough_price(&self, recipe: &Recipe, book: &Book, now: u64) -> Option<ResultPrice> {
        match recipe.sold_on {
            SoldOn::Bazaar => bazaar_result(*book.quotes.get(&recipe.id)?, None),
            SoldOn::Auction => self.outside.bulk.get(2 * HOUR, now)?.get(&recipe.id).copied().map(rough_auction),
        }
    }

    /// What to ask for the price of a result, its sales when older than `age`.
    fn due(&self, recipe: &Recipe, age: u64, now: u64) -> Vec<Request> {
        let tag = recipe.id.clone();
        let history = HISTORY_AGE - RETRY;
        let mut asks = Vec::new();
        if recipe.sold_on == SoldOn::Bazaar {
            if due_in(&self.outside.offers, &tag, history, now) {
                asks.push(Request::Offers(tag));
            }
            return asks;
        }
        if due_in(&self.outside.days, &tag, history, now) {
            asks.push(Request::Day(tag.clone()));
        }
        if due_in(&self.outside.sales, &tag, age, now) {
            let page = self.mem.answers.get(&tag).and_then(|a| a.page.as_ref());
            let rarity = page.and_then(|p| p.rarity.clone());
            asks.push(Request::Sales { tag, name: recipe.name.clone(), rarity });
        }
        asks
    }

    /// A recipe worked through at the prices of now.
    fn look(
        &self,
        recipe: &Recipe,
        (result, at): (ResultPrice, u64),
        f: &Facts,
        held: &BTreeMap<String, Held>,
    ) -> Option<Look> {
        let parts = recipe.parts.keys().map(|tag| Some((tag.clone(), f.book.part_price(tag)?)));
        let prices = Prices { parts: parts.collect::<Option<_>>()?, result };
        let unsold: Vec<&CraftResult> = self.mem.unsold(&recipe.id).collect();
        let units = unsold.iter().map(|r| r.units.saturating_sub(r.sold)).sum();
        let verdict = verdict(recipe, &prices, held, units, f.tax)?;
        let limits = Limits {
            max_coins: f.settings.max_coins,
            max_per_day: f.settings.max_per_day,
            purse: f.purse,
            free_auctions: f.free_auctions,
            unsold: unsold.len() as u64,
            crafts_today: self.mem.crafts_today(f.now),
            free_slots: f.free_slots,
            mins_to_night: f.mins_to_night,
            buying_stopped: f.buying_stopped,
        };
        let k = learned(&self.mem.results, &recipe.id, f.now);
        let fails = verdict.failing(k, f.settings.only.contains(&recipe.id), &limits);
        Some(Look { recipe: recipe.clone(), verdict, k, fails, at })
    }

    /// Everything [`next_step`] looks at. On paper its goods count, not ours.
    fn world(&self, f: &Facts, mode: Mode, paper: Option<&Paper>) -> World {
        let now = f.now;
        let mem = paper.map_or(&self.mem, |p| &p.mem);
        let held = |recipe: &Recipe| -> BTreeMap<String, Held> {
            let held = |tag: &str, need| match paper {
                Some(paper) => paper.held(tag, need),
                None => self.here(tag, need, f),
            };
            recipe.parts.iter().map(|(tag, need)| (tag.clone(), held(tag, *need))).collect()
        };
        let mut w = World {
            now,
            mode,
            paper: paper.is_some(),
            units: f.units.clone(),
            free_slots: f.free_slots,
            mins_to_night: f.mins_to_night,
            // Without an inventory every part would look missing.
            busy: f.busy || f.units.is_none() || (paper.is_none() && self.visit.is_some()),
            time_for_visit: self.since.is_some_and(|t| now.saturating_sub(t) >= 180) && f.session_left >= 300,
            free_auctions: f.free_auctions,
            // On paper nobody keeps the next slot for us; really it comes in minutes.
            slots_full: f.slots_full && paper.is_none(),
            no_buys: f.no_buys || (paper.is_none() && now.saturating_sub(self.claimed) < 5),
            stacks: self.meta.stacks.union(&mem.stacks).cloned().collect(),
            recipes_stamp: self.recipes_stamp.unwrap_or(0),
            ..World::default()
        };
        if let Some(job) = &mem.job {
            w.held = held(&job.recipe);
            if job.phase == Phase::Made {
                w.product = product(job, f);
                w.listing = self.listing.is_some() || f.queue.has_listing();
            }
            w.relisting = listing_guard::hold_left(&job.recipe.name, None).is_some();
        }
        if now.saturating_sub(f.book.at) > MAX_QUOTE_AGE {
            return w;
        }
        if let Some(job) = &mem.job {
            let price = self.real_price(&job.recipe, &f.book, now);
            w.job = price.and_then(|p| self.look(&job.recipe, p, f, &w.held));
            let age = match &w.job {
                // GO ON failed: only new prices can confirm it.
                Some(l) if job.missed_at.is_some_and(|since| l.at <= since) => 60,
                Some(l) if l.verdict.missing().is_empty() => FRESH,
                _ => SALES_AGE - RETRY,
            };
            w.asks = self.due(&job.recipe, age, now);
        } else if w.paper || mode == Mode::Read || mode.crafts() {
            self.rank(&mut w, f, |recipe, price| self.look(recipe, price, f, &held(recipe)));
            if let Some(look) = startable(mem, &w) {
                w.asks = [self.due(&look.recipe, FRESH, now), std::mem::take(&mut w.asks)].concat();
            }
        }
        let look = w.job.as_ref().or_else(|| mem.best(&w));
        let parts = look.map(|l| l.recipe.parts.clone()).unwrap_or_default();
        w.ordered = parts
            .into_keys()
            .filter(|tag| match paper {
                Some(paper) => paper.goods.get(tag).is_some_and(|g| g.order.is_some()),
                // After three lost orders the part rests.
                None => {
                    self.sent.contains_key(tag)
                        || self.lost.get(tag).is_some_and(|(times, _)| *times >= 3)
                        || self.has_order(tag, f)
                }
            })
            .collect();
        w
    }

    /// All recipes at the prices of now, and what to ask for next: the real
    /// prices of those that a rough one doesn't refuse.
    fn rank(
        &self,
        w: &mut World,
        f: &Facts,
        look: impl Fn(&Recipe, (ResultPrice, u64)) -> Option<Look>,
    ) {
        let (now, only) = (w.now, &f.settings.only);
        let (mut hopeful, mut hopeless) = (Vec::new(), Vec::new());
        for recipe in &self.recipes {
            let wanted = only.is_empty() || only.contains(&recipe.id);
            // Goods collected for later (bazaar_stock.json) are no parts.
            let collected = recipe.parts.keys().any(|tag| crate::bazaar_stock::holds(tag));
            if !wanted || collected || self.mem.barred(&recipe.id, now) {
                continue;
            }
            let recipe = self.mem.shown(recipe);
            let real = self.real_price(&recipe, &f.book, now).and_then(|p| look(&recipe, p));
            let rough = self.rough_price(&recipe, &f.book, now).and_then(|p| look(&recipe, (p, 0)));
            match rough {
                Some(l) if !l.fails_roughly() => hopeful.push(l),
                Some(l) if real.is_none() => hopeless.push(l),
                _ => {}
            }
            w.ranking.extend(real);
        }
        for looks in [&mut hopeful, &mut hopeless, &mut w.ranking] {
            looks.sort_by(|a, b| b.per_hour().total_cmp(&a.per_hour()));
        }
        w.nearest = w.ranking.first().or(hopeless.first()).cloned();
        // Without a single sale there is no price and so no place in the ranking.
        let rarely_sold = |l: &&Look| {
            let sales = self.outside.sales.get(&l.recipe.id).and_then(|s| s.get(SALES_AGE, now));
            sales.is_some_and(|s| s.last_24h < MIN_SALES)
        };
        w.refused = w
            .ranking
            .iter()
            .filter(|l| l.verdict.auction && l.fails_roughly())
            .chain(hopeful.iter().filter(rarely_sold))
            .map(|l| l.recipe.id.clone())
            .collect();

        if self.outside.bulk.due(HOUR, now) {
            w.asks.push(Request::Bulk);
        }
        let mut seats = SEATS;
        for l in &hopeful {
            if l.verdict.auction {
                if seats == 0 || self.outside.unseated.contains_key(&l.recipe.id) {
                    continue;
                }
                seats -= 1;
            }
            w.asks.extend(self.due(&l.recipe, SALES_AGE - RETRY, now));
        }
    }

    /// A recipe that its real sales refuse gives its seat away.
    fn unseat(&mut self, w: World, now: u64) -> Vec<Request> {
        for id in w.refused {
            self.outside.unseated.entry(id).or_insert(now);
        }
        w.asks
    }

    /// Item keys of the stock orders that are still the best bid.
    fn standing_orders(&self, f: &Facts) -> HashSet<String> {
        let stands = |tag: &&String| {
            let bid = f.book.quotes.get(*tag).map_or(f64::MAX, |q| q.best_bid);
            own_orders(f, &self.name(tag, &f.book)).any(|o| {
                o.is_buy_order
                    && o.price_per_unit >= bid - 0.05
                    && f.now.saturating_sub(o.placed_at) < STOCK_ORDER_FOR
            })
        };
        self.mem
            .stock
            .keys()
            .filter(stands)
            .map(|tag| bazaar_ledger::item_key(&self.name(tag, &f.book)))
            .collect()
    }

    /// Why no job starts, at most every ten minutes.
    fn say_why(&mut self, w: &World) {
        let now = w.now;
        let Some(best) = &w.nearest else { return };
        let Some((rule, why)) = best.fails.first() else { return };
        if now.saturating_sub(self.said) >= 600 {
            self.said = now;
            info!("[Craft] No job: {} fails rule {}: {}", best.recipe.id, rule, why);
        }
        let only_the_price = *rule == 5 && best.fails.iter().all(|(rule, _)| [5, 12].contains(rule));
        if only_the_price && now.saturating_sub(self.mem.too_dear_at) >= DAY {
            self.mem.too_dear_at = now;
            self.alarms.push(format!("only craft_max_job_coins stops {best}"));
        }
    }

    fn carry_out(&mut self, step: Step, w: &World, f: &Facts) -> Option<Act> {
        let now = w.now;
        match step {
            Step::Wait | Step::KeepSlot => None,
            Step::Settle => self.settle_now(w.units.as_ref()?, false, now).map(Act::Book),
            Step::Release { why, rest } => {
                self.release(&why, rest, &w.held, f);
                None
            }
            Step::List => self.list(w, f),
            Step::Visit => {
                let look = w.job.as_ref()?;
                Some(self.queue_visit(&look.recipe.id, true, look.to_string(), now))
            }
            Step::ReadPage(id) => {
                let look = w.ranking.iter().chain(&w.job).find(|l| l.recipe.id == id);
                let about = look.map_or(String::new(), |l| l.to_string());
                Some(self.queue_visit(&id, false, about, now))
            }
            Step::Order(buy) => Some(self.order("Order", &buy, f)),
            Step::Stock(buy) => {
                self.mem.stock_up(&buy.tag, w);
                Some(self.order("Stock", &buy, f))
            }
            Step::Start(id) => {
                let look = w.ranking.iter().find(|l| l.recipe.id == id)?;
                info!("[Craft] START #{now} {look}");
                for tag in look.recipe.parts.keys().chain([&id]) {
                    self.mem.names.insert(tag.clone(), self.name(tag, &f.book));
                }
                // Parts of an earlier job that weren't sold: they are needed again.
                for r in &mut self.mem.released {
                    for tag in look.recipe.parts.keys() {
                        r.open.remove(tag);
                        let left = r.left.remove(tag).unwrap_or(0);
                        r.cost -= f.ledger.peek_cost(&self.mem.names[tag], left);
                    }
                }
                self.close_released(now);
                self.mem.job = Some(Job::start(look, self.mem.online, now));
                self.last_look = None;
                None
            }
        }
    }

    /// Give everything back to the normal sellers. The stock stays.
    fn release(
        &mut self,
        why: &str,
        rest: Option<(String, u64)>,
        held: &BTreeMap<String, Held>,
        f: &Facts,
    ) {
        let now = f.now;
        let Some(job) = self.mem.job.take() else { return };
        let mut until = String::new();
        if let Some((who, secs)) = rest {
            self.mem.rest(&who, secs, now);
            until = format!(", rest until {}", crate::stealth::utc_hhmm(now + secs));
        }
        info!("[Craft] RELEASE #{}: {}{}", job.id, why, until);
        self.listing = None;
        if job.phase == Phase::Made {
            return;
        }
        let mut released = Released { id: job.id, recipe: job.recipe.id, at: now, ..Released::default() };
        for (tag, need) in job.recipe.parts {
            if self.mem.stock.contains_key(&tag) {
                continue;
            }
            if self.has_order(&tag, f) {
                released.open.insert(tag.clone());
            }
            let here = held.get(&tag).copied().unwrap_or_default();
            if here.units > 0 {
                released.cost += here.cost;
                released.left.insert(tag, here.units.min(need));
            }
        }
        if !released.left.is_empty() || !released.open.is_empty() {
            self.mem.released.push(released);
        }
    }

    /// A released job of which nothing is left is a result. One that sold nothing
    /// went into the next job.
    fn close_released(&mut self, now: u64) {
        let over = |r: &mut Released| {
            (r.open.is_empty() || now.saturating_sub(r.at) >= ORDER_FOR)
                && r.left.values().all(|units| *units == 0)
        };
        for r in self.mem.released.extract_if(.., over).filter(|r| r.got > 0.0) {
            self.mem.results.push(CraftResult {
                id: r.id,
                recipe: r.recipe,
                at: r.at,
                cost: r.cost,
                got: r.got,
                release: true,
                ..CraftResult::default()
            });
        }
        self.finish_sold(now);
    }

    fn order(&mut self, what: &str, buy: &Buy, f: &Facts) -> Act {
        let name = self.name(&buy.tag, &f.book);
        info!(
            "[Craft] {} {}x {}, at most {:.1} ({}/{} here)",
            what, buy.units, name, buy.max, buy.here, buy.need
        );
        self.sent.insert(buy.tag.clone(), f.now);
        self.mem.names.insert(buy.tag.clone(), name.clone());
        Act::Buy(BazaarFlipRecommendation {
            item_name: name,
            item_tag: Some(buy.tag.clone()),
            amount: buy.units,
            price_per_unit: buy.price,
            total_price: None,
            is_buy_order: true,
            is_sell: Some(false),
            own_pick: true,
            craft_max: Some(buy.max),
        })
    }

    /// The market of now, or break-even when it fell under it.
    fn list(&mut self, w: &World, f: &Facts) -> Option<Act> {
        let item = w.product.clone()?;
        let market = w.job.as_ref()?.verdict.result.list as u64;
        let job = self.mem.job.as_mut()?;
        let cost = job.cost.unwrap_or(0.0) as u64;
        let price = pricing::undercut_price(market, 0.0, pricing::break_even_price(cost));
        let floor = pricing::max_loss_floor(cost, 0);
        info!("[Craft] LIST {} @ {}", job.recipe.name, price);
        job.asked = Some(price);
        self.listing = Some(w.now);
        Some(Act::Send(CommandType::SellToAuction {
            item_name: crate::utils::remove_minecraft_colors(&item.name?).trim().to_string(),
            starting_bid: price,
            duration_hours: pricing::listing_hours(price, floor, f.settings.list_hours),
            item_slot: Some(item.slot as u64),
            item_id: item.uuid,
            priced_count: 1,
        }))
    }

    /// The craft, if the counts show one. Two looks have to say the same, or
    /// lag could pass for one; after a `login` nothing is on its way any more.
    fn crafted(&mut self, units: &Counts, login: bool) -> Option<Booking> {
        let job = self.mem.job.as_ref().filter(|j| j.phase != Phase::Made)?;
        let found = settle(job.before.as_ref()?, units, &job.recipe);
        let same = self.last_look.replace(found) == Some(found);
        match found {
            Settled::Done { sets } if same || login => self.booking(sets, true),
            _ => None,
        }
    }

    fn booking(&self, sets: u64, sure: bool) -> Option<Booking> {
        let job = self.mem.job.as_ref()?;
        let recipe = job.recipe.clone();
        let name = |tag: &String| self.mem.names.get(tag).unwrap_or(tag).clone();
        let parts = recipe.parts.iter().map(|(tag, need)| (name(tag), need * sets)).collect();
        let result = match recipe.sold_on {
            SoldOn::Auction => recipe.name.clone(),
            SoldOn::Bazaar => name(&recipe.id),
        };
        Some(Booking { job: job.id, recipe, name: result, parts, sets, target: job.s as u64, sure })
    }

    /// Count what the last click did.
    fn settle_now(&mut self, units: &Counts, login: bool, now: u64) -> Option<Booking> {
        let booking = self.crafted(units, login);
        let found = self.last_look?;
        let job = self.mem.job.as_mut()?;
        if found != Settled::Unclear {
            self.unclear_since = None;
        }
        if job.phase != Phase::Clicked || matches!(found, Settled::Done { .. }) {
            return booking;
        }
        if found == Settled::NotDone {
            warn!("[Craft] NOT DONE #{}: no part is gone", job.id);
            job.phase = Phase::Gather;
            job.empty_clicks += 1;
            if job.empty_clicks >= 2 {
                job.over = Some("two clicks made nothing".to_string());
                let recipe = job.recipe.id.clone();
                self.mem.rest(&recipe, DAY, now);
            }
            self.mem.next_visit = now + crate::stealth::sample_range(180, 600);
            return None;
        }
        if self.unclear_since.is_none() {
            warn!("[Craft] UNCLEAR #{}: had {:?}, now {:?}", job.id, job.before, units);
        }
        if now.saturating_sub(*self.unclear_since.get_or_insert(now)) < UNCLEAR_FOR {
            return None;
        }
        // One set, never the difference: whatever else moved would end up in
        // the cost.
        self.unclear_since = None;
        let (came, went, _) = moved(job.before.as_ref()?, units, &job.recipe);
        job.phase = Phase::Gather;
        let booking = if came > 0 || went > 0 { self.booking(1, false) } else { None };
        self.surprise("a click made something that doesn't add up", now);
        booking
    }

    /// The craft is in the ledgers.
    fn booked(&mut self, b: &Booking, cost: f64, now: u64) {
        let Some(mut job) = self.mem.job.take_if(|j| j.id == b.job && j.phase != Phase::Made) else {
            return;
        };
        info!("[Craft] DONE #{} cost {}", job.id, m(cost));
        let each = cost / b.sets.max(1) as f64;
        for i in 0..b.sets {
            self.mem.results.push(CraftResult {
                id: job.id + i,
                recipe: b.recipe.id.clone(),
                name: b.name.clone(),
                at: now,
                units: b.recipe.out,
                cost: each,
                planned: job.planned,
                extra: job.extra,
                online0: job.online0,
                ..CraftResult::default()
            });
        }
        for (_, last_used) in self.mem.stock.iter_mut().filter(|(t, _)| b.recipe.parts.contains_key(*t)) {
            *last_used = now;
        }
        self.mem.one_used |= self.mem.mode_seen == mode_word(Mode::One);
        let pause = crate::stealth::lognormal_clamped(12.0, 0.5, 5.0, 40.0) * 60.0;
        self.mem.next_visit = now + pause as u64;
        if b.recipe.sold_on == SoldOn::Auction && b.sure {
            job.phase = Phase::Made;
            job.cost = Some(each);
            job.made_online = self.mem.online;
            job.tries = 0;
            self.mem.job = Some(job);
        }
    }

    // ── The page visit ──

    fn queue_visit(&mut self, recipe: &str, click: bool, about: String, now: u64) -> Act {
        self.visit = Some(Visit {
            recipe: recipe.to_string(),
            click,
            since: now,
            about,
            read: false,
            clicked: false,
            other: None,
        });
        Act::Send(CommandType::Supercraft { recipe: recipe.to_string(), click })
    }

    fn permit(&mut self, recipe: &str, now: u64) -> bool {
        let Some(visit) = self.visit.as_mut().filter(|v| v.recipe == recipe) else { return false };
        let good = now.saturating_sub(visit.since) <= PERMIT_SECS;
        if good {
            visit.since = now;
        }
        good
    }

    /// Note what a page says. `on_bazaar` = whether a part can be bought.
    fn page_read(&mut self, recipe: &str, page: &Page, on_bazaar: impl Fn(&str) -> bool, now: u64) {
        if let Some(visit) = self.visit.as_mut().filter(|v| v.recipe == recipe) {
            visit.read = true;
        }
        if page.tag != recipe {
            return self.odd_page(recipe, &format!("it makes {}", page.tag), now);
        }
        let foreign = craft_page::foreign(page);
        let unknown = craft_page::unknown_lines(page, &self.meta.button_ok);
        let shown = Shown {
            name: page.name.clone(),
            rarity: page.rarity.clone(),
            out: page.out,
            parts: page.part_counts(),
        };
        let answer = self.mem.answers.entry(recipe.to_string()).or_default();
        answer.clean.extend(craft_page::clean(page));
        answer.clean.retain(|tag| !foreign.contains(tag));
        if answer.off.is_none() {
            answer.off = if page.uses_accessory() {
                Some("it would use up the account's own accessory".to_string())
            } else if let Some(tag) = foreign.first() {
                Some(format!("the owner has {tag} in sacks or chests"))
            } else {
                shown.parts.keys().find(|t| !on_bazaar(t)).map(|t| format!("{t} is not on the bazaar"))
            };
        }
        let all_clean = shown.parts.keys().all(|tag| answer.clean.contains(tag));
        (answer.open, answer.at, answer.missed) = (true, now, 0);
        // As long as we hold enough of a part, no page can prove it clean.
        answer.again = if all_clean { 0 } else { now + 3 * HOUR };
        let stamp = self.recipes_stamp.filter(|_| !unknown.is_empty());
        let new_line = stamp.is_some() && answer.unknown_line != stamp;
        answer.unknown_line = stamp;
        if let Some(why) = &answer.off {
            warn!("[Craft] Page {recipe}: never crafted, {why}");
        }
        let other = answer.page.as_ref().is_some_and(|old| *old != shown);
        answer.page = Some(shown.clone());
        let off = answer.off.is_some();
        if new_line {
            let line = unknown[0].to_string();
            self.odd_pages.push((recipe.to_string(), self.page.clone()));
            self.alarms.push(format!("page {recipe} has an unknown button line \"{line}\", saved"));
        }
        if other {
            info!("[Craft] Page {recipe} shows a new recipe: {shown:?}");
        }
        if let Some(job) = self.mem.job.as_mut().filter(|j| j.recipe.id == recipe) {
            if off || job.recipe.out != shown.out || job.recipe.parts != shown.parts {
                job.over = Some("the page shows another recipe or foreign parts".to_string());
            }
        }
    }

    /// A page that isn't as it always was. Two recipes in a day: the menu itself
    /// was changed.
    fn odd_page(&mut self, recipe: &str, why: &str, now: u64) {
        self.odd_pages.push((recipe.to_string(), self.page.clone()));
        self.alarms.push(format!("page {recipe} is different, saved: {why}"));
        self.end_job(recipe, "its page is different");
        self.mem.rest(recipe, DAY, now);
        self.mem.odd_pages.insert(recipe.to_string(), now);
        if self.mem.odd_pages.len() >= 2 {
            self.mem.odd_pages.clear();
            self.surprise("the recipe pages look different", now);
        }
    }

    /// The next tick releases the job, if it is of this recipe.
    fn end_job(&mut self, recipe: &str, why: &str) {
        if let Some(job) = self.mem.job.as_mut().filter(|j| j.recipe.id == recipe) {
            job.over.get_or_insert(why.to_string());
        }
    }

    /// The last proof, then the state in which a click may be sent.
    fn about_to_click(
        &mut self,
        set: Mode,
        recipe: &str,
        page: &Page,
        inventory_json: &str,
        now: u64,
    ) -> Result<(), String> {
        if !self.mode(set).crafts() {
            return Err("crafting is switched off".to_string());
        }
        if !self.permit(recipe, now) {
            return Err("no valid permit".to_string());
        }
        let free = crate::bazaar_cleanup::free_inventory_slots(inventory_json).unwrap_or(0) as u8;
        let job = self.mem.job.as_mut().filter(|j| {
            j.recipe.id == recipe && j.phase == Phase::Gather && j.over.is_none()
        });
        // One permit, one click.
        let visit = self.visit.as_mut().filter(|v| v.click && !v.clicked);
        let (Some(job), Some(visit)) = (job, visit) else {
            return Err("no job waits for this click".to_string());
        };
        if let Some(why) = craft_page::refusal(page, &job.recipe, free, &self.meta.button_ok) {
            return Err(why);
        }
        let units = craft_page::own_units(inventory_json);
        let here = |tag: &String| (tag.clone(), units.get(tag).copied().unwrap_or(0));
        let before = Before {
            units: job.recipe.parts.keys().chain([&job.recipe.id]).map(here).collect(),
            uuids: copies(&job.recipe.name, inventory_json).into_iter().filter_map(|i| i.uuid).collect(),
        };
        self.earlier = (job.clicked_at.replace(now), job.before.replace(before));
        job.phase = Phase::Clicked;
        visit.clicked = true;
        (self.last_look, self.unclear_since) = (None, None);
        info!("[Craft] CLICK #{} {}", job.id, recipe);
        Ok(())
    }

    /// Nothing was sent after all. What an earlier click made may still show up.
    fn undo_click(&mut self) {
        if let Some(job) = self.mem.job.as_mut().filter(|j| j.phase == Phase::Clicked) {
            job.phase = Phase::Gather;
            (job.clicked_at, job.before) = std::mem::take(&mut self.earlier);
        }
    }

    fn visit_over(&mut self, recipe: &str, end: VisitEnd, now: u64) {
        let Some(visit) = self.visit.take_if(|v| v.recipe == recipe) else { return };
        if !visit.click && !matches!(end, VisitEnd::NotRun | VisitEnd::GaveWay) {
            self.mem.reads.push(self.mem.online);
        }
        let mut pause = crate::stealth::sample_range(180, 600);
        // After a panic the click may have gone out: "not run" undoes nothing.
        if visit.clicked && matches!(end, VisitEnd::GaveWay | VisitEnd::Refused(_)) {
            self.undo_click();
        }
        match end {
            VisitEnd::NotRun => info!("[Craft] Page {recipe}: not run"),
            VisitEnd::GaveWay => info!("[Craft] Page {recipe}: gave way"),
            VisitEnd::Read => info!("[Craft] Page {recipe}: open"),
            VisitEnd::Locked => {
                let needs = self.recipes.iter().find(|r| r.id == recipe).map_or("", |r| &r.needs);
                info!("[Craft] Page {recipe}: locked (needs {needs}); {}", visit.about);
                let answer = self.mem.answers.entry(recipe.to_string()).or_default();
                (answer.open, answer.at, answer.missed) = (false, now, 0);
                self.end_job(recipe, "the recipe is locked");
            }
            VisitEnd::NoPage => {
                let answer = self.mem.answers.entry(recipe.to_string()).or_default();
                answer.missed += 1;
                let missed = answer.missed;
                info!("[Craft] Page {recipe}: not opened, {missed} in a row");
                pause = crate::stealth::sample_range(600, 1_200);
                if missed >= 3 {
                    answer.missed = 0;
                    self.mem.rest(recipe, DAY, now);
                    self.end_job(recipe, "its page doesn't open");
                }
            }
            VisitEnd::Refused(why) => {
                info!("[Craft] Page {recipe}: refused: {why}");
                if !visit.read {
                    self.odd_page(recipe, &why, now);
                } else if visit.click {
                    self.refused_visit(recipe, now);
                }
            }
            // The tick counts what it did.
            VisitEnd::Clicked => {
                let open = self.mem.job.as_ref().is_some_and(|j| j.phase == Phase::Clicked);
                if let (Some(title), true) = (visit.other, open) {
                    self.halt(&format!("the click opened \"{title}\" and made nothing"));
                }
                return;
            }
        }
        self.mem.next_visit = self.mem.next_visit.max(now + pause);
    }

    /// The page or the guard refused the click: lag, or something is wrong. An
    /// unknown line doesn't count: it waits for the recipe file.
    fn refused_visit(&mut self, recipe: &str, now: u64) {
        let waits = self.mem.answers.get(recipe).is_some_and(|a| a.unknown_line.is_some());
        let Some(job) = self.mem.job.as_mut().filter(|j| j.recipe.id == recipe && !waits) else { return };
        job.tries += 1;
        if job.tries >= 3 {
            job.over = Some("three visits were refused".to_string());
            self.mem.rest(recipe, DAY, now);
        }
    }

    // ── What the sales say ──

    /// Something nobody planned for: the job ends, every page has to be read
    /// again, and the engine rests. The third within a week halts it. The stock
    /// goes as well: while it is here, no page can prove its part clean.
    fn surprise(&mut self, why: &str, now: u64) {
        self.mem.surprises.retain(|at| now.saturating_sub(*at) < WEEK);
        self.mem.surprises.push(now);
        let n = self.mem.surprises.len();
        warn!("[Craft] SURPRISE {n}: {why}");
        self.mem.answers.retain(|_, a| !a.open || a.off.is_some());
        self.mem.stock.clear();
        if let Some(job) = &mut self.mem.job {
            job.over.get_or_insert(format!("surprise: {why}"));
        }
        self.mem.rest("*", if n == 1 { 2 * HOUR } else { DAY }, now);
        self.alarms.push(format!("surprise {n}: {why}"));
        if n >= 3 {
            self.halt(why);
        }
    }

    /// Only reads pages from now on, until the owner changes `craft_mode`.
    fn halt(&mut self, why: &str) {
        if !std::mem::replace(&mut self.mem.halted, true) {
            warn!("[Craft] HALTED: {why}");
            self.alarms.push(format!("halted: {why}. Change craft_mode to go on"));
        }
    }

    fn note_ledger_event(&mut self, event: &LedgerChatEvent, now: u64) {
        match event {
            LedgerChatEvent::BuyClaim { item, count, price_each } => {
                let key = bazaar_ledger::item_key(item);
                let tag = self.mem.names.iter().find(|(_, n)| bazaar_ledger::item_key(n) == key);
                let Some(tag) = tag.map(|(tag, _)| tag.clone()) else { return };
                self.claimed = now;
                self.lost.remove(&tag);
                if let Some(job) = &mut self.mem.job {
                    if job.recipe.parts.contains_key(&tag) {
                        *job.claimed.entry(tag.clone()).or_default() += count;
                    }
                    // Claimed since the click: they were not there before it.
                    if let Some(units) = job.before.as_mut().and_then(|b| b.units.get_mut(&tag)) {
                        *units += count;
                    }
                }
                let late = |r: &&mut Released| {
                    r.open.contains(&tag) && now.saturating_sub(r.at) < ORDER_FOR
                };
                if let Some(r) = self.mem.released.iter_mut().find(late) {
                    r.cost += *count as f64 * price_each;
                    *r.left.entry(tag).or_default() += count;
                }
            }
            LedgerChatEvent::SellClaim(sale) | LedgerChatEvent::Instasell(sale) => {
                self.note_sale(&sale.item, sale.count, sale.coins, now);
            }
        }
    }

    /// Goods sold on the bazaar: crafted ones and parts of released jobs, the
    /// oldest first.
    fn note_sale(&mut self, name: &str, count: u64, coins: f64, now: u64) {
        let key = bazaar_ledger::item_key(name);
        let same = |n: &str| bazaar_ledger::item_key(n) == key;
        let each = coins / count.max(1) as f64;
        let mut left = count;
        for r in self.mem.results.iter_mut().filter(|r| r.done == 0 && same(&r.name)) {
            let units = left.min(r.units - r.sold);
            (r.sold, r.got, left) = (r.sold + units, r.got + units as f64 * each, left - units);
        }
        let tag = self.mem.names.iter().find(|(_, n)| same(n)).map(|(tag, _)| tag.clone());
        for r in &mut self.mem.released {
            let Some(here) = tag.as_ref().and_then(|tag| r.left.get_mut(tag)) else { continue };
            let units = left.min(*here);
            (*here, r.got, left) = (*here - units, r.got + units as f64 * each, left - units);
        }
        self.close_released(now);
    }

    fn note_auction_sale(&mut self, sale: &CollectReport, now: u64) {
        let Some(job) = sale.job else { return };
        if let Some(r) = self.mem.results.iter_mut().find(|r| r.id == job && !r.release && r.done == 0) {
            r.sold = r.units;
            r.got = sale.coins as f64 - sale.fees as f64;
        }
        self.finish_sold(now);
    }

    /// Close every result that is sold, and act on what they earned.
    fn finish_sold(&mut self, now: u64) {
        while let Some(i) = self.mem.results.iter().position(|r| r.done == 0 && r.sold >= r.units) {
            let r = &mut self.mem.results[i];
            r.done = now;
            r.hours = self.mem.online.saturating_sub(r.online0) as f64 / HOUR as f64;
            let (r, gain) = (r.clone(), r.gain());
            if r.release {
                info!("[Craft] RELEASED PARTS SOLD #{} got {}", r.id, m(gain));
            } else {
                info!(
                    "[Craft] SOLD #{} got {} of planned {}, over resale {}, {:.1} h",
                    r.id, m(gain), m(r.planned), m(gain - r.planned + r.extra), r.hours
                );
                self.judge_crafts(&r.recipe, gain < 0.0, now);
            }
            let today = |r: &&CraftResult| r.done > 0 && now.saturating_sub(r.done) < DAY;
            let day: f64 = self.mem.results.iter().filter(today).map(CraftResult::gain).sum();
            if gain < 0.0 && day <= MAX_DAY_LOSS {
                self.halt(&format!("{} within 24 h", m(day)));
            }
        }
    }

    /// Three crafts of a recipe in a row far under plan: it rests. Crafts that
    /// lose money: a surprise.
    fn judge_crafts(&mut self, recipe: &str, lost: bool, now: u64) {
        let mut crafts: Vec<&CraftResult> =
            self.mem.results.iter().filter(|r| r.done > 0 && !r.release).collect();
        crafts.sort_by_key(|r| std::cmp::Reverse((r.done, r.id)));
        let gains: Vec<f64> = crafts.iter().map(|r| r.gain()).collect();
        let same = crafts.iter().filter(|r| r.recipe == recipe).take(3);
        let poor = same.filter(|r| r.gain() < 0.5 * r.planned).count() == 3;
        if poor {
            warn!("[Craft] {recipe} rests 3 days: three crafts in a row under half of the plan");
            self.mem.rest(recipe, 3 * DAY, now);
        }
        if lost && gains.len() >= 3 && gains[..3].iter().all(|g| *g < 0.0) {
            self.surprise("three crafts in a row lost money", now);
        } else if lost && gains.len() >= 10 && gains[..10].iter().sum::<f64>() < 0.0 {
            self.surprise("the last ten crafts together lost money", now);
        }
    }

    fn note_listed(&mut self, name: &str, price: u64) {
        let key = ah_ledger::item_key(name);
        let ours = |j: &mut Job| {
            j.phase == Phase::Made && j.asked == Some(price) && ah_ledger::item_key(&j.recipe.name) == key
        };
        if self.mem.job.take_if(ours).is_some() {
            self.listing = None;
        }
    }

    /// What the selling and buying code may ask.
    fn shared(&self) -> Shared {
        let mem = &self.mem;
        let mut goods: HashSet<String> = mem.stock.keys().cloned().collect();
        let mut product = None;
        if let Some(job) = &mem.job {
            let recipe = &job.recipe;
            let made = job.phase == Phase::Made;
            if !made {
                goods.extend(recipe.parts.keys().cloned());
            }
            // From the click on: a late craft may still show up.
            if job.before.is_some() && !made {
                goods.extend([recipe.id.clone(), bazaar_ledger::item_key(&recipe.name)]);
            }
            if job.before.is_some() && recipe.sold_on == SoldOn::Auction {
                product = Some(ah_ledger::item_key(&recipe.name));
            }
        }
        let names: Vec<String> =
            goods.iter().filter_map(|tag| mem.names.get(tag)).map(|n| bazaar_ledger::item_key(n)).collect();
        goods.extend(names);
        Shared { until: self.lease, goods, product, standing: self.standing.clone(), kept: self.kept }
    }

    /// Whether the file has to be written: time in the game alone counts once a
    /// minute.
    fn changed(&self, mut before: Memory) -> bool {
        let online = self.mem.online;
        before.online = online;
        if let (Some(old), Some(new)) = (&mut before.paper, &self.mem.paper) {
            old.mem.online = new.mem.online;
        }
        before != self.mem || online >= self.saved_online + 60
    }
}

impl Job {
    fn start(look: &Look, online: u64, now: u64) -> Self {
        let v = &look.verdict;
        Self {
            id: now,
            recipe: look.recipe.clone(),
            online0: online,
            planned: v.gain(),
            extra: v.extra(),
            s: v.result.s,
            ..Self::default()
        }
    }
}

/// GO ON fails since when. It has to fail with newly read prices as well.
fn note_go_on(mem: &mut Memory, w: &World) {
    if let (Some(job), Some(look)) = (&mut mem.job, &w.job) {
        job.missed_at = look.verdict.may_go_on().is_err().then(|| job.missed_at.unwrap_or(w.now));
    }
}

fn own_orders<'a>(f: &'a Facts, name: &str) -> impl Iterator<Item = &'a TrackedBazaarOrder> + use<'a> {
    let key = bazaar_ledger::item_key(name);
    f.orders.iter().filter(move |o| bazaar_ledger::item_key(&o.item_name) == key)
}

/// Copies of an auction item in the inventory.
fn copies(name: &str, inventory_json: &str) -> Vec<HeldItem> {
    let key = ah_ledger::item_key(name);
    let mut items = listing_guard::held_items(inventory_json);
    items.retain(|i| i.name.as_deref().is_some_and(|n| ah_ledger::item_key(n) == key));
    items
}

/// The copy the click made.
fn product(job: &Job, f: &Facts) -> Option<HeldItem> {
    let old = job.before.as_ref().map_or(&[][..], |b| &b.uuids);
    copies(&job.recipe.name, f.inventory.as_deref()?)
        .into_iter()
        .find(|i| i.count == 1 && i.uuid.as_ref().is_none_or(|uuid| !old.contains(uuid)))
}

/// Carry out a step on paper.
fn on_paper(paper: &mut Paper, step: Step, w: &World) {
    let now = w.now;
    match step {
        Step::Start(id) => {
            let mut passing = w.ranking.iter().filter(|l| l.ready());
            let Some(look) = w.ranking.iter().find(|l| l.recipe.id == id) else { return };
            let next = passing.find(|l| l.recipe.id != id);
            info!(
                "[Craft] WOULD START {}; next {}",
                look,
                next.map_or("none".to_string(), |l| l.recipe.id.clone())
            );
            paper.mem.job = Some(Job::start(look, paper.mem.online, now));
        }
        Step::Order(ref buy) | Step::Stock(ref buy) => {
            if matches!(step, Step::Stock(_)) {
                info!("[Craft] WOULD STOCK {}x {} at {:.1}", buy.units, buy.tag, buy.price);
                paper.mem.stock_up(&buy.tag, w);
            }
            let goods = paper.goods.entry(buy.tag.clone()).or_default();
            goods.order = Some(PaperOrder { price: buy.price, units: buy.units, filled: goods.begun, placed: now });
        }
        Step::Visit => {
            let Some(look) = &w.job else { return };
            let v = &look.verdict;
            let why = v.may_click(w.free_auctions);
            let answer = match &why {
                Ok(()) => format!("ok, cost {} gain {}, over resale {}", m(v.c), m(v.gain()), m(v.extra())),
                Err(why) => why.clone(),
            };
            info!("[Craft] WOULD CLICK {}: {}", look.recipe.id, answer);
            // As after a real release.
            if v.may_go_on().is_err() {
                paper.mem.rest(&look.recipe.id, HOUR, now);
            }
            paper.end_job(why.is_ok(), now);
            let pause = crate::stealth::lognormal_clamped(12.0, 0.5, 5.0, 40.0) * 60.0;
            paper.mem.next_visit = now + pause as u64;
        }
        Step::Release { why, rest } => {
            let Some(job) = &paper.mem.job else { return };
            let part = |(tag, need): (&String, &u64)| {
                format!("{}/{need} {tag}", w.held.get(tag).map_or(0, |held| held.units))
            };
            let parts: Vec<String> = job.recipe.parts.iter().map(part).collect();
            info!("[Craft] WOULD RELEASE {}: {why}; {} here", job.recipe.id, parts.join(", "));
            if let Some((who, secs)) = rest {
                paper.mem.rest(&who, secs, now);
            }
            paper.end_job(false, now);
        }
        _ => {}
    }
}

// ── Shared with the rest of the bot ─────────────────────────────────────────

/// What the selling and buying code asks for. A copy with a lock of its own:
/// nobody waits for the engine, and a dead one frees everything by itself.
#[derive(Clone, Default)]
struct Shared {
    until: Option<Instant>,
    /// Product ids and item keys that must not be sold.
    goods: HashSet<String>,
    /// Item key of the auction item the engine lists itself.
    product: Option<String>,
    /// Item keys of stock orders that stay open.
    standing: HashSet<String>,
    kept: bool,
}

impl Shared {
    fn live(&self) -> bool {
        self.until.is_some_and(|until| Instant::now() < until)
    }

    fn reserves_anything(&self) -> bool {
        self.live() && !self.goods.is_empty()
    }

    fn reserved(&self, name: &str, tag: Option<&str>) -> bool {
        self.reserves_anything()
            && (tag.is_some_and(|t| self.goods.contains(t))
                || self.goods.contains(&bazaar_ledger::item_key(name)))
    }

    fn lists_itself(&self, name: &str) -> bool {
        self.live() && self.product.as_ref().is_some_and(|p| *p == ah_ledger::item_key(name))
    }

    fn keeps_order(&self, name: &str) -> bool {
        self.live() && self.standing.contains(&bazaar_ledger::item_key(name))
    }

    fn slots_kept(&self) -> usize {
        usize::from(self.live() && self.kept)
    }
}

#[derive(Default)]
struct Globals {
    engine: Mutex<Engine>,
    settings: RwLock<Settings>,
    shared: RwLock<Shared>,
    /// When chat last said that a recipe isn't unlocked.
    locked_at: Mutex<Option<Instant>>,
}

impl Globals {
    fn load() -> Self {
        Self { engine: Mutex::new(load()), ..Self::default() }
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

/// Number of the newest state on the disk. Locked while writing, so that the
/// writes land in order.
static WRITTEN: Mutex<u64> = Mutex::new(0);
static IGN: OnceCell<String> = OnceCell::new();

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Next to the program; None in tests, which touch no files.
fn file(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(name))
}

fn load() -> Engine {
    let mut engine = Engine::default();
    let Some(path) = file(STATE_FILE) else { return engine };
    let read = match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return engine,
        Err(e) => Err(e.to_string()),
        Ok(json) => serde_json::from_slice(&json).map_err(|e| e.to_string()),
    };
    match read {
        Ok(mem) => engine.mem = mem,
        Err(e) => {
            warn!("[Craft] {} is unreadable ({e}), set aside", path.display());
            let _ = std::fs::rename(&path, path.with_extension("json.bad"));
            engine.surprise("craft_state.json was unreadable", unix_now());
        }
    }
    engine
}

/// Write the memory down. False when that failed.
fn save(mem: &Memory, seq: u64) -> bool {
    let Some(path) = file(STATE_FILE) else { return true };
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
        Err(e) => warn!("[Craft] Could not save {}: {e}", path.display()),
    }
    *written == seq
}

/// Keep a page for the owner to read, the last 20.
fn keep_page(recipe: &str, json: &str) {
    let Some(dir) = file(PAGES_DIR) else { return };
    let time_of = |p: &PathBuf| -> Option<u64> { p.file_stem()?.to_str()?.rsplit_once('-')?.1.parse().ok() };
    let keep = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let page = dir.join(format!("{recipe}-{}.json", unix_now()));
        crate::utils::write_atomic(&page, json.as_bytes(), false)?;
        let mut pages: Vec<PathBuf> = std::fs::read_dir(&dir)?.flatten().map(|e| e.path()).collect();
        pages.sort_by_key(|p| std::cmp::Reverse(time_of(p)));
        pages.iter().skip(MAX_PAGES).try_for_each(std::fs::remove_file)
    };
    if let Err(e) = keep() {
        warn!("[Craft] Could not save the page of {recipe}: {e}");
    }
}

fn send_alarm(reason: String) {
    let webhook = globals().settings.read().webhook.clone();
    if let (Some(url), Ok(runtime)) = (webhook, tokio::runtime::Handle::try_current()) {
        let ign = IGN.get().cloned().unwrap_or_default();
        runtime.spawn(async move { crate::webhook::send_webhook_craft_alarm(&ign, &reason, &url).await });
    }
}

/// Run `f` on the engine, then publish and save what it changed. Files are
/// written on a thread that may block: the bot's tasks don't wait for the disk
/// (and `block_in_place` panics in the client's own tasks).
fn with_engine<T>(f: impl FnOnce(&mut Engine) -> T) -> T {
    let mut engine = globals().engine.lock();
    let before = engine.mem.clone();
    let result = f(&mut engine);
    *globals().shared.write() = engine.shared();
    let state = engine.changed(before).then(|| {
        engine.seq += 1;
        engine.saved_online = engine.mem.online;
        (engine.mem.clone(), engine.seq)
    });
    let alarms = std::mem::take(&mut engine.alarms);
    let pages = std::mem::take(&mut engine.odd_pages);
    drop(engine);
    if state.is_some() || !pages.is_empty() {
        let write = move || {
            if let Some((mem, seq)) = state {
                save(&mem, seq);
            }
            pages.iter().for_each(|(recipe, json)| keep_page(recipe, json));
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(write)),
            Err(_) => write(),
        }
    }
    alarms.into_iter().for_each(send_alarm);
    result
}

/// Take over the config, also when the panel saves it.
pub fn configure(config: &crate::config::Config) {
    let mode = parse_mode(&config.craft_mode);
    if mode == Mode::Off && !["", "off"].contains(&config.craft_mode.trim().to_lowercase().as_str()) {
        warn!("[Craft] Unknown craft_mode {:?}: off", config.craft_mode);
    }
    *globals().settings.write() = Settings {
        mode,
        max_coins: config.craft_max_job_coins as f64,
        max_per_day: config.craft_max_per_day,
        max_clicks: config.bazaar_max_clicks_per_hour,
        only: config.craft_only.iter().map(|id| id.trim().to_uppercase()).collect(),
        webhook: config.active_webhook_url().map(str::to_string),
        list_hours: config.auction_duration_hours,
    };
}

/// Whether a good is kept for a craft and must not be sold.
pub fn reserved(name: &str, tag: Option<&str>) -> bool {
    globals().shared.read().reserved(name, tag)
}

/// Whether any good is: "Sell Inventory Now" knows no lists.
pub fn reserves_anything() -> bool {
    globals().shared.read().reserves_anything()
}

/// Whether the engine lists this auction item itself, so nobody else may.
pub fn lists_itself(name: &str) -> bool {
    globals().shared.read().lists_itself(name)
}

/// Order slots others have to leave free.
pub fn slots_kept() -> usize {
    globals().shared.read().slots_kept()
}

/// Whether the buy order for this good stays open past its usual time.
pub fn keeps_order(name: &str) -> bool {
    globals().shared.read().keeps_order(name)
}

/// Right after a login, before anything is sold: the reservations hold again,
/// and a click of the last session is settled.
pub fn at_login(inventory_json: Option<&str>) {
    let units = inventory_json.and_then(craft_page::loaded_units);
    let booking = with_engine(|e| {
        e.lease = Some(Instant::now() + LEASE);
        e.settle_now(&units?, true, unix_now())
    });
    if let Some(booking) = booking {
        book_craft(booking);
    }
}

/// Every chat line, without colour codes.
pub fn observe_chat_line(line: &str) {
    if line.trim() == LOCKED_LINE {
        *globals().locked_at.lock() = Some(Instant::now());
    }
    // How the game words a finished or refused craft isn't known. Counts decide.
    if line.contains("Supercraft") && globals().settings.read().mode != Mode::Off {
        info!("[Craft] Chat: {line}");
    }
}

/// What the bazaar ledger read from a chat line.
pub fn note_ledger_event(event: &LedgerChatEvent) {
    with_engine(|e| e.note_ledger_event(event, unix_now()));
}

/// Money for a sold auction was collected.
pub fn note_auction_sale(sale: &CollectReport) {
    with_engine(|e| e.note_auction_sale(sale, unix_now()));
}

/// An auction went up.
pub fn note_listed(name: &str, price: u64) {
    with_engine(|e| e.note_listed(name, price));
}

// For the page visit in src/bot/client.rs, in this order.

/// Whether the queued visit may still run. A yes is good for 60 s.
pub fn permit(recipe: &str) -> bool {
    with_engine(|e| e.permit(recipe, unix_now()))
}

/// Whether a window with this title is the page of the recipe: named like it in
/// the recipe file, or like the page was the last time.
pub fn is_page(recipe: &str, title: &str) -> bool {
    let engine = globals().engine.lock();
    let shown = engine.mem.answers.get(recipe).and_then(|a| a.page.as_ref()).map(|p| &p.name);
    let listed = engine.recipes.iter().find(|r| r.id == recipe).map(|r| &r.name);
    let title = norm(title);
    !title.is_empty() && shown.into_iter().chain(listed).any(|name| norm(name) == title)
}

/// Whether chat said since `at` that the recipe isn't unlocked.
pub fn locked_since(at: Instant) -> bool {
    globals().locked_at.lock().is_some_and(|t| t >= at)
}

/// Read the recipe page and note what it says. Call it with every new state of
/// the page; only this or [`about_to_click`] may be the last word on it.
pub fn page_read(recipe: &str, window_json: &str) -> Result<Page, String> {
    let page = craft_page::read(window_json);
    let loaded = market::age().is_some();
    with_engine(|e| {
        e.page = window_json.to_string();
        if let Ok(page) = &page {
            let on_bazaar = |tag: &str| !loaded || market::quote_by_tag(tag).is_some();
            e.page_read(recipe, page, on_bazaar, unix_now());
        }
    });
    page
}

/// Prove the page and note the click, on the disk too. Only after `Ok` the one
/// click may be sent. `inventory_json` = the inventory right now.
pub async fn about_to_click(recipe: &str, page: &Page, inventory_json: &str) -> Result<(), String> {
    let mode = globals().settings.read().mode;
    with_engine(|e| e.about_to_click(mode, recipe, page, inventory_json, unix_now()))?;
    // After a crash the counts then tell what the click did.
    let (mem, seq) = {
        let engine = globals().engine.lock();
        (engine.mem.clone(), engine.seq)
    };
    if tokio::task::spawn_blocking(move || save(&mem, seq)).await.unwrap_or(false) {
        return Ok(());
    }
    with_engine(Engine::undo_click);
    Err("the state could not be saved".to_string())
}

/// Compare the inventory after the click, as often as it changes. `Done` once
/// the craft is booked; `Unclear` = look again, or leave it to the next tick.
pub fn after_click(recipe: &str, units: &Counts) -> Settled {
    let booking = with_engine(|e| {
        let clicked = |j: &Job| j.recipe.id == recipe && j.phase == Phase::Clicked;
        e.mem.job.as_ref().is_some_and(clicked).then(|| e.crafted(units, false)).flatten()
    });
    let Some(booking) = booking else { return Settled::Unclear };
    let sets = booking.sets;
    book_craft(booking);
    Settled::Done { sets }
}

/// Another window opened after the click.
pub fn other_window(recipe: &str, title: &str) {
    with_engine(|e| {
        if let Some(visit) = e.visit.as_mut().filter(|v| v.recipe == recipe && v.clicked) {
            visit.other = Some(title.to_string());
        }
    });
}

/// Every visit has to end with this, whatever happened.
pub fn visit_over(recipe: &str, end: VisitEnd) {
    with_engine(|e| e.visit_over(recipe, end, unix_now()));
}

/// Book a craft in the ledgers, then in the memory. After a crash each step can
/// be repeated: the job's id is its key.
fn book_craft(b: Booking) {
    if b.recipe.sold_on == SoldOn::Auction {
        let cost = bazaar_ledger::record_craft(b.job, &b.parts, None);
        for i in 0..b.sets {
            ah_ledger::record_craft(&b.name, (cost / b.sets as f64) as u64, b.target, b.job + i);
        }
        ah_ledger::flush();
        with_engine(|e| e.booked(&b, cost, unix_now()));
    } else {
        let cost = bazaar_ledger::record_craft(b.job, &b.parts, Some((&b.name, b.recipe.out * b.sets)));
        // Or its sell offer would be taken for a repeated one.
        crate::bot::forget_listed(&b.name);
        with_engine(|e| e.booked(&b, cost, unix_now()));
    }
}

/// Read `craft_recipes.json` when it has changed. Without one no job starts.
fn read_recipes() {
    let Some(path) = file(RECIPE_FILE) else { return };
    let changed = std::fs::metadata(&path).and_then(|m| m.modified());
    let stamp = changed.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let stamp = Some(stamp.map_or(0, |t| t.as_secs()));
    let known = globals().engine.lock().recipes_stamp;
    if stamp == known {
        return;
    }
    let read = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|json| parse_recipes(&json).map_err(|e| e.to_string()));
    let recipes = read.unwrap_or_else(|e| {
        warn!("[Craft] No new jobs, {} is unreadable: {e}", path.display());
        RecipeFile::default()
    });
    info!("[Craft] {} recipes", recipes.recipes.len());
    let mut engine = globals().engine.lock();
    engine.recipes_stamp = stamp;
    engine.recipes = recipes.recipes;
    engine.meta = recipes.meta;
}

/// The bot's parts the engine works with.
struct Bot {
    ign: String,
    /// Whether the bot logs off for the night.
    nights: bool,
    client: BotClient,
    queue: CommandQueue,
    tracker: Arc<BazaarOrderTracker>,
}

impl Bot {
    /// Whether an AH buy may come any moment.
    fn ah_window(&self) -> bool {
        self.client.bazaar_flips_paused.load(Ordering::Relaxed) || self.queue.critical_queued()
    }

    /// Whether the round is left out: counting takes some ms of a thread that an
    /// AH buy may need. Not for so long that the reservations end.
    fn rests(&self, lease: Option<Instant>) -> bool {
        self.ah_window() && lease.is_none_or(|end| end > Instant::now() + LEASE / 2)
    }

    fn facts(&self, settings: Settings, book: Arc<Book>, clicks: u64) -> Facts {
        use crate::bazaar_cleanup as cleanup;
        use crate::stealth;
        let bot = &self.client;
        let now = unix_now();
        let inventory = bot.get_cached_inventory_json();
        let free_slots = bot.empty_slot_count();
        let in_game = cleanup::IN_GAME.load(Ordering::Relaxed) && !bot.in_limbo();
        let trading = cleanup::BAZAAR_FLIPS_ON.load(Ordering::Relaxed) && !bot.is_bazaar_daily_limit();
        let limit = bazaar_tracker::BAZAAR_ORDER_LIMIT.load(Ordering::Relaxed);
        let slots_full = self.tracker.order_count() + self.tracker.slots_for_sells() >= limit
            || bot.is_bazaar_at_limit();
        // The slot kept for us is free: ours is the next order.
        if !slots_full {
            globals().shared.write().kept = false;
        }
        let blocked = !slots_full && self.tracker.buy_block_reason(free_slots).is_some();
        let night = self.nights.then(|| stealth::current_or_next_night(&self.ign, now).start_unix);
        let session_end = Some(stealth::session_end_unix()).filter(|end| *end > 0);
        let max_clicks = settings.max_clicks;
        Facts {
            now,
            settings,
            in_game,
            busy: !in_game
                || bot.is_startup_in_progress()
                || cleanup::is_active()
                || cleanup::PRE_BREAK.load(Ordering::Relaxed)
                || stealth::micro_pause_active()
                || self.ah_window(),
            units: inventory.as_deref().and_then(craft_page::loaded_units),
            free_slots,
            free_auctions: free_auction_slots(bot.get_cached_my_auctions_json().as_deref()),
            purse: bot.get_purse().unwrap_or(0) as f64,
            orders: self.tracker.get_orders(),
            queue: self.queue.clone(),
            slots_full,
            no_buys: !trading || blocked || cleanup::at_stack_cap(inventory.as_deref()).is_some(),
            buying_stopped: !trading
                || crate::bazaar_limit::stops_buying()
                || clicks > max_clicks,
            mins_to_night: night.map_or(u64::MAX, |start| start.saturating_sub(now) / 60),
            session_left: session_end.map_or(u64::MAX, |end| end.saturating_sub(now)),
            ledger: bazaar_ledger::snapshot(),
            tax: crate::bazaar_pricing::tax_rate_percent(),
            book,
            inventory,
        }
    }
}

/// The background loop. Switched off and with nothing left to finish it only
/// waits.
async fn run(bot: Bot, buy: BuySender) {
    let mut pace = picker::ClickPace::new(Instant::now());
    let (mut clicks, mut counted) = (0, Instant::now());
    let mut fetched = None;
    let mut book = Arc::new(Book::default());
    let mut asking: Option<tokio::task::JoinHandle<()>> = None;
    loop {
        tokio::time::sleep(TICK).await;
        if counted.elapsed().as_secs() >= 60 {
            counted = Instant::now();
            clicks = pace.last_hour(counted, crate::bot::click_fingerprint().0);
        }
        let settings = globals().settings.read().clone();
        let (idle, lease) = {
            let engine = globals().engine.lock();
            (engine.mem.idle(), engine.lease)
        };
        if (settings.mode == Mode::Off && idle) || bot.rests(lease) {
            continue;
        }
        read_recipes();
        let last_fetch = market::fetched_at();
        if last_fetch != fetched {
            fetched = last_fetch;
            let goods = globals().engine.lock().goods();
            book = Book::read(&goods).map_or(book, Arc::new);
        }
        let facts = bot.facts(settings, book.clone(), clicks);
        let (acts, asks) = with_engine(|e| e.tick(&facts));
        for act in acts {
            match act {
                Act::Send(command) => {
                    bot.queue.enqueue(command, CommandPriority::High, false);
                }
                Act::Buy(rec) => {
                    if buy.send((Instant::now(), rec)).is_err() {
                        return;
                    }
                }
                Act::Book(booking) => book_craft(booking),
            }
        }
        if !asks.is_empty() && asking.as_ref().is_none_or(|task| task.is_finished()) {
            asking = Some(tokio::spawn(read_prices(asks, bot.ign.clone())));
        }
    }
}

/// Start the loop, once per process. `nights` = the bot logs off at night;
/// `buy` = the channel of the own picks, whose orders pass every rule for buys.
pub fn start(
    ign: String,
    nights: bool,
    client: BotClient,
    queue: CommandQueue,
    tracker: Arc<BazaarOrderTracker>,
    buy: BuySender,
) {
    let _ = IGN.set(ign.clone());
    tokio::spawn(run(Bot { ign, nights, client, queue, tracker }, buy));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::craft_page::tests as pages;
    use serde_json::{json, Value};

    const NOW: u64 = 1_798_250_000;
    const GOBBLER: &str = "CATACOMBS_GOBBLER";
    const CATALYST: &str = "WITHER_CATALYST";
    const DEVOURER: &str = "DEVOURER";

    // ── Formulas ──

    /// A recipe at the prices of 2026-12-26 01:51 UTC.
    fn worked(id: &str) -> (Recipe, Prices) {
        let all: Value = serde_json::from_str(include_str!("../tests/data/craft_prices.json")).unwrap();
        let number = |v: &Value| v.as_f64().unwrap();
        let part = |p: &Value| PartPrice {
            bid: number(&p["bid"]),
            ask: number(&p["ask"]),
            sells_h: number(&p["sells_h"]),
            known: true,
            single: false,
        };
        let parts = all[id]["parts"].as_object().unwrap();
        let s = number(&all[id]["s"]);
        let result = ResultPrice {
            s,
            s_low: number(&all[id]["s_low"]),
            list: s,
            per_hour: number(&all[id]["per_hour"]),
            last_24h: 200,
        };
        let parts = parts.iter().map(|(tag, p)| (tag.clone(), part(p))).collect();
        (pages::saved_page(id).0, Prices { parts, result })
    }

    fn fine() -> Limits {
        Limits {
            max_coins: 45e6,
            max_per_day: 8,
            purse: 1e9,
            free_auctions: 10,
            free_slots: 20,
            mins_to_night: 600,
            ..Limits::default()
        }
    }

    fn rules(v: &Verdict, only: bool, l: &Limits) -> Vec<u8> {
        v.failing(1.0, only, l).into_iter().map(|(rule, _)| rule).collect()
    }

    /// `units` of each part bought at the top bid.
    fn bought(recipe: &Recipe, prices: &Prices, units: &[(&str, u64)]) -> BTreeMap<String, Held> {
        let held = |(tag, units): &(&str, u64)| {
            let used = *units.min(&recipe.parts[*tag]) as f64;
            (tag.to_string(), Held { units: *units, cost: used * (prices.parts[*tag].bid + 0.1) })
        };
        units.iter().map(held).collect()
    }

    #[test]
    fn the_five_worked_recipes() {
        // id, [R, R', C, P, hours to buy, hours to sell, gain per hour], rules.
        // The cheap part of the first and the last isn't in stock yet.
        let table: [(&str, [f64; 7], &[u8]); 5] = [
            (GOBBLER, [30_584_100.0, 29_662_600.0, 25_767_453.8, 26_944_983.1, 1.0583, 1.0, 2_340_133.0], &[12]),
            ("ENCHANTED_COOKED_TROPICAL_FISH", [3_533_792.5, 3_356_806.3, 2_822_896.0, 3_005_594.3, 0.6063, 0.6197, 579_852.0], &[]),
            ("PULSE_RING", [1_754_200.0, 1_705_200.0, 794_009.6, 1_072_469.4, 0.712, 1.25, 489_386.0], &[4]),
            ("NULL_BLADE", [20_912_062.5, 19_865_965.0, 24_007_132.8, 26_487_092.8, 180.4411, 0.6962, -17_087.0], &[1, 2, 3, 4]),
            ("FUEL_GABAGOOL", [29_656.7, 28_173.8, 18_386.4, 20_128.8, 1.2121, 0.009736, 9_224.0], &[3, 4]),
        ];
        for (id, numbers, failing) in table {
            let (recipe, prices) = worked(id);
            let v = verdict(&recipe, &prices, &BTreeMap::new(), 0, 1.125).unwrap();
            let got = [v.r, v.r_low, v.c, v.p, v.buy_h, v.sell_h, v.gain() / v.hours()];
            for (got, expected) in got.iter().zip(numbers) {
                assert!((got / expected - 1.0).abs() < 0.001, "{id}: {got} instead of {expected}");
            }
            assert_eq!(rules(&v, false, &fine()), failing, "{id}");
        }
        // The owner may name a recipe that isn't worth the time.
        let (recipe, prices) = worked("FUEL_GABAGOOL");
        let v = verdict(&recipe, &prices, &BTreeMap::new(), 0, 1.125).unwrap();
        assert_eq!(rules(&v, true, &fine()), Vec::<u8>::new());
    }

    #[test]
    fn a_dearer_catalyst_stops_the_gobbler() {
        let (recipe, mut prices) = worked(GOBBLER);
        let held = bought(&recipe, &prices, &[(DEVOURER, 10)]);
        let mut at = |bid: f64| {
            prices.parts.get_mut(CATALYST).unwrap().bid = bid;
            verdict(&recipe, &prices, &held, 0, 1.125).unwrap()
        };
        assert!(rules(&at(2_075_000.0), false, &fine()).is_empty());
        assert_eq!(rules(&at(2_077_000.0), false, &fine()), [1]);
        assert!(at(2_116_000.0).may_go_on().is_ok());
        assert!(at(2_118_000.0).may_go_on().is_err());
    }

    #[test]
    fn each_start_rule_refuses_alone() {
        let (recipe, prices) = worked(GOBBLER);
        let held = bought(&recipe, &prices, &[(DEVOURER, 10)]);
        let good = verdict(&recipe, &prices, &held, 0, 1.125).unwrap();
        assert!(rules(&good, false, &fine()).is_empty());
        let small = Verdict { c: 2e6, r: 2.39e6, r_low: 2.2e6, p: 2.1e6, buy_h: 0.1, sell_h: 0.1, ..good.clone() };
        let result = |last_24h| ResultPrice { last_24h, ..good.result };
        let no_stock = verdict(&recipe, &prices, &BTreeMap::new(), 0, 1.125).unwrap();
        let cases = [
            (1, Verdict { r_low: 1.019 * good.c, ..good.clone() }, fine()),
            (2, Verdict { p: good.r / 1.019, ..good.clone() }, fine()),
            (3, small, fine()),
            (4, Verdict { sell_h: 9.0, ..good.clone() }, fine()),
            (5, good.clone(), Limits { max_coins: 25e6, ..fine() }),
            (6, Verdict { slots: 5, ..good.clone() }, fine()),
            (7, good.clone(), Limits { purse: 49.9e6 + good.c - good.here_cost, ..fine() }),
            (8, Verdict { unpriced: Some(CATALYST.into()), ..good.clone() }, fine()),
            (9, Verdict { out: 2, ..good.clone() }, fine()),
            (9, Verdict { result: result(11), ..good.clone() }, fine()),
            (9, good.clone(), Limits { free_auctions: 2, ..fine() }),
            (9, good.clone(), Limits { unsold: 1, free_auctions: 5, ..fine() }),
            (9, good.clone(), Limits { unsold: 2, ..fine() }),
            (9, Verdict { auction: false, ..good.clone() }, Limits { unsold: 2, ..fine() }),
            (10, good.clone(), Limits { crafts_today: 8, ..fine() }),
            (11, good.clone(), Limits { mins_to_night: 59, ..fine() }),
            (11, good.clone(), Limits { free_slots: 9, ..fine() }),
            (11, good.clone(), Limits { buying_stopped: true, ..fine() }),
            (12, no_stock, fine()),
        ];
        for (i, (rule, v, limits)) in cases.iter().enumerate() {
            assert_eq!(rules(v, false, limits), [*rule], "case {i}");
            let skipped = [3, 4].contains(rule);
            assert_eq!(rules(v, true, limits).is_empty(), skipped, "craft_only, case {i}");
        }
        // One unsold result needs six free slots, a bazaar result none.
        assert!(rules(&good, false, &Limits { unsold: 1, free_auctions: 6, ..fine() }).is_empty());
        let bazaar = Verdict { auction: false, out: 160, ..good };
        assert!(rules(&bazaar, false, &Limits { unsold: 1, free_auctions: 0, ..fine() }).is_empty());
    }

    #[test]
    fn a_missing_price_is_no_job() {
        let (recipe, prices) = worked(GOBBLER);
        let none = |change: &dyn Fn(&mut Prices)| {
            let mut prices = prices.clone();
            change(&mut prices);
            verdict(&recipe, &prices, &BTreeMap::new(), 0, 1.125).is_none()
        };
        assert!(!none(&|_| {}));
        assert!(none(&|p| p.parts.retain(|tag, _| tag != DEVOURER)));
        assert!(none(&|p| p.parts.get_mut(CATALYST).unwrap().bid = 0.0));
        assert!(none(&|p| p.parts.get_mut(CATALYST).unwrap().ask = 0.0));
        assert!(none(&|p| p.result.s = 0.0));
        // Nor is a part without a 24 h price, unless it costs next to nothing.
        let unpriced = |tag: &str| {
            let mut prices = prices.clone();
            prices.parts.get_mut(tag).unwrap().known = false;
            verdict(&recipe, &prices, &BTreeMap::new(), 0, 1.125).unwrap().unpriced
        };
        assert_eq!(unpriced(CATALYST).as_deref(), Some(CATALYST));
        assert_eq!(unpriced(DEVOURER), None);
    }

    fn finished(recipe: &str, gain: f64, done: u64) -> CraftResult {
        CraftResult {
            id: done,
            recipe: recipe.into(),
            at: done,
            units: 1,
            sold: 1,
            cost: 10e6,
            planned: 2e6,
            got: 10e6 + gain,
            done,
            ..CraftResult::default()
        }
    }

    #[test]
    fn old_results_do_not_count() {
        let k = |results: &[CraftResult]| learned(results, "A", NOW);
        assert_eq!(k(&[]), 1.0);
        assert_eq!(k(&[finished("A", 1e6, NOW)]), 0.75);
        assert_eq!(k(&[finished("A", 1e6, NOW - WEEK - 1)]), 1.0);
        assert_eq!(k(&[finished("B", -5e6, NOW)]), 1.0);
        assert_eq!(k(&[CraftResult { release: true, ..finished("A", -5e6, NOW) }]), 1.0);
        assert_eq!(k(&[CraftResult { done: 0, ..finished("A", -5e6, NOW) }]), 1.0);
        // One result can't say more than -1 or 1.5, and only the newest ten count.
        assert_eq!(k(&[finished("A", -50e6, NOW)]), 0.0);
        assert_eq!(k(&[finished("A", 50e6, NOW)]), 1.25);
        let mut many: Vec<CraftResult> = (0..10).map(|i| finished("A", 2e6, NOW - i)).collect();
        many.insert(0, finished("A", -50e6, NOW - 100));
        assert_eq!(k(&many), 1.0);
    }

    #[test]
    fn max_price_never_breaks_the_budget() {
        let (recipe, prices) = worked(GOBBLER);
        for here in [0, 5, 13] {
            for s_low in [26.8e6, 27.5e6, 30.58e6] {
                let mut prices = prices.clone();
                prices.result.s_low = s_low;
                let held = bought(&recipe, &prices, &[(CATALYST, here), (DEVOURER, 1)]);
                let v = verdict(&recipe, &prices, &held, 0, 1.125).unwrap();
                let bid = prices.parts[CATALYST].bid;
                let max = max_price(bid, &v);
                assert!(max <= 1.03 * (bid + 0.1) + 1e-6);
                let cost = v.here_cost + (14 - here) as f64 * max;
                assert!(cost <= v.r_low + 1.0, "{here} here, {s_low}: {cost} for {}", v.r_low);
                assert_eq!(max >= bid + 0.1, v.may_go_on().is_ok());
            }
        }
    }

    #[test]
    fn fees_and_claim_tax() {
        let coins = |price: f64, tax: f64| auction_money(price, tax).round();
        assert_eq!(coins(1_000_000.0, 1.125), 990_000.0);
        assert_eq!(coins(9_990_000.0, 1.125), 9_790_200.0);
        assert_eq!(coins(10_000_000.0, 1.125), 9_700_000.0);
        assert_eq!(coins(100_000_000.0, 1.125), 96_500_000.0);
        // Mayor Derpy: both taxes times four. A tax perk lowers only one.
        assert_eq!(coins(10_000_000.0, 4.5), 9_400_000.0);
        assert_eq!(coins(10_000_000.0, 1.0), 9_700_000.0);
    }

    #[test]
    fn a_spike_is_capped_by_the_day() {
        let sales = PlainSales {
            median: 40_000_000,
            p10: 30_000_000,
            lowest_bin: Some(41_000_000),
            per_hour: 5.0,
            last_24h: 100,
        };
        let r = auction_result(&sales, 31_000_000);
        assert_eq!((r.s, r.s_low, r.list), (31e6, 30e6, 40e6));
        let r = auction_result(&sales, 50_000_000);
        assert_eq!((r.s, r.s_low), (40e6, 30e6));
        let alone = PlainSales { lowest_bin: None, p10: 39_900_000, ..sales };
        let r = auction_result(&alone, 50_000_000);
        assert_eq!((r.s, r.s_low.round()), (39_990_000.0, 38_790_300.0));
        // The offer of now, unless yesterday or last week was cheaper.
        let q = MarketQuote { best_bid: 24e6, best_ask: 28.9e6, sell_moving_week: 0.0, buy_moving_week: 1680.0 };
        let r = bazaar_result(q, Some((28e6, 21.15e6))).unwrap();
        assert_eq!((r.s, r.s_low.round(), r.per_hour), (21.15e6, 20_092_500.0, 10.0));
        assert_eq!(bazaar_result(q, None).unwrap().s, 28.9e6 - 0.1);
        assert_eq!(bazaar_result(MarketQuote { best_ask: 0.0, ..q }, None), None);
    }

    #[test]
    fn units_on_offer_are_not_here() {
        assert_eq!(ours(5, 20, 20, 0), 0);
        assert_eq!(ours(5, 20, 18, 0), 2);
        assert_eq!(ours(5, 20, 0, 0), 5);
        assert_eq!(ours(5, 3, 0, 0), 3, "the owner's own units");
        assert_eq!(ours(5, 0, 4, 0), 0);
        // 10 of the 19 on offer are sold, 14 came in for the job.
        assert_eq!(ours(14, 9 + 14, 19, 14), 14);
    }

    #[test]
    fn sold_auctions_hold_their_slot() {
        let auctions = |active: usize, sold: usize| {
            let row = |status: &str| json!({"item_name": "X", "status": status});
            let all: Vec<Value> =
                (0..active).map(|_| row("active")).chain((0..sold).map(|_| row("sold"))).collect();
            json!(all).to_string()
        };
        assert_eq!(free_auction_slots(Some(&auctions(16, 4))), 0);
        assert_eq!(free_auction_slots(Some(&auctions(3, 2))), 15);
        assert_eq!(free_auction_slots(Some(&auctions(20, 3))), 0);
        assert_eq!(free_auction_slots(Some("[]")), 20);
        assert_eq!(free_auction_slots(Some("no list")), 0);
        assert_eq!(free_auction_slots(None), 0);
    }

    #[test]
    fn unknown_words_switch_off_and_bad_recipes_are_left_out() {
        for (word, mode) in [("on", Mode::On), (" One ", Mode::One), ("READ", Mode::Read), ("log", Mode::Log)] {
            assert_eq!(parse_mode(word), mode);
            assert_eq!(parse_mode(mode_word(mode)), mode);
        }
        assert_eq!([parse_mode("yes"), parse_mode(""), parse_mode("off")], [Mode::Off; 3]);
        let recipe = |id: &str, out: u64, need: u64| {
            json!({"id": id, "name": "A", "out": out, "parts": {"B": need}, "sold_on": "bazaar", "needs": ""})
        };
        let file = json!({
            "meta": {"made_utc": "2026-12-26T02:48Z", "button_ok": ["Click to craft!"], "stacks": ["B"]},
            "recipes": [recipe("A_1", 160, 2), recipe("A B", 1, 1), recipe("/A", 1, 1), recipe("A", 0, 1), recipe("A", 1, 0)]
        });
        let file = parse_recipes(&file.to_string()).unwrap();
        assert_eq!(file.recipes.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["A_1"]);
        assert_eq!(file.recipes[0].sold_on, SoldOn::Bazaar);
        assert_eq!((file.meta.button_ok.len(), file.meta.stacks.len()), (1, 1));
        assert!(parse_recipes("{}").is_err());
    }

    // ── What a click did ──

    fn counts(units: &[(&str, u64)]) -> Counts {
        units.iter().map(|(tag, n)| (tag.to_string(), *n)).collect()
    }

    #[test]
    fn settling() {
        let recipe = worked(GOBBLER).0;
        let before = Before { units: counts(&[(CATALYST, 20), (DEVOURER, 10), (GOBBLER, 1)]), uuids: vec![] };
        let after = |catalysts, devourers, gobblers| {
            let now = counts(&[(CATALYST, catalysts), (DEVOURER, devourers), (GOBBLER, gobblers)]);
            settle(&before, &now, &recipe)
        };
        assert_eq!(after(6, 9, 2), Settled::Done { sets: 1 });
        // Bought parts arrived as well, or the button made two.
        let two = Before { units: counts(&[(CATALYST, 28), (DEVOURER, 10), (GOBBLER, 0)]), uuids: vec![] };
        let now = counts(&[(DEVOURER, 8), (GOBBLER, 2)]);
        assert_eq!(settle(&two, &now, &recipe), Settled::Done { sets: 2 });
        assert_eq!(after(20, 10, 1), Settled::NotDone);
        assert_eq!(after(25, 12, 1), Settled::NotDone);
        assert_eq!(after(20, 10, 2), Settled::NotDone, "one came back from the auction house");
        assert_eq!(after(6, 9, 1), Settled::Unclear, "the product lies in the stash");
        assert_eq!(after(6, 10, 1), Settled::Unclear);
        assert_eq!(after(13, 9, 2), Settled::Unclear);
        assert_eq!(after(6, 9, 0), Settled::Unclear);
    }

    // ── The one thing to do ──

    fn gobbler(held: &[(&str, u64)]) -> Look {
        let (recipe, prices) = worked(GOBBLER);
        let verdict = verdict(&recipe, &prices, &bought(&recipe, &prices, held), 0, 1.125).unwrap();
        let fails = verdict.failing(1.0, false, &fine());
        Look { recipe, verdict, k: 1.0, fails, at: NOW }
    }

    fn clean_answer(recipe: &Recipe, at: u64) -> Answer {
        Answer {
            open: true,
            at,
            clean: recipe.parts.keys().cloned().collect(),
            page: Some(Shown {
                name: recipe.name.clone(),
                rarity: Some("EPIC".into()),
                out: recipe.out,
                parts: recipe.parts.clone(),
            }),
            ..Answer::default()
        }
    }

    fn memory(job: Option<Job>) -> Memory {
        let recipe = worked(GOBBLER).0;
        let answers = [(GOBBLER.to_string(), clean_answer(&recipe, NOW - HOUR))].into();
        Memory { job, answers, online: 50_000, ..Memory::default() }
    }

    fn world() -> World {
        World {
            now: NOW,
            mode: Mode::On,
            units: Some(Counts::new()),
            free_slots: 20,
            mins_to_night: 600,
            time_for_visit: true,
            free_auctions: 10,
            stacks: [CATALYST.to_string(), DEVOURER.to_string()].into(),
            first_for: 3,
            ..World::default()
        }
    }

    fn kind(step: &Step) -> &'static str {
        match step {
            Step::Wait => "wait",
            Step::Settle => "settle",
            Step::Release { .. } => "release",
            Step::List => "list",
            Step::Visit => "visit",
            Step::Order(_) => "order",
            Step::Stock(_) => "stock",
            Step::KeepSlot => "keep",
            Step::ReadPage(_) => "read",
            Step::Start(_) => "start",
        }
    }

    type Change<'a> = &'a dyn Fn(&mut Memory, &mut World);

    /// Each case changes one thing of a situation that leads to `usual`.
    fn check(usual: &str, mem: &Memory, w: &World, cases: &[(&str, Change)]) {
        assert_eq!(kind(&next_step(mem, w)), usual, "unchanged");
        for (i, (expected, change)) in cases.iter().enumerate() {
            let (mut mem, mut w) = (mem.clone(), w.clone());
            change(&mut mem, &mut w);
            assert_eq!(kind(&next_step(&mem, &w)), *expected, "{usual}, case {i}");
        }
    }

    #[test]
    fn the_tick_does_one_thing_in_order() {
        let job = Job { id: NOW - 600, recipe: worked(GOBBLER).0, online0: 49_400, ..Job::default() };
        fn of(mem: &mut Memory) -> &mut Job {
            mem.job.as_mut().unwrap()
        }
        /// GO ON fails, and prices read since then say the same.
        fn falls(mem: &mut Memory, w: &mut World) {
            w.job.as_mut().unwrap().verdict.r_low = 1e6;
            of(mem).missed_at = Some(NOW - 30);
        }

        // Catalysts are missing.
        let mem = memory(Some(job.clone()));
        let w = World { job: Some(gobbler(&[(DEVOURER, 10)])), ..world() };
        check("order", &mem, &w, &[
            ("wait", &|_, w| w.busy = true),
            ("wait", &|_, w| w.no_buys = true),
            ("wait", &|_, w| w.job = None),
            ("wait", &|_, w| w.ordered = [CATALYST.to_string()].into()),
            ("keep", &|_, w| w.slots_full = true),
            ("release", &|_, w| w.mode = Mode::Read),
            ("release", &|_, w| w.mode = Mode::Off),
            ("release", &|m, w| (of(m).over, w.busy) = (Some("why".into()), true)),
            ("release", &|m, _| of(m).online0 = 50_000 - 3 * HOUR),
            ("release", &|_, w| w.mins_to_night = 19),
            ("release", &|_, w| w.free_slots = 4),
            ("order", &|_, w| (w.free_slots, w.units) = (4, None)),
            // GO ON fails: only newly read prices confirm it.
            ("wait", &|_, w| w.job.as_mut().unwrap().verdict.r_low = 1e6),
            ("wait", &|m, w| {
                w.job.as_mut().unwrap().verdict.r_low = 1e6;
                of(m).missed_at = Some(NOW);
            }),
            ("release", &falls),
            ("release", &|m, w| (w.paper, _) = (true, falls(m, w))),
            // A click of long ago shows its effect.
            ("settle", &|m, w| {
                let units = counts(&[(CATALYST, 14), (DEVOURER, 1)]);
                of(m).before = Some(Before { units, uuids: vec![] });
                w.units = Some(counts(&[(GOBBLER, 1)]));
                w.mode = Mode::Off;
            }),
        ]);

        // All parts are here.
        let w = World { job: Some(gobbler(&[(CATALYST, 14), (DEVOURER, 10)])), ..world() };
        check("visit", &mem, &w, &[
            ("wait", &|_, w| w.busy = true),
            ("wait", &|m, _| m.next_visit = NOW + 1),
            ("wait", &|_, w| w.time_for_visit = false),
            ("wait", &|_, w| w.relisting = true),
            ("wait", &|_, w| w.free_auctions = 0),
            ("wait", &|_, w| w.job.as_mut().unwrap().at = NOW - 301),
            ("wait", &|_, w| w.job.as_mut().unwrap().verdict.unpriced = Some(CATALYST.into())),
            // The answer got too old meanwhile: the page is read again.
            ("read", &|m, _| m.answers.clear()),
            // On paper a no is an answer too.
            ("release", &falls),
            ("visit", &|m, w| (w.paper, _) = (true, falls(m, w))),
        ]);

        let clicked = Job { phase: Phase::Clicked, clicked_at: Some(NOW - 20), ..job.clone() };
        let mem = memory(Some(clicked));
        check("settle", &mem, &World { busy: true, mode: Mode::Off, ..world() }, &[
            ("wait", &|m, _| of(m).clicked_at = Some(NOW - 19)),
            ("wait", &|_, w| w.units = None),
        ]);

        let made = Job { phase: Phase::Made, made_online: 49_900, ..job };
        let mem = memory(Some(made));
        let item = HeldItem { slot: 9, name: Some("Catacombs Gobbler".into()), uuid: None, count: 1 };
        let w = World { job: Some(gobbler(&[])), product: Some(item), mode: Mode::Off, ..world() };
        check("list", &mem, &w, &[
            ("wait", &|_, w| w.busy = true),
            ("wait", &|_, w| w.listing = true),
            ("wait", &|_, w| w.product = None),
            ("wait", &|_, w| w.free_auctions = 0),
            ("wait", &|_, w| w.job = None),
            ("release", &|m, _| of(m).tries = 3),
            ("release", &|m, _| of(m).over = Some("why".into())),
            ("release", &|m, _| of(m).made_online = 50_000 - HOUR / 2),
        ]);

        // No job.
        let mem = memory(None);
        let w = World { ranking: vec![gobbler(&[(DEVOURER, 10)])], ..world() };
        check("start", &mem, &w, &[
            ("wait", &|_, w| w.busy = true),
            ("wait", &|_, w| w.mode = Mode::Log),
            ("wait", &|_, w| w.mode = Mode::Off),
            ("read", &|_, w| w.mode = Mode::Read),
            ("wait", &|m, _| m.rest(GOBBLER, 60, NOW)),
            ("wait", &|m, _| m.rest("*", 60, NOW)),
            ("wait", &|_, w| w.ranking[0].at = NOW - 301),
            ("wait", &|_, w| w.ranking[0].fails = vec![(5, "too dear".into())]),
            // Stock first.
            ("stock", &|_, w| w.ranking[0] = gobbler(&[])),
            ("start", &|_, w| w.ranking[0] = gobbler(&[(DEVOURER, 2)])),
            ("stock", &|_, w| w.ranking[0] = gobbler(&[(DEVOURER, 1)])),
            ("keep", &|_, w| (w.ranking[0], w.slots_full) = (gobbler(&[]), true)),
            ("wait", &|_, w| (w.ranking[0], w.no_buys) = (gobbler(&[]), true)),
            ("wait", &|_, w| (w.ranking[0], w.ordered) = (gobbler(&[]), [DEVOURER.to_string()].into())),
            // A page first.
            ("read", &|m, _| m.answers.clear()),
            ("wait", &|m, w| (m.answers, w.first_for) = (BTreeMap::new(), 2)),
            ("wait", &|m, _| (m.answers, m.reads) = (BTreeMap::new(), vec![49_000, 49_500])),
            ("wait", &|m, _| (m.answers, m.next_visit) = (BTreeMap::new(), NOW + 1)),
            ("wait", &|m, w| (m.answers, w.time_for_visit) = (BTreeMap::new(), false)),
        ]);
    }

    #[test]
    fn no_order_without_an_open_answer() {
        let job = Job { id: NOW, recipe: worked(GOBBLER).0, online0: 50_000, ..Job::default() };
        let missing = World { job: Some(gobbler(&[])), first_for: 1, ..world() };
        let idle = World { ranking: vec![gobbler(&[])], first_for: 1, ..world() };
        let refused: [&dyn Fn(&mut Answer); 7] = [
            &|a| a.open = false,
            &|a| a.at = NOW - WEEK - 1,
            &|a| a.page = None,
            &|a| a.clean.clear(),
            &|a| a.clean.retain(|tag| tag != DEVOURER),
            &|a| a.off = Some("foreign parts".into()),
            &|a| a.unknown_line = Some(0),
        ];
        for (i, change) in refused.iter().enumerate() {
            for (job, w) in [(Some(job.clone()), &missing), (None, &idle)] {
                let mut mem = memory(job);
                assert!(["order", "stock"].contains(&kind(&next_step(&mem, w))));
                change(mem.answers.get_mut(GOBBLER).unwrap());
                assert!(["read", "wait"].contains(&kind(&next_step(&mem, w))), "case {i}");
            }
        }
        // A line nobody has read: not even the page is opened again.
        let mut mem = memory(Some(job));
        mem.answers.get_mut(GOBBLER).unwrap().unknown_line = Some(0);
        assert_eq!(next_step(&mem, &missing), Step::Wait);
        assert!(!mem.barred(GOBBLER, NOW));
        mem.answers.get_mut(GOBBLER).unwrap().open = false;
        assert!(mem.barred(GOBBLER, NOW) && !mem.barred(GOBBLER, NOW + WEEK));
    }

    #[test]
    fn unknown_stack_size_orders_two() {
        let mem = memory(Some(Job { id: NOW, recipe: worked(GOBBLER).0, online0: 50_000, ..Job::default() }));
        let units = |here: &[(&str, u64)], stacks: &[&str]| {
            let stacks = stacks.iter().map(|s| s.to_string()).collect();
            match next_step(&mem, &World { job: Some(gobbler(here)), stacks, ..world() }) {
                Step::Order(b) | Step::Stock(b) => (b.tag, b.units),
                step => (kind(&step).to_string(), 0),
            }
        };
        assert_eq!(units(&[(DEVOURER, 10)], &[CATALYST]), (CATALYST.to_string(), 14));
        assert_eq!(units(&[(DEVOURER, 10), (CATALYST, 9)], &[CATALYST]), (CATALYST.to_string(), 5));
        assert_eq!(units(&[(DEVOURER, 10)], &[]), (CATALYST.to_string(), 2));
        assert_eq!(units(&[(DEVOURER, 10), (CATALYST, 13)], &[]), (CATALYST.to_string(), 1));
        // Ten crafts' worth of the cheap part, two pieces until it is known.
        let stock = |stacks: &[&str]| {
            let mem = memory(None);
            let stacks = stacks.iter().map(|s| s.to_string()).collect();
            match next_step(&mem, &World { ranking: vec![gobbler(&[])], stacks, ..world() }) {
                Step::Stock(b) => b,
                step => panic!("{step:?}"),
            }
        };
        assert_eq!((stock(&[DEVOURER]).units, stock(&[]).units), (10, 2));
        // At most 1% of the whole set for the units of one craft.
        assert!(stock(&[DEVOURER]).max <= 0.01 * gobbler(&[]).verdict.c);
    }

    // ── Whole jobs ──

    const NAMES: [(&str, &str); 3] =
        [(CATALYST, "Wither Catalyst"), (DEVOURER, "Devourer"), (GOBBLER, "Catacombs Gobbler")];

    fn name_of(tag: &str) -> &'static str {
        NAMES.iter().find(|(t, _)| *t == tag).unwrap().1
    }

    /// An engine in the middle of a session, at the prices of the worked
    /// example. The page of the Gobbler was read an hour ago.
    struct Play {
        e: Engine,
        f: Facts,
        /// Top bid for a catalyst.
        bid: f64,
        /// Median of the Gobblers sold.
        pays: u64,
        /// Units of each part that somebody sold instantly so far.
        sold: f64,
    }

    impl Play {
        fn new(mode: Mode) -> Self {
            let recipe = worked(GOBBLER).0;
            let mut e = Engine { recipes: vec![recipe.clone()], ..Engine::default() };
            (e.recipes_stamp, e.last_tick, e.since) = (Some(1), NOW, Some(NOW - HOUR));
            e.meta.stacks = [CATALYST.to_string(), DEVOURER.to_string()].into();
            e.mem.answers.insert(GOBBLER.to_string(), clean_answer(&recipe, NOW - HOUR));
            let settings = Settings { mode, max_coins: 45e6, max_per_day: 8, list_hours: 48, ..Settings::default() };
            let f = Facts {
                now: NOW,
                settings,
                in_game: true,
                free_slots: 20,
                free_auctions: 10,
                purse: 1e9,
                mins_to_night: 600,
                session_left: 7200,
                tax: 1.125,
                ..Facts::default()
            };
            let mut play = Self { e, f, bid: 1_839_004.1, pays: 31_530_000, sold: 0.0 };
            play.hold(&[]);
            play
        }

        /// What the inventory holds from now on, all of it bought by the bot.
        fn hold(&mut self, goods: &[(&str, u64)]) {
            let mut slots = vec![Value::Null; 46];
            slots[44] = json!({"displayName": "SkyBlock Menu", "tag": "SKYBLOCK_MENU", "count": 1});
            let mut free = 9..44;
            self.f.ledger = bazaar_ledger::Ledger::default();
            for (tag, units) in goods {
                let mut left = *units;
                while left > 0 {
                    let count = left.min(if *tag == GOBBLER { 1 } else { 64 });
                    let slot = free.next().unwrap();
                    let data = json!({"minecraft:custom_data": {"uuid": format!("copy {slot}")}});
                    slots[slot] = json!({"displayName": name_of(tag), "tag": tag, "count": count, "nbt": data});
                    left -= count;
                }
                self.f.ledger.buy(name_of(tag), *units, if *tag == CATALYST { 1_839_004.2 } else { 21_395.0 }, NOW);
            }
            let json = json!({ "slots": slots }).to_string();
            self.f.units = craft_page::loaded_units(&json);
            self.f.inventory = Some(json);
        }

        /// An open buy order, or none.
        fn order(&mut self, tag: Option<&str>) {
            let order = |tag: &str| TrackedBazaarOrder {
                item_name: name_of(tag).to_string(),
                amount: 14,
                price_per_unit: self.bid + 0.1,
                is_buy_order: true,
                status: "open".to_string(),
                placed_at: self.f.now,
            };
            self.f.orders = tag.map(order).into_iter().collect();
        }

        /// Prices read just now.
        fn read_prices(&mut self) {
            let now = self.f.now;
            let mut prices = worked(GOBBLER).1;
            prices.parts.get_mut(CATALYST).unwrap().bid = self.bid;
            let quote = |p: &PartPrice| MarketQuote {
                best_bid: p.bid,
                best_ask: p.ask,
                sell_moving_week: 168.0 * p.sells_h + self.sold,
                buy_moving_week: 0.0,
            };
            self.f.book = Arc::new(Book {
                at: now,
                quotes: prices.parts.iter().map(|(tag, p)| (tag.clone(), quote(p))).collect(),
                known: prices.parts.keys().cloned().collect(),
                names: NAMES.map(|(tag, name)| (tag.to_string(), name.to_string())).into(),
            });
            let sales = PlainSales {
                median: self.pays,
                p10: self.pays - 950_000,
                lowest_bin: Some(31_540_000),
                per_hour: 10.0,
                last_24h: 200,
            };
            let outside = &mut self.e.outside;
            outside.sales.entry(GOBBLER.to_string()).or_default().note(Some(sales), now);
            outside.days.entry(GOBBLER.to_string()).or_default().note(Some(31_530_000), now);
            outside.bulk.note(Some([(GOBBLER.to_string(), 30_000_000)].into()), now);
        }

        /// 15 s later.
        fn tick(&mut self) -> Vec<Act> {
            self.f.now += 15;
            self.read_prices();
            self.e.tick(&self.f).0
        }

        /// The next tick in a word.
        fn does(&mut self) -> String {
            let word = |act: Act| match act {
                Act::Buy(rec) => format!("buy {}x {}", rec.amount, rec.item_name),
                Act::Send(CommandType::Supercraft { click: true, .. }) => "craft".to_string(),
                Act::Send(CommandType::Supercraft { click: false, .. }) => "read".to_string(),
                Act::Send(CommandType::SellToAuction { starting_bid, .. }) => format!("list at {starting_bid}"),
                Act::Send(other) => format!("{other:?}"),
                Act::Book(b) => format!("book {}", b.sets),
            };
            self.tick().into_iter().map(word).collect()
        }

        /// What the next `ticks` do, without the empty ones.
        fn all(&mut self, ticks: usize) -> Vec<String> {
            (0..ticks).map(|_| self.does()).filter(|word| !word.is_empty()).collect()
        }

        fn job(&mut self) -> &mut Job {
            self.e.mem.job.as_mut().unwrap()
        }

        /// A job with its stock here and `catalysts` of 14.
        fn with_job(mode: Mode, catalysts: u64) -> Self {
            let mut play = Self::new(Mode::On);
            play.hold(&[(DEVOURER, 10)]);
            assert_eq!(play.does(), "");
            assert!(play.e.mem.job.is_some(), "START");
            play.hold(&[(CATALYST, catalysts), (DEVOURER, 10)]);
            play.e.mem.mode_seen = mode_word(mode).to_string();
            play.f.settings.mode = mode;
            play
        }

        /// The page as the game shows it with these parts in the inventory.
        fn page(&self, full: bool) -> Page {
            let page = pages::saved_page(GOBBLER).1;
            craft_page::read(&if full { pages::full(&page) } else { page }.to_string()).unwrap()
        }

        fn over(&mut self, end: VisitEnd) {
            self.e.visit_over(GOBBLER, end, self.f.now);
        }

        fn about_to_click(&mut self) -> Result<(), String> {
            let (page, inventory) = (self.page(true), self.f.inventory.clone().unwrap());
            self.e.about_to_click(self.f.settings.mode, GOBBLER, &page, &inventory, self.f.now)
        }

        /// A job right after its click.
        fn clicked(mode: Mode) -> Self {
            let mut play = Self::with_job(mode, 14);
            assert_eq!(play.does(), "craft");
            assert!(play.e.permit(GOBBLER, play.f.now));
            let page = play.page(true);
            play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
            play.about_to_click().unwrap();
            play.over(VisitEnd::Clicked);
            assert_eq!(play.job().phase, Phase::Clicked);
            play
        }

        /// Runs until a craft is to be booked, and books it.
        fn book(&mut self) -> u64 {
            for _ in 0..4 {
                for act in self.tick() {
                    if let Act::Book(b) = act {
                        self.e.booked(&b, 25_767_453.8, self.f.now);
                        return b.sets;
                    }
                }
            }
            0
        }

        /// A job whose Gobbler is booked.
        fn made(mode: Mode) -> Self {
            let mut play = Self::clicked(mode);
            play.hold(&[(GOBBLER, 1), (DEVOURER, 9)]);
            assert_eq!(play.book(), 1);
            assert_eq!(play.job().phase, Phase::Made);
            play
        }

        fn wait(&mut self, secs: u64) {
            self.f.now += secs;
        }

        /// Make this the engine that the rest of the bot asks in this test. A
        /// visit that is queued gets its permit now.
        fn publish(mut self) {
            if let Some(visit) = &mut self.e.visit {
                visit.since = unix_now();
            }
            *globals().settings.write() = self.f.settings;
            *globals().engine.lock() = self.e;
            with_engine(|_| ());
        }
    }

    /// Catalysts of a buy order.
    fn claim(count: u64) -> LedgerChatEvent {
        LedgerChatEvent::BuyClaim { item: "Wither Catalyst".to_string(), count, price_each: 1_839_004.2 }
    }

    fn sale(item: &str, count: u64, coins: f64) -> LedgerChatEvent {
        let item = item.to_string();
        LedgerChatEvent::SellClaim(bazaar_ledger::SaleReport { item, count, coins, cost: 0.0, profit: None })
    }

    // ── For the tests of other modules ──

    /// A Gobbler job that has all its Devourers and `catalysts` of 14, right
    /// after a tick. Returns the inventory.
    pub(crate) fn run_job(catalysts: u64) -> String {
        let mut play = Play::with_job(Mode::On, catalysts);
        play.tick();
        let inventory = play.f.inventory.clone().unwrap();
        play.publish();
        inventory
    }

    /// Nobody knows yet whether the recipe is unlocked: a page read is queued.
    pub(crate) fn run_page_read() {
        let mut play = Play::new(Mode::Read);
        play.e.mem.answers.clear();
        assert_eq!(play.all(3), ["read"]);
        play.publish();
    }

    /// A stock order for ten Devourers is open and the best bid.
    pub(crate) fn run_stock_order() {
        let mut play = Play::new(Mode::On);
        assert_eq!(play.does(), "buy 10x Devourer");
        play.order(Some(DEVOURER));
        play.f.orders[0].price_per_unit = 21_395.0;
        play.tick();
        play.publish();
    }

    /// The mode of the settings in use.
    pub(crate) fn mode_set() -> &'static str {
        mode_word(globals().settings.read().mode)
    }

    /// What a visit has left so far, in words.
    pub(crate) fn told() -> String {
        let engine = globals().engine.lock();
        let mem = &engine.mem;
        let job = mem.job.as_ref().map_or("no job".to_string(), |job| {
            format!("{:?}, {} refused, {} booked", job.phase, job.tries, mem.results.len())
        });
        let page = mem.answers.get(GOBBLER).map_or("no answer".to_string(), |a| {
            format!("open {}, {} missed", a.open, a.missed)
        });
        let halted = if mem.halted { "halted, " } else { "" };
        format!("{halted}{job}; {page}{}", if engine.visit.is_some() { "; runs" } else { "" })
    }

    /// The bot starts again and has only what was on the disk.
    pub(crate) fn restart() {
        let mem = globals().engine.lock().mem.clone();
        *globals().engine.lock() = Engine { mem, ..Engine::default() };
        with_engine(|_| ());
    }

    /// Ten minutes pass without a tick.
    pub(crate) fn hang() {
        with_engine(|e| e.lease = Some(Instant::now()));
    }

    #[test]
    fn coflnet_never_lists_our_craft() {
        let ours = || lists_itself("§5Catacombs Gobbler");
        assert!(!ours());
        // Before the click a Gobbler can only be a bought one.
        run_job(14);
        assert!(!ours());
        for play in [Play::clicked(Mode::On), Play::made(Mode::On)] {
            play.publish();
            assert!(ours() && !lists_itself("Hyperion"));
        }
        let mut play = Play::made(Mode::On);
        assert_eq!(play.does(), "list at 31530000");
        play.publish();
        assert!(ours(), "until its auction is up");
        note_listed("Catacombs Gobbler", 31_530_000);
        assert!(!ours());
    }

    #[test]
    fn a_job_from_its_stock_to_its_sale() {
        let mut play = Play::new(Mode::On);
        // No catalyst before the Devourers are here.
        assert_eq!(play.all(3), ["buy 10x Devourer"]);
        play.hold(&[(DEVOURER, 10)]);
        assert_eq!(play.does(), "");
        let job = play.job().clone();
        assert!((job.planned / 4.817e6 - 1.0).abs() < 0.001, "{}", job.planned);
        assert!((job.extra / 3.639e6 - 1.0).abs() < 0.001, "{}", job.extra);
        assert_eq!(play.does(), "buy 14x Wither Catalyst");
        play.order(Some(CATALYST));
        play.hold(&[(CATALYST, 9), (DEVOURER, 10)]);
        assert_eq!(play.all(10), [""; 0]);
        // The bot took it down after 20 min.
        play.order(None);
        assert_eq!(play.does(), "buy 5x Wither Catalyst");
        play.hold(&[(CATALYST, 14), (DEVOURER, 10)]);
        assert_eq!(play.does(), "craft");
        let page = play.page(true);
        play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
        play.about_to_click().unwrap();
        play.over(VisitEnd::Clicked);
        play.hold(&[(GOBBLER, 1), (DEVOURER, 9)]);
        assert_eq!(play.book(), 1);
        let made = play.e.mem.results[0].clone();
        assert_eq!((made.id, made.at > 0, made.done, made.units), (job.id, true, 0, 1));
        assert_eq!(play.does(), "list at 31530000");
        play.e.note_listed("Catacombs Gobbler", 31_530_000);
        assert_eq!(play.e.mem.job, None);
        let sale = CollectReport {
            item: "Catacombs Gobbler".to_string(),
            coins: 31_214_700,
            fees: 630_600,
            cost: Some(25_767_453),
            profit: None,
            job: Some(job.id),
        };
        play.e.note_auction_sale(&sale, play.f.now);
        let sold = &play.e.mem.results[0];
        assert!(sold.done > 0 && (sold.gain() / 4.817e6 - 1.0).abs() < 0.001, "{sold:?}");
        assert!((learned(&play.e.mem.results, GOBBLER, play.f.now) - 1.0).abs() < 0.001);
    }

    #[test]
    fn no_order_before_the_parts_are_clean() {
        let fresh = || {
            let mut play = Play::new(Mode::On);
            play.e.mem.answers.clear();
            assert_eq!(play.all(3), ["read"], "after three price updates");
            assert!(!play.about_to_click().is_ok(), "nothing to click for");
            play
        };
        let mut play = fresh();
        let page = play.page(false);
        play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
        play.over(VisitEnd::Read);
        assert_eq!(play.does(), "buy 10x Devourer");

        // The game finds catalysts that aren't ours: never crafted.
        let mut play = fresh();
        let mut page = play.page(false);
        page.parts[1].have = 3;
        play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
        play.over(VisitEnd::Read);
        let page = play.page(false);
        play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
        assert_eq!(play.all(400), [""; 0]);
        assert!(play.e.mem.answers[GOBBLER].off.is_some());

        // With enough of a part here the page proves nothing: read again later.
        let mut play = fresh();
        let mut page = play.page(false);
        (page.parts[0].have, page.parts[0].enough) = (1, true);
        page.own.insert(DEVOURER.to_string(), 1);
        play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
        play.over(VisitEnd::Read);
        assert_eq!(play.all(100), [""; 0]);
        play.wait(3 * HOUR);
        assert_eq!(play.does(), "read");
        assert!(play.e.mem.answers[GOBBLER].clean.contains(CATALYST));

        // A part that nobody can buy, and the account's own accessory.
        let mut play = fresh();
        let mut page = play.page(false);
        play.e.page_read(GOBBLER, &page, |tag| tag != DEVOURER, play.f.now);
        assert!(play.e.mem.answers[GOBBLER].off.is_some());
        let mut play = fresh();
        page.button.push("Your accessory is upgraded in your".to_string());
        play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
        assert!(play.e.mem.answers[GOBBLER].off.is_some());
    }

    #[test]
    fn the_page_wins_over_the_file() {
        let mut play = Play::with_job(Mode::On, 9);
        let mut page = play.page(false);
        page.parts[1].need = 15;
        play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
        play.tick();
        assert_eq!(play.e.mem.job, None, "planned for another recipe");
        play.tick();
        assert_eq!(play.job().recipe.parts[CATALYST], 15);
        // A line nobody has read: no visit until the recipe file changes.
        let mut play = Play::with_job(Mode::On, 14);
        assert_eq!(play.does(), "craft");
        let mut page = play.page(true);
        page.button.push("Click to craft!".to_string());
        play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
        play.over(VisitEnd::Refused("unknown button line".to_string()));
        assert_eq!((play.e.alarms.len(), play.e.odd_pages.len()), (1, 1));
        assert_eq!(play.all(100), [""; 0]);
        (play.e.recipes_stamp, play.e.meta.button_ok) = (Some(2), vec!["Click to craft!".to_string()]);
        assert_eq!(play.does(), "craft");
        assert_eq!(play.job().tries, 0, "waiting is no miss");
    }

    #[test]
    fn stock_comes_first_and_stays() {
        let mut play = Play::with_job(Mode::On, 9);
        play.e.mem.stock.insert(DEVOURER.to_string(), play.f.now);
        play.tick();
        let sells = |play: &Play, name: &str| !play.e.shared().reserved(name, None);
        assert!(!sells(&play, "Devourer") && !sells(&play, "Wither Catalyst"));
        play.job().over = Some("why".to_string());
        play.f.free_slots = 9;
        play.tick();
        assert!(play.e.mem.job.is_none());
        assert!(!sells(&play, "Devourer") && sells(&play, "Wither Catalyst"));
        // Over a restart, and for three days.
        let json = serde_json::to_string(&play.e.mem).unwrap();
        play.e.mem = serde_json::from_str(&json).unwrap();
        play.wait(3 * DAY - 100);
        play.tick();
        assert!(!sells(&play, "Devourer"));
        play.wait(100);
        play.tick();
        assert!(sells(&play, "Devourer"));
        // Freed at once in a mode without jobs, or for the last way out of a
        // full inventory.
        for change in [&|f: &mut Facts| f.settings.mode = Mode::Off, &|f: &mut Facts| f.free_slots = 1]
            as [&dyn Fn(&mut Facts); 2]
        {
            let mut play = Play::new(Mode::On);
            assert_eq!(play.does(), "buy 10x Devourer");
            assert!(!sells(&play, "Devourer"));
            change(&mut play.f);
            play.tick();
            assert!(sells(&play, "Devourer"));
        }
        // Of the stock for other recipes the two goods used last stay.
        let mut play = Play::new(Mode::On);
        let used = [("A", 3), ("B", 1), ("C", 2)].map(|(tag, hours)| (tag.to_string(), NOW - hours * HOUR));
        play.e.mem.stock = used.into();
        assert_eq!(play.does(), "buy 10x Devourer");
        assert_eq!(play.e.mem.stock.keys().collect::<Vec<_>>(), ["B", "C", DEVOURER]);
    }

    #[test]
    fn a_stock_order_stays_while_it_is_the_best() {
        let mut play = Play::new(Mode::On);
        assert_eq!(play.does(), "buy 10x Devourer");
        play.order(Some(DEVOURER));
        play.f.orders[0].price_per_unit = 21_395.0;
        play.tick();
        assert!(play.e.shared().keeps_order("Devourer") && !play.e.shared().keeps_order("Wither Catalyst"));
        play.f.orders[0].price_per_unit = 21_394.0;
        play.tick();
        assert!(!play.e.shared().keeps_order("Devourer"), "outbid");
        play.f.orders[0].price_per_unit = 21_395.0;
        play.wait(3 * HOUR);
        play.tick();
        assert!(!play.e.shared().keeps_order("Devourer"), "too old");
    }

    #[test]
    fn a_release_does_not_start_the_next_job() {
        let refused = |play: &mut Play| {
            for _ in 0..3 {
                play.wait(HOUR / 2);
                assert_eq!(play.does(), "craft");
                let page = play.page(true);
                play.e.page_read(GOBBLER, &page, |_| true, play.f.now);
                play.over(VisitEnd::Refused("lag".to_string()));
            }
        };
        let empty = |play: &mut Play| {
            for _ in 0..2 {
                play.wait(HOUR / 2);
                assert_eq!(play.does(), "craft");
                play.about_to_click().unwrap();
                play.over(VisitEnd::Clicked);
                assert_eq!(play.all(4), [""; 0]);
            }
        };
        let not_opened = |play: &mut Play| {
            for _ in 0..3 {
                play.wait(HOUR / 2);
                assert_eq!(play.does(), "craft");
                play.over(VisitEnd::NoPage);
            }
        };
        let cases: [(&str, u64, &dyn Fn(&mut Play)); 10] = [
            ("3 online hours", 9, &|p| p.e.mem.online += 3 * HOUR),
            ("dearer parts", 9, &|p| p.bid = 2_700_000.0),
            ("night", 9, &|p| p.f.mins_to_night = 19),
            ("full inventory", 9, &|p| p.f.free_slots = 4),
            ("mode", 9, &|p| p.f.settings.mode = Mode::Read),
            ("three refused visits", 14, &refused),
            ("two empty clicks", 14, &empty),
            ("no page", 14, &not_opened),
            ("locked", 14, &|p| {
                assert_eq!(p.does(), "craft");
                p.over(VisitEnd::Locked);
            }),
            ("surprise", 9, &|p| p.e.surprise("why", p.f.now)),
        ];
        for (why, catalysts, change) in cases {
            let mut play = Play::with_job(Mode::On, catalysts);
            play.order(Some(CATALYST));
            change(&mut play);
            play.tick();
            play.tick();
            assert!(play.e.mem.job.is_none(), "{why}");
            assert_eq!(play.e.mem.released[0].left, counts(&[(CATALYST, catalysts), (DEVOURER, 1)]), "{why}");
            play.order(None);
            // Back to normal, except for what doesn't end by itself.
            (play.bid, play.f.free_slots) = (1_839_004.1, 20);
            let done = play.all(100);
            assert!(done.iter().all(|word| why == "mode" && word == "read"), "{why}: {done:?}");
            assert!(play.e.mem.job.is_none(), "{why}");
        }
    }

    #[test]
    fn never_two_orders_for_one_part() {
        let mut play = Play::with_job(Mode::On, 9);
        assert_eq!(play.does(), "buy 5x Wither Catalyst");
        // On its way, in the queue, then open.
        assert_eq!(play.all(3), [""; 0]);
        play.f.queue.enqueue(
            CommandType::BazaarBuyOrder {
                item_name: "Wither Catalyst".to_string(),
                item_tag: None,
                amount: 5,
                price_per_unit: 1.0,
            },
            CommandPriority::Low,
            true,
        );
        assert_eq!(play.all(10), [""; 0]);
        play.f.queue = CommandQueue::default();
        play.order(Some(CATALYST));
        assert_eq!(play.all(10), [""; 0]);
        play.order(None);
        assert_eq!(play.does(), "buy 5x Wither Catalyst");
        // Three that never showed up: the part rests half an hour.
        assert_eq!(play.all(100), ["buy 5x Wither Catalyst"; 2]);
        assert_eq!(play.all(35), ["buy 5x Wither Catalyst"]);
        // Goods that arrive end the count.
        play.all(5);
        assert!(!play.e.lost.is_empty());
        play.e.note_ledger_event(&claim(2), play.f.now);
        assert!(play.e.lost.is_empty());
        // Claimed a moment ago, the inventory may not show it yet.
        let mut play = Play::with_job(Mode::On, 9);
        play.e.note_ledger_event(&claim(2), play.f.now + 12);
        assert_eq!([play.does(), play.does()], ["", "buy 5x Wither Catalyst"]);
    }

    #[test]
    fn parts_that_are_here_are_not_bought_again() {
        // The inventory is gone for a moment, or it is a lobby's.
        let mut play = Play::with_job(Mode::On, 14);
        let units = play.f.units.take();
        assert_eq!(play.all(4), [""; 0]);
        play.f.units = units;
        assert_eq!(play.does(), "craft");
        // An earlier lot is on offer, 10 of its 19 are sold and claimed.
        let mut play = Play::with_job(Mode::On, 14);
        play.e.note_ledger_event(&claim(14), play.f.now);
        play.f.ledger.buy("Wither Catalyst", 9, 1_839_004.2, NOW);
        play.order(Some(CATALYST));
        (play.f.orders[0].amount, play.f.orders[0].is_buy_order) = (19, false);
        assert_eq!(play.does(), "craft");
    }

    #[test]
    fn restart_in_every_phase() {
        let restart = |play: &mut Play| {
            let json = serde_json::to_vec_pretty(&play.e.mem).unwrap();
            let mem: Memory = serde_json::from_slice(&json).unwrap();
            assert_eq!(mem, play.e.mem);
            let outside = std::mem::take(&mut play.e.outside);
            let (recipes, meta) = (std::mem::take(&mut play.e.recipes), std::mem::take(&mut play.e.meta));
            play.e = Engine { mem, outside, recipes, meta, recipes_stamp: Some(1), ..Engine::default() };
            play.e.lease = Some(Instant::now() + LEASE);
            play.wait(3 * HOUR);
            let units = play.f.units.clone().unwrap();
            play.e.settle_now(&units, true, play.f.now)
        };
        let mut play = Play::with_job(Mode::On, 9);
        assert!(restart(&mut play).is_none());
        assert_eq!(play.does(), "buy 5x Wither Catalyst");

        // Settled before the cleanup sells anything, and kept from it till then.
        let mut play = Play::clicked(Mode::On);
        play.hold(&[(GOBBLER, 1), (DEVOURER, 9)]);
        let booking = restart(&mut play).unwrap();
        assert!(play.e.shared().reserved("Catacombs Gobbler", Some(GOBBLER)));
        assert!(play.e.shared().lists_itself("Catacombs Gobbler"));
        play.e.booked(&booking, 25e6, play.f.now);
        assert_eq!(play.does(), "list at 31530000");

        // The click never reached the game.
        let mut play = Play::clicked(Mode::On);
        assert!(restart(&mut play).is_none());
        assert_eq!((play.job().phase, play.job().empty_clicks), (Phase::Gather, 1));

        let mut play = Play::made(Mode::On);
        assert!(restart(&mut play).is_none());
        assert!(play.e.shared().lists_itself("Catacombs Gobbler"));
        assert_eq!(play.does(), "list at 31530000");
    }

    #[test]
    fn a_craft_is_settled_by_two_looks() {
        // Late: found after the click was given up.
        let mut play = Play::clicked(Mode::On);
        play.wait(20);
        assert_eq!(play.all(4), [""; 0]);
        assert_eq!((play.job().phase, play.job().empty_clicks), (Phase::Gather, 1));
        play.hold(&[(GOBBLER, 1), (DEVOURER, 9)]);
        assert_eq!(play.does(), "", "one look is not enough");
        assert_eq!(play.book(), 1);
        // Even after a second visit that ended right before its click.
        let mut play = Play::clicked(Mode::On);
        play.wait(20);
        assert_eq!(play.all(4), [""; 0]);
        play.wait(600);
        assert_eq!(play.does(), "craft");
        play.about_to_click().unwrap();
        play.over(VisitEnd::GaveWay);
        play.hold(&[(GOBBLER, 1), (DEVOURER, 9)]);
        assert_eq!(play.book(), 1);
        // Catalysts claimed after the click: 14 of 23 are gone.
        let mut play = Play::clicked(Mode::On);
        play.e.note_ledger_event(&claim(9), play.f.now);
        play.hold(&[(GOBBLER, 1), (CATALYST, 9), (DEVOURER, 9)]);
        assert_eq!(play.book(), 1);
        // The parts are gone and nothing came: ten minutes to show up, then one
        // set is booked and everything rests.
        let mut play = Play::clicked(Mode::On);
        play.hold(&[(DEVOURER, 9)]);
        assert_eq!(play.all(41), [""; 0]);
        assert_eq!(play.job().phase, Phase::Clicked);
        assert_eq!(play.book(), 1);
        assert_eq!((play.e.mem.job.clone(), play.e.mem.results.len()), (None, 1));
        assert_eq!(play.e.mem.surprises.len(), 1);
        // One part of two is gone: nothing is booked, the rest is sold.
        let mut play = Play::clicked(Mode::On);
        play.hold(&[(CATALYST, 14), (DEVOURER, 9)]);
        assert_eq!(play.all(50), [""; 0]);
        assert_eq!((play.e.mem.job.clone(), play.e.mem.results.len()), (None, 0));
        assert_eq!(play.e.mem.surprises.len(), 1);
    }

    #[test]
    fn a_booking_that_comes_twice_counts_once() {
        let mut play = Play::clicked(Mode::On);
        let units = counts(&[(GOBBLER, 1), (DEVOURER, 9)]);
        assert!(play.e.crafted(&units, false).is_none());
        let seen_by_the_visit = play.e.crafted(&units, false).unwrap();
        let seen_by_the_tick = play.e.crafted(&units, false).unwrap();
        for booking in [seen_by_the_visit, seen_by_the_tick] {
            assert_eq!(booking.parts, [("Devourer".to_string(), 1), ("Wither Catalyst".to_string(), 14)]);
            play.e.booked(&booking, 25e6, play.f.now);
        }
        assert_eq!(play.e.mem.results.len(), 1);
        assert_eq!(play.job().phase, Phase::Made);
    }

    #[test]
    fn listed_only_by_its_event() {
        let mut play = Play::made(Mode::On);
        assert_eq!(play.does(), "list at 31530000");
        // The item lies in the preview slot of the auction menu.
        play.hold(&[(DEVOURER, 9)]);
        assert_eq!(play.all(20), [""; 0]);
        play.e.note_listed("Catacombs Gobbler", 30_000_000);
        play.e.note_listed("Hyperion", 31_530_000);
        assert_eq!(play.job().phase, Phase::Made);
        play.e.note_listed("§5Catacombs Gobbler", 31_530_000);
        assert_eq!(play.e.mem.job, None);
        // No event: again after three minutes, then the normal way.
        let mut play = Play::made(Mode::On);
        play.f.settings.mode = Mode::Off;
        assert_eq!(play.all(60), ["list at 31530000"; 3]);
        assert_eq!(play.e.mem.job, None);
        assert!(!play.e.shared().lists_itself("Catacombs Gobbler"));
        // The market fell under what it cost: break-even.
        let mut play = Play::made(Mode::On);
        play.job().cost = Some(32e6);
        assert_eq!(play.does(), format!("list at {}", pricing::break_even_price(32_000_000)));
        // A copy that was here before the click is not ours to list.
        let mut play = Play::made(Mode::On);
        play.job().before.as_mut().unwrap().uuids = vec!["copy 9".to_string()];
        assert_eq!(play.does(), "");
        // Without a free slot for 30 min it goes the way of every flip.
        let mut play = Play::made(Mode::On);
        play.f.free_auctions = 0;
        assert_eq!(play.all(119), [""; 0]);
        assert!(play.e.mem.job.is_some());
        play.tick();
        assert!(play.e.mem.job.is_none());
    }

    #[test]
    fn a_dropped_visit_is_no_miss() {
        let calm = |play: &mut Play| {
            assert_eq!((play.job().tries, play.e.mem.answers[GOBBLER].missed), (0, 0));
            assert!((180..=600).contains(&(play.e.mem.next_visit - play.f.now)));
            play.wait(600);
            assert_eq!(play.does(), "craft");
        };
        let mut play = Play::with_job(Mode::On, 14);
        assert_eq!(play.does(), "craft");
        assert_eq!(play.does(), "", "one at a time");
        play.over(VisitEnd::NotRun);
        calm(&mut play);
        play.over(VisitEnd::GaveWay);
        calm(&mut play);
        // An AH buy came between the saved state and the click.
        play.about_to_click().unwrap();
        assert_eq!(play.job().phase, Phase::Clicked);
        play.over(VisitEnd::GaveWay);
        assert_eq!((play.job().phase, play.job().before.is_some()), (Phase::Gather, false));
        calm(&mut play);
        // Forgotten by the queue, and called up too late.
        play.wait(PERMIT_SECS + 1);
        assert!(!play.e.permit(GOBBLER, play.f.now));
        play.wait(60);
        play.tick();
        calm(&mut play);
        // An open page keeps its permit while it is asked for.
        play.wait(50);
        assert!(play.e.permit(GOBBLER, play.f.now) && !play.e.permit("NULL_BLADE", play.f.now));
        play.wait(50);
        assert!(play.e.permit(GOBBLER, play.f.now));
    }

    #[test]
    fn one_permit_is_good_for_one_click() {
        let mut play = Play::with_job(Mode::On, 14);
        assert!(play.about_to_click().is_err(), "no visit was asked for");
        assert_eq!(play.does(), "craft");
        play.f.settings.mode = Mode::Read;
        assert!(play.about_to_click().is_err());
        play.f.settings.mode = Mode::On;
        let (page, inventory) = (play.page(false), play.f.inventory.clone().unwrap());
        let now = play.f.now;
        assert!(play.e.about_to_click(Mode::On, GOBBLER, &page, &inventory, now).is_err(), "✖");
        assert_eq!(play.job().phase, Phase::Gather);
        play.about_to_click().unwrap();
        let before = play.job().before.clone().unwrap();
        assert_eq!(before.units, counts(&[(CATALYST, 14), (DEVOURER, 10), (GOBBLER, 0)]));
        assert!(play.about_to_click().is_err(), "never twice");
        // The guard refused it, so nothing was sent.
        let page = play.page(true);
        play.e.page_read(GOBBLER, &page, |_| true, now);
        play.over(VisitEnd::Refused("menu changed".to_string()));
        assert_eq!((play.job().phase, play.job().tries), (Phase::Gather, 1));
        // Something else opened after the click, and nothing was made.
        let mut play = Play::with_job(Mode::On, 14);
        assert_eq!(play.does(), "craft");
        play.about_to_click().unwrap();
        play.e.visit.as_mut().unwrap().other = Some("Confirm".to_string());
        play.over(VisitEnd::Clicked);
        assert!(play.e.mem.halted);
    }

    #[test]
    fn surprises_climb_and_halt() {
        let mut play = Play::with_job(Mode::On, 9);
        let locked = Answer { at: NOW, ..Answer::default() };
        play.e.mem.answers.insert("NULL_BLADE".to_string(), locked);
        let start = play.f.now;
        for (n, rest) in [(1, 2 * HOUR), (2, DAY), (3, DAY)] {
            play.f.now = start + n * 60;
            play.e.surprise("why", play.f.now);
            assert_eq!(play.e.mem.rest["*"], play.f.now + rest);
            assert_eq!(play.e.mem.halted, n == 3);
        }
        assert_eq!(play.e.mem.answers.keys().collect::<Vec<_>>(), ["NULL_BLADE"], "only what was open");
        // Halted it only reads, until the owner changes the mode.
        play.wait(DAY + HOUR);
        play.tick();
        assert_eq!(play.does(), "read");
        play.f.settings.mode = Mode::One;
        play.tick();
        assert!(!play.e.mem.halted);
        // A week later the next one is the first again.
        play.wait(WEEK);
        play.e.surprise("why", play.f.now);
        assert_eq!(play.e.mem.surprises.len(), 1);
        // Two pages that look different on one day: the menu was changed.
        let mut play = Play::new(Mode::On);
        play.e.odd_page("NULL_BLADE", "slot 32", NOW);
        assert_eq!((play.e.mem.surprises.len(), play.e.alarms.len()), (0, 1));
        assert!(play.e.mem.resting("NULL_BLADE", NOW) && !play.e.mem.resting(GOBBLER, NOW));
        play.e.odd_page(GOBBLER, "slot 32", NOW + HOUR);
        assert_eq!(play.e.mem.surprises.len(), 1);
    }

    #[test]
    fn losing_results_halt() {
        let ends = |gains: &[f64]| {
            let mut play = Play::new(Mode::On);
            for (i, gain) in gains.iter().enumerate() {
                let result = CraftResult { sold: 1, done: 0, ..finished(GOBBLER, *gain, NOW + i as u64) };
                play.e.mem.results.push(result);
                play.e.finish_sold(NOW + i as u64);
            }
            let mem = &play.e.mem;
            (mem.surprises.len(), mem.halted, mem.rest.get(GOBBLER).is_some())
        };
        // Surprises, halted, and whether the recipe rests.
        assert_eq!(ends(&[-1e5, -1e5]), (0, false, false));
        assert_eq!(ends(&[-1e5, -1e5, -1e5]), (1, false, true));
        assert_eq!(ends(&[9e5, 9e5, 9e5]), (0, false, true), "under half of the plan");
        assert_eq!(ends(&[-1e5, 2e6, -1e5, -1e5]), (0, false, false));
        assert_eq!(ends(&[-3e5, 1e5, -3e5, 1e5, -3e5, 1e5, -3e5, 1e5, 1e5, -3e5]).0, 1, "ten together");
        assert_eq!(ends(&[2e6, -5e6]), (0, false, false));
        assert_eq!(ends(&[-5e6]), (0, true, false));

        // The parts of a released job count once they are sold.
        let mut play = Play::with_job(Mode::On, 14);
        play.job().over = Some("why".to_string());
        play.f.free_slots = 9;
        play.tick();
        play.e.note_ledger_event(&sale("Wither Catalyst", 9, 13e6), NOW);
        play.e.note_ledger_event(&sale("Devourer", 10, 1e5), NOW);
        assert_eq!((play.e.mem.results.len(), play.e.mem.halted), (0, false));
        play.e.note_ledger_event(&sale("Wither Catalyst", 7, 9e6), NOW);
        let sold = &play.e.mem.results[0];
        assert!(sold.release && sold.done > 0 && play.e.mem.released.is_empty());
        let expected = 13e6 + 1e4 + 5.0 * 9e6 / 7.0;
        assert!((sold.got - expected).abs() < 1.0, "{} instead of {expected}", sold.got);
        assert!(play.e.mem.halted, "it lost 6M");
        assert_eq!(learned(&play.e.mem.results, GOBBLER, NOW), 1.0);
    }

    #[test]
    fn a_released_job_counts_to_its_last_unit() {
        let released = |catalysts: u64, order: Option<&str>| {
            let mut play = Play::with_job(Mode::On, catalysts);
            play.order(order);
            play.job().over = Some("why".to_string());
            play.f.free_slots = 9;
            play.tick();
            play
        };
        // Its order for the last five fills after the release.
        let mut play = released(9, Some(CATALYST));
        let now = play.f.now;
        play.e.note_ledger_event(&sale("Devourer", 1, 2e4), now);
        play.e.note_ledger_event(&sale("Wither Catalyst", 9, 16e6), now + 60);
        assert!(play.e.mem.results.is_empty(), "the order is still open");
        play.e.note_ledger_event(&claim(5), now + 600);
        play.e.note_ledger_event(&sale("Wither Catalyst", 5, 4e6), now + 1_000);
        play.e.note_ledger_event(&claim(5), now + ORDER_FOR);
        play.e.note_ledger_event(&sale("anything", 1, 1.0), now + ORDER_FOR);
        let sold = play.e.mem.results[0].clone();
        assert!((sold.cost - 14.0 * 1_839_004.2 - 21_395.0).abs() < 1.0, "{sold:?}");
        assert!(play.e.mem.released.is_empty() && play.e.mem.halted, "it lost 5.7M");

        // The next job takes what isn't sold. What was lost by then counts.
        for (coins, halted) in [(10.5e6, true), (16.5e6, false), (0.0, false)] {
            let mut play = released(14, None);
            if coins > 0.0 {
                play.e.note_ledger_event(&sale("Wither Catalyst", 9, coins), play.f.now);
                play.hold(&[(CATALYST, 5), (DEVOURER, 10)]);
            }
            play.f.free_slots = 20;
            play.tick();
            assert!(play.e.mem.job.is_some() && play.e.mem.released.is_empty());
            let gains: Vec<f64> = play.e.mem.results.iter().map(CraftResult::gain).collect();
            assert_eq!(gains.len(), usize::from(coins > 0.0));
            assert!(gains.iter().all(|gain| (gain - coins + 9.0 * 1_839_004.2).abs() < 1.0), "{gains:?}");
            assert_eq!(play.e.mem.halted, halted, "{coins}");
        }
    }

    #[test]
    fn mode_one_is_used_once() {
        let mut play = Play::made(Mode::One);
        assert_eq!(play.does(), "list at 31530000", "still brought to its end");
        play.e.note_listed("Catacombs Gobbler", 31_530_000);
        play.wait(HOUR);
        assert_eq!(play.all(8), ["read"]);
        assert!(play.e.mem.job.is_none() && play.e.mem.one_used && !play.e.mem.halted);
        // Written off and on again, it is good for one more.
        for mode in [Mode::Off, Mode::One] {
            play.f.settings.mode = mode;
            play.tick();
        }
        assert!(!play.e.mem.one_used);
    }

    #[test]
    fn a_dead_engine_frees_everything() {
        let mut play = Play::clicked(Mode::On);
        play.e.kept = true;
        play.e.standing = ["devourer".to_string()].into();
        let asked = |s: &Shared| {
            (
                s.reserves_anything(),
                s.reserved("Wither Catalyst", None),
                s.reserved("anything", Some(DEVOURER)),
                s.lists_itself("Catacombs Gobbler"),
                s.keeps_order("Devourer"),
                s.slots_kept(),
            )
        };
        let mut shared = play.e.shared();
        assert_eq!(asked(&shared), (true, true, true, true, true, 1));
        assert!(!shared.reserved("Hyperion", Some("HYPERION")) && !shared.lists_itself("Hyperion"));
        shared.until = Some(Instant::now());
        assert_eq!(asked(&shared), (false, false, false, false, false, 0));
        assert_eq!(asked(&Shared::default()), (false, false, false, false, false, 0));
    }

    #[test]
    fn the_next_free_slot_is_kept_for_a_part() {
        let mut play = Play::with_job(Mode::On, 9);
        play.f.slots_full = true;
        play.tick();
        assert_eq!(play.e.shared().slots_kept(), 1);
        play.f.busy = true;
        play.tick();
        assert_eq!(play.e.shared().slots_kept(), 1, "still, when an AH buy comes");
        (play.f.busy, play.f.slots_full) = (false, false);
        assert_eq!(play.does(), "buy 5x Wither Catalyst");
        assert_eq!(play.e.shared().slots_kept(), 0);
        play.f.slots_full = true;
        play.order(Some(CATALYST));
        play.tick();
        assert_eq!(play.e.shared().slots_kept(), 0, "nothing more to order");
        play.order(None);
        play.tick();
        assert_eq!(play.e.shared().slots_kept(), 1);
        (play.f.busy, play.f.settings.mode) = (true, Mode::Off);
        play.tick();
        assert_eq!(play.e.shared().slots_kept(), 0, "switched off");
    }

    fn bot_with(tracker: Arc<BazaarOrderTracker>) -> Bot {
        Bot {
            ign: String::new(),
            nights: false,
            client: BotClient::new(),
            queue: CommandQueue::new(),
            tracker,
        }
    }

    #[test]
    fn it_does_not_count_while_an_ah_buy_may_come() {
        let bot = bot_with(Arc::new(BazaarOrderTracker::new_in_memory()));
        let fresh = Some(Instant::now() + LEASE);
        assert!(!bot.rests(None) && !bot.rests(fresh));
        bot.client.bazaar_flips_paused.store(true, Ordering::Relaxed);
        assert!(bot.rests(None) && bot.rests(fresh));
        // What is kept for a craft stays kept, however long that lasts.
        assert!(!bot.rests(Some(Instant::now() + LEASE / 3)));
        bot.client.bazaar_flips_paused.store(false, Ordering::Relaxed);
        assert!(!bot.rests(fresh));
    }

    #[test]
    fn a_kept_slot_blocks_others_not_us() {
        let tracker = Arc::new(BazaarOrderTracker::new_in_memory());
        tracker.note_scan(0);
        let limit = bazaar_tracker::BAZAAR_ORDER_LIMIT.load(Ordering::Relaxed);
        for i in 0..limit - bazaar_tracker::SELL_RESERVED_SLOTS {
            tracker.add_order(format!("Item {i}"), 1, 1.0, true);
        }
        let bot = bot_with(tracker.clone());
        let slots_full = || bot.facts(Settings::default(), Arc::default(), 0).slots_full;
        assert!(slots_full());
        let mut play = Play::with_job(Mode::On, 9);
        play.f.slots_full = true;
        play.tick();
        play.publish();
        assert!(slots_full() && slots_kept() == 1);
        // One gets free. Nobody else may have it.
        tracker.remove_order("Item 0", true);
        assert_eq!(tracker.buy_block_reason(30), Some("order slots kept free for sell offers"));
        // Our next tick sees it, and its order passes the same rule.
        assert!(!slots_full());
        assert_eq!((slots_kept(), tracker.buy_block_reason(30)), (0, None));
        // Three lots wait for their offer: the three free slots are theirs.
        crate::bazaar_sell_hold::tests::WAITING.set(Some(3));
        assert!(slots_full());
        crate::bazaar_sell_hold::tests::WAITING.set(Some(0));
    }

    #[test]
    fn log_mode_works_on_paper_only() {
        let mut play = Play::new(Mode::Log);
        play.e.mem.answers.clear();
        let paper = |play: &Play| play.e.mem.paper.clone().unwrap();
        let goods = |play: &Play, tag: &str| paper(play).goods.get(tag).map_or(0, |g| g.units);
        play.f.no_buys = true;
        assert_eq!(play.does(), "");
        assert!(paper(&play).goods.is_empty(), "the bot could not buy either");
        play.f.no_buys = false;
        assert_eq!(play.does(), "");
        assert_eq!(paper(&play).goods[DEVOURER].order.unwrap().units, 10);
        play.sold += 10.0;
        assert_eq!(play.does(), "");
        assert_eq!(goods(&play, DEVOURER), 0, "six of ten");
        play.sold += 10.0;
        play.tick();
        assert_eq!(goods(&play, DEVOURER), 10);
        assert!(paper(&play).mem.job.is_some(), "START at the same tick");
        play.tick();
        assert_eq!(paper(&play).goods[CATALYST].order.unwrap().units, 14);
        // After 20 min the rest is ordered at the price of then: 6.6 came in.
        play.sold += 11.0;
        play.tick();
        play.wait(ORDER_FOR);
        play.tick();
        assert_eq!(goods(&play, CATALYST), 6);
        assert_eq!(paper(&play).goods[CATALYST].order.unwrap().units, 8);
        play.sold += 13.0;
        play.tick();
        let after = paper(&play);
        assert!(after.mem.job.is_none() && after.mem.next_visit > play.f.now, "WOULD CLICK");
        assert_eq!((goods(&play, CATALYST), goods(&play, DEVOURER)), (0, 9));
        // Nothing of it is real.
        assert_eq!(play.all(200), [""; 0]);
        assert!(play.e.mem.stock.is_empty() && play.e.mem.job.is_none() && play.e.mem.results.is_empty());
        assert!(!play.e.shared().reserved("Devourer", Some(DEVOURER)));
        // The next set is here, but the price fell meanwhile: a click would be
        // refused, and the recipe rests as in earnest.
        play.sold += 30.0;
        play.pays = 25_000_000;
        play.all(3);
        let after = paper(&play);
        assert!(after.mem.job.is_none() && after.mem.resting(GOBBLER, play.f.now));
        assert!(after.mem.next_visit > play.f.now, "WOULD CLICK, not WOULD RELEASE");
        play.f.settings.mode = Mode::Off;
        play.tick();
        assert!(play.e.mem.paper.is_none() && play.e.mem.idle());
    }

    #[test]
    fn read_mode_opens_two_pages_an_hour() {
        let mut play = Play::new(Mode::Read);
        play.e.mem.answers.clear();
        let mut read = Vec::new();
        for tick in 0..400 {
            if play.does() == "read" {
                read.push(tick);
                play.over(VisitEnd::Read);
            }
        }
        // In 100 minutes, each after a pause.
        assert_eq!(read.len(), 4, "{read:?}");
        assert!(read[1] - read[0] >= 12 && read[2] - read[0] >= 240 && read[3] - read[1] >= 240, "{read:?}");
        // Not right after the login, nor before the break.
        let mut play = Play::new(Mode::Read);
        play.e.since = Some(NOW);
        assert_eq!(play.all(11), [""; 0]);
        assert_eq!(play.does(), "read");
        let mut play = Play::new(Mode::Read);
        play.f.session_left = 299;
        assert_eq!(play.all(40), [""; 0]);
    }

    #[test]
    fn prices_are_asked_for_when_they_are_needed() {
        let mut play = Play::new(Mode::On);
        play.f.now += 15;
        play.read_prices();
        play.e.outside = Outside::default();
        let asks = |play: &mut Play| {
            play.f.now += 15;
            play.f.book = Arc::new(Book { at: play.f.now, ..Book::clone(&play.f.book) });
            play.e.tick(&play.f).1
        };
        assert_eq!(asks(&mut play), [Request::Bulk]);
        let now = play.f.now;
        play.e.outside.bulk.note(Some([(GOBBLER.to_string(), 30_000_000)].into()), now);
        let real = [
            Request::Day(GOBBLER.to_string()),
            Request::Sales {
                tag: GOBBLER.to_string(),
                name: "Catacombs Gobbler".to_string(),
                rarity: Some("EPIC".to_string()),
            },
        ];
        assert_eq!(asks(&mut play), real);
        // No answer: asked again five minutes later.
        play.e.outside.sales.entry(GOBBLER.to_string()).or_default().note(None, now + 30);
        play.e.outside.days.entry(GOBBLER.to_string()).or_default().note(None, now + 30);
        assert_eq!(asks(&mut play), []);
        play.wait(RETRY);
        assert_eq!(asks(&mut play), real);
        // Real sales far under the rough price: the seat is free for others.
        let poor = PlainSales { median: 20_000_000, p10: 19_000_000, lowest_bin: None, per_hour: 9.0, last_24h: 99 };
        let now = play.f.now;
        play.e.outside.sales.entry(GOBBLER.to_string()).or_default().note(Some(poor), now);
        play.e.outside.days.entry(GOBBLER.to_string()).or_default().note(Some(20_000_000), now);
        asks(&mut play);
        play.wait(SALES_AGE);
        assert_eq!(asks(&mut play), []);
        play.wait(HISTORY_AGE);
        let now = play.f.now;
        play.e.outside.bulk.note(Some([(GOBBLER.to_string(), 30_000_000)].into()), now);
        assert!(asks(&mut play).contains(&real[1]));
        // Not one sold in three days: there is no price, and its seat is free too.
        let now = play.f.now;
        play.e.outside.sales.entry(GOBBLER.to_string()).or_default().note(Some(PlainSales::default()), now);
        asks(&mut play);
        play.wait(SALES_AGE);
        assert_eq!(asks(&mut play), []);
    }

    #[test]
    fn the_owner_hears_once_a_day_that_only_the_limit_stops_it() {
        let mut play = Play::new(Mode::On);
        play.f.settings.max_coins = 25e6;
        play.hold(&[(DEVOURER, 10)]);
        assert_eq!(play.all(100), [""; 0]);
        assert_eq!(play.e.alarms.len(), 1, "{:?}", play.e.alarms);
        play.wait(DAY);
        play.tick();
        assert_eq!(play.e.alarms.len(), 2);
    }

    #[test]
    fn answers_of_the_first_day_only_rank() {
        let seed = r#"{"answers": {
            "CATACOMBS_GOBBLER": {"open": true, "at": 1798227000, "page": null},
            "FLYCATCHER_UPGRADE": {"open": false, "at": 1798227000, "page": null}}}"#;
        let mem: Memory = serde_json::from_str(seed).unwrap();
        let recipe = worked(GOBBLER).0;
        assert!(!mem.barred(GOBBLER, NOW) && mem.barred("FLYCATCHER_UPGRADE", NOW));
        assert!(!mem.valid(&recipe, &world()) && mem.may_read(GOBBLER, &world()));
        assert_eq!(mem.shown(&recipe), recipe);
        assert!(mem.idle());
    }
}
