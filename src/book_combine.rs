//! Enchanted books: buys a few equal ones instantly, combines them on the anvil
//! (`/av`) and hands the one high book to the bazaar's sell offers.
//!
//! Two equal books make one of the next level, for free. Four "Quantum III" cost
//! less than one "Quantum V" sells for, because few players take the clicks. The
//! demand is thin (some 50 to 90 a day of the best ones, 2026-12-27), so it is
//! one set at a time and few of them open.
//!
//! Every 5 s [`next_step`] names the one thing to do: look at the pages, start a
//! set, buy its missing books, combine one pair, fetch books out of the anvil,
//! hand over, give up. Each is one command of the queue, and between two of them
//! anything else may run. src/bot/client/book_visit.rs carries it out, page by
//! page as src/book_pages.rs reads them.
//!
//! What a set really holds is counted in the inventory, by the enchantment in the
//! item data. A purchase is written down before its click ([`Buying`], on the disk
//! too), and the books that are there tell which combines were made
//! ([`Line::combines`]). So a restart at any moment changes nothing: the memory
//! lies in `book_state.json` next to the program. Whatever goes wrong ends the same
//! way: the books that are there go to the normal sell offers, at what they cost.
//!
//! Config `book_combine`: `off` clicks nothing any more, and gives the books of a
//! set back to the sell offers; `log` only writes what it would buy; `probe`
//! opens the two pages and saves them, without a click that buys or combines;
//! `one` makes one set; `on` as many as `book_max_*` allows. `one` and `on` want
//! both pages read before. `log` and `probe` never buy: a set that has all its books
//! is finished, any other is given up. Three surprises in a row, a wrong item, a lost
//! book or a line on "Combine Items" that nobody has read halt it until a `book_*`
//! setting is changed.
//!
//! Log lines start with `[Books]`. Study: /root/backtest/craftforge/books/REPORT.md.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::bazaar_ledger::{self as ledger, item_key, Ledger, LedgerChatEvent};
use crate::bazaar_market::{self as market, MarketQuote};
use crate::bazaar_tracker::{BazaarOrderTracker, TrackedBazaarOrder, BAZAAR_BUY_MIN_FREE_SLOTS};
use crate::book_pages::{self as pages, Books, Bought, Pair};
use crate::bot::BotClient;
use crate::state::CommandQueue;
use crate::types::{CommandPriority, CommandType};

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// How often it looks. Without a set and switched off it only waits.
const TICK: Duration = Duration::from_secs(5);
/// Books stay reserved this long after the last tick. A dead loop frees them.
const LEASE: Duration = Duration::from_secs(600);

/// The bazaar quotes 4% over the cheapest offers and gives back the difference.
const TOLERANCE: f64 = 1.04;
/// A set has to bring this much over its cost, after tax.
const MIN_RETURN: f64 = 1.10;
/// And still this much before the first combine.
const MIN_RETURN_LATER: f64 = 1.03;
/// Units bought instantly per hour that a product needs: the mean of Hypixel's 7
/// days, so a sudden fall shows late. The unsold sets limit what that can cost.
const MIN_SALES_PER_HOUR: f64 = 2.0;
/// A book may cost this much more than its page said: the 4%, and some rounding.
const MAX_OVER_PAGE: f64 = 1.05;
/// Books on offer for every one that is needed.
const MIN_ON_OFFER: f64 = 1.5;
/// Most books of a set: five visits of the anvil more for the next level.
const MAX_BOOKS: u64 = 8;
/// What an order slot earns per hour with other goods (2026-12-27).
const SLOT_HOUR: f64 = 0.35e6;
/// Buyers that come before ours finds one. Guessed: others undercut.
const BUYERS_FIRST: f64 = 2.0;
/// Seconds. Prices come once a minute.
const MAX_QUOTE_AGE: u64 = 120;
/// Coflnet's median offer, for goods our own history leaves out.
const MEDIAN_AGE: u64 = 3 * HOUR;
const MEDIAN_RETRY: u64 = 600;

/// Most looks at each of the two pages in mode `probe`.
const MAX_PROBES: u32 = 3;
/// A yes to a visit is good for this long.
const PERMIT_SECS: u64 = 60;
/// Longer than any visit may wait in the queue and take.
const VISIT_MAX: u64 = 300;
/// The inventory shows what a visit did by then.
const SETTLE_AFTER: u64 = 8;
/// A purchase that was counted out is remembered for this long, see [`Late`].
const LATE_MAX: u64 = 3 * DAY;
/// A book that was paid for may lie in the stash: how long to wait for it.
const LOST_AFTER: u64 = 600;
/// Books that a set lacks are looked for in the anvil after this, twice.
const MISSING_AFTER: u64 = 45;
const MAX_RESCUES: u32 = 2;
/// Visits in a row that led nowhere.
const MAX_TRIES: u32 = 4;
/// Visits in a row that never began or gave way, and the seconds after the first
/// ones. All others wait as long as after the last.
const MAX_GAVE_WAY: u32 = 10;
const GAVE_WAY_REST: [u64; 3] = [20, 60, 300];
/// How long the books of a set wait for its missing ones, for prices or for the
/// end of a halt before they go to the sell offers.
const SET_MAX: u64 = 4 * HOUR;
/// The rest of a line after a set that failed.
const LINE_REST: u64 = 2 * HOUR;
/// Books that nobody buys no longer count as unsold.
const UNSOLD_MAX: u64 = 3 * DAY;
/// Seconds of play that have to be left: for a new set, and for one more visit.
const START_NEEDS: u64 = 15 * 60;
const VISIT_NEEDS: u64 = 150;
/// Inventory slots that stay free while a set buys its missing books. A new one
/// leaves the bazaar's buy orders the room they need.
const FREE_SLOTS: u8 = 3;
const SURPRISES_TO_HALT: u32 = 3;
/// Seconds until the next visit after a surprise.
const SURPRISE_REST: u64 = 300;

const LOG_EVERY: u64 = 300;
const REASON_EVERY: u64 = 1800;
const STATE_FILE: &str = "book_state.json";
const PAGES_DIR: &str = "book_pages";
const MAX_PAGES: usize = 40;

// ── Settings ────────────────────────────────────────────────────────────────

/// Config `book_combine`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Log,
    Probe,
    One,
    On,
}

impl Mode {
    fn word(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Log => "log",
            Mode::Probe => "probe",
            Mode::One => "one",
            Mode::On => "on",
        }
    }

    /// Whether it may spend coins, also for a set that was begun in another mode.
    fn buys(self) -> bool {
        matches!(self, Mode::One | Mode::On)
    }
}

/// None for a word it doesn't know.
fn parse_mode(value: &str) -> Option<Mode> {
    let word = value.trim().to_lowercase();
    if word.is_empty() {
        return Some(Mode::Off);
    }
    [Mode::Off, Mode::Log, Mode::Probe, Mode::One, Mode::On]
        .into_iter()
        .find(|m| m.word() == word)
}

#[derive(Clone, Debug, Default)]
struct Settings {
    mode: Mode,
    max_coins: f64,
    max_open: usize,
    max_per_day: usize,
    lines: Vec<Line>,
    /// Lines on "Combine Items" that the owner has read.
    allowed: Vec<String>,
}

impl Settings {
    /// A change of this text ends a halt.
    fn text(&self) -> String {
        let lines: Vec<String> = self.lines.iter().map(Line::id).collect();
        format!(
            "{}|{}|{}",
            self.mode.word(),
            lines.join(","),
            self.allowed.join(",")
        )
    }
}

// ── The lines ───────────────────────────────────────────────────────────────

/// Enchantments whose books combine on an anvil, the lowest level that does and
/// the highest one that comes out. From the pages of the wiki of December 2026,
/// each checked against the bazaar's products (727 lines, lines.json of the
/// study). Everything else never combines, or nobody has checked it.
#[rustfmt::skip]
const COMBINES: [(&str, u64, u64); 76] = [
    ("BIG_BRAIN", 3, 5), ("BUG_BLENDER", 1, 5), ("CAYENNE", 4, 5), ("CHARM", 1, 5),
    ("CORRUPTION", 1, 5), ("DEDICATION", 1, 3), ("FEAST", 1, 5), ("FEATHER_FALLING", 6, 10),
    ("FEROCIOUS_MANA", 1, 10), ("FOREST_PLEDGE", 3, 5), ("GREEN_THUMB", 1, 5),
    ("HARDENED_MANA", 1, 10), ("ICE_COLD", 1, 5), ("INFINITE_QUIVER", 6, 10), ("KARMA", 1, 5),
    ("LAPIDARY", 1, 5), ("MANA_STEAL", 1, 3), ("MANA_VAMPIRE", 1, 10), ("OVERLOAD", 1, 5),
    ("PALEONTOLOGIST", 1, 5), ("PESTERMINATOR", 1, 5), ("PETALFALL", 1, 5), ("PRISTINE", 1, 5),
    ("PROSPERITY", 1, 5), ("QUANTUM", 3, 5), ("QUICK_BITE", 1, 5), ("REFLECTION", 1, 5),
    ("REJUVENATE", 1, 5), ("RESPITE", 1, 5), ("SCUBA", 1, 5), ("SMALL_BRAIN", 3, 5),
    ("SMARTY_PANTS", 1, 5), ("STEALTH", 1, 5), ("STRONG_MANA", 1, 10), ("SUGAR_RUSH", 1, 3),
    ("TABASCO", 2, 3), ("TIDAL", 1, 3), ("TRANSYLVANIAN", 4, 5), ("TURBO_CACTUS", 1, 5),
    ("TURBO_CANE", 1, 5), ("TURBO_CARROT", 1, 5), ("TURBO_COCO", 1, 5), ("TURBO_MELON", 1, 5),
    ("TURBO_MOONFLOWER", 1, 5), ("TURBO_MUSHROOMS", 1, 5), ("TURBO_POTATO", 1, 5),
    ("TURBO_PUMPKIN", 1, 5), ("TURBO_ROSE", 1, 5), ("TURBO_SUNFLOWER", 1, 5),
    ("TURBO_WARTS", 1, 5), ("TURBO_WHEAT", 1, 5), ("ULTIMATE_BANK", 1, 5),
    ("ULTIMATE_BOBBIN_TIME", 3, 5), ("ULTIMATE_CHIMERA", 1, 5), ("ULTIMATE_COMBO", 1, 5),
    ("ULTIMATE_CROP_FEVER", 1, 5), ("ULTIMATE_FIRST_IMPRESSION", 1, 5), ("ULTIMATE_FLASH", 1, 5),
    ("ULTIMATE_FLOWSTATE", 1, 3), ("ULTIMATE_HABANERO_TACTICS", 4, 5),
    ("ULTIMATE_INFERNO", 1, 5), ("ULTIMATE_JERRY", 1, 5), ("ULTIMATE_LAST_STAND", 1, 5),
    ("ULTIMATE_LEGION", 1, 5), ("ULTIMATE_MISSILE", 1, 5), ("ULTIMATE_NO_PAIN_NO_GAIN", 1, 5),
    ("ULTIMATE_REFRIGERATE", 1, 5), ("ULTIMATE_REITERATE", 1, 5), ("ULTIMATE_REND", 1, 5),
    ("ULTIMATE_SOUL_EATER", 1, 5), ("ULTIMATE_SUNSET", 1, 5), ("ULTIMATE_SWARM", 1, 5),
    ("ULTIMATE_THE_ONE", 4, 5), ("ULTIMATE_WISDOM", 1, 5), ("ULTIMATE_WISE", 1, 5),
    ("VICIOUS", 3, 5),
];

/// Books of one enchantment, combined from one level up to another. Its id is
/// "QUANTUM_3_5".
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Line {
    enchantment: String,
    from: u64,
    to: u64,
}

impl Line {
    fn parse(id: &str) -> Option<Line> {
        let id = id.trim().to_uppercase();
        let (rest, to) = id.rsplit_once('_')?;
        let (enchantment, from) = rest.rsplit_once('_')?;
        let enchantment = enchantment
            .strip_prefix("ENCHANTMENT_")
            .unwrap_or(enchantment);
        let line = Line {
            enchantment: enchantment.into(),
            from: from.parse().ok()?,
            to: to.parse().ok()?,
        };
        line.is_known().then_some(line)
    }

    fn is_known(&self) -> bool {
        let known = COMBINES.iter().find(|(name, ..)| *name == self.enchantment);
        known.is_some_and(|(_, lowest, highest)| {
            *lowest <= self.from
                && self.from < self.to
                && self.to <= *highest
                && self.books() <= MAX_BOOKS
        })
    }

    /// Every line of up to [`MAX_BOOKS`] books.
    fn all() -> Vec<Line> {
        let of = |(name, lowest, highest): &(&str, u64, u64)| {
            let (name, lowest, highest) = (name.to_string(), *lowest, *highest);
            (lowest..highest).flat_map(move |from| {
                let enchantment = name.clone();
                (from + 1..=highest).map(move |to| Line {
                    enchantment: enchantment.clone(),
                    from,
                    to,
                })
            })
        };
        COMBINES
            .iter()
            .flat_map(of)
            .filter(Line::is_known)
            .collect()
    }

    fn id(&self) -> String {
        format!("{}_{}_{}", self.enchantment, self.from, self.to)
    }

    fn tag(&self, level: u64) -> String {
        format!("ENCHANTMENT_{}_{level}", self.enchantment)
    }

    fn tags(&self) -> Vec<String> {
        (self.from..=self.to).map(|level| self.tag(level)).collect()
    }

    /// Books of the lowest level in one set.
    fn books(&self) -> u64 {
        1 << (self.to - self.from).min(32)
    }

    /// Books of the lowest level that went into these.
    fn worth(&self, books: &Books) -> u64 {
        let of =
            |level: u64| books.get(&self.tag(level)).copied().unwrap_or(0) << (level - self.from);
        (self.from..=self.to).map(of).sum()
    }

    /// How many pairs of each level, from the lowest on, were combined when
    /// `bought` books of the lowest have become these. None when they don't add up.
    fn combines(&self, bought: u64, books: &Books) -> Option<Vec<u64>> {
        let of = |level: u64| books.get(&self.tag(level)).copied().unwrap_or(0);
        let mut came = bought;
        let mut pairs = Vec::new();
        for level in self.from..self.to {
            let gone = came.checked_sub(of(level)).filter(|gone| gone % 2 == 0)?;
            came = gone / 2;
            pairs.push(came);
        }
        (of(self.to) == came).then_some(pairs)
    }

    /// The lowest level with two books to combine.
    fn pair(&self, books: &Books) -> Option<u64> {
        (self.from..self.to).find(|level| books.get(&self.tag(*level)).is_some_and(|n| *n >= 2))
    }
}

/// "Quantum III to V"
fn title(names: &[String]) -> String {
    match names {
        [first, .., last] => {
            let level = last.rsplit(' ').next().unwrap_or(last);
            format!("{first} to {level}")
        }
        _ => names.join(""),
    }
}

/// Coins for the log.
fn m(coins: f64) -> String {
    format!("{:.2}M", coins / 1e6)
}

// ── Prices ──────────────────────────────────────────────────────────────────

/// What the bazaar says about a line at one refresh.
#[derive(Clone, Debug)]
struct LinePrices {
    line: Line,
    /// The bazaar's names of all levels, the lowest first. Empty when it lacks one.
    names: Vec<String>,
    /// Sell offers of the lowest level, the cheapest first.
    offers: Vec<(u64, f64)>,
    /// The highest level.
    to: MarketQuote,
    /// Its median lowest offer over 24 h.
    median: Option<f64>,
}

impl LinePrices {
    fn read(line: &Line, medians: &HashMap<String, Median>, now: u64) -> Self {
        let names: Option<Vec<String>> = line
            .tags()
            .iter()
            .map(|tag| market::display_name(tag))
            .collect();
        let to = line.tag(line.to);
        let median = market::median_ask_24h(&to).or_else(|| medians.get(&to)?.fresh(now));
        Self {
            line: line.clone(),
            names: names.unwrap_or_default(),
            offers: market::sell_offers(&line.tag(line.from)).unwrap_or_default(),
            to: market::quote_by_tag(&to).unwrap_or_default(),
            median,
        }
    }

    /// A new best offer for the high book. None when nobody sells one.
    fn offer_now(&self) -> Option<f64> {
        (self.to.best_ask > 0.1).then_some(self.to.best_ask - 0.1)
    }

    /// What the high book brings before tax: the lower of a new best offer now
    /// and the usual one of the last day. A peak of an hour is no price. None
    /// while one of them is unknown.
    fn sells_at(&self) -> Option<f64> {
        Some(self.offer_now()?.min(self.median?))
    }

    /// The price of `count` books, one offer after the other.
    fn cost(&self, count: u64) -> Option<f64> {
        let (mut left, mut coins) = (count, 0.0);
        for (units, price) in &self.offers {
            let take = left.min(*units);
            coins += take as f64 * price;
            left -= take;
            if left == 0 {
                return Some(coins);
            }
        }
        None
    }
}

/// All lines at one refresh.
#[derive(Clone, Debug, Default)]
struct Prices {
    at: u64,
    lines: Vec<LinePrices>,
}

impl Prices {
    fn of(&self, line: &Line, now: u64) -> Option<&LinePrices> {
        (now.saturating_sub(self.at) <= MAX_QUOTE_AGE)
            .then(|| self.lines.iter().find(|p| p.line == *line))?
    }
}

/// Coflnet's answer to the usual offer of a product.
#[derive(Clone, Copy, Debug, Default)]
struct Median {
    tried: u64,
    at: u64,
    price: Option<f64>,
}

impl Median {
    fn fresh(&self, now: u64) -> Option<f64> {
        self.price
            .filter(|_| now.saturating_sub(self.at) <= MEDIAN_AGE)
    }
}

/// What a set of a line would bring, and everything that speaks against it.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    line: Line,
    names: Vec<String>,
    /// Books, their price now, and with the bazaar's 4% on top.
    books: u64,
    cost: f64,
    cost_most: f64,
    sells_at: f64,
    /// After tax.
    net: f64,
    /// Sales per hour of the high book.
    sales: f64,
    against: Vec<String>,
    /// Only the usual price of the last day is missing.
    asks_median: bool,
}

impl Look {
    /// What it earns over other goods in the slot of its offer.
    fn worth(&self) -> f64 {
        self.net - SLOT_HOUR * BUYERS_FIRST / self.sales.max(0.01)
    }

    fn text(&self) -> String {
        format!(
            "{}: {} for {}, sells at {}, net {:+.2}M ({:+.0}%), {:.1} sales an hour",
            title(&self.names),
            self.books,
            m(self.cost),
            m(self.sells_at),
            self.net / 1e6,
            self.net / self.cost.max(1.0) * 100.0,
            self.sales
        )
    }
}

/// Most coins a set may cost, so that it still brings [`MIN_RETURN`].
fn ceiling(sells_at: f64, tax_percent: f64, max_coins: f64) -> f64 {
    (sells_at * (1.0 - tax_percent / 100.0) / MIN_RETURN).min(max_coins)
}

/// Rule of the study, section 5. `for_profit`: it has to beat other goods too.
fn judge(p: &LinePrices, max_coins: f64, tax_percent: f64, for_profit: bool) -> Look {
    let books = p.line.books();
    let mut look = Look {
        line: p.line.clone(),
        names: p.names.clone(),
        books,
        cost: p.cost(books).unwrap_or(0.0),
        cost_most: 0.0,
        // Without the median this is the best it can be.
        sells_at: p.sells_at().or_else(|| p.offer_now()).unwrap_or(0.0),
        net: 0.0,
        sales: p.to.instabuys_per_hour(),
        against: Vec::new(),
        asks_median: false,
    };
    if p.names.is_empty() || !p.names.iter().all(|name| pages::titles_fit(name)) {
        look.against
            .push("the bazaar's names of its books are unknown or too long".to_string());
        look.names = vec![p.line.id()];
        return look;
    }
    let on_offer: u64 = p.offers.iter().map(|(units, _)| units).sum();
    if (on_offer as f64) < MIN_ON_OFFER * books as f64 || look.cost <= 0.0 {
        look.against
            .push(format!("only {on_offer} books on offer for {books}"));
        return look;
    }
    look.cost_most = look.cost * TOLERANCE;
    let mut against = Vec::new();
    if look.sales < MIN_SALES_PER_HOUR {
        against.push(format!("only {:.1} sales an hour", look.sales));
    }
    if look.cost_most > max_coins {
        against.push(format!(
            "costs up to {}, book_max_set_coins is {}",
            m(look.cost_most),
            m(max_coins)
        ));
    }
    look.net = look.sells_at * (1.0 - tax_percent / 100.0) - look.cost;
    if look.cost_most > ceiling(look.sells_at, tax_percent, f64::MAX) {
        let percent = (MIN_RETURN - 1.0) * 100.0;
        against.push(format!(
            "leaves less than {percent:.0}% over {}",
            m(look.cost_most)
        ));
    } else if for_profit && look.worth() <= 0.0 {
        against.push("its order slot earns more with other goods".to_string());
    }
    if p.median.is_none() {
        look.asks_median = against.is_empty();
        against.push("its usual price of the last 24 h is unknown".to_string());
    }
    look.against = against;
    look
}

// ── Memory ──────────────────────────────────────────────────────────────────

/// A click on "Buy only one!" that went out, or was about to, and isn't settled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Buying {
    at: u64,
    /// Books of the lowest level in the inventory before, and all others.
    before: Books,
    /// The price on the button.
    price: f64,
    /// What the bazaar said in chat.
    #[serde(default)]
    paid: Option<f64>,
}

/// One set, from the first book to the hand-over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Set {
    /// Unix seconds of its start.
    id: u64,
    line: Line,
    names: Vec<String>,
    need: u64,
    #[serde(default)]
    bought: u64,
    #[serde(default)]
    paid: f64,
    /// Pairs combined and booked, see [`Line::combines`].
    #[serde(default)]
    combined: Vec<u64>,
    #[serde(default)]
    buying: Option<Buying>,
    /// Not before this time, after a visit that led nowhere.
    #[serde(default)]
    next_try: u64,
    /// Such visits in a row.
    #[serde(default)]
    tries: u32,
    /// Books are missing since, and visits of the anvil for them.
    #[serde(default)]
    missing: Option<u64>,
    #[serde(default)]
    rescues: u32,
    /// Why the set is to be given up.
    #[serde(default)]
    over: Option<String>,
}

impl Set {
    fn name(&self, level: u64) -> &str {
        self.names
            .get((level - self.line.from) as usize)
            .map_or("", String::as_str)
    }

    /// Pairs combined of all levels.
    fn combines(&self) -> u64 {
        self.combined.iter().sum()
    }

    fn made(&self) -> bool {
        self.combines() + 1 >= self.need
    }
}

/// Books handed over to the sell offers: the high one, or what was left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Unsold {
    id: u64,
    enchantment: String,
    names: Vec<String>,
    /// The set was made.
    made: bool,
    units: u64,
    cost: f64,
    at: u64,
    #[serde(default)]
    sold: u64,
    #[serde(default)]
    got: f64,
}

/// A purchase whose book didn't come as long as its set waited for it: the click
/// went out right before the connection broke, or the stash has it. Should it turn up
/// after all, the bazaar's ledger has to learn of it, or the lister takes all books of
/// its kind for the player's own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Late {
    /// Its set.
    set: u64,
    enchantment: String,
    tag: String,
    name: String,
    /// What the bazaar said, else the price on the page.
    price: f64,
    /// The bazaar said that it was bought, so the cost of the set has it.
    paid: bool,
    at: u64,
}

/// All that survives a restart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// The settings at the last look, see [`Settings::text`].
    settings: String,
    set: Option<Set>,
    unsold: Vec<Unsold>,
    /// When the sets of the last 24 h were started.
    starts: Vec<u64>,
    /// Sets made so far.
    made: u64,
    /// The set of mode `one` was started.
    one_used: bool,
    /// Looks at the pages in mode `probe`, and when one matched what the bot
    /// expects (0 = never).
    buy_probes: u32,
    anvil_probes: u32,
    buy_page: u64,
    anvil: u64,
    /// Without a visit in between that ended well.
    surprises: u32,
    halted: Option<String>,
    /// Visits in a row that never began or gave way.
    gave_way: u32,
    /// No look at a page before this time.
    next_look: u64,
    late: Vec<Late>,
    /// Line id -> until when it rests.
    rest: BTreeMap<String, u64>,
}

impl Memory {
    /// What a mode comes to: halted, or with its work done, it only logs.
    fn mode(&self, set: Mode) -> Mode {
        let idle = self.halted.is_some()
            || (set == Mode::One && self.one_used)
            || (set == Mode::Probe && self.next_probe().is_none());
        if idle && set != Mode::Off {
            Mode::Log
        } else {
            set
        }
    }

    fn next_probe(&self) -> Option<Page> {
        if self.buy_page == 0 && self.buy_probes < MAX_PROBES {
            Some(Page::Buy)
        } else {
            (self.anvil == 0 && self.anvil_probes < MAX_PROBES).then_some(Page::Anvil)
        }
    }

    fn open_sets(&self) -> usize {
        self.unsold.len() + usize::from(self.set.is_some())
    }
}

/// A page that mode `probe` looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Buy,
    Anvil,
}

// ── What to do next ─────────────────────────────────────────────────────────

/// Everything a decision looks at.
#[derive(Clone, Debug, Default)]
struct World {
    now: u64,
    mode: Mode,
    /// The mode in the config allows purchases.
    buys: bool,
    /// The bot has nothing else to do, and no AH buy is likely.
    ready: bool,
    /// Bazaar flips are on, and the day's limit leaves room.
    can_buy: bool,
    /// Seconds until the next rest break.
    session_left: u64,
    free_slots: u8,
    purse: f64,
    max_open: usize,
    max_per_day: usize,
    max_coins: f64,
    tax: f64,
    /// None until the inventory has loaded.
    books: Option<Books>,
    /// Sorted, the best first.
    looks: Vec<Look>,
    /// Of the running set's line: what the high book sells at, and the price of
    /// the cheapest low one. None without fresh prices.
    now_at: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Nothing(&'static str),
    Probe(Page),
    Start(Look),
    /// This many books are missing.
    Buy(u64),
    /// Two books of this level.
    Combine(u64),
    Rescue,
    HandOver,
    GiveUp(String),
    /// The same, because this many books of the lowest level are gone.
    Lost(u64),
}

fn next_step(mem: &Memory, w: &World) -> Step {
    if let Some(set) = &mem.set {
        return set_step(set, mem, w);
    }
    // Without its inventory the bot isn't on SkyBlock yet.
    if !w.ready || w.books.is_none() || w.session_left < VISIT_NEEDS {
        return Step::Nothing("the bot is busy");
    }
    match w.mode {
        Mode::Off | Mode::Log => Step::Nothing("only logging"),
        Mode::Probe if w.now < mem.next_look => Step::Nothing("the last look led nowhere"),
        Mode::Probe => mem
            .next_probe()
            .map_or(Step::Nothing("the pages were read"), Step::Probe),
        Mode::One | Mode::On => start_step(mem, w),
    }
}

fn start_step(mem: &Memory, w: &World) -> Step {
    if mem.buy_page == 0 || mem.anvil == 0 {
        return Step::Nothing("the pages were never read: book_combine = \"probe\" first");
    }
    if mem.open_sets() >= w.max_open {
        return Step::Nothing("book_max_open_sets is reached");
    }
    if mem.starts.len() >= w.max_per_day {
        return Step::Nothing("book_max_per_day is reached");
    }
    if !w.can_buy {
        return Step::Nothing("the bazaar is off or its daily limit is near");
    }
    if w.session_left < START_NEEDS {
        return Step::Nothing("a break is near");
    }
    let Some(look) = w.looks.iter().find(|look| look.against.is_empty()) else {
        return Step::Nothing("no line is worth it");
    };
    if u64::from(w.free_slots) < look.books + u64::from(BAZAAR_BUY_MIN_FREE_SLOTS) {
        return Step::Nothing("too few free inventory slots");
    }
    if w.purse < 2.0 * look.cost_most {
        return Step::Nothing("the purse is too small");
    }
    Step::Start(look.clone())
}

fn set_step(set: &Set, mem: &Memory, w: &World) -> Step {
    let Some(books) = &w.books else {
        return Step::Nothing("the inventory is unknown");
    };
    // Counted first, whatever else is to happen.
    if set.buying.is_some() {
        return Step::Nothing("the last purchase isn't settled");
    }
    if set.made() {
        return Step::HandOver;
    }
    if w.mode == Mode::Off {
        return Step::GiveUp("book_combine is off".to_string());
    }
    let waits_long = w.now.saturating_sub(set.id) > SET_MAX;
    if waits_long && (mem.halted.is_some() || set.bought < set.need || w.now_at.is_none()) {
        return Step::GiveUp("it took too long".to_string());
    }
    if mem.halted.is_some() {
        return Step::Nothing("halted");
    }
    let here = set.line.worth(books);
    if here < set.bought {
        if set.rescues >= MAX_RESCUES {
            return Step::Lost(set.bought - here);
        }
        let waited = set
            .missing
            .is_some_and(|since| w.now.saturating_sub(since) >= MISSING_AFTER);
        let goes = waited && w.ready && w.now >= set.next_try && w.session_left >= VISIT_NEEDS;
        return if goes {
            Step::Rescue
        } else {
            Step::Nothing("books are missing")
        };
    }
    if here > set.bought {
        return Step::GiveUp("more such books than it bought".to_string());
    }
    if let Some(why) = &set.over {
        return Step::GiveUp(why.clone());
    }
    if set.tries >= MAX_TRIES {
        return Step::GiveUp(format!("{MAX_TRIES} visits in a row led nowhere"));
    }
    if mem.gave_way >= MAX_GAVE_WAY {
        return Step::GiveUp(format!("{MAX_GAVE_WAY} visits in a row were cut off"));
    }
    let missing = set.need.saturating_sub(set.bought);
    if missing > 0 && !w.buys {
        return Step::GiveUp("book_combine allows no more purchases".to_string());
    }
    if !w.ready || w.now < set.next_try || w.session_left < VISIT_NEEDS {
        return Step::Nothing("the bot is busy");
    }
    let Some((sells_at, low)) = w.now_at else {
        return Step::Nothing("no current prices");
    };
    if missing > 0 {
        let cost = set.paid + low * missing as f64;
        if cost > ceiling(sells_at, w.tax, w.max_coins) {
            return Step::GiveUp(format!(
                "too dear by now: {} for a set that sells at {}",
                m(cost),
                m(sells_at)
            ));
        }
        if !w.can_buy {
            return Step::Nothing("the bazaar is off or its daily limit is near");
        }
        if u64::from(w.free_slots) < missing + u64::from(FREE_SLOTS) - 1 {
            return Step::Nothing("too few free inventory slots");
        }
        return Step::Buy(missing);
    }
    // The last look at the price. The books themselves may have fallen as much:
    // then the set is still the better sale.
    let keep = 1.0 - w.tax / 100.0;
    let brings = sells_at * keep;
    if set.combines() == 0
        && brings < MIN_RETURN_LATER * set.paid
        && brings < low * keep * set.need as f64
    {
        return Step::GiveUp(format!(
            "{} by now, the books cost {}",
            m(sells_at),
            m(set.paid)
        ));
    }
    if w.free_slots < 1 {
        return Step::Nothing("too few free inventory slots");
    }
    match set.line.pair(books) {
        Some(level) => Step::Combine(level),
        None => Step::GiveUp("no two equal books are left".to_string()),
    }
}

/// What the click on "Buy only one!" did, by the books in the inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settled {
    /// Not clear yet.
    Open,
    Bought,
    Nothing,
}

fn settle(buying: &Buying, tag: &str, books: &Books, sight: Sight) -> Settled {
    let of = |books: &Books| books.get(tag).copied().unwrap_or(0);
    match (of(books) > of(&buying.before), buying.paid) {
        (true, Some(_)) => Settled::Bought,
        // The chat line comes some ms before or after the book.
        (true, None) if sight != Sight::Visit => Settled::Bought,
        (false, None) if sight == Sight::Fresh => Settled::Nothing,
        _ => Settled::Open,
    }
}

/// How much the books in the inventory say about a purchase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sight {
    /// Its visit still runs.
    Visit,
    /// The visit is over. The server may not have shown the inventory since: the bot
    /// keeps the old one through a disconnect.
    Old,
    /// The server has shown it since, long enough after the visit.
    Fresh,
}

/// Books in the inventory that a purchase of `wanted` doesn't explain.
fn wrong_books(before: &Books, now: &Books, wanted: &str) -> Vec<String> {
    now.iter()
        .filter(|(id, n)| *id != wanted && **n > before.get(*id).copied().unwrap_or(0))
        .map(|(id, _)| id.clone())
        .collect()
}

// ── The engine ──────────────────────────────────────────────────────────────

/// What a visit of the pages is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Open the "Instant Buy" page of this book, read it, close it.
    LookAtPrice {
        name: String,
    },
    /// Open the anvil, read it, close it.
    LookAtAnvil,
    /// Buy this many, one after the other.
    Buy {
        name: String,
        want: u64,
    },
    Combine(Pair),
    /// Take these books out of the anvil.
    Rescue(Vec<String>),
}

/// How a visit ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// It did what it was for, or as much as it was allowed to.
    Fine,
    /// Dropped from the queue, or its permit was too old.
    NotRun,
    /// An AH buy or a break came first.
    GaveWay,
    /// A window didn't open or fill, or closed.
    NoPage(String),
    /// A window differs from what the bot expects. Nothing was clicked in it.
    Refused(String),
    /// A click without its proof, or with another answer.
    Odd(String),
    /// Something that another visit would only find again: it halts at once.
    Hopeless(String),
}

struct Visit {
    id: u64,
    plan: Plan,
    /// When it was queued, then when it began.
    since: u64,
    runs: bool,
}

/// What a tick reads from the bot.
#[derive(Clone, Default)]
struct Facts {
    now: u64,
    settings: Settings,
    ready: bool,
    can_buy: bool,
    session_left: u64,
    free_slots: u8,
    purse: f64,
    books: Option<Books>,
    /// When the server showed them, 0 = never.
    books_at: u64,
    orders: Vec<TrackedBazaarOrder>,
    ledger: Ledger,
    tax: f64,
    prices: Arc<Prices>,
}

/// What has to be done without the engine's lock.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    Visit(u64),
    /// Give the book to the seller of the bazaar.
    Sell {
        name: String,
        tag: String,
        price: f64,
    },
    /// A book was bought. The ledger may not hold more than `held` after it.
    BookBuy {
        name: String,
        held: u64,
        price: f64,
    },
    BookCombine {
        job: u64,
        low: String,
        high: String,
    },
}

#[derive(Default)]
struct Engine {
    mem: Memory,
    /// Settings, prices and tax of the last tick.
    settings: Settings,
    prices: Arc<Prices>,
    tax: f64,
    /// The books in the inventory at the last tick.
    books: Option<Books>,
    visit: Option<Visit>,
    visits: u64,
    /// When the last visit ended.
    ended: u64,
    lease: Option<Instant>,
    /// The last "WOULD BUY" and the last reason why nothing is bought.
    logged: (u64, u64),
    /// Work for [`with_engine`].
    acts: Vec<Act>,
    odd_pages: Vec<(String, String)>,
    /// Number of the last state handed over to be written.
    seq: u64,
}

impl Engine {
    fn tick(&mut self, f: &Facts) {
        let now = f.now;
        self.lease = Some(Instant::now() + LEASE);
        self.new_settings(&f.settings);
        self.prices = f.prices.clone();
        self.tax = f.tax;
        self.books.clone_from(&f.books);
        self.mem.starts.retain(|at| now.saturating_sub(*at) < DAY);
        self.mem.rest.retain(|_, until| *until > now);
        self.mem
            .late
            .retain(|late| now.saturating_sub(late.at) < LATE_MAX);
        self.close_old(f);
        if self
            .visit
            .as_ref()
            .is_some_and(|v| now.saturating_sub(v.since) > VISIT_MAX)
        {
            warn!("[Books] No answer from a visit for {VISIT_MAX} s");
            let id = self.visit.as_ref().map_or(0, |v| v.id);
            self.visit_over(id, End::NotRun, now);
        }
        // While a visit runs it counts by itself, and right after it the inventory
        // may still show less.
        if self.visit.is_some() || now.saturating_sub(self.ended) < SETTLE_AFTER {
            return;
        }
        if let Some(books) = &f.books {
            let set = self.mem.set.as_ref();
            let clicked = set.and_then(|set| Some(set.buying.as_ref()?.at));
            let sight = match clicked.unwrap_or(0).max(self.ended) + SETTLE_AFTER <= f.books_at {
                true => Sight::Fresh,
                false => Sight::Old,
            };
            self.settle_buy(books, sight, now);
            self.note_late(books, &f.ledger, now);
            self.count(books, now);
        }
        let w = self.world(f);
        let step = next_step(&self.mem, &w);
        self.log(&step, &w);
        self.carry_out(step, &w);
    }

    fn new_settings(&mut self, s: &Settings) {
        self.settings = s.clone();
        let text = s.text();
        if self.mem.settings == text {
            return;
        }
        let word = s.mode.word();
        info!(
            "[Books] book_combine is \"{word}\", {} lines",
            s.lines.len()
        );
        let mem = &mut self.mem;
        if mem.settings.split('|').next() != Some(word) {
            mem.one_used = false;
            (mem.buy_probes, mem.anvil_probes) = (0, 0);
            (mem.gave_way, mem.next_look) = (0, 0);
            if s.mode == Mode::Probe {
                (mem.buy_page, mem.anvil) = (0, 0);
            }
        }
        // A halt from before the first look is about an unreadable file.
        if !mem.settings.is_empty() {
            mem.halted = None;
            mem.surprises = 0;
        }
        mem.settings = text;
        if let Some(set) = &mut mem.set {
            set.tries = 0;
        }
    }

    fn world(&self, f: &Facts) -> World {
        let mode = self.mem.mode(f.settings.mode);
        let mut looks: Vec<Look> = Vec::new();
        if self.mem.set.is_none() && f.settings.mode != Mode::Off && f.prices.of_age(f.now) {
            for p in &f.prices.lines {
                let mut look = judge(p, f.settings.max_coins, f.tax, f.settings.mode != Mode::One);
                if let Some(why) = self.taken(&look, f) {
                    look.against.push(why);
                    look.asks_median = false;
                }
                looks.push(look);
            }
            // Lines with nothing against them, then those with the least.
            looks.sort_by(|a, b| {
                a.against
                    .len()
                    .cmp(&b.against.len())
                    .then(b.worth().total_cmp(&a.worth()))
            });
        }
        let now_at = self
            .mem
            .set
            .as_ref()
            .and_then(|set| self.now_at(set, f.now));
        World {
            now: f.now,
            mode,
            buys: f.settings.mode.buys(),
            ready: f.ready,
            can_buy: f.can_buy,
            session_left: f.session_left,
            free_slots: f.free_slots,
            purse: f.purse,
            max_open: f.settings.max_open,
            max_per_day: f.settings.max_per_day,
            max_coins: f.settings.max_coins,
            tax: f.tax,
            books: f.books.clone(),
            looks,
            now_at,
        }
    }

    /// See [`World::now_at`].
    fn now_at(&self, set: &Set, now: u64) -> Option<(f64, f64)> {
        let p = self.prices.of(&set.line, now)?;
        // Once all books are bought an unknown median must not stop the combines.
        let all_bought = set.bought >= set.need;
        let sells_at = p
            .sells_at()
            .or_else(|| p.offer_now().filter(|_| all_bought))?;
        Some((sells_at, p.offers.first()?.1))
    }

    /// Why no set of this line may start although its prices are right: books of
    /// this enchantment are around, and a set must be countable.
    fn taken(&self, look: &Look, f: &Facts) -> Option<String> {
        let line = &look.line;
        if self.mem.rest.contains_key(&line.id()) {
            return Some("rests after a set that failed".to_string());
        }
        if self
            .mem
            .unsold
            .iter()
            .any(|u| u.enchantment == line.enchantment)
        {
            return Some("one of its sets isn't sold yet".to_string());
        }
        if f.books.as_ref().is_some_and(|books| line.worth(books) > 0) {
            return Some("such books lie in the inventory already".to_string());
        }
        look.names.iter().find_map(|name| {
            let key = item_key(name);
            if f.ledger.held_units(name) > 0 {
                Some(format!("the bot holds {name} already"))
            } else {
                let ordered = f.orders.iter().any(|o| item_key(&o.item_name) == key);
                ordered.then(|| format!("there is an order for {name}"))
            }
        })
    }

    fn log(&mut self, step: &Step, w: &World) {
        if w.mode == Mode::Off || self.mem.set.is_some() || matches!(step, Step::Start(_)) {
            return;
        }
        let good = w.looks.iter().find(|look| look.against.is_empty());
        if let Some(look) = good.filter(|_| w.now.saturating_sub(self.logged.0) >= LOG_EVERY) {
            self.logged.0 = w.now;
            let not = match step {
                Step::Nothing(why) if matches!(w.mode, Mode::One | Mode::On) => {
                    format!(" (not now: {why})")
                }
                _ => String::new(),
            };
            info!("[Books] WOULD BUY {}{not}", look.text());
        }
        if good.is_none()
            && !w.looks.is_empty()
            && w.now.saturating_sub(self.logged.1) >= REASON_EVERY
        {
            self.logged.1 = w.now;
            for look in w.looks.iter().take(3) {
                info!(
                    "[Books] Not worth it, {}: {}",
                    look.text(),
                    look.against.join(", ")
                );
            }
        }
    }

    fn carry_out(&mut self, step: Step, w: &World) {
        let now = w.now;
        match step {
            Step::Nothing(_) => {}
            Step::Probe(Page::Buy) => {
                // The product only has to be one the bot knows, the best line's.
                let name = w
                    .looks
                    .iter()
                    .find(|look| look.names.len() > 1)
                    .map(|look| look.names[0].clone());
                if let Some(name) = name {
                    self.mem.buy_probes += 1;
                    self.send(Plan::LookAtPrice { name }, now);
                }
            }
            Step::Probe(Page::Anvil) => {
                self.mem.anvil_probes += 1;
                self.send(Plan::LookAtAnvil, now);
            }
            Step::Start(look) => {
                info!(
                    "[Books] SET {now} START {}, at most {}",
                    look.text(),
                    m(ceiling(look.sells_at, w.tax, w.max_coins))
                );
                self.mem.starts.push(now);
                self.mem.gave_way = 0;
                self.mem.one_used |= w.mode == Mode::One;
                let set = Set {
                    id: now,
                    need: look.books,
                    line: look.line,
                    names: look.names,
                    bought: 0,
                    paid: 0.0,
                    combined: Vec::new(),
                    buying: None,
                    next_try: 0,
                    tries: 0,
                    missing: None,
                    rescues: 0,
                    over: None,
                };
                let plan = Plan::Buy {
                    name: set.name(set.line.from).to_string(),
                    want: set.need,
                };
                self.mem.set = Some(set);
                self.send(plan, now);
            }
            Step::Buy(want) => {
                let Some(set) = &self.mem.set else { return };
                self.send(
                    Plan::Buy {
                        name: set.name(set.line.from).to_string(),
                        want,
                    },
                    now,
                );
            }
            Step::Combine(level) => {
                let Some(set) = &self.mem.set else { return };
                let pair = Pair {
                    low: set.line.tag(level),
                    high: set.line.tag(level + 1),
                };
                self.send(Plan::Combine(pair), now);
            }
            Step::Rescue => {
                let Some(set) = &mut self.mem.set else { return };
                set.rescues += 1;
                warn!(
                    "[Books] SET {}: books are missing, looking into the anvil",
                    set.id
                );
                let tags = set.line.tags();
                self.send(Plan::Rescue(tags), now);
            }
            Step::HandOver => self.hand_over(w),
            Step::GiveUp(why) => self.give_up(&why, w),
            Step::Lost(n) => {
                // The next set might lose its books the same way.
                let set = self.mem.set.as_ref();
                let name = set.map_or("", |set| set.name(set.line.from)).to_string();
                self.halt(&format!("books worth {n} {name} are gone"));
                self.give_up("its books are gone", w);
            }
        }
    }

    fn send(&mut self, plan: Plan, now: u64) {
        self.visits += 1;
        self.visit = Some(Visit {
            id: self.visits,
            plan,
            since: now,
            runs: false,
        });
        self.acts.push(Act::Visit(self.visits));
    }

    /// The high book is there: the normal seller takes it from here.
    fn hand_over(&mut self, w: &World) {
        let Some(set) = self.mem.set.take() else {
            return;
        };
        let (tag, name) = (set.line.tag(set.line.to), set.name(set.line.to).to_string());
        info!(
            "[Books] SET {} MADE {name} for {} in {} s, to be sold",
            set.id,
            m(set.paid),
            w.now.saturating_sub(set.id)
        );
        let price = self
            .prices
            .of(&set.line, w.now)
            .map(|p| p.to.best_ask - 0.1)
            .filter(|p| *p > 0.0);
        if let Some(price) = price {
            self.acts.push(Act::Sell {
                name: name.clone(),
                tag,
                price,
            });
        }
        self.mem.unsold.push(Unsold {
            id: set.id,
            enchantment: set.line.enchantment,
            names: vec![name],
            made: true,
            units: 1,
            cost: set.paid,
            at: w.now,
            sold: 0,
            got: 0.0,
        });
        self.mem.made += 1;
    }

    /// What was bought is no longer reserved: the lister of the bazaar's
    /// leftovers offers it, never far under its cost.
    fn give_up(&mut self, why: &str, w: &World) {
        let Some(set) = self.mem.set.take() else {
            return;
        };
        let here = w.books.as_ref().map(|books| set.line.worth(books));
        let gone = set.bought.saturating_sub(here.unwrap_or(set.bought));
        let look = match gone {
            0 => String::new(),
            _ => format!(
                ". Books worth {gone} {} are NOT in the inventory: look into /av and the stash",
                set.name(set.line.from)
            ),
        };
        warn!(
            "[Books] SET {} GIVEN UP with {} of {} books ({}): {why}{look}",
            set.id,
            set.bought,
            set.need,
            m(set.paid)
        );
        self.mem.rest.insert(set.line.id(), w.now + LINE_REST);
        if set.bought == 0 {
            return;
        }
        let units: u64 = set
            .line
            .tags()
            .iter()
            .filter_map(|tag| w.books.as_ref()?.get(tag))
            .sum();
        self.mem.unsold.push(Unsold {
            id: set.id,
            enchantment: set.line.enchantment,
            names: set.names,
            made: false,
            units: units.max(1),
            cost: set.paid,
            at: w.now,
            sold: 0,
            got: 0.0,
        });
    }

    /// Compare the inventory with the purchase that is still open.
    fn settle_buy(&mut self, books: &Books, sight: Sight, now: u64) -> Settled {
        let Some(set) = &mut self.mem.set else {
            return Settled::Nothing;
        };
        let Some(buying) = &set.buying else {
            return Settled::Nothing;
        };
        let tag = set.line.tag(set.line.from);
        let name = set.name(set.line.from).to_string();
        let coins = buying.paid.unwrap_or(buying.price);
        let settled = settle(buying, &tag, books, sight);
        let late = Late {
            set: set.id,
            enchantment: set.line.enchantment.clone(),
            tag: tag.clone(),
            name: name.clone(),
            price: coins,
            paid: buying.paid.is_some(),
            at: now,
        };
        match settled {
            Settled::Bought => {
                set.bought += 1;
                set.paid += coins;
                set.buying = None;
                set.tries = 0;
                self.mem.gave_way = 0;
                info!(
                    "[Books] SET {} BOUGHT {}/{} {name} for {coins:.0} coins, {} so far",
                    set.id,
                    set.bought,
                    set.need,
                    m(set.paid)
                );
                let held = books.get(&tag).copied().unwrap_or(0);
                self.acts.push(Act::BookBuy {
                    name,
                    held,
                    price: coins,
                });
            }
            Settled::Nothing => {
                info!("[Books] SET {}: the last click bought nothing", set.id);
                set.buying = None;
                self.mem.late.push(late);
            }
            Settled::Open
                if sight == Sight::Fresh && now.saturating_sub(buying.at) > LOST_AFTER =>
            {
                // Paid for, but it never came: nothing to look for in the anvil.
                set.bought += 1;
                set.paid += coins;
                set.rescues = MAX_RESCUES;
                set.buying = None;
                self.mem.late.push(late);
            }
            Settled::Open => {}
        }
        settled
    }

    /// Take in the books of purchases that were counted out, see [`Late`].
    fn note_late(&mut self, books: &Books, ledger: &Ledger, now: u64) {
        let of = |tag: &str| books.get(tag).copied().unwrap_or(0);
        if let Some(set) = &mut self.mem.set {
            let tag = set.line.tag(set.line.from);
            let more = set.line.worth(books).saturating_sub(set.bought);
            let known = self.mem.late.iter().filter(|late| late.tag == tag).count() as u64;
            // A purchase that is still open explains one as well. More than all of
            // them together would be somebody else's.
            if set.buying.is_some() || more == 0 || more > known {
                return;
            }
            let name = set.name(set.line.from).to_string();
            for i in (1..=more).rev() {
                let Some(at) = self.mem.late.iter().position(|late| late.tag == tag) else {
                    return;
                };
                let late = self.mem.late.remove(at);
                set.bought += 1;
                set.paid += late.price;
                info!(
                    "[Books] SET {} BOUGHT {}/{} {name} for {:.0} coins, {} so far (it came late)",
                    set.id,
                    set.bought,
                    set.need,
                    late.price,
                    m(set.paid)
                );
                self.acts.push(Act::BookBuy {
                    name: name.clone(),
                    held: of(&tag).saturating_sub(i - 1),
                    price: late.price,
                });
            }
            return;
        }
        // Its set is gone. One at a time, the next tick has the new ledger.
        let came = |late: &Late| of(&late.tag) > ledger.held_units(&late.name);
        let Some(at) = self.mem.late.iter().position(came) else {
            return;
        };
        let late = self.mem.late.remove(at);
        info!(
            "[Books] SET {}: a {} for {:.0} coins came late, it goes to the sell offers",
            late.set, late.name, late.price
        );
        self.acts.push(Act::BookBuy {
            held: ledger.held_units(&late.name) + 1,
            name: late.name.clone(),
            price: late.price,
        });
        let cost = if late.paid { 0.0 } else { late.price };
        match self.mem.unsold.iter_mut().find(|u| u.id == late.set) {
            Some(u) => {
                u.units += 1;
                u.cost += cost;
            }
            None => self.mem.unsold.push(Unsold {
                id: late.set,
                enchantment: late.enchantment,
                names: vec![late.name],
                made: false,
                units: 1,
                cost,
                at: now,
                sold: 0,
                got: 0.0,
            }),
        }
    }

    /// Book the combines that the books in the inventory show, and notice books
    /// that are gone, for [`Step::Rescue`].
    fn count(&mut self, books: &Books, now: u64) {
        let Some(set) = self.mem.set.as_mut().filter(|set| set.buying.is_none()) else {
            return;
        };
        let Some(pairs) = set.line.combines(set.bought, books) else {
            if set.line.worth(books) < set.bought {
                set.missing.get_or_insert(now);
            }
            return;
        };
        set.missing = None;
        set.combined.resize(pairs.len(), 0);
        for (i, pairs) in pairs.into_iter().enumerate() {
            while set.combined[i] < pairs {
                let (low, high) = (set.names.get(i), set.names.get(i + 1));
                let (low, high) = (
                    low.cloned().unwrap_or_default(),
                    high.cloned().unwrap_or_default(),
                );
                // A number of its own for each combine of each set: a set has at
                // most three levels to climb and four pairs of one, and its id is a
                // time in seconds.
                let job = set.id * 32 + i as u64 * 8 + set.combined[i];
                set.combined[i] += 1;
                (set.tries, set.rescues) = (0, 0);
                self.mem.gave_way = 0;
                info!(
                    "[Books] SET {} COMBINED two {low} into {high} ({} of {})",
                    set.id,
                    set.combines(),
                    set.need - 1
                );
                self.acts.push(Act::BookCombine { job, low, high });
            }
        }
    }

    /// Sets that are sold or that nobody will ever buy.
    fn close_old(&mut self, f: &Facts) {
        self.mem.unsold.retain(|u| {
            let old = f.now.saturating_sub(u.at) > UNSOLD_MAX;
            if old {
                warn!(
                    "[Books] SET {}: {} not sold in 3 days, no longer counted",
                    u.id,
                    u.names.join(", ")
                );
            }
            !old && u.sold < u.units
        });
    }

    fn note_sale(&mut self, item: &str, count: u64, coins: f64, now: u64) {
        let key = item_key(item);
        let Some(u) = self
            .mem
            .unsold
            .iter_mut()
            .find(|u| u.names.iter().any(|n| item_key(n) == key))
        else {
            return;
        };
        u.sold += count;
        u.got += coins;
        let what = if u.made { "SOLD" } else { "PARTS SOLD" };
        info!(
            "[Books] SET {} {what} {count}x {} for {coins:.0} coins after {:.1} h: {} of {} units, cost {}, profit {:+.2}M",
            u.id,
            item.trim(),
            now.saturating_sub(u.at) as f64 / 3600.0,
            u.sold,
            u.units,
            m(u.cost),
            (u.got - u.cost) / 1e6
        );
    }

    fn surprise(&mut self, why: &str) {
        // A halt has said it already.
        if self.mem.halted.is_some() {
            return;
        }
        self.mem.surprises += 1;
        let n = self.mem.surprises;
        if n >= SURPRISES_TO_HALT {
            self.halt(&format!("{n} surprises in a row, the last: {why}"));
        } else {
            warn!("[Books] SURPRISE {n} of {SURPRISES_TO_HALT}: {why}");
        }
    }

    fn halt(&mut self, why: &str) {
        if self.mem.halted.is_none() {
            warn!("[Books] HALTED until a book_ setting is changed: {why}");
            self.mem.halted = Some(why.to_string());
        }
    }

    // For the visit.

    fn permit(&mut self, id: u64, now: u64) -> Option<Plan> {
        let halted = self.mem.halted.is_some();
        let mode = self.settings.mode;
        let v = self.visit.as_mut().filter(|v| v.id == id && !v.runs)?;
        let allowed = mode.buys() || !matches!(v.plan, Plan::Buy { .. });
        if halted || mode == Mode::Off || !allowed || now.saturating_sub(v.since) > PERMIT_SECS {
            return None;
        }
        (v.runs, v.since) = (true, now);
        Some(v.plan.clone())
    }

    fn runs(&self, id: u64) -> Option<&Plan> {
        self.visit
            .as_ref()
            .filter(|v| v.id == id && v.runs)
            .map(|v| &v.plan)
    }

    /// Whether "Buy only one!" may be clicked at this price, and note it. `Err` =
    /// how the visit ends.
    fn about_to_buy(&mut self, id: u64, price: f64, books: &Books, now: u64) -> Result<(), End> {
        let refused = |why: &str| Err(End::Refused(why.to_string()));
        if !matches!(self.runs(id), Some(Plan::Buy { .. })) || self.mem.halted.is_some() {
            return refused("no visit that may buy");
        }
        let Some(set) = &self.mem.set else {
            return refused("no set");
        };
        if set.buying.is_some() || set.bought >= set.need {
            return refused("the set lacks no book");
        }
        // One that was counted out may have come meanwhile: count again first.
        if set.line.worth(books) != set.bought {
            return Err(End::GaveWay);
        }
        let Some((sells_at, _)) = self.now_at(set, now) else {
            return Err(End::GaveWay);
        };
        let most = ceiling(sells_at, self.tax, self.settings.max_coins);
        // The next ones will hardly be cheaper.
        let cost = set.paid + price * (set.need - set.bought) as f64;
        let buys = self.settings.mode.buys();
        let Some(set) = &mut self.mem.set else {
            return refused("no set");
        };
        if !buys {
            set.over = Some("book_combine allows no more purchases".to_string());
            return Err(End::Fine);
        }
        if cost > most {
            set.over = Some(format!(
                "too dear: {} on the page, {} for the set, at most {}",
                m(price),
                m(cost),
                m(most)
            ));
            return Err(End::Fine);
        }
        set.buying = Some(Buying {
            at: now,
            before: books.clone(),
            price,
            paid: None,
        });
        Ok(())
    }

    /// What a purchase came to, by the inventory in the open window.
    fn after_buy(&mut self, id: u64, books: &Books, now: u64) -> Result<Settled, String> {
        if self.runs(id).is_none() {
            return Err("the visit is over".to_string());
        }
        let Some(set) = &self.mem.set else {
            return Err("no set".to_string());
        };
        let wanted = set.line.tag(set.line.from);
        if let Some(buying) = &set.buying {
            let wrong = wrong_books(&buying.before, books, &wanted);
            if !wrong.is_empty() {
                let why = format!("{} came instead of {wanted}", wrong.join(", "));
                self.halt(&why);
                return Err(why);
            }
        }
        if let Some(why) = &self.mem.halted {
            return Err(why.clone());
        }
        Ok(self.settle_buy(books, Sight::Visit, now))
    }

    /// Whether the pair of this visit may be combined.
    fn may_combine(&self, id: u64) -> bool {
        let set = self
            .mem
            .set
            .as_ref()
            .filter(|set| set.buying.is_none() && !set.made());
        let ours = |pair: &Pair| set.is_some_and(|set| set.line.tags().contains(&pair.low));
        self.mem.halted.is_none()
            && self.settings.mode != Mode::Off
            && matches!(self.runs(id), Some(Plan::Combine(pair)) if ours(pair))
    }

    /// The books in the player's slots, with nothing left in the anvil.
    fn after_combine(&mut self, id: u64, books: &Books, now: u64) {
        if matches!(self.runs(id), Some(Plan::Combine(_))) {
            self.count(books, now);
        }
    }

    /// The bazaar said what was bought. Before the ledger's own books: that line
    /// is none of them.
    fn note_bought(&mut self, bought: &Bought) {
        let name = self
            .mem
            .set
            .as_ref()
            .map(|set| set.name(set.line.from).to_string());
        let buying = self.mem.set.as_mut().and_then(|set| set.buying.as_mut());
        let (Some(name), Some(buying)) = (name, buying) else {
            // The word on a purchase that was counted out: its book is on the way.
            let key = item_key(&bought.name);
            let mut late = self.mem.late.iter_mut().rev();
            if let Some(late) = late.find(|l| bought.count == 1 && item_key(&l.name) == key) {
                late.price = bought.coins;
            }
            return;
        };
        let (price, dear) = (buying.price, bought.coins > buying.price * MAX_OVER_PAGE);
        if bought.count != 1 || item_key(&bought.name) != item_key(&name) {
            let why = format!(
                "bought {}x {} instead of 1x {name}",
                bought.count, bought.name
            );
            self.halt(&why);
            return;
        }
        buying.paid = Some(bought.coins);
        if dear {
            self.halt(&format!(
                "paid {:.0} for a book that cost {price:.0} on the page",
                bought.coins
            ));
        }
    }

    fn page_read(&mut self, id: u64, page: Page, read: &Result<String, String>, now: u64) {
        if self.runs(id).is_none() {
            return;
        }
        let what = match page {
            Page::Buy => "The \"Instant Buy\" page",
            Page::Anvil => "The anvil",
        };
        match read {
            Ok(text) => {
                info!("[Books] {what} is as expected: {text}");
                match page {
                    Page::Buy => self.mem.buy_page = now,
                    Page::Anvil => self.mem.anvil = now,
                }
            }
            Err(why) => warn!("[Books] {what} differs, nothing will be clicked there: {why}"),
        }
    }

    /// Every visit ends with this, whatever happened.
    fn visit_over(&mut self, id: u64, end: End, now: u64) {
        let Some(visit) = self.visit.take_if(|v| v.id == id) else {
            return;
        };
        self.ended = now;
        let gave_way = matches!(end, End::NotRun | End::GaveWay);
        self.mem.gave_way = if gave_way { self.mem.gave_way + 1 } else { 0 };
        let wait = match &end {
            End::Fine => 0,
            End::NotRun | End::GaveWay => {
                GAVE_WAY_REST[(self.mem.gave_way as usize).min(GAVE_WAY_REST.len()) - 1]
            }
            End::NoPage(_) => 45,
            End::Refused(_) | End::Odd(_) | End::Hopeless(_) => SURPRISE_REST,
        };
        if matches!(visit.plan, Plan::LookAtPrice { .. } | Plan::LookAtAnvil) {
            if end != End::Fine {
                info!("[Books] The look at a page ended with {end:?}");
            }
            self.mem.next_look = now + wait;
            let tries = match visit.plan {
                Plan::LookAtAnvil => &mut self.mem.anvil_probes,
                _ => &mut self.mem.buy_probes,
            };
            if self.mem.gave_way >= MAX_GAVE_WAY {
                warn!(
                    "[Books] {MAX_GAVE_WAY} looks at a page in a row were cut off, no more of them"
                );
                (*tries, self.mem.gave_way) = (MAX_PROBES, 0);
            } else if gave_way {
                // A look that never happened doesn't count.
                *tries = tries.saturating_sub(1);
            }
            return;
        }
        let Some(set) = &mut self.mem.set else { return };
        set.next_try = now + wait;
        let id = set.id;
        match end {
            End::Fine => self.mem.surprises = 0,
            End::NotRun | End::GaveWay => {}
            End::NoPage(why) => {
                info!("[Books] SET {id}: a page didn't come: {why}");
                set.tries += 1;
            }
            End::Refused(why) | End::Odd(why) => {
                set.tries += 1;
                self.surprise(&format!("SET {id}: {why}"));
            }
            End::Hopeless(why) => self.halt(&format!("SET {id}: {why}")),
        }
    }

    /// The queue no longer holds the command of this visit, and it never began.
    fn dropped(&mut self, id: u64, now: u64) {
        if self.visit.as_ref().is_some_and(|v| v.id == id && !v.runs) {
            self.visit_over(id, End::NotRun, now);
        }
    }

    fn shared(&self) -> Shared {
        let mut shared = Shared {
            until: self.lease,
            ..Shared::default()
        };
        if let Some(set) = &self.mem.set {
            shared.books.extend(set.line.tags());
            shared.books.extend(set.names.iter().map(|n| item_key(n)));
        }
        let lies_here = |u: &Unsold| {
            let start = format!("ENCHANTMENT_{}_", u.enchantment);
            self.books
                .as_ref()
                .is_none_or(|books| books.keys().any(|id| id.starts_with(&start)))
        };
        shared.here = self.mem.set.is_some() || self.mem.unsold.iter().any(lies_here);
        let names = self.mem.unsold.iter().flat_map(|u| &u.names);
        shared.ours = names
            .chain(self.mem.set.iter().flat_map(|s| &s.names))
            .map(|n| item_key(n))
            .collect();
        shared
    }
}

impl Prices {
    fn of_age(&self, now: u64) -> bool {
        self.at > 0 && now.saturating_sub(self.at) <= MAX_QUOTE_AGE
    }
}

// ── The one engine of the program ───────────────────────────────────────────

/// What the selling code asks for, a copy with a lock of its own.
#[derive(Clone, Default)]
struct Shared {
    until: Option<Instant>,
    /// Ids and [`item_key`]s of the books of the running set.
    books: HashSet<String>,
    /// [`item_key`]s of every book of ours that isn't sold yet.
    ours: HashSet<String>,
    /// Such a book may lie in the inventory.
    here: bool,
}

impl Shared {
    fn reserves_anything(&self) -> bool {
        !self.books.is_empty() && self.until.is_some_and(|until| Instant::now() < until)
    }

    fn reserved(&self, name: &str, tag: Option<&str>) -> bool {
        self.reserves_anything()
            && (tag.is_some_and(|t| self.books.contains(t)) || self.books.contains(&item_key(name)))
    }

    fn keeps_from_auction(&self, name: &str, id: Option<&str>) -> bool {
        let key = item_key(name);
        let any_book = key == "enchanted book" || id == Some("ENCHANTED_BOOK");
        self.ours.contains(&key) || (self.here && any_book)
    }
}

#[derive(Default)]
struct Globals {
    engine: Mutex<Engine>,
    settings: RwLock<Settings>,
    shared: RwLock<Shared>,
    medians: Mutex<HashMap<String, Median>>,
}

impl Globals {
    fn load() -> Self {
        let engine = load();
        Self {
            shared: RwLock::new(engine.shared()),
            engine: Mutex::new(engine),
            ..Self::default()
        }
    }
}

#[cfg(not(test))]
fn globals() -> &'static Globals {
    static GLOBALS: once_cell::sync::OnceCell<Globals> = once_cell::sync::OnceCell::new();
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

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Next to the program; None in tests, which touch no files.
fn file(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(name))
}

fn load() -> Engine {
    // The books stay reserved until the first tick has counted them.
    let mut engine = Engine {
        lease: Some(Instant::now() + LEASE),
        ..Engine::default()
    };
    let Some(path) = file(STATE_FILE) else {
        return engine;
    };
    let read = match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return engine,
        Err(e) => Err(e.to_string()),
        Ok(json) => serde_json::from_slice(&json).map_err(|e| e.to_string()),
    };
    match read {
        Ok(mem) => engine.mem = mem,
        Err(e) => {
            // Without it nobody knows whose books are in the inventory.
            let _ = std::fs::rename(&path, path.with_extension("json.bad"));
            engine.halt(&format!(
                "{} is unreadable ({e}), set aside",
                path.display()
            ));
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
    if *written >= seq {
        return true;
    }
    let saved = serde_json::to_vec_pretty(mem)
        .map_err(std::io::Error::other)
        .and_then(|json| crate::utils::write_atomic(&path, &json, true));
    match saved {
        Ok(()) => *written = seq,
        Err(e) => warn!("[Books] Could not save {}: {e}", path.display()),
    }
    *written == seq
}

/// Keep a page for the owner to read, the last [`MAX_PAGES`].
fn keep_page(kind: &str, json: &str) {
    let Some(dir) = file(PAGES_DIR) else { return };
    let keep = || -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(&dir)?;
        // The names sort by time.
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let page = dir.join(format!("{ms}-{kind}.json"));
        crate::utils::write_atomic(&page, json.as_bytes(), false)?;
        let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.path())
            .collect();
        old.sort();
        let extra = old.len().saturating_sub(MAX_PAGES);
        old.iter().take(extra).try_for_each(std::fs::remove_file)?;
        Ok(page)
    };
    match keep() {
        Ok(page) => info!("[Books] Page saved: {}", page.display()),
        Err(e) => warn!("[Books] Could not save a page: {e}"),
    }
}

/// Run `f` on the engine, then publish and save what it changed. The disk is
/// written on a thread that may block. What costs other locks comes last, as a
/// list for [`carry_out`].
fn with_engine<T>(f: impl FnOnce(&mut Engine) -> T) -> T {
    let mut engine = globals().engine.lock();
    let before = engine.mem.clone();
    let result = f(&mut engine);
    *globals().shared.write() = engine.shared();
    let state = (engine.mem != before).then(|| {
        engine.seq += 1;
        (engine.mem.clone(), engine.seq)
    });
    let pages = std::mem::take(&mut engine.odd_pages);
    drop(engine);
    if state.is_some() || !pages.is_empty() {
        let write = move || {
            if let Some((mem, seq)) = state {
                save(&mem, seq);
            }
            pages.iter().for_each(|(kind, json)| keep_page(kind, json));
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(write)),
            Err(_) => write(),
        }
    }
    result
}

/// Book in the bazaar's ledger what a set bought and made: the sell offers get
/// their floor from there, and the profit of the sale its cost. The rest needs
/// the bot's queue and stays for [`run`].
fn book() {
    let acts = {
        let mut engine = globals().engine.lock();
        let (now, later) = std::mem::take(&mut engine.acts)
            .into_iter()
            .partition(|act| matches!(act, Act::BookBuy { .. } | Act::BookCombine { .. }));
        engine.acts = later;
        let now: Vec<Act> = now;
        now
    };
    for act in acts {
        match act {
            // No set starts while the bot holds such a book, so the ledger has as
            // many as the inventory. After a crash the same one comes again.
            Act::BookBuy { name, held, price } => {
                if ledger::held_units(&name) < held {
                    ledger::record_buy_claim(&name, 1, price);
                }
            }
            Act::BookCombine { job, low, high } => {
                ledger::record_craft(job, &[(low, 2)], Some((&high, 1)));
                // Or its sell offer would be taken for a repeated one.
                crate::bot::forget_listed(&high);
            }
            Act::Visit(_) | Act::Sell { .. } => {}
        }
    }
}

/// Take over the config, also when the panel saves it.
pub fn configure(config: &crate::config::Config) {
    let mode = parse_mode(&config.book_combine).unwrap_or_else(|| {
        warn!(
            "[Books] Unknown book_combine {:?}: off",
            config.book_combine
        );
        Mode::Off
    });
    let line = |id: &String| {
        let line = Line::parse(id);
        if line.is_none() {
            warn!("[Books] book_only: \"{id}\" is no line of books that combine, like QUANTUM_3_5");
        }
        line
    };
    // A list without a single right line must not mean all of them.
    let lines = if config.book_only.is_empty() {
        Line::all()
    } else {
        config.book_only.iter().filter_map(line).collect()
    };
    *globals().settings.write() = Settings {
        mode,
        max_coins: config.book_max_set_coins as f64,
        max_open: config.book_max_open_sets,
        max_per_day: config.book_max_per_day,
        lines,
        allowed: config.book_anvil_lines.clone(),
    };
}

/// Whether a book is kept for the running set and must not be sold.
pub fn reserved(name: &str, tag: Option<&str>) -> bool {
    globals().shared.read().reserved(name, tag)
}

/// Whether any is: "Sell Inventory Now" knows no lists.
pub fn reserves_anything() -> bool {
    globals().shared.read().reserves_anything()
}

/// Whether this may be one of our books, which are never sold as an auction.
/// Coflnet asks to list what lies in the inventory, and calls all of them
/// "Enchanted Book": while one of ours lies there, no such book is listed.
/// It asks about every 20 s: the log says it once in half an hour.
pub fn keeps_from_auction(name: &str, id: Option<&str>) -> bool {
    static SAID: Mutex<Option<(String, Instant)>> = Mutex::new(None);
    let keeps = globals().shared.read().keeps_from_auction(name, id);
    if keeps {
        let mut said = SAID.lock();
        let rest = Duration::from_secs(REASON_EVERY);
        if !said
            .as_ref()
            .is_some_and(|(n, at)| n == name && at.elapsed() < rest)
        {
            info!("[Books] Not listing {name} as an auction: books of a set lie in the inventory");
            *said = Some((name.to_string(), Instant::now()));
        }
    }
    keeps
}

/// Every chat line, without colour codes.
pub fn observe_chat_line(line: &str) {
    if let Some(bought) = pages::bought_line(line) {
        with_engine(|e| e.note_bought(&bought));
    }
}

/// What the bazaar ledger read from a chat line.
pub fn note_ledger_event(event: &LedgerChatEvent) {
    if let LedgerChatEvent::SellClaim(sale) | LedgerChatEvent::Instasell(sale) = event {
        with_engine(|e| e.note_sale(&sale.item, sale.count, sale.coins, unix_now()));
    }
}

// For the visit in src/bot/client/book_visit.rs.

/// What the queued visit is for. None when it may no longer run.
pub fn permit(visit: u64) -> Option<Plan> {
    with_engine(|e| e.permit(visit, unix_now()))
}

/// Lines on "Combine Items" that the owner allowed.
pub fn allowed_lines() -> Vec<String> {
    globals().settings.read().allowed.clone()
}

/// Keep a page for the owner while the pages are still new to the bot, or when
/// one is `odd`.
pub fn keep(kind: &str, view: &pages::View, odd: bool) {
    with_engine(|e| {
        if odd || e.mem.made == 0 {
            let json = serde_json::to_string_pretty(view).unwrap_or_default();
            e.odd_pages.push((kind.to_string(), json));
        }
    });
}

/// What a look in mode `probe` showed.
pub fn page_read(visit: u64, page: Page, read: &Result<String, String>) {
    with_engine(|e| e.page_read(visit, page, read, unix_now()));
}

/// Note the purchase that comes next, on the disk too: after a crash the count
/// tells whether it went through. Only after `Ok` the click may be sent. `books` =
/// those in the player's slots right now, `price` = the one on the button.
pub async fn about_to_buy(visit: u64, price: f64, books: &Books) -> Result<(), End> {
    with_engine(|e| e.about_to_buy(visit, price, books, unix_now()))?;
    let (mem, seq) = {
        let engine = globals().engine.lock();
        (engine.mem.clone(), engine.seq)
    };
    let saved = tokio::task::spawn_blocking(move || save(&mem, seq)).await;
    noted(saved.unwrap_or(false))
}

/// Without the note on the disk the click must not go out, and the next visit would
/// come to the same: the disk is full, or the file can't be written.
fn noted(saved: bool) -> Result<(), End> {
    if saved {
        return Ok(());
    }
    not_clicked();
    Err(End::Hopeless(format!("{STATE_FILE} can't be written")))
}

/// The click that was noted didn't go out.
pub fn not_clicked() {
    with_engine(|e| {
        if let Some(set) = &mut e.mem.set {
            set.buying = None;
        }
    });
}

/// Whether the book that was clicked for is there and paid for. `Err` = stop.
pub fn after_buy(visit: u64, books: &Books) -> Result<bool, String> {
    let settled = with_engine(|e| e.after_buy(visit, books, unix_now()));
    book();
    settled.map(|settled| settled == Settled::Bought)
}

/// Whether "Combine Items" may be clicked in this visit.
pub fn may_combine(visit: u64) -> bool {
    with_engine(|e| e.may_combine(visit))
}

/// The new book lies in the inventory, with these others.
pub fn after_combine(visit: u64, books: &Books) {
    with_engine(|e| e.after_combine(visit, books, unix_now()));
    book();
}

/// Every visit has to end with this, whatever happened.
pub fn visit_over(visit: u64, end: End) {
    with_engine(|e| e.visit_over(visit, end, unix_now()));
}

// ── The loop ────────────────────────────────────────────────────────────────

struct Bot {
    ign: String,
    /// Whether the bot logs off for the night.
    nights: bool,
    client: BotClient,
    queue: CommandQueue,
    tracker: Arc<BazaarOrderTracker>,
}

impl Bot {
    fn facts(&self, settings: Settings, prices: Arc<Prices>) -> Facts {
        use crate::bazaar_cleanup as cleanup;
        use crate::stealth;
        let bot = &self.client;
        let now = unix_now();
        let ah_window = bot.bazaar_flips_paused.load(Ordering::Relaxed)
            || self.queue.critical_queued()
            || stealth::ah_flip_likely_now()
            || stealth::countdown_due_now();
        // IN_GAME stays true through a disconnect.
        let in_game =
            cleanup::IN_GAME.load(Ordering::Relaxed) && !bot.in_limbo() && !crate::bot::silent();
        // Before the books: they may only be newer than this says.
        let books_at =
            crate::bot::inventory_age().map_or(0, |age| now.saturating_sub(age.as_secs()));
        let ready = in_game
            && !ah_window
            && self.queue.is_empty()
            && bot.state().allows_commands()
            && !bot.is_startup_in_progress()
            && !cleanup::is_active()
            && !cleanup::PRE_BREAK.load(Ordering::Relaxed)
            && !stealth::micro_pause_active();
        let can_buy = cleanup::BAZAAR_FLIPS_ON.load(Ordering::Relaxed)
            && !bot.is_bazaar_daily_limit()
            && !crate::bazaar_limit::stops_buying();
        let night = self
            .nights
            .then(|| stealth::current_or_next_night(&self.ign, now).start_unix);
        let breaks = [
            Some(stealth::session_end_unix()).filter(|end| *end > 0),
            night,
        ];
        let session_left = breaks
            .into_iter()
            .flatten()
            .map(|at| at.saturating_sub(now))
            .min()
            .unwrap_or(u64::MAX);
        Facts {
            now,
            settings,
            ready,
            can_buy,
            session_left,
            free_slots: bot.empty_slot_count(),
            purse: bot.get_purse().unwrap_or(0) as f64,
            books: bot
                .get_cached_inventory_json()
                .as_deref()
                .and_then(pages::inventory_books),
            books_at,
            orders: self.tracker.get_orders(),
            ledger: ledger::snapshot(),
            tax: crate::bazaar_pricing::tax_rate_percent(),
            prices,
        }
    }
}

/// The product whose usual offer Coflnet is asked for next: that of the best line
/// which lacks nothing else.
fn median_wanted(engine: &Engine, prices: &Prices, now: u64) -> Option<String> {
    let medians = globals().medians.lock();
    let s = &engine.settings;
    // The running set is asked for at any price.
    let running = engine.mem.set.as_ref().map(|set| &set.line);
    let wanted = |p: &LinePrices| {
        let look = judge(p, s.max_coins, engine.tax, s.mode != Mode::One);
        let runs = running == Some(&p.line) && p.median.is_none();
        let tag = p.line.tag(p.line.to);
        let asked = medians.get(&tag).map_or(0, |median| median.tried);
        let worth = if runs { f64::MAX } else { look.worth() };
        ((look.asks_median || runs) && now.saturating_sub(asked) >= MEDIAN_RETRY)
            .then_some((worth, tag))
    };
    let best = prices
        .lines
        .iter()
        .filter_map(wanted)
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(best.1)
}

async fn ask_median(tag: String) {
    let price = crate::new_item_pricing::offer_medians(&tag)
        .await
        .map(|(day, _)| day);
    let now = unix_now();
    let mut medians = globals().medians.lock();
    let median = medians.entry(tag).or_default();
    median.tried = now;
    if price.is_some() {
        (median.at, median.price) = (now, price);
    }
}

async fn run(bot: Bot) {
    let mut fetched = None;
    let mut watched: Vec<Line> = Vec::new();
    let mut prices = Arc::new(Prices::default());
    let mut asking: Option<tokio::task::JoinHandle<()>> = None;
    // The command of the last visit.
    let mut sent: Option<(u64, uuid::Uuid)> = None;
    let mut pauses_told = Instant::now();
    loop {
        tokio::time::sleep(TICK).await;
        // The queue drops commands in Limbo, at a login and with a full inventory.
        if let Some((visit, _)) = sent.take_if(|(_, id)| !bot.queue.contains_command_id(id)) {
            with_engine(|e| e.dropped(visit, unix_now()));
        }
        let settings = globals().settings.read().clone();
        let mut lines = settings.lines.clone();
        {
            let engine = globals().engine.lock();
            let mem = &engine.mem;
            if settings.mode == Mode::Off
                && mem.set.is_none()
                && mem.unsold.is_empty()
                && mem.late.is_empty()
            {
                continue;
            }
            // The running set keeps its prices when its line leaves the list.
            lines.extend(
                mem.set
                    .iter()
                    .map(|set| set.line.clone())
                    .filter(|line| !settings.lines.contains(line)),
            );
        }
        if lines != watched {
            market::watch_offers(lines.iter().map(|line| line.tag(line.from)).collect());
            watched = lines;
        }
        let (now, last_fetch) = (unix_now(), market::fetched_at());
        let asked = asking.as_ref().is_some_and(|task| task.is_finished());
        if last_fetch != fetched || asked {
            fetched = last_fetch;
            let medians = globals().medians.lock().clone();
            let lines = watched
                .iter()
                .map(|line| LinePrices::read(line, &medians, now))
                .collect();
            let age = market::age().map_or(now, |age| age.as_secs());
            prices = Arc::new(Prices {
                at: now.saturating_sub(age),
                lines,
            });
        }
        if asked {
            asking = None;
        }
        let facts = bot.facts(settings, prices.clone());
        let acts = with_engine(|e| {
            e.tick(&facts);
            std::mem::take(&mut e.acts)
        });
        for act in acts {
            match act {
                Act::Visit(visit) => {
                    let command = CommandType::Books { visit };
                    let id = bot.queue.enqueue(command, CommandPriority::High, false);
                    sent = Some((visit, id));
                }
                Act::Sell { name, tag, price } => {
                    let sell = CommandType::BazaarSellOrder {
                        item_name: name,
                        item_tag: Some(tag),
                        amount: 1,
                        price_per_unit: price,
                    };
                    bot.queue.enqueue(sell, CommandPriority::High, true);
                }
                act => {
                    globals().engine.lock().acts.push(act);
                    book();
                }
            }
        }
        if pauses_told.elapsed().as_secs() >= REASON_EVERY {
            pauses_told = Instant::now();
            // "Silent" is a guess until the owner has seen some hours of this.
            info!("[Books] Pauses of the server: {}", crate::bot::pauses());
        }
        if asking.is_none() && facts.settings.mode != Mode::Off {
            let wanted = median_wanted(&globals().engine.lock(), &prices, now);
            asking = wanted.map(|tag| tokio::spawn(ask_median(tag)));
        }
    }
}

/// Start the loop, once per process. `nights` = the bot logs off at night.
pub fn start(
    ign: String,
    nights: bool,
    client: BotClient,
    queue: CommandQueue,
    tracker: Arc<BazaarOrderTracker>,
) {
    tokio::spawn(run(Bot {
        ign,
        nights,
        client,
        queue,
        tracker,
    }));
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const T0: u64 = 1_798_000_000;
    const Q3: &str = "ENCHANTMENT_QUANTUM_3";
    const Q4: &str = "ENCHANTMENT_QUANTUM_4";
    const Q5: &str = "ENCHANTMENT_QUANTUM_5";
    const NAMES: [&str; 3] = ["Quantum III", "Quantum IV", "Quantum V"];

    fn quantum() -> Line {
        Line::parse("QUANTUM_3_5").unwrap()
    }

    fn have(books: &[(&str, u64)]) -> Books {
        books.iter().map(|(id, n)| (id.to_string(), *n)).collect()
    }

    /// Four books for 5.2M make one that sells at 7.85M, 2.1 times an hour.
    fn good() -> LinePrices {
        LinePrices {
            line: quantum(),
            names: NAMES.map(String::from).to_vec(),
            offers: vec![(1, 1.27e6), (2, 1.3e6), (5, 1.33e6)],
            to: MarketQuote {
                best_bid: 6.0e6,
                best_ask: 7_850_000.1,
                sell_moving_week: 300.0,
                buy_moving_week: 2.1 * 168.0,
            },
            median: Some(8.0e6),
        }
    }

    fn settings(mode: Mode) -> Settings {
        Settings {
            mode,
            max_coins: 8e6,
            max_open: 2,
            max_per_day: 6,
            lines: vec![quantum()],
            allowed: Vec::new(),
        }
    }

    /// The bot is idle and has nothing.
    fn facts(mode: Mode, now: u64) -> Facts {
        Facts {
            now,
            settings: settings(mode),
            ready: true,
            can_buy: true,
            session_left: u64::MAX,
            free_slots: 20,
            purse: 3e9,
            books: Some(Books::new()),
            books_at: now,
            orders: Vec::new(),
            ledger: Ledger::default(),
            tax: 1.125,
            prices: Arc::new(Prices {
                at: now,
                lines: vec![good()],
            }),
        }
    }

    /// An engine that has read both pages.
    fn ready(mode: Mode) -> Engine {
        let mut e = Engine::default();
        e.new_settings(&settings(mode));
        (e.mem.buy_page, e.mem.anvil) = (1, 1);
        e
    }

    impl Engine {
        /// The visit that is queued, begun now.
        fn begin(&mut self, now: u64) -> (u64, Plan) {
            let id = self.visit.as_ref().expect("a visit").id;
            (id, self.permit(id, now).expect("a permit"))
        }

        fn set(&self) -> &Set {
            self.mem.set.as_ref().expect("a set")
        }

        /// Buy one book at this price in the visit that runs.
        fn buy(&mut self, id: u64, price: f64, had: u64, now: u64) {
            assert_eq!(
                self.about_to_buy(id, price, &have(&[(Q3, had)]), now),
                Ok(())
            );
            self.note_bought(&Bought {
                count: 1,
                name: NAMES[0].into(),
                coins: price,
            });
            assert_eq!(
                self.after_buy(id, &have(&[(Q3, had + 1)]), now),
                Ok(Settled::Bought)
            );
        }

        fn restarted(&self) -> Engine {
            let json = serde_json::to_vec(&self.mem).unwrap();
            let mem = serde_json::from_slice(&json).unwrap();
            Engine {
                mem,
                settings: self.settings.clone(),
                ..Engine::default()
            }
        }
    }

    /// A set with its four books, idle.
    fn four_books() -> Engine {
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, plan) = e.begin(T0);
        assert_eq!(
            plan,
            Plan::Buy {
                name: NAMES[0].into(),
                want: 4
            }
        );
        for had in 0..4 {
            e.buy(id, 1.3e6, had, T0 + 5);
        }
        e.visit_over(id, End::Fine, T0 + 10);
        e.acts.clear();
        e
    }

    /// A tick with these books in the inventory.
    fn tick(e: &mut Engine, books: &[(&str, u64)], now: u64) {
        e.tick(&Facts {
            books: Some(have(books)),
            ..facts(e.settings.mode, now)
        });
    }

    // For the tests of the visit, which run on this thread's engine.

    /// A visit is queued: "look-buy", "look-anvil", "buy" (two books are missing),
    /// "combine", "rescue". Its number.
    pub fn queue(what: &str) -> u64 {
        let now = unix_now();
        let mut e = ready(Mode::On);
        e.tax = 1.125;
        e.prices = Arc::new(Prices {
            at: now,
            lines: vec![good()],
        });
        let mut set = Set {
            id: now,
            line: quantum(),
            names: NAMES.map(String::from).to_vec(),
            need: 4,
            bought: 2,
            paid: 2.6e6,
            combined: Vec::new(),
            buying: None,
            next_try: 0,
            tries: 0,
            missing: None,
            rescues: 0,
            over: None,
        };
        let pair = Pair {
            low: Q3.into(),
            high: Q4.into(),
        };
        let plan = match what {
            "look-buy" => Plan::LookAtPrice {
                name: NAMES[0].into(),
            },
            "look-anvil" => Plan::LookAtAnvil,
            "buy" => Plan::Buy {
                name: NAMES[0].into(),
                want: 2,
            },
            "combine" => Plan::Combine(pair),
            _ => Plan::Rescue(set.line.tags()),
        };
        if matches!(plan, Plan::Combine(_) | Plan::Rescue(_)) {
            (set.bought, set.paid) = (4, 5.2e6);
        }
        if what.starts_with("look") {
            (e.mem.buy_page, e.mem.anvil) = (0, 0);
        } else {
            e.mem.set = Some(set);
        }
        e.send(plan, now);
        let id = e.visits;
        *globals().settings.write() = settings(Mode::On);
        *globals().engine.lock() = e;
        id
    }

    /// The mode that the config set.
    pub fn mode_set() -> &'static str {
        globals().settings.read().mode.word()
    }

    /// What became of it.
    pub fn told() -> String {
        let e = globals().engine.lock();
        let visit = if e.visit.is_some() { "runs" } else { "over" };
        let halted = if e.mem.halted.is_some() {
            ", halted"
        } else {
            ""
        };
        let set = e.mem.set.as_ref().map_or("no set".to_string(), |s| {
            let open = if s.buying.is_some() { ", one open" } else { "" };
            format!(
                "{} bought for {:.0}{open}, {} combined",
                s.bought,
                s.paid,
                s.combines()
            )
        });
        let pages = [e.mem.buy_page > 0, e.mem.anvil > 0];
        format!(
            "{visit}, {set}, {} surprises{halted}, pages {pages:?}",
            e.mem.surprises
        )
    }

    pub fn anvil_line(line: &str) {
        globals().settings.write().allowed.push(line.to_string());
    }

    pub fn price_falls() {
        let mut e = globals().engine.lock();
        let mut p = good();
        p.to.best_ask = 5.0e6;
        e.prices = Arc::new(Prices {
            at: unix_now(),
            lines: vec![p],
        });
    }

    // ── Lines and prices ────────────────────────────────────────────────────

    #[test]
    fn a_line_is_one_that_combines() {
        let line = quantum();
        assert_eq!((line.id().as_str(), line.books()), ("QUANTUM_3_5", 4));
        assert_eq!(line.tags(), [Q3, Q4, Q5]);
        assert_eq!(
            Line::parse("ultimate_no_pain_no_gain_1_3").unwrap().books(),
            4
        );
        for wrong in [
            "QUANTUM_2_5",
            "QUANTUM_3_6",
            "QUANTUM_5_5",
            "QUANTUM_5_3",
            "SHARPNESS_5_6",
            "QUANTUM",
            "",
        ] {
            assert_eq!(Line::parse(wrong), None, "{wrong}");
        }
        // Sixteen books are too many for one set.
        assert_eq!(Line::parse("CHARM_1_5"), None);
        let all = Line::all();
        assert!(all.contains(&line) && all.iter().all(|l| l.books() <= MAX_BOOKS && l.is_known()));
        assert_eq!(title(&NAMES.map(String::from)), "Quantum III to V");
    }

    #[test]
    fn the_books_tell_what_was_combined() {
        let of = |bought: u64, books: &[(&str, u64)]| quantum().combines(bought, &have(books));
        assert_eq!(of(4, &[(Q3, 4)]), Some(vec![0, 0]));
        assert_eq!(of(4, &[(Q3, 2), (Q4, 1)]), Some(vec![1, 0]));
        assert_eq!(of(4, &[(Q4, 2)]), Some(vec![2, 0]));
        assert_eq!(of(4, &[(Q5, 1)]), Some(vec![2, 1]));
        assert_eq!(of(3, &[(Q3, 1), (Q4, 1)]), Some(vec![1, 0]));
        // One in the anvil, one too many.
        assert_eq!(of(4, &[(Q3, 3)]), None);
        assert_eq!(of(4, &[(Q3, 2)]), None);
        assert_eq!(of(4, &[(Q4, 3)]), None);
        assert_eq!(of(4, &[(Q3, 5)]), None);
    }

    fn against(change: impl FnOnce(&mut LinePrices)) -> String {
        let mut p = good();
        change(&mut p);
        judge(&p, 8e6, 1.125, true).against.join(", ")
    }

    #[test]
    fn a_set_has_to_be_worth_it() {
        let look = judge(&good(), 8e6, 1.125, true);
        assert_eq!(look.against, Vec::<String>::new());
        // One at 1.27M, two at 1.3M, one at 1.33M: the offers are walked.
        assert!((look.cost - 5.2e6).abs() < 1.0 && (look.cost_most - 5.408e6).abs() < 1.0);
        assert!(
            (look.net - (7.85e6 * 0.98875 - 5.2e6)).abs() < 1.0,
            "{}",
            look.net
        );

        assert!(against(|p| p.to.buy_moving_week = 1.9 * 168.0).contains("1.9 sales"));
        assert!(against(|p| p.offers = vec![(5, 1.3e6)]).contains("only 5 books on offer for 4"));
        assert!(against(|p| p.offers.clear()).contains("only 0 books"));
        assert!(against(|p| p.names.clear()).contains("names"));
        assert!(against(|p| p.names[0] = "First Impression III".into()).contains("names"));
        // 1.10 x 5.408M / 0.98875 = 6.016M.
        assert!(against(|p| p.to.best_ask = 6.0e6).contains("less than 10%"));
        assert!(judge(
            &LinePrices {
                to: MarketQuote {
                    best_ask: 6.1e6,
                    ..good().to
                },
                ..good()
            },
            8e6,
            1.125,
            false
        )
        .against
        .is_empty());
        // A peak right now, or a fall: the lower price counts.
        assert!(against(|p| p.median = Some(6.0e6)).contains("less than 10%"));
        // With the 4% on top it is over the limit.
        let look = judge(&good(), 5.3e6, 1.125, true);
        assert!(look.against.join("").contains("book_max_set_coins"));
        // 0.28M, but its slot earns 0.35M an hour with other goods.
        let small = |p: &mut LinePrices| (p.offers, p.to.best_ask) = (vec![(9, 0.3e6)], 1.5e6);
        assert_eq!(against(small), "its order slot earns more with other goods");
    }

    #[test]
    fn coflnet_is_asked_only_for_a_missing_median() {
        let unknown = |ask: f64| {
            let mut p = good();
            (p.median, p.to.best_ask) = (None, ask);
            let look = judge(&p, 8e6, 1.125, true);
            assert!(look.against.join("").contains("last 24 h is unknown"));
            look.asks_median
        };
        assert!(unknown(7.85e6));
        assert!(!unknown(5e6), "not worth it at any median");
        assert!(!judge(&good(), 8e6, 1.125, true).asks_median);
    }

    // ── A set ───────────────────────────────────────────────────────────────

    #[test]
    fn a_set_from_the_first_book_to_the_sale() {
        let mut e = four_books();
        assert_eq!((e.set().bought, e.set().paid), (4, 5.2e6));
        let steps = [
            ([(Q3, 4)].as_slice(), Q3, Q4),
            (&[(Q3, 2), (Q4, 1)], Q3, Q4),
            (&[(Q4, 2)], Q4, Q5),
        ];
        let after = [[(Q3, 2), (Q4, 1)].as_slice(), &[(Q4, 2)], &[(Q5, 1)]];
        let mut jobs = HashSet::new();
        for (i, ((books, low, high), after)) in steps.into_iter().zip(after).enumerate() {
            let now = T0 + 60 * (i as u64 + 1);
            tick(&mut e, books, now);
            let (id, plan) = e.begin(now);
            assert_eq!(
                plan,
                Plan::Combine(Pair {
                    low: low.into(),
                    high: high.into()
                })
            );
            assert!(e.may_combine(id));
            e.after_combine(id, &have(after), now + 5);
            e.visit_over(id, End::Fine, now + 6);
            let booked = e.acts.drain(..).filter_map(|act| match act {
                Act::BookCombine { job, .. } => Some(job),
                _ => None,
            });
            jobs.extend(booked);
        }
        assert_eq!(
            (e.set().combines(), jobs.len()),
            (3, 3),
            "each booked once, with its own number"
        );
        // Counting them again changes nothing.
        e.count(&have(&[(Q5, 1)]), T0 + 200);
        assert!(e.acts.is_empty());

        tick(&mut e, &[(Q5, 1)], T0 + 300);
        assert!(e.mem.set.is_none() && e.mem.made == 1);
        assert_eq!(
            e.acts,
            [Act::Sell {
                name: NAMES[2].into(),
                tag: Q5.into(),
                price: 7_850_000.0
            }]
        );
        // Now it may be sold on the bazaar, but never as an auction.
        let shared = e.shared();
        assert!(!shared.reserves_anything() && !shared.reserved(NAMES[2], Some(Q5)));
        assert!(shared.keeps_from_auction("Enchanted Book", None));
        assert_eq!(e.mem.unsold.len(), 1);
        e.note_sale("Quantum V", 1, 7.76e6, T0 + HOUR);
        tick(&mut e, &[], T0 + HOUR + 5);
        assert!(e.mem.unsold.is_empty());
    }

    #[test]
    fn a_restart_at_any_moment_changes_nothing() {
        // Bought, but the process ended before it was counted.
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, _) = e.begin(T0);
        e.buy(id, 1.3e6, 0, T0);
        assert_eq!(
            e.about_to_buy(id, 1.31e6, &have(&[(Q3, 1)]), T0 + 2),
            Ok(())
        );
        let clicked = e.restarted();
        for (books, bought, paid) in [(2, 2, 2.61e6), (1, 1, 1.3e6)] {
            let mut e = clicked.restarted();
            tick(&mut e, &[(Q3, books)], T0 + 900);
            assert_eq!((e.set().bought, e.set().paid), (bought, paid));
            assert!(e.set().buying.is_none());
            // It goes on with the missing ones, never with more.
            let (_, plan) = e.begin(T0 + 900);
            assert_eq!(
                plan,
                Plan::Buy {
                    name: NAMES[0].into(),
                    want: 4 - bought
                }
            );
            assert!(e.shared().reserved("Enchanted Book", Some(Q3)));
        }

        // Combined, but nobody saw it.
        let mut e = four_books();
        tick(&mut e, &[(Q3, 4)], T0 + 60);
        e.begin(T0 + 60);
        let mut e = e.restarted();
        tick(&mut e, &[(Q3, 2), (Q4, 1)], T0 + 900);
        assert_eq!((e.set().combines(), e.set().bought), (1, 4));
        assert!(matches!(e.begin(T0 + 900).1, Plan::Combine(pair) if pair.low == Q3));
        // Made, but not handed over.
        let mut e = e.restarted();
        tick(&mut e, &[(Q5, 1)], T0 + 1800);
        assert!(e.mem.set.is_none() && e.mem.made == 1);
        let mut e = e.restarted();
        tick(&mut e, &[(Q5, 1)], T0 + 1805);
        assert_eq!(e.mem.unsold.len(), 1);
    }

    #[test]
    fn nothing_happens_before_the_inventory_is_known() {
        let mut e = four_books();
        e.tick(&Facts {
            books: None,
            ..facts(Mode::On, T0 + 60)
        });
        assert!(e.visit.is_none() && e.set().missing.is_none());
        let mut e = ready(Mode::On);
        e.tick(&Facts {
            books: None,
            ..facts(Mode::On, T0)
        });
        assert!(e.mem.set.is_none());
    }

    #[test]
    fn a_purchase_is_settled_by_the_count() {
        let buying = |paid| Buying {
            at: T0,
            before: have(&[(Q3, 1)]),
            price: 1.3e6,
            paid,
        };
        let settled = |paid, now: u64, sight| settle(&buying(paid), Q3, &have(&[(Q3, now)]), sight);
        use Sight::{Fresh, Old, Visit};
        assert_eq!(settled(Some(1.3e6), 2, Visit), Settled::Bought);
        assert_eq!(
            settled(None, 2, Visit),
            Settled::Open,
            "the price is still to come"
        );
        assert_eq!(
            settled(Some(1.3e6), 1, Visit),
            Settled::Open,
            "the book is still to come"
        );
        assert_eq!(settled(None, 1, Visit), Settled::Open);
        // The visit is over.
        assert_eq!(settled(None, 2, Old), Settled::Bought);
        assert_eq!(settled(None, 1, Fresh), Settled::Nothing);
        assert_eq!(
            settled(None, 1, Old),
            Settled::Open,
            "an inventory of before the click"
        );
        assert_eq!(settled(Some(1.3e6), 1, Fresh), Settled::Open, "paid for");
    }

    #[test]
    fn a_paid_book_that_never_comes_ends_the_set() {
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, _) = e.begin(T0);
        e.buy(id, 1.3e6, 0, T0);
        assert_eq!(e.about_to_buy(id, 1.3e6, &have(&[(Q3, 1)]), T0), Ok(()));
        e.note_bought(&Bought {
            count: 1,
            name: NAMES[0].into(),
            coins: 1.32e6,
        });
        e.visit_over(id, End::Odd("no answer".into()), T0 + 5);
        tick(&mut e, &[(Q3, 1)], T0 + 60);
        assert!(
            e.set().buying.is_some() && e.visit.is_none(),
            "it waits, it doesn't buy again"
        );
        tick(&mut e, &[(Q3, 1)], T0 + LOST_AFTER + 10);
        assert!(e.mem.set.is_none());
        let left = &e.mem.unsold[0];
        assert_eq!(
            (left.made, left.units, left.cost),
            (false, 1, 2.62e6),
            "its cost counts"
        );
    }

    /// Three books are there, the click for the fourth went out, and then the server
    /// said nothing more.
    fn cut_off() -> Engine {
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, _) = e.begin(T0);
        for had in 0..3 {
            e.buy(id, 1.3e6, had, T0 + 5);
        }
        let three = have(&[(Q3, 3)]);
        assert_eq!(e.about_to_buy(id, 1.31e6, &three, T0 + 8), Ok(()));
        e.visit_over(id, End::GaveWay, T0 + 9);
        e.acts.clear();
        e
    }

    /// What the ledger is told to book.
    fn booked(e: &mut Engine) -> Vec<(u64, f64)> {
        let of = |act| match act {
            Act::BookBuy { held, price, .. } => Some((held, price)),
            _ => None,
        };
        e.acts.drain(..).filter_map(of).collect()
    }

    #[test]
    fn a_purchase_is_not_judged_by_an_inventory_from_before_it() {
        let mut e = cut_off();
        // Offline for a minute. The bot still has the inventory of before the click.
        for t in (10..70).step_by(5) {
            e.tick(&Facts {
                books: Some(have(&[(Q3, 3)])),
                books_at: T0 + 8,
                ..facts(Mode::On, T0 + t)
            });
            assert!(e.set().buying.is_some() && e.visit.is_none(), "{t}");
        }
        // Back in the game: the fourth book is there.
        let mut nothing = e.restarted();
        tick(&mut e, &[(Q3, 4)], T0 + 120);
        assert_eq!((e.set().bought, e.set().paid), (4, 3.0 * 1.3e6 + 1.31e6));
        assert_eq!(booked(&mut e), [(4, 1.31e6)]);
        assert!(matches!(e.begin(T0 + 120).1, Plan::Combine(_)));
        // Or it isn't, then one more is bought.
        tick(&mut nothing, &[(Q3, 3)], T0 + 120);
        assert!(nothing.set().buying.is_none() && nothing.mem.late.len() == 1);
        assert!(matches!(
            nothing.begin(T0 + 120).1,
            Plan::Buy { want: 1, .. }
        ));
    }

    /// The inventory was new, but the purchase took longer than that.
    #[test]
    fn a_book_that_comes_late_still_belongs_to_its_set() {
        let mut e = cut_off();
        tick(&mut e, &[(Q3, 3)], T0 + 30);
        let id = e.visit.as_ref().unwrap().id;
        assert!(matches!(
            e.permit(id, T0 + 30),
            Some(Plan::Buy { want: 1, .. })
        ));
        // It comes while the next visit is on its way: no fifth book.
        let four = have(&[(Q3, 4)]);
        assert_eq!(e.about_to_buy(id, 1.3e6, &four, T0 + 35), Err(End::GaveWay));
        // The bazaar's word on it corrects the price of the page.
        e.note_bought(&Bought {
            count: 1,
            name: NAMES[0].into(),
            coins: 1.25e6,
        });
        assert!(e.set().buying.is_none() && e.mem.halted.is_none());
        e.visit_over(id, End::GaveWay, T0 + 36);
        tick(&mut e, &[(Q3, 4)], T0 + 100);
        assert_eq!((e.set().bought, e.set().paid), (4, 3.0 * 1.3e6 + 1.25e6));
        assert_eq!(
            booked(&mut e),
            [(4, 1.25e6)],
            "the lister may offer all four"
        );
        assert!(matches!(e.begin(T0 + 100).1, Plan::Combine(_)));
        assert!(e.mem.late.is_empty());

        // Two more books than it bought, with one purchase counted out: not ours.
        let mut e = cut_off();
        tick(&mut e, &[(Q3, 3)], T0 + 30);
        let id = e.visit.as_ref().unwrap().id;
        e.visit_over(id, End::NotRun, T0 + 35);
        tick(&mut e, &[(Q3, 5)], T0 + 100);
        assert!(e.mem.set.is_none() && booked(&mut e).is_empty());
    }

    /// Its set was given up, then the stash gives it back.
    #[test]
    fn a_book_that_comes_after_its_set_is_booked_for_the_lister() {
        let mut e = cut_off();
        e.note_bought(&Bought {
            count: 1,
            name: NAMES[0].into(),
            coins: 1.32e6,
        });
        tick(&mut e, &[(Q3, 3)], T0 + LOST_AFTER + 20);
        assert!(e.mem.set.is_none() && e.mem.late.len() == 1);
        let mut e = e.restarted();
        let later = |e: &mut Engine, books: u64, held: u64, now: u64| {
            let mut f = facts(Mode::Off, now);
            f.books = Some(have(&[(Q3, books)]));
            f.ledger.buy(NAMES[0], held, 1.3e6, unix_now());
            e.tick(&f);
            booked(e)
        };
        assert_eq!(later(&mut e, 3, 3, T0 + 1000), []);
        assert_eq!(later(&mut e, 4, 3, T0 + 1005), [(4, 1.32e6)]);
        assert_eq!(later(&mut e, 4, 3, T0 + 1010), [], "once");
        // Its price was in the cost of the set already.
        let left = &e.mem.unsold[0];
        assert_eq!((left.units, left.cost), (4, 3.0 * 1.3e6 + 1.32e6));

        // The only click of a set, and nobody thought that it had bought anything.
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, _) = e.begin(T0);
        assert_eq!(e.about_to_buy(id, 1.3e6, &Books::new(), T0), Ok(()));
        e.visit_over(id, End::GaveWay, T0 + 5);
        tick(&mut e, &[], T0 + 15);
        e.tick(&facts(Mode::Off, T0 + 20));
        assert!(e.mem.set.is_none() && e.mem.unsold.is_empty());
        assert_eq!(later(&mut e, 1, 0, T0 + 1000), [(1, 1.3e6)]);
        assert_eq!((e.mem.unsold[0].units, e.mem.unsold[0].cost), (1, 1.3e6));
        assert!(e.shared().keeps_from_auction("Enchanted Book", None));
    }

    #[test]
    fn a_set_that_gets_too_dear_stops_halfway() {
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, _) = e.begin(T0);
        e.buy(id, 1.3e6, 0, T0);
        // 1.3M and three times 1.95M are 7.15M, at most 7.06M may go.
        assert_eq!(
            e.about_to_buy(id, 1.95e6, &have(&[(Q3, 1)]), T0),
            Err(End::Fine)
        );
        assert!(e.set().buying.is_none(), "no click was noted");
        e.visit_over(id, End::Fine, T0 + 5);
        tick(&mut e, &[(Q3, 1)], T0 + 60);
        assert!(e.mem.set.is_none() && e.visit.is_none());
        assert!(
            !e.shared().reserved(NAMES[0], Some(Q3)),
            "the book goes to the sell offers"
        );
        assert!(e.shared().keeps_from_auction("Enchanted Book", None));
        // The line rests, also after its book is sold.
        e.note_sale(NAMES[0], 1, 1.4e6, T0 + 100);
        tick(&mut e, &[], T0 + 200);
        assert!(e.mem.set.is_none() && e.mem.unsold.is_empty());
        tick(&mut e, &[], T0 + 60 + LINE_REST + 5);
        assert!(e.mem.set.is_some());

        // The offers went up between two visits.
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, _) = e.begin(T0);
        e.visit_over(id, End::GaveWay, T0 + 5);
        let mut p = good();
        p.offers = vec![(9, 2.0e6)];
        let prices = Arc::new(Prices {
            at: T0 + 60,
            lines: vec![p],
        });
        e.tick(&Facts {
            prices,
            ..facts(Mode::On, T0 + 60)
        });
        assert!(e.mem.set.is_none() && e.mem.unsold.is_empty() && e.visit.is_none());
    }

    #[test]
    fn a_price_that_fell_stops_the_first_combine_only() {
        let fallen = |e: &mut Engine, books: &[(&str, u64)], low: f64| {
            let mut p = good();
            (p.to.best_ask, p.offers) = (5.0e6, vec![(9, low)]);
            let prices = Arc::new(Prices {
                at: T0 + 60,
                lines: vec![p],
            });
            e.tick(&Facts {
                prices,
                books: Some(have(books)),
                ..facts(Mode::On, T0 + 60)
            });
        };
        let mut e = four_books();
        fallen(&mut e, &[(Q3, 4)], 1.3e6);
        assert!(e.mem.set.is_none(), "the books bring more as they are");
        let mut e = four_books();
        fallen(&mut e, &[(Q3, 4)], 1.0e6);
        assert!(e.visit.is_some(), "the books fell as much");
        let mut e = four_books();
        fallen(&mut e, &[(Q3, 2), (Q4, 1)], 1.3e6);
        assert!(e.visit.is_some(), "too late to turn back");
    }

    /// After a restart the usual price has to be asked for again.
    #[test]
    fn an_unknown_median_stops_the_buys_but_not_the_combines() {
        let unknown = |now: u64| {
            let p = LinePrices {
                median: None,
                ..good()
            };
            Facts {
                prices: Arc::new(Prices {
                    at: now,
                    lines: vec![p],
                }),
                ..facts(Mode::On, now)
            }
        };
        let mut e = four_books();
        e.tick(&Facts {
            books: Some(have(&[(Q3, 4)])),
            ..unknown(T0 + 60)
        });
        assert!(matches!(e.begin(T0 + 60).1, Plan::Combine(_)));

        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, _) = e.begin(T0);
        e.buy(id, 1.3e6, 0, T0);
        e.visit_over(id, End::GaveWay, T0 + 5);
        e.tick(&Facts {
            books: Some(have(&[(Q3, 1)])),
            ..unknown(T0 + 60)
        });
        assert!(e.visit.is_none() && e.mem.set.is_some());
        let prices = Prices {
            at: T0,
            lines: vec![LinePrices {
                median: None,
                ..good()
            }],
        };
        assert_eq!(median_wanted(&e, &prices, T0), Some(Q5.to_string()));
        // It doesn't wait for one forever.
        e.tick(&Facts {
            books: Some(have(&[(Q3, 1)])),
            ..unknown(T0 + SET_MAX + 5)
        });
        assert!(e.mem.set.is_none());
    }

    #[test]
    fn a_wrong_item_halts_at_once() {
        let running = || {
            let mut e = ready(Mode::On);
            e.tick(&facts(Mode::On, T0));
            let (id, _) = e.begin(T0);
            assert_eq!(e.about_to_buy(id, 1.3e6, &Books::new(), T0), Ok(()));
            (e, id)
        };
        // By the bazaar's word, by the inventory.
        let (mut e, id) = running();
        e.note_bought(&Bought {
            count: 1,
            name: "Quantum II".into(),
            coins: 1e6,
        });
        assert!(e.after_buy(id, &Books::new(), T0).is_err() && e.mem.halted.is_some());
        let (mut e, _) = running();
        e.note_bought(&Bought {
            count: 64,
            name: NAMES[0].into(),
            coins: 8e7,
        });
        assert!(e.mem.halted.is_some());
        // The right one, far over the price on the page. It still counts.
        let (mut e, id) = running();
        e.note_bought(&Bought {
            count: 1,
            name: NAMES[0].into(),
            coins: 1.4e6,
        });
        assert!(e.after_buy(id, &have(&[(Q3, 1)]), T0).is_err() && e.mem.halted.is_some());
        e.visit_over(id, End::Odd("dear".into()), T0 + 5);
        tick(&mut e, &[(Q3, 1)], T0 + 60);
        assert_eq!((e.set().bought, e.set().paid), (1, 1.4e6));
        let (mut e, id) = running();
        assert!(e.after_buy(id, &have(&[(Q4, 1)]), T0).is_err() && e.mem.halted.is_some());

        // From here on it clicks nothing, whatever it is asked.
        assert!(!e.may_combine(id));
        assert!(e.about_to_buy(id, 1.0, &Books::new(), T0).is_err());
        e.visit_over(id, End::Odd("wrong".into()), T0 + 5);
        tick(&mut e, &[], T0 + 60);
        tick(&mut e, &[], T0 + 600);
        assert!(e.visit.is_none() && e.mem.halted.is_some());
        // Another purchase of the player's own changes nothing.
        let mut e = four_books();
        e.note_bought(&Bought {
            count: 1,
            name: "Booster Cookie".into(),
            coins: 1.4e7,
        });
        assert!(e.mem.halted.is_none());
    }

    #[test]
    fn books_that_are_gone_are_looked_for_twice() {
        let mut e = four_books();
        tick(&mut e, &[(Q3, 3)], T0 + 100);
        assert!(e.visit.is_none(), "it may still come");
        let mut now = T0 + 100;
        for _ in 0..MAX_RESCUES {
            now += MISSING_AFTER;
            tick(&mut e, &[(Q3, 3)], now);
            let (id, plan) = e.begin(now);
            assert_eq!(plan, Plan::Rescue([Q3, Q4, Q5].map(String::from).to_vec()));
            assert!(!e.may_combine(id));
            e.visit_over(id, End::Fine, now + 5);
        }
        let mut found = e.restarted();
        tick(&mut found, &[(Q3, 4)], now + 60);
        assert!(
            matches!(found.begin(now + 60).1, Plan::Combine(_)),
            "found: it goes on"
        );
        tick(&mut e, &[(Q3, 3)], now + 60);
        assert!(e.mem.set.is_none());
        assert_eq!((e.mem.unsold[0].units, e.mem.unsold[0].cost), (3, 5.2e6));
        assert!(
            e.mem.halted.is_some(),
            "the next set may lose its books too"
        );
    }

    #[test]
    fn more_books_than_it_bought_end_the_set() {
        let mut e = four_books();
        tick(&mut e, &[(Q3, 5)], T0 + 60);
        assert!(e.mem.set.is_none() && e.visit.is_none());
    }

    // ── What may start ──────────────────────────────────────────────────────

    /// Whether a set starts, with these facts and this memory.
    fn starts(mem: impl FnOnce(&mut Memory), change: impl FnOnce(&mut Facts)) -> bool {
        let mut e = ready(Mode::On);
        mem(&mut e.mem);
        let mut f = facts(Mode::On, T0);
        change(&mut f);
        e.tick(&f);
        assert_eq!(e.mem.set.is_some(), e.visit.is_some());
        e.mem.set.is_some()
    }

    fn unsold(enchantment: &str) -> Unsold {
        Unsold {
            id: T0,
            enchantment: enchantment.into(),
            names: vec!["Some Book V".into()],
            made: true,
            units: 1,
            cost: 1e6,
            at: T0 - HOUR,
            sold: 0,
            got: 0.0,
        }
    }

    #[test]
    fn a_set_starts_only_when_nothing_speaks_against_it() {
        assert!(starts(|_| {}, |_| {}));
        // The bot.
        assert!(!starts(|_| {}, |f| f.ready = false));
        assert!(!starts(|_| {}, |f| f.can_buy = false));
        assert!(!starts(|_| {}, |f| f.session_left = START_NEEDS - 1));
        // The bazaar places no buy order below ten free slots.
        assert_eq!(BAZAAR_BUY_MIN_FREE_SLOTS, 10);
        assert!(!starts(|_| {}, |f| f.free_slots = 13));
        assert!(starts(|_| {}, |f| f.free_slots = 14));
        assert!(!starts(|_| {}, |f| f.purse = 1e7));
        // Prices of ten minutes ago.
        assert!(!starts(
            |_| {},
            |f| f.prices = Arc::new(Prices {
                at: T0 - 600,
                lines: vec![good()]
            })
        ));
        // The pages were never read.
        assert!(!starts(|m| m.buy_page = 0, |_| {}));
        assert!(!starts(|m| m.anvil = 0, |_| {}));
        // The limits.
        assert!(starts(|m| m.unsold = vec![unsold("CHARM")], |_| {}));
        assert!(!starts(
            |m| m.unsold = vec![unsold("CHARM"), unsold("OVERLOAD")],
            |_| {}
        ));
        assert!(
            !starts(|m| m.unsold = vec![unsold("QUANTUM")], |_| {}),
            "its last set isn't sold"
        );
        assert!(!starts(|m| m.starts = vec![T0 - HOUR; 6], |_| {}));
        assert!(starts(|m| m.starts = vec![T0 - 25 * HOUR; 6], |_| {}));
        assert!(!starts(|m| m.halted = Some("x".into()), |_| {}));
        assert!(!starts(|_| {}, |f| f.settings.max_open = 0));
        assert!(!starts(|_| {}, |f| f.settings.max_per_day = 0));
    }

    #[test]
    fn books_of_others_are_never_mixed_in() {
        // Any level of them, in the inventory, in the ledger, in an order.
        for id in [Q3, Q4, Q5] {
            assert!(!starts(|_| {}, |f| f.books = Some(have(&[(id, 1)]))));
        }
        assert!(starts(
            |_| {},
            |f| f.books = Some(have(&[("ENCHANTMENT_CHARM_3", 1)]))
        ));
        for name in NAMES {
            assert!(
                !starts(|_| {}, |f| f.ledger.buy(name, 1, 1e6, unix_now())),
                "{name}"
            );
            let order = TrackedBazaarOrder {
                item_name: name.to_string(),
                amount: 1,
                price_per_unit: 1e6,
                is_buy_order: true,
                status: "open".into(),
                placed_at: T0,
            };
            assert!(!starts(|_| {}, |f| f.orders = vec![order]), "{name}");
        }
    }

    #[test]
    fn each_mode_does_only_its_own() {
        for mode in [Mode::Off, Mode::Log] {
            let mut e = ready(mode);
            e.tick(&facts(mode, T0));
            assert!(e.visit.is_none() && e.mem.set.is_none(), "{mode:?}");
        }

        // One set, and never a second one without the owner.
        let mut e = ready(Mode::One);
        e.tick(&facts(Mode::One, T0));
        assert!(e.mem.set.is_some() && e.mem.one_used);
        let (id, _) = e.begin(T0);
        e.visit_over(id, End::GaveWay, T0);
        e.mem.set = None;
        let mut e = e.restarted();
        e.tick(&facts(Mode::One, T0 + HOUR));
        assert!(e.mem.set.is_none());
        e.tick(&facts(Mode::Log, T0 + HOUR));
        e.tick(&facts(Mode::One, T0 + HOUR));
        assert!(e.mem.set.is_some());

        // Three looks at each page that isn't as expected, then none.
        let mut e = Engine::default();
        let mut looks = Vec::new();
        for i in 0..12 {
            let now = T0 + i * 60;
            e.tick(&facts(Mode::Probe, now));
            if e.visit.is_some() {
                let (id, plan) = e.begin(now);
                let page = if plan == Plan::LookAtAnvil {
                    Page::Anvil
                } else {
                    Page::Buy
                };
                looks.push(page);
                e.page_read(id, page, &Err("different".into()), now);
                assert!(
                    e.about_to_buy(id, 1.0, &Books::new(), now).is_err(),
                    "nothing is bought"
                );
                assert!(!e.may_combine(id));
                e.visit_over(id, End::Fine, now);
            }
        }
        assert_eq!(looks, [[Page::Buy; 3], [Page::Anvil; 3]].concat());
        assert_eq!(
            (e.mem.buy_page, e.mem.anvil, e.mem.set.is_none()),
            (0, 0, true)
        );
        // Without both pages it buys nothing.
        e.tick(&facts(Mode::On, T0 + HOUR));
        assert!(e.visit.is_none() && e.mem.set.is_none());

        // As expected: one look at each. A look that gave way doesn't count.
        let mut e = Engine::default();
        for (i, end) in [End::GaveWay, End::Fine, End::Fine].into_iter().enumerate() {
            let now = T0 + i as u64 * 60;
            e.tick(&facts(Mode::Probe, now));
            let (id, plan) = e.begin(now);
            if end == End::Fine {
                let page = if plan == Plan::LookAtAnvil {
                    Page::Anvil
                } else {
                    Page::Buy
                };
                e.page_read(id, page, &Ok("fine".into()), now);
            }
            e.visit_over(id, end, now);
        }
        assert_eq!((e.mem.buy_probes, e.mem.anvil_probes), (1, 1));
        e.tick(&facts(Mode::Probe, T0 + 300));
        assert!(e.visit.is_none());
        e.tick(&facts(Mode::One, T0 + 305));
        assert!(e.mem.set.is_some(), "the pages were read");
    }

    #[test]
    fn off_stops_every_click_and_frees_the_books() {
        let mut e = four_books();
        tick(&mut e, &[(Q3, 4)], T0 + 60);
        let id = e.visit.as_ref().unwrap().id;
        e.new_settings(&settings(Mode::Off));
        assert_eq!(e.permit(id, T0 + 60), None, "not even the visit that waits");
        e.visit_over(id, End::NotRun, T0 + 60);
        tick(&mut e, &[(Q3, 4)], T0 + 90);
        assert!(e.mem.set.is_none() && e.visit.is_none() && !e.shared().reserves_anything());
        assert_eq!(e.mem.unsold[0].units, 4);

        // In the middle of a visit: no purchase, no combine.
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let (id, _) = e.begin(T0);
        e.new_settings(&settings(Mode::Off));
        assert!(e.about_to_buy(id, 1.0, &Books::new(), T0).is_err() && !e.may_combine(id));
        assert!(e.set().buying.is_none());
    }

    /// "log" is the word of an owner who wants to spend nothing more.
    #[test]
    fn only_one_and_on_buy_the_missing_books() {
        // One of four books, then another mode.
        let changed = |mode: Mode| {
            let mut e = ready(Mode::On);
            e.tick(&facts(Mode::On, T0));
            let (id, _) = e.begin(T0);
            e.buy(id, 1.3e6, 0, T0 + 5);
            e.visit_over(id, End::GaveWay, T0 + 6);
            e.tick(&Facts {
                books: Some(have(&[(Q3, 1)])),
                ..facts(mode, T0 + 60)
            });
            e
        };
        for mode in [Mode::Log, Mode::Probe] {
            let e = changed(mode);
            assert!(e.visit.is_none() && e.mem.set.is_none(), "{mode:?}");
            assert_eq!(e.mem.unsold[0].units, 1);
        }
        for mode in [Mode::One, Mode::On] {
            assert!(matches!(
                changed(mode).begin(T0 + 60).1,
                Plan::Buy { want: 3, .. }
            ));
        }

        // While its visit waits in the queue, or runs already.
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        let mut runs = ready(Mode::On);
        runs.tick(&facts(Mode::On, T0));
        let id = e.visit.as_ref().unwrap().id;
        e.new_settings(&settings(Mode::Log));
        assert_eq!(e.permit(id, T0), None);
        let (id, _) = runs.begin(T0);
        runs.new_settings(&settings(Mode::Log));
        assert_eq!(
            runs.about_to_buy(id, 1.3e6, &Books::new(), T0),
            Err(End::Fine)
        );
        assert!(runs.set().buying.is_none());
        runs.visit_over(id, End::Fine, T0);
        runs.tick(&facts(Mode::Log, T0 + 60));
        assert!(runs.mem.set.is_none());
    }

    #[test]
    fn a_set_is_finished_in_the_other_modes() {
        for mode in [Mode::Log, Mode::Probe, Mode::One] {
            let mut e = four_books();
            e.tick(&Facts {
                books: Some(have(&[(Q3, 4)])),
                ..facts(mode, T0 + 60)
            });
            assert!(matches!(e.begin(T0 + 60).1, Plan::Combine(_)), "{mode:?}");
        }
    }

    #[test]
    fn three_surprises_in_a_row_halt_it() {
        let mut e = four_books();
        let odd = |e: &mut Engine, now: u64| {
            tick(e, &[(Q3, 4)], now);
            let (id, _) = e.begin(now);
            e.visit_over(id, End::Refused("another page".into()), now);
        };
        odd(&mut e, T0 + 60);
        tick(&mut e, &[(Q3, 4)], T0 + 70);
        assert!(e.visit.is_none(), "it waits a while");
        odd(&mut e, T0 + 1000);
        assert!(e.mem.halted.is_none());
        // Only a visit that ends well begins the count anew, not what an odd one did.
        let mut lucky = e.restarted();
        tick(&mut lucky, &[(Q3, 2), (Q4, 1)], T0 + 2000);
        assert_eq!((lucky.set().combines(), lucky.mem.surprises), (1, 2));
        let (id, _) = lucky.begin(T0 + 2000);
        lucky.visit_over(id, End::Fine, T0 + 2005);
        assert_eq!(lucky.mem.surprises, 0);
        odd(&mut e, T0 + 2000);
        assert!(e.mem.halted.is_some());

        // It keeps the books for some hours and clicks nothing, also after a restart.
        let mut e = e.restarted();
        tick(&mut e, &[(Q3, 4)], T0 + 3000);
        assert!(e.visit.is_none() && e.mem.set.is_some());
        let mut later = e.restarted();
        tick(&mut later, &[(Q3, 4)], T0 + SET_MAX + 5);
        assert!(later.mem.set.is_none() && later.mem.halted.is_some());
        // Until the owner changes a setting.
        let mut f = facts(Mode::On, T0 + 3005);
        f.books = Some(have(&[(Q3, 4)]));
        f.settings.allowed.push("A new line".into());
        e.tick(&f);
        assert!(e.mem.halted.is_none() && e.visit.is_some());
    }

    #[test]
    fn visits_that_lead_nowhere_end_the_set() {
        let mut e = four_books();
        for i in 1..=u64::from(MAX_TRIES) {
            tick(&mut e, &[(Q3, 4)], T0 + i * 100);
            let (id, _) = e.begin(T0 + i * 100);
            e.visit_over(id, End::NoPage("no anvil page".into()), T0 + i * 100);
        }
        assert_eq!((e.mem.surprises, e.set().tries), (0, MAX_TRIES));
        tick(&mut e, &[(Q3, 4)], T0 + 1000);
        assert!(e.mem.set.is_none());
    }

    /// Each opens the bazaar and closes it again.
    #[test]
    fn visits_that_are_always_cut_off_end_too() {
        let mut e = ready(Mode::On);
        let mut visits = Vec::new();
        for t in (0..SET_MAX).step_by(5) {
            e.tick(&facts(Mode::On, T0 + t));
            if let Some(id) = e.visit.as_ref().map(|v| v.id) {
                e.permit(id, T0 + t);
                e.visit_over(id, End::GaveWay, T0 + t + 4);
                visits.push(t);
            } else if e.mem.set.is_none() {
                break;
            }
        }
        assert_eq!(visits.len(), MAX_GAVE_WAY as usize);
        assert!(visits[1] >= 20 && visits[2] - visits[1] >= 60 && visits[3] - visits[2] >= 300);
        assert!(e.mem.set.is_none() && !e.mem.rest.is_empty());

        // One that buys a book is none of them.
        let mut e = ready(Mode::On);
        e.tick(&facts(Mode::On, T0));
        e.mem.gave_way = 8;
        let (id, _) = e.begin(T0);
        e.buy(id, 1.3e6, 0, T0);
        e.visit_over(id, End::GaveWay, T0);
        assert_eq!(e.mem.gave_way, 1);

        // Looks at the pages.
        let mut e = Engine::default();
        let mut looks = 0;
        for t in (0..SET_MAX).step_by(5) {
            e.tick(&facts(Mode::Probe, T0 + t));
            if let Some(id) = e.visit.as_ref().map(|v| v.id) {
                e.visit_over(id, End::NotRun, T0 + t);
                looks += 1;
            }
        }
        assert_eq!(looks, 2 * MAX_GAVE_WAY, "ten for each page");
    }

    /// A full disk, or a line on "Combine Items" that nobody has read.
    #[test]
    fn what_another_visit_would_only_find_again_halts_at_once() {
        let mut e = four_books();
        tick(&mut e, &[(Q3, 4)], T0 + 60);
        let (id, _) = e.begin(T0 + 60);
        e.visit_over(id, End::Hopeless("the anvil says \"Cost\"".into()), T0 + 65);
        assert!(e
            .mem
            .halted
            .as_ref()
            .is_some_and(|why| why.contains("Cost")));
        tick(&mut e, &[(Q3, 4)], T0 + 3000);
        assert!(e.visit.is_none() && e.shared().reserved("Enchanted Book", Some(Q3)));

        queue("buy");
        with_engine(|e| {
            let books = have(&[(Q3, 2)]);
            let id = e.visits;
            e.permit(id, unix_now()).unwrap();
            assert_eq!(e.about_to_buy(id, 1.3e6, &books, unix_now()), Ok(()));
        });
        assert_eq!(noted(true), Ok(()));
        assert!(matches!(noted(false), Err(End::Hopeless(_))));
        assert!(
            told().contains("2 bought for 2600000, 0 combined"),
            "{}",
            told()
        );
    }

    /// In Limbo, at a login, with a full inventory.
    #[test]
    fn a_visit_that_the_queue_dropped_is_over() {
        let mut e = four_books();
        tick(&mut e, &[(Q3, 4)], T0 + 60);
        let id = e.visit.as_ref().unwrap().id;
        e.dropped(id + 1, T0 + 65);
        assert!(e.visit.is_some());
        let mut runs = four_books();
        tick(&mut runs, &[(Q3, 4)], T0 + 60);
        let (running, _) = runs.begin(T0 + 60);
        runs.dropped(running, T0 + 65);
        assert!(runs.visit.is_some(), "it answers for itself");
        e.dropped(id, T0 + 65);
        assert_eq!((e.visit.is_none(), e.mem.gave_way), (true, 1));
    }

    #[test]
    fn a_permit_is_good_once_and_not_for_long() {
        let mut e = four_books();
        tick(&mut e, &[(Q3, 4)], T0 + 60);
        let id = e.visit.as_ref().unwrap().id;
        assert_eq!(e.permit(id + 1, T0 + 60), None);
        assert_eq!(
            e.permit(id, T0 + 60 + PERMIT_SECS + 1),
            None,
            "it waited in the queue"
        );
        assert!(!e.may_combine(id), "no permit");
        assert!(e.permit(id, T0 + 70).is_some());
        assert_eq!(e.permit(id, T0 + 70), None);
        assert!(e.may_combine(id));
        // Another visit than the one that runs says nothing.
        e.after_combine(id + 1, &have(&[(Q3, 2), (Q4, 1)]), T0 + 70);
        e.visit_over(id + 1, End::Fine, T0 + 70);
        assert!(e.visit.is_some() && e.set().combines() == 0);
        // One that never answers doesn't block it forever.
        tick(&mut e, &[(Q3, 4)], T0 + 70 + VISIT_MAX + 1);
        assert_eq!(e.visit.as_ref().map(|v| v.id), None);
    }

    #[test]
    fn the_books_of_a_set_are_kept_from_every_seller() {
        let e = four_books();
        let shared = e.shared();
        assert!(shared.reserves_anything());
        for (name, tag) in [
            ("Quantum III", None),
            ("quantum v", None),
            ("Enchanted Book", Some(Q4)),
        ] {
            assert!(shared.reserved(name, tag), "{name}");
        }
        assert!(!shared.reserved("Quantum II", Some("ENCHANTMENT_QUANTUM_2")));
        assert!(shared.keeps_from_auction("Enchanted Book", Some("ENCHANTED_BOOK")));
        assert!(shared.keeps_from_auction("Quantum V", None));
        assert!(!shared.keeps_from_auction("Hyperion", Some("HYPERION")));
        // A loop that died gives them back.
        let dead = Shared {
            until: Some(Instant::now()),
            ..shared
        };
        assert!(!dead.reserves_anything() && !dead.reserved("Quantum III", None));

        // An unsold book that isn't here keeps no other book from the auctions.
        let mut e = ready(Mode::On);
        e.mem.unsold.push(unsold("CHARM"));
        assert!(
            e.shared().keeps_from_auction("Enchanted Book", None),
            "nobody has looked yet"
        );
        e.books = Some(have(&[("ENCHANTMENT_CHARM_5", 1)]));
        assert!(e.shared().keeps_from_auction("Enchanted Book", None));
        e.books = Some(have(&[(Q3, 1)]));
        assert!(!e.shared().keeps_from_auction("Enchanted Book", None));
        assert!(!Engine::default()
            .shared()
            .keeps_from_auction("Enchanted Book", None));
    }

    /// The other parts of the bot ask the functions of the module.
    #[test]
    fn a_running_set_stops_the_other_sellers() {
        let id = queue("combine");
        with_engine(|e| {
            e.lease = Some(Instant::now() + LEASE);
        });
        assert!(reserves_anything() && reserved("Quantum IV", None));
        assert!(crate::bazaar_pricing::never_sell(
            "Enchanted Book",
            Some(Q3)
        ));
        assert!(!crate::bazaar_pricing::never_sell(
            "Sharpness VI",
            Some("ENCHANTMENT_SHARPNESS_6")
        ));
        assert!(keeps_from_auction("Enchanted Book", Some("ENCHANTED_BOOK")));
        visit_over(id, End::Fine);
        with_engine(|e| e.mem.set = None);
        assert!(
            !reserves_anything() && !crate::bazaar_pricing::never_sell("Enchanted Book", Some(Q3))
        );
    }

    #[test]
    fn the_config_is_read_with_care() {
        let config = |text: &str| -> Settings {
            configure(&toml::from_str(text).unwrap());
            globals().settings.read().clone()
        };
        let s = config("");
        assert_eq!(
            (s.mode, s.max_coins, s.max_open, s.max_per_day),
            (Mode::Off, 8e6, 2, 6)
        );
        assert_eq!(
            s.lines.iter().map(Line::id).collect::<Vec<_>>(),
            ["QUANTUM_3_5", "BIG_BRAIN_3_5"]
        );
        assert_eq!(config("book_combine = \"On\"").mode, Mode::On);
        assert_eq!(
            config("book_combine = \"yes\"").mode,
            Mode::Off,
            "a word it doesn't know"
        );
        assert!(
            config("book_only = [\"QUANTUM_1_5\"]").lines.is_empty(),
            "not all of them"
        );
        assert_eq!(config("book_only = []").lines, Line::all());
    }

    #[test]
    fn a_memory_nobody_can_read_stays_halted() {
        let mut e = Engine::default();
        e.halt("unreadable");
        (e.mem.buy_page, e.mem.anvil) = (1, 1);
        e.tick(&facts(Mode::On, T0));
        assert!(e.mem.halted.is_some() && e.mem.set.is_none());
        e.tick(&facts(Mode::Log, T0 + 5));
        e.tick(&facts(Mode::On, T0 + 10));
        assert!(e.mem.set.is_some());
    }

    #[test]
    fn a_book_that_never_sells_is_forgotten() {
        let mut e = ready(Mode::Log);
        e.mem.unsold.push(unsold("CHARM"));
        tick(&mut e, &[], T0);
        assert_eq!(e.mem.unsold.len(), 1);
        tick(&mut e, &[], T0 + UNSOLD_MAX);
        assert!(e.mem.unsold.is_empty());
    }
}
