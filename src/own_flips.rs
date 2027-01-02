//! The owner's limits on flips of the own finder (`finder = "BAF_FINDER"`).
//!
//! Coflnet's blacklist, minimum profit and price cap only cover the flips
//! Coflnet sends. A flip of the own finder passes none of them, so the bot
//! checks these itself, whatever the finder sends:
//!
//! - nothing is bought unless `finder_buy_flips` is on;
//! - nothing on `finder_skip_items`, nothing over `finder_max_price`;
//! - `own_flips_per_hour` at most, and `own_flips_max_open_coins` in unsold ones;
//! - with a full auction house too, but only while fewer than
//!   `own_flips_max_waiting` goods wait in the inventory for a place;
//! - none for 24 hours at `finder_day_stop_loss` or after
//!   `finder_stop_after_losses` losing buys in a row;
//! - none in breaks and the last `own_flips_minutes_before_break` before one, in
//!   short pauses, cleanups or without room in the inventory;
//! - no stacks: every price here is for one item;
//! - the auction that opens must show the item and the price the finder named,
//!   else it is closed without a click, also if it opens late ([`Watch`]).
//!
//! Every flip leaves lines starting with `[OwnFlip]` and its auction uuid:
//! taken or not and why, the times of command, windows and clicks, the result,
//! the listing and the sale. The buys are kept in `own_flips.json` next to the
//! executable, because every rest break restarts the bot.
//!
//! What was bought the bot lists itself ([`listing`]).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::ah_ledger::{self, after_claim_tax, item_key, listing_fee, AhLot, CollectReport};
use crate::auction_ownership::{self, normalize_item_name};
use crate::config::Config;
use crate::listing_guard;
use crate::types::Flip;
use crate::utils::format_number_with_separators as coins;

mod listing;
pub use listing::{lists_itself, run as list_what_was_bought, without_hidden_goods};
#[cfg(test)]
mod replay;

/// `finder` of the flips our own finder sends.
pub const FINDER: &str = "BAF_FINDER";
/// File name of the persisted buys, next to the executable.
const STATE_FILE: &str = "own_flips.json";
/// Auctions this account can have up at the same time.
const AH_SLOTS: usize = 20;
/// Own flips opened in an hour at most, won or not. Each one is a command and a
/// window, and a finder gone wrong could send hundreds.
const MAX_TRIES_PER_HOUR: usize = 20;
/// A flip that waited longer than this for its turn is dropped: a bargain is
/// gone by then, and what is still there was more likely priced wrong by us.
const MAX_WAIT: Duration = Duration::from_secs(3);
/// So long a flip on its way counts as a buy, and "You purchased" can be its.
const ON_THE_WAY_SECS: u64 = 60;
/// So long after an own flip has ended its auction view may still open. The
/// slowest of 1,458 views came 3.9 s after its command (logs 12-19 to 12-26).
const LATE_VIEW_MS: u64 = 30_000;
/// So many inventory slots stay free after a buy: with fewer than 5 the bot
/// claims nothing any more (`is_inventory_near_full`).
const FREE_INVENTORY_SLOTS: usize = 4;
/// Buys are forgotten this long after the sale, unsold ones after the buy, like
/// the lots of the AH ledger.
const KEEP_SECS: u64 = 30 * DAY;
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// Bought for less: common talismans that Hypixel doesn't let us auction. They wait
/// for no place, and the profit watchdog doesn't count them either.
const JUNK: u64 = 100_000;
/// Hypixel's buy button. On a sold auction of our own the same gold nugget
/// collects the money and closes the view, and the pre-click on Confirm then
/// lands in a window that never opened (the click before the 2026-12-01 ban).
pub const BUY_BUTTON: &str = "Buy Item Right Now";

pub fn is_own(flip: &Flip) -> bool {
    flip.finder.as_deref() == Some(FINDER)
}

/// Whether an entry of `multisocket_urls` is a finder and not a Coflnet socket.
pub fn is_feed(url: &str) -> bool {
    let url = url.trim();
    !url.is_empty() && !url.contains("coflnet") && !url.contains("/modsocket")
}

/// The finders to connect to. Without an address in the config there are none, and
/// then nothing of an own finder is ever received or bought.
pub fn feeds(config: &Config) -> Vec<String> {
    let extra = config.multisocket_urls.iter();
    let extra = extra.filter(|url| is_feed(url) && url.trim() != config.websocket_url);
    let own = config
        .finder_ws_url
        .iter()
        .filter(|url| !url.trim().is_empty());
    let mut feeds: Vec<String> = Vec::new();
    for url in extra.chain(own).map(|url| url.trim().to_string()) {
        if !feeds.contains(&url) {
            feeds.push(url);
        }
    }
    feeds
}

/// What to connect to for the finder at `url`. Always with a path: without one the
/// request would begin with "GET ?token=…", which no HTTP server takes.
pub fn feed_address(url: &str, token: &str) -> String {
    let url = url.trim_end_matches('/');
    if token.is_empty() {
        format!("{url}/")
    } else {
        format!("{url}/?token={token}")
    }
}

// ── Limits ──────────────────────────────────────────────────────────────────

/// The `finder_*` limits of the config.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    on: bool,
    /// `finder_skip_items`, each as lower-case words.
    skip: Vec<String>,
    max_price: u64,
    buys_per_hour: u64,
    max_waiting: u64,
    max_open_coins: u64,
    before_break_secs: u64,
    day_stop_loss: u64,
    stop_after_losses: u64,
    /// `ah_hide_held_goods`, for [`listing`] like the next two.
    hide_held: bool,
    /// For [`listing`]: percent of the finder's target, and `auction_duration_hours`.
    list_percent: f64,
    list_hours: u64,
}

impl Limits {
    pub fn from_config(config: &Config) -> Self {
        Self {
            on: config.finder_buy_flips,
            skip: config
                .finder_skip_items
                .iter()
                .map(|entry| normalize_item_name(entry))
                .filter(|entry| !entry.is_empty())
                .collect(),
            max_price: config.finder_max_price,
            buys_per_hour: config.own_flips_per_hour,
            max_waiting: config.own_flips_max_waiting,
            max_open_coins: config.own_flips_max_open_coins,
            before_break_secs: config.own_flips_minutes_before_break.saturating_mul(60),
            day_stop_loss: config.finder_day_stop_loss,
            // 0 would stop before the first buy.
            stop_after_losses: config.finder_stop_after_losses.max(1),
            hide_held: config.ah_hide_held_goods,
            // "nan" is a number in TOML.
            list_percent: Some(config.own_flips_list_percent)
                .filter(|percent| percent.is_finite())
                .map_or(100.0, |percent| percent.clamp(80.0, 100.0)),
            list_hours: config.auction_duration_hours,
        }
    }

    /// The skip list entry whose words are in this item name or SkyBlock id.
    fn blocks(&self, name_or_id: &str) -> Option<&str> {
        let words = format!(" {} ", normalize_item_name(name_or_id));
        self.skip
            .iter()
            .find(|entry| words.contains(&format!(" {} ", entry)))
            .map(String::as_str)
    }
}

static LIMITS: Lazy<RwLock<Arc<Limits>>> =
    Lazy::new(|| RwLock::new(Arc::new(Limits::from_config(&Config::default()))));

/// Take over the limits: at startup and whenever the panel saves the config.
pub fn configure(config: &Config) {
    let new = Arc::new(Limits::from_config(config));
    let old = std::mem::replace(&mut *LIMITS.write(), new.clone());
    if old != new {
        info!(
            "[OwnFlip] Buying own flips is {}: at most {} coins each, {} an hour, {} in unsold ones, fewer than {} goods waiting for an AH slot, none in the last {} min before a break, stop for 24 h at -{} or {} losing buys in a row, {} skip list entries; listed at {}% of the target",
            if new.on { "ON" } else { "off" },
            coins(new.max_price),
            new.buys_per_hour,
            coins(new.max_open_coins),
            new.max_waiting,
            new.before_break_secs / 60,
            coins(new.day_stop_loss),
            new.stop_after_losses,
            new.skip.len(),
            new.list_percent
        );
    }
}

fn limits() -> Arc<Limits> {
    LIMITS.read().clone()
}

/// A listing price from the finder, raised to the bot's own 5% loss limit when
/// the buy price is known. Only used in finder-only mode: next to Coflnet
/// [`listing`] prices what the bot bought from the finder.
pub fn listing_price(list_at: u64, buy_price: Option<u64>) -> u64 {
    list_at.max(buy_price.map_or(0, |buy| crate::new_item_pricing::max_loss_floor(buy, 0)))
}

// ── What the bot is doing ───────────────────────────────────────────────────

/// What the bot is doing while a flip waits for its decision.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// AH flips are switched off in the panel.
    pub ah_flips_off: bool,
    /// A rest break has begun, its last bazaar visit included, or the panel's
    /// Disconnect button was pressed.
    pub on_break: bool,
    /// When the next rest break is due in Unix seconds, None = not planned.
    pub break_at: Option<u64>,
    pub short_pause: bool,
    /// The bazaar cleanup after a login.
    pub cleanup: bool,
    pub login: bool,
    pub limbo: bool,
    /// An item is stuck in the slot of the auction window: nothing can be listed.
    pub listing_blocked: bool,
    /// Empty inventory slots.
    pub free_slots: usize,
    /// The bot's inventory, None = not read yet.
    pub inventory: Option<String>,
    /// The cap for all flips, 0 = off.
    pub max_auction_price: u64,
}

impl Scene {
    fn refusal(&self) -> Option<&'static str> {
        if self.ah_flips_off {
            Some("AH flips are switched off")
        } else if let Some(why) = self.busy() {
            Some(why)
        } else if self.listing_blocked {
            Some("an item is stuck in the auction window")
        } else if self.free_slots <= FREE_INVENTORY_SLOTS {
            Some("the inventory is full")
        } else {
            None
        }
    }

    /// Why nothing at all is begun right now, a listing neither.
    fn busy(&self) -> Option<&'static str> {
        if self.on_break {
            Some("a break has begun")
        } else if self.short_pause {
            Some("a short pause is on")
        } else if self.login {
            Some("the login is not finished")
        } else if self.cleanup {
            Some("the cleanup after the login is running")
        } else if self.limbo {
            Some("the bot is in Limbo")
        } else {
            None
        }
    }
}

/// Entries in the bot's "Manage Auctions" snapshot.
pub fn auction_count(my_auctions_json: Option<&str>) -> Option<usize> {
    serde_json::from_str::<Vec<serde::de::IgnoredAny>>(my_auctions_json?)
        .ok()
        .map(|entries| entries.len())
}

// ── The book ────────────────────────────────────────────────────────────────

/// One own flip that was bought.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Buy {
    uuid: String,
    /// As Hypixel's chat names it, like the lot in the AH ledger.
    name: String,
    price: u64,
    /// Unix seconds.
    at: u64,
    /// When it was sold and what that left after all fees.
    #[serde(default)]
    sold: Option<(u64, i64)>,
    /// What the finder says it is worth.
    #[serde(default)]
    target: u64,
    /// Uuid of the item itself, from the auction that passed the check.
    #[serde(default)]
    item: Option<String>,
    /// When it was listed for the first time.
    #[serde(default)]
    listed_at: Option<u64>,
}

/// No more buys until then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Stop {
    /// Unix seconds.
    until: u64,
    why: String,
    /// The loss and the losing buys that were allowed. Changing one of them in
    /// the panel looks again. None = holds whatever is set.
    #[serde(default)]
    limits: Option<(u64, u64)>,
}

/// A flip that was taken and whose result is not known yet.
#[derive(Debug, Clone)]
struct OnTheWay {
    uuid: String,
    name: String,
    price: u64,
    target: u64,
    at: u64,
    /// Its auction was opened. Before that "You purchased" is another flip's.
    opened: bool,
    /// "Putting coins in escrow..." came, and no refusal.
    paid: bool,
    lost: bool,
    item: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Book {
    /// In buying order.
    #[serde(default)]
    buys: Vec<Buy>,
    #[serde(default)]
    stop: Option<Stop>,
    /// Sales before this time are out of the losing row: they led to a stop that
    /// is over. Without it three losses would stop every following day as well.
    #[serde(default)]
    row_from: u64,
    /// Unix seconds of the buys the dry run would have made in the last hour.
    #[serde(default)]
    dry: Vec<u64>,
    #[serde(skip)]
    on_the_way: Vec<OnTheWay>,
    /// Unix seconds of the flips opened in the last hour.
    #[serde(skip)]
    tries: VecDeque<u64>,
    /// Auctions an own flip had claimed and left untouched ([`given_back`]).
    #[serde(skip)]
    given_back: VecDeque<String>,
}

/// What a decision rests on besides the limits and the book.
struct Facts<'a> {
    scene: &'a Scene,
    /// Unsold lots of the AH ledger.
    lots: &'a [AhLot],
    /// We listed this item at this price ourselves.
    ours: bool,
    waiting: Waiting,
    now_ms: u64,
}

/// Unsold goods that are not up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Waiting {
    /// They need a place in the auction house, Coflnet's flips included.
    for_a_place: usize,
    /// Of these, bought a moment ago and still to be claimed into the inventory.
    unclaimed: usize,
}

impl OnTheWay {
    fn counts(&self, now: u64) -> bool {
        !self.lost && now.saturating_sub(self.at) < ON_THE_WAY_SECS
    }
}

impl Book {
    /// Why `flip` may not be bought, None = it may.
    fn refusal(&mut self, flip: &Flip, limits: &Limits, facts: &Facts) -> Option<String> {
        let (price, now) = (flip.starting_bid, facts.now_ms / 1000);
        // As Hypixel's API and Coflnet write it: it goes into a command, and the
        // check for a second purchase compares the text.
        let id_ok = flip.uuid.as_deref().is_some_and(|u| {
            u.len() == 32 && u.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        });
        if !id_ok {
            return Some("its auction id is not usable".to_string());
        }
        if price == 0 {
            return Some("it has no price".to_string());
        }
        // The open auction is compared with the name.
        if item_key(&flip.item_name).is_empty() {
            return Some("it has no name".to_string());
        }
        if listing_guard::has_count_prefix(&flip.item_name) {
            return Some("it is a stack".to_string());
        }
        if let Some(entry) = limits.blocks(&flip.item_name) {
            return Some(format!("\"{}\" is on finder_skip_items", entry));
        }
        if price > limits.max_price {
            return Some(format!("over finder_max_price {}", coins(limits.max_price)));
        }
        let cap = facts.scene.max_auction_price;
        if cap > 0 && price > cap {
            return Some(format!("over max_auction_price {}", coins(cap)));
        }
        if after_claim_tax(flip.target).saturating_sub(listing_fee(flip.target)) <= price {
            return Some("its target leaves no profit after fees".to_string());
        }
        // Its bed would be clicked until it lifts: only Coflnet's flips do that.
        if flip
            .purchase_at_ms
            .is_some_and(|at| at > facts.now_ms as i64)
        {
            return Some("it is still in its grace period".to_string());
        }
        if facts.ours {
            return Some("it looks like our own auction".to_string());
        }
        if let Some(why) = facts.scene.refusal() {
            return Some(why.to_string());
        }
        // A good bought late is not sold before the break, or not even listed.
        let to_break = facts.scene.break_at.map(|at| at.saturating_sub(now));
        if let Some(left) = to_break.filter(|left| *left < limits.before_break_secs) {
            return Some(format!("the next break is {} min away", left / 60));
        }
        let coming = self.coming(now);
        let free = facts.scene.free_slots;
        if free <= FREE_INVENTORY_SLOTS + coming + facts.waiting.unclaimed {
            return Some(format!(
                "{} inventory slots are free, {} goods still come in and {} slots have to stay free",
                free,
                coming + facts.waiting.unclaimed,
                FREE_INVENTORY_SLOTS
            ));
        }
        let waiting = (facts.waiting.for_a_place + coming) as u64;
        if waiting >= limits.max_waiting {
            return Some(format!(
                "{} goods wait for an auction slot already",
                waiting
            ));
        }
        let open = self.open_coins(facts.lots, now);
        if open.saturating_add(price) > limits.max_open_coins {
            return Some(format!(
                "{} coins are tied up in unsold own flips, {} are allowed",
                coins(open),
                coins(limits.max_open_coins)
            ));
        }
        let bought = self.used_this_hour(limits, now);
        if bought >= limits.buys_per_hour {
            return Some(format!(
                "{} of {} buys this hour are used",
                bought, limits.buys_per_hour
            ));
        }
        if self.tries_this_hour(now) >= MAX_TRIES_PER_HOUR {
            return Some(format!(
                "{} own flips were tried this hour",
                MAX_TRIES_PER_HOUR
            ));
        }
        if let Some(why) = self.stopped(limits, facts.lots, now) {
            return Some(format!("no more buys for now: {}", why));
        }
        None
    }

    /// Coins in own flips that are not sold, those on their way included. One that
    /// left the AH ledger without a sale counts for a day.
    fn open_coins(&self, ledger: &[AhLot], now: u64) -> u64 {
        let coming = self.on_the_way.iter().filter(|f| f.counts(now));
        let lots = self.lots_of_buys(ledger);
        let unsold = self.buys.iter().zip(lots).filter(|(buy, lot)| {
            buy.sold.is_none() && (lot.is_some() || now.saturating_sub(buy.at) < DAY)
        });
        let paid = unsold.map(|(buy, _)| buy.price);
        coming.map(|f| f.price).chain(paid).sum()
    }

    fn coming(&self, now: u64) -> usize {
        self.on_the_way.iter().filter(|f| f.counts(now)).count()
    }

    /// Buys of the last 60 minutes, flips on their way included.
    fn buys_this_hour(&self, now: u64) -> u64 {
        let bought = self
            .buys
            .iter()
            .filter(|b| now.saturating_sub(b.at) < HOUR)
            .count();
        (bought + self.coming(now)) as u64
    }

    /// The same for the hourly limit: while buying is off, the buys the dry run
    /// would have made count too.
    fn used_this_hour(&self, limits: &Limits, now: u64) -> u64 {
        let dry = self.dry.iter().filter(|at| now.saturating_sub(**at) < HOUR);
        self.buys_this_hour(now) + if limits.on { 0 } else { dry.count() as u64 }
    }

    fn tries_this_hour(&self, now: u64) -> usize {
        self.tries
            .iter()
            .filter(|at| now.saturating_sub(**at) < HOUR)
            .count()
    }

    fn take(&mut self, flip: &Flip, now: u64) {
        self.tries.retain(|at| now.saturating_sub(*at) < HOUR);
        self.tries.push_back(now);
        self.on_the_way
            .retain(|f| now.saturating_sub(f.at) < ON_THE_WAY_SECS);
        self.on_the_way.push(OnTheWay {
            uuid: flip.uuid.clone().unwrap_or_default(),
            name: flip.item_name.clone(),
            price: flip.starting_bid,
            target: flip.target,
            at: now,
            opened: false,
            paid: false,
            lost: false,
            item: None,
        });
    }

    fn coming_flip(&mut self, uuid: &str) -> Option<&mut OnTheWay> {
        self.on_the_way.iter_mut().rev().find(|f| f.uuid == uuid)
    }

    /// The checked auction showed which item it is. True when a buy that is in
    /// the file already learned it.
    fn note_item(&mut self, uuid: &str, item: Option<String>) -> bool {
        if item.is_none() {
            return false;
        }
        if let Some(flip) = self.coming_flip(uuid) {
            flip.item = item;
            return false;
        }
        let nameless = |b: &&mut Buy| b.uuid == uuid && b.item.is_none();
        let Some(buy) = self.buys.iter_mut().rev().find(nameless) else {
            return false;
        };
        buy.item = item;
        true
    }

    /// It was not bought: the next flip may go. A late "You purchased" still
    /// finds it.
    fn lost(&mut self, uuid: &str) {
        for flip in self.on_the_way.iter_mut().filter(|f| f.uuid == uuid) {
            flip.lost = true;
        }
    }

    /// It was not opened, or closed without a click. Coflnet's copy of the
    /// auction may still be bought, and that is no own buy.
    fn give_back(&mut self, uuid: &str) {
        self.on_the_way.retain(|f| f.uuid != uuid);
        self.given_back.push_back(uuid.to_string());
        if self.given_back.len() > MAX_TRIES_PER_HOUR {
            self.given_back.pop_front();
        }
    }

    /// The own flip that "You purchased" is about: one that was opened and cost
    /// exactly this. It has the item's name, or Hypixel took the coins for it:
    /// a name in another spelling must not hide a buy from the limits, and a flip
    /// of Coflnet at the same price must not become an own buy.
    fn bought(&mut self, name: &str, price: u64, now: u64) -> Option<&Buy> {
        let fits = |f: &OnTheWay| {
            let named = same_item(name, &f.name);
            let recent = now.saturating_sub(f.at) < ON_THE_WAY_SECS;
            (f.opened && f.price == price && recent && (named || f.paid))
                .then_some((f.paid, named, !f.lost))
        };
        let best = self.on_the_way.iter().enumerate();
        let (_, i) = best.filter_map(|(i, f)| Some((fits(f)?, i))).max()?;
        let flip = self.on_the_way.remove(i);
        self.buys.push(Buy {
            uuid: flip.uuid,
            name: name.trim().to_string(),
            price,
            at: now,
            sold: None,
            target: flip.target,
            item: flip.item,
            listed_at: None,
        });
        self.buys.last()
    }

    fn sold(&mut self, name: &str, price: u64, profit: i64, now: u64) -> Option<&Buy> {
        let key = item_key(name);
        let buy = self
            .buys
            .iter_mut()
            .find(|b| b.sold.is_none() && b.price == price && item_key(&b.name) == key)?;
        buy.sold = Some((now, profit));
        Some(buy)
    }

    /// For each buy its unsold lot in the AH ledger, None when it is gone.
    fn lots_of_buys<'a>(&self, ledger: &'a [AhLot]) -> Vec<Option<&'a AhLot>> {
        let mut rest: Vec<&AhLot> = ledger.iter().collect();
        self.buys
            .iter()
            .map(|buy| {
                if buy.sold.is_some() {
                    return None;
                }
                let key = item_key(&buy.name);
                let i = rest
                    .iter()
                    .position(|l| l.cost == Some(buy.price) && item_key(&l.name) == key)?;
                Some(rest.remove(i))
            })
            .collect()
    }

    /// The sum of the last 24 hours and the losing buys in a row up to the latest.
    /// The sum has the sales and what unsold goods would lose at their list price.
    /// The row has all sales since the last stop, and the unsold goods that are
    /// listed under cost or went up 24 hours ago (without a listing: were bought).
    /// Any other unsold good says nothing yet: it neither ends the row nor adds
    /// to it.
    fn last_day(&self, ledger: &[AhLot], now: u64) -> (i64, u64) {
        let (mut sum, mut in_a_row) = (0, 0);
        for (buy, lot) in self.buys.iter().zip(self.lots_of_buys(ledger)) {
            let lost = match (buy.sold, lot) {
                (Some((at, profit)), _) => {
                    if now.saturating_sub(at) < DAY {
                        sum += profit;
                    }
                    if at < self.row_from {
                        continue;
                    }
                    profit < 0
                }
                (None, Some(lot)) => {
                    let left = left_if_sold(buy, lot).unwrap_or(0);
                    sum += left.min(0);
                    let on_offer = now.saturating_sub(buy.listed_at.unwrap_or(buy.at));
                    if left >= 0 && on_offer < DAY {
                        continue;
                    }
                    true
                }
                // Gone from the ledger.
                (None, None) => continue,
            };
            in_a_row = if lost { in_a_row + 1 } else { 0 };
        }
        (sum, in_a_row)
    }

    /// Why nothing is bought for now, None = it is. Once stopped it stays so for
    /// 24 hours, also over a restart.
    fn stopped(&mut self, limits: &Limits, ledger: &[AhLot], now: u64) -> Option<String> {
        let allowed = (limits.day_stop_loss, limits.stop_after_losses);
        let known = self
            .stop
            .as_ref()
            .filter(|s| now < s.until && s.limits.is_none_or(|l| l == allowed));
        if let Some(stop) = known {
            return Some(stop.why.clone());
        }
        if let Some(over) = self.stop.as_ref().filter(|s| s.until <= now) {
            self.row_from = over.until;
        }
        let (sum, in_a_row) = self.last_day(ledger, now);
        let why = if sum < 0 && sum.unsigned_abs() >= limits.day_stop_loss {
            format!("own flips stand at {}", signed(sum))
        } else if in_a_row >= limits.stop_after_losses {
            format!("{} losing buys in a row", in_a_row)
        } else {
            return None;
        };
        warn!("[OwnFlip] No more buys for 24 hours: {}", why);
        self.stop = Some(Stop {
            until: now + DAY,
            why: why.clone(),
            limits: Some(allowed),
        });
        self.save(now);
        Some(why)
    }

    fn save(&mut self, now: u64) {
        self.buys.retain(|b| {
            let last = b.sold.map_or(b.at, |(at, _)| at);
            now.saturating_sub(last) < KEEP_SECS
        });
        self.dry.retain(|at| now.saturating_sub(*at) < HOUR);
        if let Some(path) = state_path() {
            if let Err(e) = self.write(&path) {
                warn!("[OwnFlip] Failed to write {}: {}", path.display(), e);
            }
        }
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        crate::utils::write_atomic(path, &serde_json::to_vec_pretty(self)?, false)
    }

    /// A damaged file hides what was bought and lost: no buys for 24 hours then.
    /// It is kept as `.json.bad`, like the AH ledger's.
    fn load(path: &Path, now: u64) -> Self {
        let read = match std::fs::read(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => Err(e.to_string()),
            Ok(json) => serde_json::from_slice(&json).map_err(|e| e.to_string()),
        };
        read.unwrap_or_else(|e| {
            warn!(
                "[OwnFlip] {} is unreadable, no more buys for 24 hours: {}",
                path.display(),
                e
            );
            let book = Self {
                stop: Some(Stop {
                    until: now + DAY,
                    why: format!("{} was unreadable", STATE_FILE),
                    limits: None,
                }),
                ..Self::default()
            };
            let kept = std::fs::rename(path, path.with_extension("json.bad"));
            if let Err(e) = kept.and_then(|()| book.write(path)) {
                warn!("[OwnFlip] Failed to replace {}: {}", path.display(), e);
            }
            book
        })
    }
}

/// What a buy leaves after all fees if it sells at its list price. One that came
/// back unsold: at the last one.
fn left_if_sold(buy: &Buy, lot: &AhLot) -> Option<i64> {
    let last = lot.target.filter(|_| lot.fees > 0);
    let price = lot.listed_price.or(last)?;
    Some(after_claim_tax(price) as i64 - lot.fees as i64 - buy.price as i64)
}

fn signed(amount: i64) -> String {
    let sign = if amount < 0 { "-" } else { "+" };
    format!("{}{}", sign, coins(amount.unsigned_abs()))
}

static BOOK: Lazy<Mutex<Book>> = Lazy::new(|| {
    Mutex::new(match state_path() {
        Some(path) => Book::load(&path, now_ms() / 1000),
        None => Book::default(),
    })
});

fn state_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(STATE_FILE))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

// ── A flip's way through the bot ────────────────────────────────────────────

/// Decide on an own flip that just arrived, and log it. While buying is off
/// nothing is taken: the log says what would be, and a flip that would be bought
/// uses up its hour like a real buy.
///
/// `claim(uuid, keep)` says whether nobody else had the auction before, and with
/// `keep` marks it as seen. It is asked last: a refused flip must not hide
/// Coflnet's copy of the same auction.
pub fn take(flip: &Flip, scene: &Scene, claim: impl FnOnce(&str, bool) -> bool) -> bool {
    let limits = limits();
    let lots = ah_ledger::open_lots();
    let ours = i64::try_from(flip.starting_bid).is_ok_and(|price| {
        let (_, at_price) = auction_ownership::listing_stats(&flip.item_name, price, 0);
        at_price.is_some()
    });
    let now_ms = now_ms();
    let now = now_ms / 1000;
    let goods = scene.inventory.as_deref().map(listing::goods);
    let facts = Facts {
        scene,
        lots: &lots,
        ours,
        waiting: listing::waiting(&lots, goods.as_deref(), now),
        now_ms,
    };
    let uuid = flip.uuid.as_deref().unwrap_or("-");

    let mut book = BOOK.lock();
    let mut why = book.refusal(flip, &limits, &facts);
    if why.is_none() && !claim(uuid, limits.on) {
        why = Some("this auction came before".to_string());
    }
    let state = match &why {
        Some(_) => String::new(),
        None => {
            if limits.on {
                book.take(flip, now);
            } else {
                book.dry.push(now);
                book.save(now);
            }
            format!(
                " | buy {} of {} this hour, {} goods wait for an AH slot, {} coins in unsold ones, last 24 h {}",
                book.used_this_hour(&limits, now),
                limits.buys_per_hour,
                facts.waiting.for_a_place,
                coins(book.open_coins(&lots, now)),
                signed(book.last_day(&lots, now).0)
            )
        }
    };
    drop(book);

    let taken = limits.on && why.is_none();
    info!(
        "[OwnFlip] {} {} | {} for {}, target {}{}",
        uuid,
        match (&why, limits.on) {
            (None, true) => "taken".to_string(),
            (Some(why), true) => format!("not taken: {}", why),
            (None, false) =>
                "not taken: finder_buy_flips is off; else it would be taken".to_string(),
            (Some(why), false) => format!("not taken: finder_buy_flips is off; else: {}", why),
        },
        flip.item_name,
        coins(flip.starting_bid),
        coins(flip.target),
        state
    );
    taken
}

/// Coflnet sends an auction that came before. True, once, if it was an own flip
/// that claimed it and then left it untouched: Coflnet's copy may be bought.
pub fn given_back(uuid: &str) -> bool {
    let mut book = BOOK.lock();
    let i = book.given_back.iter().position(|u| u == uuid);
    i.and_then(|i| book.given_back.remove(i)).is_some()
}

/// An own flip the queue is waiting for. Dropped when the queue is done with it,
/// however its command ended: from then on it can't be opened any more.
#[must_use]
pub struct Opened(());

impl Drop for Opened {
    fn drop(&mut self) {
        finished();
    }
}

/// The queue is about to open a flip that was taken. None = drop it: a pause
/// began meanwhile or it waited too long.
pub fn start(flip: &Flip, scene: &Scene) -> Option<Opened> {
    let limits = limits();
    let received_at = flip.received_at.unwrap_or_else(Instant::now);
    let waited = received_at.elapsed();
    let why = if !limits.on {
        Some("finder_buy_flips is off".to_string())
    } else if waited > MAX_WAIT {
        Some(format!(
            "it waited {:.1} s for its turn",
            waited.as_secs_f64()
        ))
    } else {
        scene.refusal().map(str::to_string)
    };
    let uuid = flip.uuid.clone().unwrap_or_default();
    if let Some(why) = why {
        info!("[OwnFlip] {} not sent: {}", uuid, why);
        BOOK.lock().give_back(&uuid);
        return None;
    }
    if let Some(coming) = BOOK.lock().coming_flip(&uuid) {
        coming.opened = true;
    }
    *OPENING.write() = Some(Opening {
        uuid,
        received_at,
        reached_us: Default::default(),
        answer: Mutex::new(None),
        refused: AtomicBool::new(false),
        item: OnceLock::new(),
    });
    let mut watch = WATCH.write();
    watch.start(Wanted::of(flip, Some(limits)));
    CHECK_UNTIL.store(watch.until, Ordering::Release);
    Some(Opened(()))
}

/// The bot task is about to send the `/viewauction` of `flip`. False = it must
/// not go out: the queue has given up this own flip after a stall, or it is too
/// old by now.
pub fn may_send(flip: &Flip) -> bool {
    let own = is_own(flip);
    if !own && !checks_view() {
        return true;
    }
    let too_old = own && flip.received_at.is_some_and(|at| at.elapsed() > MAX_WAIT);
    let go = !too_old && WATCH.write().send(flip);
    if own && go {
        mark(Step::Command);
    }
    go
}

/// The queue is done with the own flip, one way or another.
fn finished() {
    let mut watch = WATCH.write();
    watch.finish(mono_ms());
    CHECK_UNTIL.store(watch.until, Ordering::Release);
    drop(watch);
    let opening = OPENING.write().take();
    let Some(opening) = opening else { return };
    let (sent, paid) = (
        opening.reached(Step::Command),
        opening.reached(Step::Escrow),
    );
    let answer = opening.answer.lock().take();
    let refused = opening.refused.load(Ordering::Relaxed) && !opening.reached(Step::BuyClick);
    let mut book = BOOK.lock();
    if !sent || refused {
        book.give_back(&opening.uuid);
    } else if !paid || answer.is_some() {
        // Hypixel can refuse after "Putting coins in escrow" too, and refunds then.
        book.lost(&opening.uuid);
    } else if let Some(coming) = book.coming_flip(&opening.uuid) {
        coming.paid = true;
    }
    if book.note_item(&opening.uuid, opening.item.get().cloned()) {
        book.save(now_ms() / 1000);
    }
    drop(book);
    let no_answer = match (sent, paid) {
        (false, _) => "not sent",
        (true, true) => "paid",
        (true, false) => "no answer",
    };
    info!(
        "[OwnFlip] {} result: {} | ms after it arrived: {}",
        opening.uuid,
        answer.as_deref().unwrap_or(no_answer),
        opening.times()
    );
}

/// Whether Hypixel took the coins for this own flip. "You purchased" then means
/// it, and not a flip of Coflnet with the same name and price.
pub fn paid(uuid: &str) -> bool {
    let paid_now =
        |o: &Opening| o.uuid == uuid && o.reached(Step::Escrow) && o.answer.lock().is_none();
    if OPENING.read().as_ref().is_some_and(paid_now) {
        return true;
    }
    BOOK.lock().coming_flip(uuid).is_some_and(|f| f.paid)
}

/// "You purchased `name` for `price` coins!", after the AH ledger has it.
pub fn note_bought(name: &str, price: u64) {
    let now = now_ms() / 1000;
    // The chat line can come before the queue is done with the flip.
    let opening = OPENING.read().as_ref().map(|o| {
        let paid = o.reached(Step::Escrow) && o.answer.lock().is_none();
        (o.uuid.clone(), paid, o.item.get().cloned())
    });
    let mut book = BOOK.lock();
    if let Some((uuid, paid, item)) = opening {
        if let Some(coming) = book.coming_flip(&uuid) {
            coming.paid |= paid;
            coming.item = item;
        }
    }
    if let Some(buy) = book.bought(name, price, now) {
        info!(
            "[OwnFlip] {} bought | {} for {}",
            buy.uuid,
            name,
            coins(price)
        );
        book.save(now);
    }
}

/// A listing went up at `price` and is in the AH ledger.
pub fn note_listed(price: u64) {
    let (limits, lots, now) = (limits(), ah_ledger::open_lots(), now_ms() / 1000);
    let mut book = BOOK.lock();
    let mut listed = Vec::new();
    for (i, (buy, lot)) in book.buys.iter().zip(book.lots_of_buys(&lots)).enumerate() {
        let Some(lot) = lot else { continue };
        if lot.listed_price != Some(price) || now.saturating_sub(lot.touched_unix) > 5 {
            continue;
        }
        listed.push(i);
        info!(
            "[OwnFlip] {} listed | {} at {}, bought for {}, would leave {}",
            buy.uuid,
            buy.name,
            coins(price),
            coins(buy.price),
            signed(left_if_sold(buy, lot).unwrap_or(0))
        );
    }
    if listed.is_empty() {
        return;
    }
    for i in listed {
        book.buys[i].listed_at.get_or_insert(now);
    }
    book.stopped(&limits, &lots, now);
    book.save(now);
}

/// The money of a sale was collected and booked in the AH ledger.
pub fn note_sold(sale: &CollectReport) {
    let (Some(price), Some(profit)) = (sale.cost, sale.profit) else {
        return;
    };
    let (limits, lots, now) = (limits(), ah_ledger::open_lots(), now_ms() / 1000);
    let mut book = BOOK.lock();
    let Some(buy) = book.sold(&sale.item, price, profit, now) else {
        return;
    };
    info!(
        "[OwnFlip] {} sold | {} bought for {}, brought {}, fees {}, profit {} after {:.1} h",
        buy.uuid,
        buy.name,
        coins(price),
        coins(sale.coins),
        coins(sale.fees),
        signed(profit),
        now.saturating_sub(buy.at) as f64 / HOUR as f64
    );
    book.stopped(&limits, &lots, now);
    book.save(now);
}

// ── The open auction ────────────────────────────────────────────────────────

/// The steps of a purchase whose times are logged.
#[derive(Debug, Clone, Copy)]
pub enum Step {
    Command,
    View,
    BuyClick,
    /// With `skip` in the same burst as the buy click, before its window opens.
    ConfirmClick,
    ConfirmWindow,
    Escrow,
}
const STEP_NAMES: [&str; 6] = [
    "command",
    "view",
    "buy click",
    "confirm click",
    "confirm window",
    "escrow",
];

/// What came of the own flip the queue is waiting for, for its result line.
struct Opening {
    uuid: String,
    received_at: Instant,
    /// Microseconds from the flip's arrival to each [`Step`], 0 = not reached.
    reached_us: [AtomicU64; STEP_NAMES.len()],
    /// Hypixel's answer, or why the view was refused. The first one counts.
    answer: Mutex<Option<String>>,
    /// We refused its view, and somebody may still buy it.
    refused: AtomicBool,
    /// Uuid of the item in the view that passed the check.
    item: OnceLock<String>,
}

impl Opening {
    fn reached(&self, step: Step) -> bool {
        self.reached_us[step as usize].load(Ordering::Relaxed) > 0
    }

    fn times(&self) -> String {
        let step = |(name, us): (&&str, &AtomicU64)| match us.load(Ordering::Relaxed) {
            0 => format!("{} -", name),
            us => format!("{} {:.1}", name, us as f64 / 1000.0),
        };
        let steps: Vec<String> = STEP_NAMES.iter().zip(&self.reached_us).map(step).collect();
        steps.join(", ")
    }
}

/// What an auction view has to show before its buy button is clicked.
#[derive(Debug, Clone)]
struct Wanted {
    uuid: String,
    name: String,
    price: u64,
    /// Of an own flip, None = one of Coflnet's.
    limits: Option<Arc<Limits>>,
}

impl Wanted {
    fn of(flip: &Flip, limits: Option<Arc<Limits>>) -> Self {
        Self {
            uuid: flip.uuid.clone().unwrap_or_default(),
            name: flip.item_name.clone(),
            price: flip.starting_bid,
            limits,
        }
    }
}

/// Which auction may be bought while an own flip's view can still open.
///
/// A view doesn't say which `/viewauction` it answers. The one of an own flip can
/// open after the queue has given the flip up, in the middle of the next purchase
/// or claim. So from the start of an own flip until [`LATE_VIEW_MS`] after its
/// end a buy button is only clicked if the view shows what the flip opened last
/// has named, whoever clicks.
#[derive(Debug, Clone)]
struct Watch {
    /// The own flip the queue is waiting for.
    own: Option<Wanted>,
    /// The flip whose `/viewauction` went out last. None = nothing may be bought.
    sent: Option<Wanted>,
    /// When the checks end, in [`mono_ms`].
    until: u64,
}

impl Watch {
    const OFF: Self = Self {
        own: None,
        sent: None,
        until: 0,
    };

    fn start(&mut self, own: Wanted) {
        *self = Self {
            own: Some(own),
            sent: None,
            until: u64::MAX,
        };
    }

    /// `flip` is about to be opened. False = an own flip nobody waits for.
    fn send(&mut self, flip: &Flip) -> bool {
        if !is_own(flip) {
            self.sent = Some(Wanted::of(flip, None));
            return true;
        }
        let waiting = |own: &&Wanted| Some(own.uuid.as_str()) == flip.uuid.as_deref();
        let Some(own) = self.own.as_ref().filter(waiting) else {
            return false;
        };
        self.sent = Some(own.clone());
        true
    }

    /// Nobody waits for the own flip any more, so nobody buys it.
    fn finish(&mut self, now: u64) {
        self.own = None;
        self.sent.take_if(|sent| sent.limits.is_some());
        self.until = now + LATE_VIEW_MS;
    }

    fn refusal(&self, view: &View, now: u64) -> Option<String> {
        if now >= self.until {
            return None;
        }
        match &self.sent {
            Some(wanted) => check_view(view, wanted),
            None => Some("no flip is waiting for it".to_string()),
        }
    }
}

/// Written before a command goes out and when it has ended, so the packet hook
/// finds them free.
static WATCH: RwLock<Watch> = parking_lot::const_rwlock(Watch::OFF);
static OPENING: RwLock<Option<Opening>> = parking_lot::const_rwlock(None);
/// `until` of [`WATCH`]. As long as no own flip was opened it is 0, and every
/// other purchase only pays for this load.
static CHECK_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Whether an open auction view must pass [`view_refusal`] before a click.
pub fn checks_view() -> bool {
    let until = CHECK_UNTIL.load(Ordering::Acquire);
    until != 0 && mono_ms() < until
}

/// Milliseconds since the first call. Unlike the wall clock it never jumps.
fn mono_ms() -> u64 {
    static START: Lazy<Instant> = Lazy::new(Instant::now);
    START.elapsed().as_millis() as u64
}

/// What an auction view shows; None = not readable.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub item: Option<String>,
    /// How many of it. 0 = no item there.
    pub count: i32,
    /// SkyBlock id of the item.
    pub tag: Option<String>,
    /// Its own uuid; stackable items have none.
    pub uuid: Option<String>,
    /// "Buy it now: N coins" in the item's lore.
    pub item_price: Option<u64>,
    /// Name of the gold nugget in slot 31, "" when it can't be read. None = another
    /// item is there, like the bed of a grace period.
    pub button: Option<String>,
    /// "Price: N coins" in the lore of slot 31.
    pub button_price: Option<u64>,
}

impl View {
    fn has_buy_button(&self) -> bool {
        let button = self.button.as_deref().unwrap_or("").trim();
        button.eq_ignore_ascii_case(BUY_BUTTON)
    }
}

/// Why the open auction view may not be bought, None = it shows what the flip
/// opened last has named. Never waits: the packet hook calls it.
pub fn view_refusal(view: &View) -> Option<String> {
    let Some(watch) = WATCH.try_read() else {
        return Some("the check is busy".to_string());
    };
    let why = watch.refusal(view, mono_ms());
    // What is about to be bought is found again by its uuid when it is listed.
    let own = watch
        .sent
        .as_ref()
        .filter(|w| why.is_none() && w.limits.is_some());
    if let (Some(own), Some(item), Some(opening)) = (own, &view.uuid, OPENING.try_read()) {
        if let Some(o) = opening.as_ref().filter(|o| o.uuid == own.uuid) {
            let _ = o.item.set(item.clone());
        }
    }
    why
}

fn check_view(view: &View, wanted: &Wanted) -> Option<String> {
    // Coflnet's flips are bought from a bed too, and whatever their button says.
    if wanted.limits.is_some() && !view.has_buy_button() {
        let button = view.button.as_deref().unwrap_or("");
        return Some(format!("the button is \"{}\"", button.trim()));
    }
    let Some(item) = view.item.as_deref() else {
        return Some("the item is not readable".to_string());
    };
    if !same_item(item, &wanted.name) {
        return Some(format!("the item is \"{}\"", item));
    }
    if wanted.limits.is_some() && view.count > 1 {
        return Some(format!("it is a stack of {}", view.count));
    }
    let blocked = wanted.limits.as_ref().and_then(|limits| {
        let by_tag = || view.tag.as_deref().and_then(|tag| limits.blocks(tag));
        limits.blocks(item).or_else(by_tag)
    });
    if let Some(entry) = blocked {
        return Some(format!("\"{}\" is on finder_skip_items", entry));
    }
    let prices = [view.item_price, view.button_price];
    if prices == [None, None] {
        return Some("the price is not readable".to_string());
    }
    prices
        .into_iter()
        .flatten()
        .find(|shown| *shown != wanted.price)
        .map(|shown| format!("the price is {}", coins(shown)))
}

/// The flip of Coflnet's whose `/viewauction` went out last, for [`rehearse`].
static OPENED_LAST: Mutex<Option<Wanted>> = parking_lot::const_mutex(None);
/// How many more views [`rehearse`] looks at before the next start.
static REHEARSALS: AtomicU64 = AtomicU64::new(40);

/// The `/viewauction` of `flip` went out.
pub fn note_opened(flip: &Flip) {
    if REHEARSALS.load(Ordering::Relaxed) > 0 {
        *OPENED_LAST.lock() = Some(Wanted::of(flip, None));
    }
}

/// What the check of an own flip says to the view of a flip of Coflnet's: whether it
/// reads real views right shows before an own flip depends on it. None = enough seen.
pub fn rehearse(view: &View) -> Option<String> {
    let wanted = OPENED_LAST.lock().take()?;
    REHEARSALS.fetch_sub(1, Ordering::Relaxed);
    Some(verdict(view, wanted))
}

fn verdict(view: &View, wanted: Wanted) -> String {
    let limits = Limits {
        skip: Vec::new(),
        ..Limits::from_config(&Config::default())
    };
    let wanted = Wanted {
        limits: Some(Arc::new(limits)),
        ..wanted
    };
    match check_view(view, &wanted) {
        None => "it would be bought".to_string(),
        Some(why) => format!("it would be refused, {}", why),
    }
}

/// The window shows a name plain. Coflnet writes it with colour codes, also
/// between two stars, and with a count or marks of its own.
fn same_item(a: &str, b: &str) -> bool {
    let key = |name: &str| item_key(&crate::challenge::item_key(name));
    key(a) == key(b)
}

/// A step of the running purchase was reached. The first time counts. Never
/// waits: the packet hook calls it.
pub fn mark(step: Step) {
    if !checks_view() {
        return;
    }
    let Some(opening) = OPENING.try_read() else {
        return;
    };
    // Before its own command only an earlier purchase gets here.
    let started = |o: &&Opening| matches!(step, Step::Command) || o.reached(Step::Command);
    if let Some(o) = opening.as_ref().filter(started) {
        let us = (o.received_at.elapsed().as_micros() as u64).max(1);
        let _ = o.reached_us[step as usize].compare_exchange(
            0,
            us,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }
}

/// What came of the running purchase, for its result line.
pub fn note_answer(text: &str) {
    if !checks_view() {
        return;
    }
    let opening = OPENING.read();
    if let Some(o) = opening.as_ref().filter(|o| o.reached(Step::Command)) {
        o.answer.lock().get_or_insert_with(|| text.to_string());
    }
}

/// The open `view` is refused because of `why` and closed without a click.
pub fn note_refused(view: &View, why: &str) {
    note_answer(&format!("view refused: {}", why));
    // With another button nobody can buy it: it is sold, or our own.
    let for_sale = view.button.is_none() || view.has_buy_button();
    if let Some(o) = OPENING.read().as_ref() {
        o.refused.store(for_sale, Ordering::Relaxed);
    }
}

/// Tests that open own flips share the state above: one at a time, and each
/// starts with the check off.
#[cfg(test)]
pub(crate) fn test_turn() -> parking_lot::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = parking_lot::const_mutex(());
    let turn = TURN.lock();
    *WATCH.write() = Watch::OFF;
    CHECK_UNTIL.store(0, Ordering::Release);
    turn
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const UUID: &str = "22a24aad0ef745fd88cac64aaa25a15f";
    const ITEM: &str = "0d703744-71f6-4932-aa7b-6ee092b36dd1";
    /// 2026-12-26 08:00 UTC.
    pub(super) const NOW: u64 = 1_798_272_000;

    fn limits_with(change: impl FnOnce(&mut Config)) -> Limits {
        let mut config = Config {
            finder_buy_flips: true,
            ..Config::default()
        };
        change(&mut config);
        Limits::from_config(&config)
    }

    fn limits_on() -> Limits {
        limits_with(|_| {})
    }

    fn flip(name: &str, price: u64) -> Flip {
        Flip {
            item_name: name.to_string(),
            starting_bid: price,
            target: price * 2,
            finder: Some(FINDER.to_string()),
            profit_perc: None,
            purchase_at_ms: None,
            uuid: Some(UUID.to_string()),
            list_at: None,
            received_at: None,
        }
    }

    /// Nothing in the way.
    fn quiet() -> Scene {
        Scene {
            free_slots: 20,
            ..Scene::default()
        }
    }

    pub(super) fn lot(name: &str, cost: u64, listed_price: Option<u64>) -> AhLot {
        AhLot {
            name: name.to_string(),
            cost: Some(cost),
            fees: listed_price.map_or(0, listing_fee),
            listed_price,
            touched_unix: NOW,
            ..AhLot::default()
        }
    }

    fn buy(name: &str, price: u64, at: u64, sold: Option<(u64, i64)>) -> Buy {
        Buy {
            uuid: UUID.to_string(),
            name: name.to_string(),
            price,
            at,
            sold,
            target: price * 2,
            item: None,
            listed_at: None,
        }
    }

    fn book(buys: Vec<Buy>) -> Book {
        Book {
            buys,
            ..Book::default()
        }
    }

    fn ask(book: &mut Book, limits: &Limits, flip: &Flip, scene: &Scene, lots: &[AhLot]) -> String {
        let facts = Facts {
            scene,
            lots,
            ours: false,
            waiting: Waiting::default(),
            now_ms: NOW * 1000,
        };
        book.refusal(flip, limits, &facts).unwrap_or_default()
    }

    /// The answer to an ordinary flip in a quiet moment, "" = it may be bought.
    fn ask_plain(book: &mut Book, limits: &Limits, lots: &[AhLot]) -> String {
        ask(
            book,
            limits,
            &flip("Pulse Artifact", 8_000_000),
            &quiet(),
            lots,
        )
    }

    #[test]
    fn a_flip_of_coflnets_rehearses_the_check() {
        let view = |button: &str, price: u64| View {
            item: Some("Pulse Artifact".to_string()),
            count: 1,
            item_price: Some(price),
            button: Some(button.to_string()),
            button_price: Some(price),
            ..View::default()
        };
        let asked = || Wanted::of(&flip("§6Pulse Artifact", 8_000_000), None);
        let say = |view: View| verdict(&view, asked());
        assert_eq!(say(view(BUY_BUTTON, 8_000_000)), "it would be bought");
        assert_eq!(
            say(view("Buy it now", 8_000_000)),
            "it would be refused, the button is \"Buy it now\""
        );
        assert_eq!(
            say(view(BUY_BUTTON, 9_000_000)),
            "it would be refused, the price is 9,000,000"
        );
    }

    #[test]
    fn no_address_means_no_connection() {
        let feeds_of = |toml: &str| feeds(&toml::from_str(toml).expect("a config"));
        assert!(feeds(&Config::default()).is_empty() && feeds_of("").is_empty());
        for none in [
            "finder_ws_url = \"\"",
            "finder_ws_url = \"  \"\nfinder_buy_flips = true",
            "multisocket_urls = [\"\", \" \", \"wss://us-sky.coflnet.com/modsocket\"]",
        ] {
            assert!(feeds_of(none).is_empty(), "{none}");
        }
        let both =
            "finder_ws_url = \"ws://127.0.0.1:1\"\nmultisocket_urls = [\"ws://127.0.0.1:1 \"]";
        assert_eq!(feeds_of(both), ["ws://127.0.0.1:1"]);
        // And with an address nothing is bought before the switch is on.
        assert!(!Limits::from_config(&Config::default()).on);
    }

    /// Real case, 2027-01-01: "GET ?token=… HTTP/1.1" is no HTTP request, and the finder
    /// hung up on the bot 205 times ("Handshake not finished").
    #[test]
    fn the_finder_is_asked_with_a_path() {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        use tokio_tungstenite::tungstenite::handshake::client::generate_request;
        for (url, token, line) in [
            ("ws://127.0.0.1:1", "x", "GET /?token=x HTTP/1.1"),
            ("ws://127.0.0.1:1/", "x", "GET /?token=x HTTP/1.1"),
            ("ws://127.0.0.1:1/feed", "x", "GET /feed/?token=x HTTP/1.1"),
            ("ws://127.0.0.1:1", "", "GET / HTTP/1.1"),
        ] {
            let request = feed_address(url, token).into_client_request().expect("an address");
            let (bytes, _) = generate_request(request).expect("a request");
            let text = String::from_utf8(bytes).expect("text");
            assert_eq!(text.lines().next(), Some(line), "{url}");
        }
    }

    #[test]
    fn an_ordinary_flip_inside_all_limits_passes() {
        assert_eq!(ask_plain(&mut Book::default(), &limits_on(), &[]), "");
    }

    #[test]
    fn the_default_is_off_with_careful_limits() {
        let limits = Limits::from_config(&Config::default());
        assert!(!limits.on);
        assert_eq!(limits.max_price, 20_000_000);
        assert_eq!(limits.buys_per_hour, 3);
        assert_eq!(limits.max_waiting, 2);
        assert_eq!(
            (limits.before_break_secs, limits.list_percent),
            (3600, 98.5)
        );
        assert!(!limits.hide_held);
        assert_eq!(limits.max_open_coins, 200_000_000);
        assert_eq!(limits.day_stop_loss, 15_000_000);
        assert_eq!(limits.stop_after_losses, 3);
    }

    #[test]
    fn the_default_skip_list_covers_the_owners_blacklist() {
        let limits = limits_on();
        // Names from the Hypixel API, 2026-12-25/26, and SkyBlock ids.
        for blocked in [
            "Cursed Skull Skin",
            "Mutated Helianthus Helmet Skin",
            "PET_SKIN_ORCHID_MANTIS_PETAL",
            "JERRY_BARN_SKIN",
            "◆ Lightning Rune III",
            "UNIQUE_RUNE_AXE_SOUL_SLICE",
            "RUNE",
            "Ocean Dye",
            "DYE_CYCLAMEN",
            "Travel Scroll to Spirit Cave",
            "PARK_SPIRIT_CAVE_TRAVEL_SCROLL",
            "Withered Pooch Sword",
            "STARRED_POOCH_SWORD",
            "Clover Helmet",
            "EDIBLE_MACE",
            "PROSPECTING_BOOTS",
            "Plasma Nucleus",
            "[Lvl 100] Ender Dragon",
            "PET_ENDER_DRAGON",
            "Withered Midas' Sword ✪✪✪✪✪",
            "STARRED_MIDAS_STAFF",
            "Heroic Hyperion ✪✪✪✪✪➍",
            "\u{e068} Precise Terminator ✪✪✪✪✪➎",
            "Jaded Boots of Divan",
            "Runeblade Talisman",
            "Pocket Espresso Machine",
        ] {
            assert!(limits.blocks(blocked).is_some(), "{blocked}");
        }
        for allowed in [
            "Pulse Artifact",
            "[Lvl 100] Blue Whale",
            "\u{e068} Shadow Assassin Helmet ✪✪✪",
            "Aspect of the Dragons",
            "FROZEN_AMULET",
            // Words are compared, not letters.
            "Runebook",
            "Skinny Boots",
        ] {
            assert_eq!(limits.blocks(allowed), None, "{allowed}");
        }
        let why = ask(
            &mut Book::default(),
            &limits,
            &flip("◆ Lightning Rune III", 5_000_000),
            &quiet(),
            &[],
        );
        assert_eq!(why, "\"rune\" is on finder_skip_items");
    }

    #[test]
    fn nothing_over_the_highest_price_is_bought() {
        let ask_price = |limits: &Limits, scene: &Scene, price| {
            let flip = flip("Pulse Artifact", price);
            ask(&mut Book::default(), limits, &flip, scene, &[])
        };
        let limits = limits_on();
        assert_eq!(ask_price(&limits, &quiet(), 20_000_000), "");
        assert_eq!(
            ask_price(&limits, &quiet(), 20_000_001),
            "over finder_max_price 20,000,000"
        );
        // The cap for all flips holds too.
        let capped = Scene {
            max_auction_price: 10_000_000,
            ..quiet()
        };
        assert_eq!(
            ask_price(&limits, &capped, 10_000_001),
            "over max_auction_price 10,000,000"
        );
        // 0 buys nothing, it is not "off".
        let none = limits_with(|c| c.finder_max_price = 0);
        assert_ne!(ask_price(&none, &quiet(), 1), "");
    }

    #[test]
    fn unusable_flips_are_refused() {
        let refused = |change: fn(&mut Flip)| {
            let mut flip = flip("Pulse Artifact", 8_000_000);
            change(&mut flip);
            ask(&mut Book::default(), &limits_on(), &flip, &quiet(), &[])
        };
        for uuid in [
            None,
            Some(""),
            Some("22a24aad0ef745fd88cac64a /lobby"),
            Some("22A24AAD0EF745FD88CAC64AAA25A15F"),
            Some("22a24aad-0ef7-45fd-88ca-c64aaa25a15f"),
        ] {
            let mut flip = flip("Pulse Artifact", 8_000_000);
            flip.uuid = uuid.map(str::to_string);
            let why = ask(&mut Book::default(), &limits_on(), &flip, &quiet(), &[]);
            assert_eq!(why, "its auction id is not usable", "{uuid:?}");
        }
        assert_eq!(refused(|f| f.starting_bid = 0), "it has no price");
        assert_eq!(refused(|f| f.item_name = "?".to_string()), "it has no name");
        let stack = |f: &mut Flip| f.item_name = "§f15x Reassembled Golemheart".to_string();
        assert_eq!(refused(stack), "it is a stack");
        // 8.1M bring 7.94M after the listing fee and the claim tax.
        let no_profit = "its target leaves no profit after fees";
        assert_eq!(refused(|f| f.target = 8_100_000), no_profit);
        assert_eq!(refused(|f| f.target = 0), no_profit);
        assert_eq!(refused(|f| f.target = 8_200_000), "");
        assert_eq!(
            refused(|f| f.purchase_at_ms = Some(NOW as i64 * 1000 + 1)),
            "it is still in its grace period"
        );
        assert_eq!(refused(|f| f.purchase_at_ms = Some(NOW as i64 * 1000)), "");
    }

    #[test]
    fn our_own_auction_is_not_opened() {
        let scene = quiet();
        let facts = Facts {
            scene: &scene,
            lots: &[],
            ours: true,
            waiting: Waiting::default(),
            now_ms: NOW * 1000,
        };
        let flip = flip("Pulse Artifact", 8_000_000);
        let why = Book::default().refusal(&flip, &limits_on(), &facts);
        assert_eq!(why.as_deref(), Some("it looks like our own auction"));
    }

    #[test]
    fn breaks_pauses_cleanups_and_a_full_inventory_stop_buys() {
        type Case = (fn(&mut Scene), &'static str);
        let cases: [Case; 8] = [
            (|s| s.ah_flips_off = true, "AH flips are switched off"),
            (|s| s.on_break = true, "a break has begun"),
            (|s| s.short_pause = true, "a short pause is on"),
            (|s| s.login = true, "the login is not finished"),
            (
                |s| s.cleanup = true,
                "the cleanup after the login is running",
            ),
            (|s| s.limbo = true, "the bot is in Limbo"),
            (|s| s.free_slots = 4, "the inventory is full"),
            (
                |s| s.listing_blocked = true,
                "an item is stuck in the auction window",
            ),
        ];
        for (change, why) in cases {
            let mut scene = quiet();
            change(&mut scene);
            let flip = flip("Pulse Artifact", 8_000_000);
            assert_eq!(
                ask(&mut Book::default(), &limits_on(), &flip, &scene, &[]),
                why
            );
        }
    }

    #[test]
    fn nothing_is_bought_in_the_last_hour_before_a_break() {
        let ask_at = |limits: &Limits, break_at| {
            let scene = Scene {
                break_at,
                ..quiet()
            };
            let flip = flip("Pulse Artifact", 8_000_000);
            ask(&mut Book::default(), limits, &flip, &scene, &[])
        };
        let limits = limits_on();
        // Not planned yet right after the login.
        assert_eq!(ask_at(&limits, None), "");
        assert_eq!(ask_at(&limits, Some(NOW + HOUR)), "");
        let soon = "the next break is 59 min away";
        assert_eq!(ask_at(&limits, Some(NOW + HOUR - 1)), soon);
        // It is late, and the night's break is a break too.
        let late = "the next break is 0 min away";
        assert_eq!(ask_at(&limits, Some(NOW - 600)), late);
        let shorter = limits_with(|c| c.own_flips_minutes_before_break = 15);
        assert_eq!(ask_at(&shorter, Some(NOW + 15 * 60)), "");
        assert_ne!(ask_at(&shorter, Some(NOW + 15 * 60 - 1)), "");
        let off = limits_with(|c| c.own_flips_minutes_before_break = 0);
        assert_eq!(ask_at(&off, Some(NOW - 600)), "");
    }

    /// The answer to an ordinary flip while these goods wait and slots are free.
    fn ask_with(
        book: &mut Book,
        free_slots: usize,
        for_a_place: usize,
        unclaimed: usize,
    ) -> String {
        let scene = Scene {
            free_slots,
            ..Scene::default()
        };
        let facts = Facts {
            scene: &scene,
            // The auction house is full, and that is no reason.
            lots: &vec![lot("Frozen Amulet", 5_000_000, Some(7_000_000)); 20],
            ours: false,
            waiting: Waiting {
                for_a_place,
                unclaimed,
            },
            now_ms: NOW * 1000,
        };
        let flip = flip("Pulse Artifact", 8_000_000);
        book.refusal(&flip, &limits_on(), &facts)
            .unwrap_or_default()
    }

    #[test]
    fn it_buys_with_a_full_house_while_few_goods_wait() {
        let mut book = Book::default();
        assert_eq!(ask_with(&mut book, 20, 0, 0), "");
        assert_eq!(ask_with(&mut book, 20, 1, 0), "");
        let full = "2 goods wait for an auction slot already";
        assert_eq!(ask_with(&mut book, 20, 2, 0), full);
        // A flip on its way will wait too, until it is lost.
        book.take(&flip("Pulse Artifact", 1), NOW);
        assert_eq!(ask_with(&mut book, 20, 1, 0), full);
        book.lost(UUID);
        assert_eq!(ask_with(&mut book, 20, 1, 0), "");
        let none = limits_with(|c| c.own_flips_max_waiting = 0);
        let why = ask_plain(&mut Book::default(), &none, &[]);
        assert_eq!(why, "0 goods wait for an auction slot already");
    }

    #[test]
    fn four_inventory_slots_stay_free() {
        let mut book = Book::default();
        assert_eq!(ask_with(&mut book, 5, 0, 0), "");
        assert_eq!(ask_with(&mut book, 4, 0, 0), "the inventory is full");
        // One that is still in the claim bin needs a slot as well.
        let full =
            "5 inventory slots are free, 1 goods still come in and 4 slots have to stay free";
        assert_eq!(ask_with(&mut book, 5, 1, 1), full);
        assert_eq!(ask_with(&mut book, 6, 1, 1), "");
        book.take(&flip("Pulse Artifact", 1), NOW);
        assert_eq!(ask_with(&mut book, 5, 0, 0), full);
        assert_eq!(ask_with(&mut book, 6, 0, 0), "");
    }

    #[test]
    fn coins_in_unsold_goods_are_limited() {
        let limits = limits_with(|c| c.own_flips_max_open_coins = 30_000_000);
        let old = NOW - 9 * DAY;
        let mut boots = buy("Glacite Boots", 22_000_000, old, None);
        // On offer since this morning, or it would be a losing buy.
        boots.listed_at = Some(NOW - HOUR);
        let lots = [lot("Glacite Boots", 22_000_000, Some(30_000_000))];
        let mut book = book(vec![boots]);
        assert_eq!(ask_plain(&mut book, &limits, &lots), "");
        // The next one costs 8M: one coin more and it is too much.
        let less = limits_with(|c| c.own_flips_max_open_coins = 29_999_999);
        assert_eq!(
            ask_plain(&mut book, &less, &lots),
            "22,000,000 coins are tied up in unsold own flips, 29,999,999 are allowed"
        );
        // One on its way counts, a sold one doesn't.
        book.take(&flip("Pulse Artifact", 1_000), NOW);
        assert_ne!(ask_plain(&mut book, &limits, &lots), "");
        book.buys[0].sold = Some((NOW, 1));
        assert_eq!(ask_plain(&mut book, &limits, &[]), "");
        // Gone from the ledger without a sale: it counts for a day.
        book.buys[0].sold = None;
        assert_eq!(book.open_coins(&[], NOW), 1_000);
        book.buys[0].at = NOW - DAY + 1;
        assert_eq!(book.open_coins(&[], NOW), 22_001_000);
    }

    #[test]
    fn auctions_are_counted_whatever_their_state() {
        let json = r#"[{"status":"active"},{"status":"sold"},{"status":"expired","lore":["x"]}]"#;
        assert_eq!(auction_count(Some(json)), Some(3));
        assert_eq!(auction_count(Some("[]")), Some(0));
        assert_eq!(auction_count(Some("broken")), None);
        assert_eq!(auction_count(None), None);
    }

    #[test]
    fn buys_per_hour_are_limited() {
        let limits = limits_with(|c| c.own_flips_per_hour = 1);
        let used = "1 of 1 buys this hour are used";
        let sold = Some((NOW, 1_000_000));
        let mut recent = book(vec![buy("Pulse Artifact", 8_000_000, NOW - HOUR + 1, sold)]);
        assert_eq!(ask_plain(&mut recent, &limits, &[]), used);
        let mut older = book(vec![buy("Pulse Artifact", 8_000_000, NOW - HOUR, sold)]);
        assert_eq!(ask_plain(&mut older, &limits, &[]), "");
        // A flip on its way counts until it is lost.
        let mut busy = Book::default();
        busy.take(&flip("Pulse Artifact", 8_000_000), NOW);
        assert_eq!(ask_plain(&mut busy, &limits, &[]), used);
        busy.lost(UUID);
        assert_eq!(ask_plain(&mut busy, &limits, &[]), "");
        // Three an hour without a setting.
        let sold = |at| buy("Pulse Artifact", 8_000_000, at, Some((NOW, 1)));
        let mut two = book(vec![sold(NOW - 60), sold(NOW - 50)]);
        assert_eq!(ask_plain(&mut two, &limits_on(), &[]), "");
        two.buys.push(sold(NOW - 40));
        assert_eq!(
            ask_plain(&mut two, &limits_on(), &[]),
            "3 of 3 buys this hour are used"
        );
        let none = limits_with(|c| c.own_flips_per_hour = 0);
        assert_eq!(
            ask_plain(&mut Book::default(), &none, &[]),
            "0 of 0 buys this hour are used"
        );
        // Sold before midnight, it still counts for its hour.
        let midnight = NOW - NOW % DAY;
        let sold = Some((midnight - 600, 1));
        let mut night = book(vec![buy(
            "Pulse Artifact",
            8_000_000,
            midnight - 1200,
            sold,
        )]);
        night.save(midnight + 60);
        assert_eq!(night.buys_this_hour(midnight + 60), 1);
        assert_eq!(night.buys_this_hour(midnight + HOUR), 0);
        // It is remembered for the losing row, but not for ever.
        night.save(midnight + 29 * DAY);
        assert_eq!(night.buys.len(), 1);
        night.save(midnight + 30 * DAY);
        assert!(night.buys.is_empty());
    }

    #[test]
    fn the_dry_run_uses_up_its_hour_and_real_buys_do_not_care() {
        let on = limits_with(|c| c.own_flips_per_hour = 1);
        let off = Limits {
            on: false,
            ..on.clone()
        };
        let used = "1 of 1 buys this hour are used";
        let mut dry = Book {
            dry: vec![NOW - HOUR + 1],
            ..Book::default()
        };
        assert_eq!(ask_plain(&mut dry, &off, &[]), used);
        assert_eq!(ask_plain(&mut dry, &on, &[]), "");
        dry.dry = vec![NOW - HOUR];
        assert_eq!(ask_plain(&mut dry, &off, &[]), "");
        // A real buy from before the switch was turned off counts too.
        dry.buys = vec![buy("Pulse Artifact", 8_000_000, NOW - 60, Some((NOW, 1)))];
        assert_eq!(ask_plain(&mut dry, &off, &[]), used);
        // It survives a restart, and a file from before it is still read.
        dry.dry = vec![NOW - 60, NOW - 2 * HOUR];
        dry.save(NOW);
        let json = serde_json::to_string(&dry).expect("json");
        let read = |json: &str| serde_json::from_str::<Book>(json).expect("book").dry;
        assert_eq!(read(&json), [NOW - 60]);
        assert!(read(r#"{"buys": []}"#).is_empty());
    }

    #[test]
    fn tries_per_hour_are_limited_even_when_all_are_lost() {
        let mut book = Book::default();
        for i in 0..MAX_TRIES_PER_HOUR as u64 {
            assert_eq!(ask_plain(&mut book, &limits_on(), &[]), "", "{i}");
            book.take(&flip("Pulse Artifact", 8_000_000), NOW - HOUR + 1 + i);
            book.lost(UUID);
        }
        assert_eq!(
            ask_plain(&mut book, &limits_on(), &[]),
            "20 own flips were tried this hour"
        );
    }

    #[test]
    fn it_stops_at_the_loss_limit_of_24_hours() {
        let limits = limits_with(|c| c.finder_stop_after_losses = 9);
        let day_ago = NOW - DAY;
        // -9M sold and an unsold one that would lose 6.4M at its list price:
        // 14M - 1% tax - 2% fee - 20M.
        let mut lossy = book(vec![
            buy(
                "Pulse Artifact",
                9_000_000,
                day_ago,
                Some((NOW, -9_000_000)),
            ),
            buy("Glacite Boots", 20_000_000, day_ago, None),
        ]);
        let lots = [lot("Glacite Boots", 20_000_000, Some(14_000_000))];
        assert_eq!(lossy.last_day(&lots, NOW), (-15_420_000, 2));
        assert_eq!(
            ask_plain(&mut lossy.clone(), &limits, &lots),
            "no more buys for now: own flips stand at -15,420,000"
        );
        // The sold one alone is not enough, and a sale of a day ago is not in the sum.
        lossy.buys[1].sold = Some((day_ago, -6_420_000));
        assert_eq!(lossy.last_day(&[], NOW), (-9_000_000, 2));
        assert_eq!(ask_plain(&mut lossy.clone(), &limits, &[]), "");
        // The gain an unsold good may bring is not counted against the loss.
        lossy.buys[0].sold = Some((NOW, -15_000_000));
        lossy.buys[1].sold = None;
        let lots = [lot("Glacite Boots", 20_000_000, Some(60_000_000))];
        assert_eq!(lossy.last_day(&lots, NOW).0, -15_000_000);
        assert_ne!(ask_plain(&mut lossy, &limits, &lots), "");
        // A sale that brought money does count.
        let mut mixed = book(vec![
            buy("Pulse Artifact", 9_000_000, day_ago, Some((NOW, 5_000_000))),
            buy(
                "Glacite Boots",
                9_000_000,
                day_ago,
                Some((NOW, -16_000_000)),
            ),
        ]);
        assert_eq!(ask_plain(&mut mixed, &limits, &[]), "");
        // Midnight is no fresh start: 23 hours later it still counts.
        let late = NOW + 23 * HOUR;
        assert!(late / DAY > NOW / DAY);
        assert_eq!(mixed.last_day(&[], late).0, -11_000_000);
        assert_eq!(mixed.last_day(&[], NOW + DAY).0, 0);
        // Back in the inventory unsold: its last price still tells the loss.
        let mut back = lot("Glacite Boots", 20_000_000, None);
        (back.target, back.fees) = (Some(14_000_000), listing_fee(14_000_000));
        let unsold = book(vec![buy("Glacite Boots", 20_000_000, NOW - HOUR, None)]);
        assert_eq!(unsold.last_day(&[back.clone()], NOW).0, -6_420_000);
        // Never listed: Coflnet's or the finder's target is no price.
        back.fees = 0;
        assert_eq!(unsold.last_day(&[back], NOW).0, 0);
    }

    #[test]
    fn a_loss_limit_of_zero_stops_at_the_first_loss() {
        let limits = limits_with(|c| c.finder_day_stop_loss = 0);
        assert_eq!(ask_plain(&mut Book::default(), &limits, &[]), "");
        let mut lossy = book(vec![buy("Pulse Artifact", 9, NOW - DAY, Some((NOW, -1)))]);
        assert_ne!(ask_plain(&mut lossy, &limits, &[]), "");
    }

    #[test]
    fn it_stops_after_losing_buys_in_a_row() {
        let limits = two_losses();
        let sold = |profit| {
            buy(
                "Pulse Artifact",
                8_000_000,
                NOW - DAY,
                Some((NOW - 60, profit)),
            )
        };
        let stop = "no more buys for now: 2 losing buys in a row";
        assert_eq!(ask_plain(&mut book(vec![sold(-100_000)]), &limits, &[]), "");
        assert_eq!(
            ask_plain(&mut book(vec![sold(-100_000), sold(-1)]), &limits, &[]),
            stop
        );
        // One that won in between starts the count again.
        let mut won = book(vec![sold(-1), sold(3_000_000), sold(-1)]);
        assert_eq!(ask_plain(&mut won, &limits, &[]), "");
        // An unsold one listed under what it cost is a losing buy already.
        let mut unsold = book(vec![
            sold(-100_000),
            buy("Glacite Boots", 5_000_000, NOW - DAY, None),
        ]);
        let lots = [lot("Glacite Boots", 5_000_000, Some(4_900_000))];
        assert_eq!(ask_plain(&mut unsold, &limits, &lots), stop);
        // 0 means "after the first".
        let first = limits_with(|c| c.finder_stop_after_losses = 0);
        assert_eq!(
            ask_plain(&mut book(vec![sold(-1)]), &first, &[]),
            "no more buys for now: 1 losing buys in a row"
        );
    }

    fn two_losses() -> Limits {
        limits_with(|c| c.finder_stop_after_losses = 2)
    }

    #[test]
    fn three_losses_in_a_row_are_the_default() {
        let sold = |profit| buy("Pulse Artifact", 8_000_000, NOW - DAY, Some((NOW, profit)));
        let mut row = book(vec![sold(-1), sold(-1)]);
        assert_eq!(ask_plain(&mut row, &limits_on(), &[]), "");
        row.buys.push(sold(-1));
        assert_eq!(
            ask_plain(&mut row, &limits_on(), &[]),
            "no more buys for now: 3 losing buys in a row"
        );
    }

    /// What the bot says to the next flip after these buys. "Glacite Boots" cost
    /// 5M and are up for 9M.
    fn ask_after(buys: Vec<Buy>) -> String {
        let lots = [lot("Glacite Boots", 5_000_000, Some(9_000_000))];
        ask_plain(&mut book(buys), &two_losses(), &lots)
    }

    #[test]
    fn an_unsold_good_does_not_end_a_losing_row() {
        let sold = |profit| buy("Pulse Artifact", 8_000_000, NOW - DAY, Some((NOW, profit)));
        let unsold = || buy("Glacite Boots", 5_000_000, NOW - 2 * HOUR, None);
        let stop = "no more buys for now: 2 losing buys in a row";
        assert_eq!(ask_after(vec![sold(-1), sold(-1), unsold()]), stop);
        assert_eq!(ask_after(vec![sold(-1), unsold(), sold(-1)]), stop);
        // It is no losing buy either.
        assert_eq!(ask_after(vec![sold(-1), unsold()]), "");
        // One that was sold at a profit in between ends the row.
        assert_eq!(ask_after(vec![sold(-1), sold(1), sold(-1), unsold()]), "");
    }

    #[test]
    fn a_good_unsold_after_24_hours_is_a_losing_buy() {
        let sold = |profit| buy("Pulse Artifact", 8_000_000, NOW - DAY, Some((NOW, profit)));
        let unsold = |hours: u64, minutes: u64| {
            let age = hours * HOUR + minutes * 60;
            buy("Glacite Boots", 5_000_000, NOW - age, None)
        };
        let stop = "no more buys for now: 2 losing buys in a row";
        assert_eq!(ask_after(vec![unsold(23, 59), sold(-1)]), "");
        assert_eq!(ask_after(vec![unsold(24, 1), sold(-1)]), stop);
        assert_eq!(ask_after(vec![sold(-1), unsold(23, 59)]), "");
        assert_eq!(ask_after(vec![sold(-1), unsold(24, 1)]), stop);
        // It waited a day for a place: the 24 hours begin with its listing.
        let mut waited = unsold(48, 0);
        waited.listed_at = Some(NOW - 23 * HOUR);
        assert_eq!(ask_after(vec![sold(-1), waited.clone()]), "");
        waited.listed_at = Some(NOW - 24 * HOUR);
        assert_eq!(ask_after(vec![sold(-1), waited]), stop);
        // Sold for a profit after all, it ends the row, and the day's sum never
        // had a loss for it.
        assert_eq!(
            ask_after(vec![sold(-1), unsold(24, 1), sold(1), sold(-1)]),
            ""
        );
        let lots = [lot("Glacite Boots", 5_000_000, Some(9_000_000))];
        assert_eq!(book(vec![unsold(24, 1)]).last_day(&lots, NOW), (0, 1));
        // Gone from the ledger: nobody knows what became of it.
        assert_eq!(book(vec![unsold(24, 1)]).last_day(&[], NOW), (0, 0));
    }

    #[test]
    fn a_losing_row_starts_anew_after_its_stop() {
        let limits = two_losses();
        let sold = |at, profit| buy("Pulse Artifact", 8_000_000, NOW - DAY, Some((at, profit)));
        let (evening, night) = (NOW - 15 * HOUR, NOW - HOUR);
        // Neither midnight nor a file written in between ends the row.
        let mut row = book(vec![sold(evening, -9_000_000), sold(night, -1_000_000)]);
        row.save(evening + 60);
        assert_eq!(row.last_day(&[], night), (-10_000_000, 2));
        let stop = Some("2 losing buys in a row".to_string());
        assert_eq!(row.stopped(&limits, &[], night), stop);
        // A sale at a profit ends the row.
        let mut won = book(vec![sold(evening, -1), sold(evening, 1), sold(night, -1)]);
        assert_eq!(won.stopped(&limits, &[], night), None);
        // The stop was the answer to these two: after it the row starts anew.
        let after = night + DAY;
        assert_eq!(row.stopped(&limits, &[], after - 1), stop);
        assert_eq!(row.stopped(&limits, &[], after), None);
        row.buys.push(sold(after, -1));
        assert_eq!(row.stopped(&limits, &[], after), None);
        row.buys.push(sold(after, -1));
        assert_eq!(row.stopped(&limits, &[], after), stop);
        // One more allowed by hand: the paid ones stay out.
        assert_eq!(row.stopped(&limits_on(), &[], after), None);
    }

    #[test]
    fn a_stop_holds_for_a_day_and_over_a_restart() {
        let limits = two_losses();
        let sold = |profit| buy("Pulse Artifact", 8_000_000, NOW - DAY, Some((NOW, profit)));
        let mut stopped = book(vec![sold(-1), sold(-1)]);
        assert!(stopped.stopped(&limits, &[], NOW).is_some());
        // A good sale after that changes nothing.
        stopped.buys.push(sold(9_000_000));

        let dir = std::env::temp_dir().join(format!("own_flips_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(STATE_FILE);
        stopped.write(&path).expect("written");
        let mut loaded = Book::load(&path, NOW);
        assert_eq!(loaded.buys, stopped.buys);
        assert_eq!(
            loaded.stopped(&limits, &[], NOW).as_deref(),
            Some("2 losing buys in a row")
        );
        // A day later it starts fresh, and so it does with another limit set by hand.
        assert_eq!(loaded.clone().stopped(&limits, &[], NOW + DAY), None);
        let raised = limits_with(|c| c.finder_stop_after_losses = 5);
        assert_eq!(loaded.stopped(&raised, &[], NOW), None);

        // A damaged file hides the losses: nothing more for a day.
        std::fs::write(&path, "{\"buys\": [").expect("written");
        // Also after a restart.
        for _ in 0..2 {
            let mut damaged = Book::load(&path, NOW);
            assert_eq!(
                ask_plain(&mut damaged, &raised, &[]),
                "no more buys for now: own_flips.json was unreadable"
            );
            assert_eq!(damaged.stopped(&raised, &[], NOW + DAY), None);
        }
        assert!(dir.join("own_flips.json.bad").exists());
        std::fs::remove_dir_all(&dir).expect("removed");
        assert!(Book::load(&path, NOW).stop.is_none());
    }

    /// Taken and opened.
    fn opened(book: &mut Book, uuid: &str, name: &str, price: u64, now: u64) {
        let flip = Flip {
            uuid: Some(uuid.to_string()),
            ..flip(name, price)
        };
        book.take(&flip, now);
        book.coming_flip(uuid).expect("on its way").opened = true;
    }

    #[test]
    fn a_purchase_is_matched_by_name_and_price_and_a_sale_too() {
        let name = "Pulse Artifact";
        let mut book = Book::default();
        opened(&mut book, UUID, name, 8_000_000, NOW);
        assert!(book.bought(name, 7_999_999, NOW).is_none());
        // Its command ended without an answer, then the chat line came.
        book.lost(UUID);
        let bought = book.bought("\u{e068} Pulse Artifact", 8_000_000, NOW + 2);
        let bought = bought.expect("matched");
        assert_eq!((bought.uuid.as_str(), bought.target), (UUID, 16_000_000));
        assert_eq!(book.buys_this_hour(NOW + 2), 1);
        assert!(book.bought(name, 8_000_000, NOW + 2).is_none());

        assert!(book.sold(name, 7_000_000, 1, NOW).is_none());
        assert!(book.sold("Frozen Amulet", 8_000_000, 1, NOW).is_none());
        let sold = book.sold("§6Pulse Artifact", 8_000_000, 2_000_000, NOW + HOUR);
        assert_eq!(sold.expect("matched").sold, Some((NOW + HOUR, 2_000_000)));
        // Of two at one price the one that was not lost.
        for lost in ["first", "second"] {
            let mut two = Book::default();
            opened(&mut two, "first", name, 8_000_000, NOW);
            opened(&mut two, "second", name, 8_000_000, NOW + 1);
            two.lost(lost);
            let bought = two.bought(name, 8_000_000, NOW + 2).expect("matched");
            assert_ne!(bought.uuid, lost);
            assert_eq!(two.buys_this_hour(NOW + 2), 1);
        }
        // Too late to be the same purchase.
        opened(&mut book, UUID, name, 9_000_000, NOW);
        assert!(book
            .bought(name, 9_000_000, NOW + ON_THE_WAY_SECS)
            .is_none());
    }

    /// A flip of Coflnet bought in the same second is no own buy: its coins would
    /// use up the limits, and it would be listed at the finder's target.
    #[test]
    fn coflnets_purchase_at_the_same_price_stays_coflnets() {
        let mut book = Book::default();
        let own = flip("Pulse Artifact", 8_000_000);
        book.take(&own, NOW);
        // The own flip still waits behind Coflnet's, even for the same item.
        assert!(book.bought("Pulse Artifact", 8_000_000, NOW).is_none());
        // Opened and sold to somebody else, then Coflnet's flip was bought.
        book.coming_flip(UUID).expect("on its way").opened = true;
        assert!(book.bought("Glacite Boots", 8_000_000, NOW + 1).is_none());
        book.lost(UUID);
        assert!(book.bought("Glacite Boots", 8_000_000, NOW + 1).is_none());
        // Hypixel took the coins for it: it counts under whatever name.
        let mut paid = Book::default();
        opened(&mut paid, UUID, "Pulse Artifact", 8_000_000, NOW);
        paid.coming_flip(UUID).expect("on its way").paid = true;
        assert!(paid
            .bought("Some Other Spelling", 8_000_000, NOW + 1)
            .is_some());
        assert_eq!(paid.open_coins(&[], NOW + 1), 8_000_000);
    }

    fn view(item: &str, price: u64) -> View {
        View {
            item: Some(item.to_string()),
            count: 1,
            tag: Some("SOME_ITEM".to_string()),
            uuid: Some(ITEM.to_string()),
            item_price: Some(price),
            button: Some(BUY_BUTTON.to_string()),
            button_price: Some(price),
        }
    }

    #[test]
    fn only_the_auction_the_finder_named_is_clicked() {
        let own = flip("\u{e068} Shadow Assassin Helmet ✪✪✪", 7_000_000);
        let wanted = Wanted::of(&own, Some(Arc::new(limits_on())));
        let check = |view: &View| check_view(view, &wanted).unwrap_or_default();
        // Icons and colours differ between the API and the window.
        let good = view("§6Shadow Assassin Helmet §6✪✪✪", 7_000_000);
        assert_eq!(check(&good), "");
        // One readable price is enough, two different ones are not.
        for (item_price, button_price, why) in [
            (Some(7_000_000), None, ""),
            (None, Some(7_000_000), ""),
            (None, None, "the price is not readable"),
            (Some(7_000_000), Some(70_000_000), "the price is 70,000,000"),
            (Some(6_999_999), Some(7_000_000), "the price is 6,999,999"),
        ] {
            let shown = View {
                item_price,
                button_price,
                ..good.clone()
            };
            assert_eq!(check(&shown), why);
        }
        // Another item, or one star less.
        assert_ne!(check(&view("Shadow Assassin Boots ✪✪✪", 7_000_000)), "");
        assert_ne!(check(&view("Shadow Assassin Helmet ✪✪", 7_000_000)), "");
        assert_ne!(
            check(&View {
                item: None,
                ..good.clone()
            }),
            ""
        );
        // The price would be for all of them.
        let stack = View {
            count: 15,
            ..good.clone()
        };
        assert_eq!(check(&stack), "it is a stack of 15");
        // The id gives a blocked item away whatever its name says.
        let skin = View {
            tag: Some("PET_SKIN_WOLF_TACTICAL_CANINE".to_string()),
            ..good.clone()
        };
        assert_eq!(check(&skin), "\"skin\" is on finder_skip_items");
        // A sold auction of our own, a bed, an unreadable button.
        for button in [Some("Collect Auction"), Some("Bed"), Some(""), None] {
            let other = View {
                button: button.map(str::to_string),
                ..good.clone()
            };
            assert!(check(&other).starts_with("the button is"), "{button:?}");
        }
    }

    /// One of Coflnet's flips.
    fn coflnets(name: &str, price: u64) -> Flip {
        Flip {
            finder: Some("SNIPER_MEDIAN".to_string()),
            uuid: Some(format!("{price:032x}")),
            ..flip(name, price)
        }
    }

    #[test]
    fn a_flip_of_coflnet_passes_with_its_own_item_and_price() {
        // The first two as Coflnet and Hypixel wrote them on 12-20 and 12-23.
        for (named, shown) in [
            (
                "§6Pitchin' Inferno Rod §d✪✪§6✪✪✪",
                "Pitchin' Inferno Rod ✪✪✪✪✪",
            ),
            (
                "§f✿ §dAncient Skeleton Master Chestplate §6✪✪✪✪✪§c➊",
                "✿ Ancient Skeleton Master Chestplate ✪✪✪✪✪➊",
            ),
            ("§7[Lvl 100] §6Blue Whale", "[Lvl 100] Blue Whale"),
            ("§f2x Diamond Ore", "Diamond Ore"),
            ("§6Crown of Greed.", "Crown of Greed"),
        ] {
            let wanted = Wanted::of(&coflnets(named, 26_000_000), None);
            let check = |view: &View| check_view(view, &wanted).unwrap_or_default();
            let mut good = view(shown, 26_000_000);
            good.count = if named.contains("2x") { 2 } else { 1 };
            assert_eq!(check(&good), "", "{named}");
            // In its grace period a bed is there instead of the button.
            let bed = View {
                button: None,
                button_price: None,
                ..good.clone()
            };
            assert_eq!(check(&bed), "", "{named}");
            assert_ne!(check(&view(shown, 25_999_999)), "", "{named}");
            assert_ne!(check(&view("Pulse Artifact", 26_000_000)), "", "{named}");
            // A text we don't know is no reason to lose it.
            for button in ["Buy now", ""] {
                let other = View {
                    button: Some(button.to_string()),
                    ..good.clone()
                };
                assert_eq!(check(&other), "", "{named}, {button}");
            }
        }
    }

    /// The bot between two events, for [`every_order_of_events`].
    #[derive(Debug, Clone)]
    struct Moment {
        watch: Watch,
        now: u64,
        /// Flips still in the queue, and the one the queue is waiting for.
        queued: VecDeque<usize>,
        running: Option<usize>,
        /// Handed to the bot task, not run yet.
        commands: VecDeque<usize>,
        /// Asked for with `/viewauction` at this time, no answer yet.
        asked: Vec<(usize, u64)>,
        last_asked: Option<usize>,
        /// The flip whose auction is open, and when it was asked for.
        open: Option<(usize, u64)>,
    }

    impl Moment {
        /// Moments with the same key go on alike.
        fn key(&self) -> impl std::hash::Hash + Eq {
            let uuid = |wanted: &Option<Wanted>| wanted.as_ref().map(|w| w.uuid.clone());
            (
                (self.now, self.watch.until),
                (uuid(&self.watch.own), uuid(&self.watch.sent)),
                (self.queued.clone(), self.running),
                (self.commands.clone(), self.asked.clone()),
                (self.last_asked, self.open),
            )
        }
    }

    /// Walks through every order in which these flips can go through the bot, and
    /// shows each moment to `look`:
    /// - the queue is done with a flip at any time after its start, whatever became
    ///   of it: a stall, the time limit, a refusal meant for something else;
    /// - the bot task runs its commands in order, but as late as it likes;
    /// - each `/viewauction` is answered in any order, by its view or not at all,
    ///   and the view stays open as long as it likes. The one thing assumed: less
    ///   than [`LATE_VIEW_MS`] after the command it is closed again.
    fn every_order_of_events(flips: &[Flip], permit: bool, mut look: impl FnMut(&Moment)) -> usize {
        let limits = Arc::new(limits_with(|c| c.finder_skip_items.clear()));
        let mut todo = vec![Moment {
            watch: Watch::OFF,
            now: 0,
            queued: (0..flips.len()).collect(),
            running: None,
            commands: VecDeque::new(),
            asked: Vec::new(),
            last_asked: None,
            open: None,
        }];
        let mut known = HashSet::new();
        while let Some(moment) = todo.pop() {
            if !known.insert(moment.key()) {
                continue;
            }
            look(&moment);
            let mut then = |event: &dyn Fn(&mut Moment)| {
                let mut next = moment.clone();
                event(&mut next);
                todo.push(next);
            };
            if let Some(i) = moment.running {
                then(&|m| {
                    m.running = None;
                    if is_own(&flips[i]) {
                        m.watch.finish(m.now);
                    }
                });
            } else if let Some(&i) = moment.queued.front() {
                then(&|m| {
                    m.queued.pop_front();
                    m.running = Some(i);
                    m.commands.push_back(i);
                    if is_own(&flips[i]) {
                        let own = Wanted::of(&flips[i], Some(limits.clone()));
                        m.watch.start(own);
                    }
                });
            }
            if let Some(&i) = moment.commands.front() {
                then(&|m| {
                    m.commands.pop_front();
                    // As in may_send.
                    let unchecked = !is_own(&flips[i]) && m.now >= m.watch.until;
                    if unchecked || m.watch.send(&flips[i]) || !permit {
                        m.asked.push((i, m.now));
                        m.last_asked = Some(i);
                    }
                });
            }
            for k in 0..moment.asked.len() {
                then(&|m| m.open = Some(m.asked.remove(k)));
                then(&|m| {
                    m.asked.remove(k);
                });
            }
            if moment.open.is_some() {
                then(&|m| m.open = None);
            }
            for wait in [10_000, LATE_VIEW_MS - 1] {
                let later = moment.now + wait;
                let in_time = |(_, at): &(usize, u64)| later < at + LATE_VIEW_MS;
                let mut views = moment.asked.iter().chain(&moment.open);
                if later <= 2 * LATE_VIEW_MS && views.all(in_time) {
                    then(&|m| m.now = later);
                }
            }
        }
        known.len()
    }

    /// Whoever clicks the open view, whenever: the purchase it opened in, the next
    /// one, a claim, a click loop that is still running.
    #[test]
    fn no_order_of_events_buys_an_own_flip_unchecked() {
        let flips = [
            coflnets("Frozen Amulet", 5_000_000),
            flip("Pulse Artifact", 8_000_000),
            Flip {
                uuid: Some("33a24aad0ef745fd88cac64aaa25a15f".to_string()),
                ..flip("Glacite Boots", 3_000_000)
            },
            coflnets("[Lvl 100] Blue Whale", 26_000_000),
        ];
        let own = |i: usize| is_own(&flips[i]);
        // What each auction shows. Behind the first own flip may be something else
        // than it named: only its first view may be bought.
        let mut views: Vec<Vec<View>> = flips
            .iter()
            .map(|f| vec![view(&f.item_name, f.starting_bid)])
            .collect();
        for button in [Some("Collect Auction"), None] {
            let button = button.map(str::to_string);
            let right = views[1][0].clone();
            views[1].push(View { button, ..right });
        }
        views[1].push(view("Runebook", 8_000_000));
        views[1].push(view("Pulse Artifact", 80_000_000));

        let (mut bought, mut blocked, mut unchecked) = (0, 0, 0);
        let moments = every_order_of_events(&flips, true, |m| {
            let Some((i, _)) = m.open else { return };
            for (k, shown) in views[i].iter().enumerate() {
                let buys = m.watch.refusal(shown, m.now).is_none();
                if m.last_asked == Some(i) && m.running == Some(i) {
                    // The check never keeps a purchase from its own auction.
                    assert_eq!(buys, k == 0, "{shown:?}, {m:?}");
                } else if own(i) {
                    // Nobody waits for this own flip, so nobody buys it.
                    assert!(!buys, "{shown:?}, {m:?}");
                }
                if own(i) && buys {
                    bought += 1;
                } else if own(i) {
                    blocked += 1;
                }
            }
            // As it was, with the check on only while the queue waits.
            if own(i) && !m.running.is_some_and(own) {
                unchecked += 1;
            }
        });
        assert!(moments > 1_000 && bought > 0 && blocked > 0, "{moments}");
        assert!(unchecked > 0, "the model must find the old hole");
        // Nor is the check enough without the permit to send.
        let mut too_late = 0;
        every_order_of_events(&flips, false, |m| {
            if m.open.is_some_and(|(i, _)| own(i)) && m.now >= m.watch.until {
                too_late += 1;
            }
        });
        assert!(too_late > 0, "the model must find a view after the checks");
    }

    #[test]
    fn the_finders_listing_price_never_breaks_the_loss_limit() {
        // Bought for 10M: 5% loss after 2% fee and 1% tax is 9.8M or more.
        let floor = crate::new_item_pricing::max_loss_floor(10_000_000, 0);
        assert!(floor > 9_500_000);
        assert_eq!(listing_price(1_000_000, Some(10_000_000)), floor);
        assert_eq!(listing_price(15_000_000, Some(10_000_000)), 15_000_000);
        assert_eq!(listing_price(1_000_000, None), 1_000_000);
    }

    /// The shared state.
    #[test]
    fn a_flip_from_arrival_to_sale() {
        let _turn = test_turn();
        let mut flip = flip("Test Artifact Of Own Flips", 8_000_000);
        flip.received_at = Some(Instant::now());
        let never = |_: &str, _: bool| -> bool { panic!("a refused flip must not be claimed") };
        let used = || {
            let book = BOOK.lock();
            book.used_this_hour(&LIMITS.read(), now_ms() / 1000)
        };

        // Off: only looked up, so Coflnet's copy of the auction stays free. What
        // would be bought uses up the hour, what Coflnet had first doesn't.
        let one_an_hour = |on| Config {
            finder_buy_flips: on,
            own_flips_per_hour: 1,
            ..Config::default()
        };
        configure(&one_an_hour(false));
        let look = |_: &str, keep: bool| {
            assert!(!keep, "the dry run must not claim an auction");
            true
        };
        assert!(!take(&flip, &quiet(), |_, _| false));
        assert_eq!(used(), 0);
        assert!(!take(&flip, &quiet(), look));
        assert_eq!(used(), 1);
        assert!(!take(&flip, &quiet(), never), "one buy an hour");
        // On: the switch in the panel works at once.
        configure(&one_an_hour(true));
        assert_eq!(used(), 0);
        assert!(!take(&flip, &Scene::default(), never));
        // Coflnet had it first.
        assert!(!take(&flip, &quiet(), |_, _| false));
        assert!(take(&flip, &quiet(), |uuid, keep| uuid == UUID && keep));
        assert!(!take(&flip, &quiet(), never), "one buy an hour");

        // A pause began while it waited, or it waited too long.
        let pause = Scene {
            short_pause: true,
            ..quiet()
        };
        assert!(!given_back(UUID));
        assert!(start(&flip, &pause).is_none());
        assert!(!checks_view());
        // Not sent: Coflnet's copy may come, once.
        assert!(given_back(UUID) && !given_back(UUID));
        let mut old = flip.clone();
        old.received_at = Instant::now().checked_sub(MAX_WAIT + Duration::from_millis(1));
        assert!(old.received_at.is_some() && start(&old, &quiet()).is_none());
        assert!(given_back(UUID));

        // Given up before the bot task had its turn: never opened.
        let (good, wrong) = (
            view(&flip.item_name, 8_000_000),
            view(&flip.item_name, 80_000_000),
        );
        assert!(take(&flip, &quiet(), |_, _| true));
        drop(start(&flip, &quiet()));
        assert!(!may_send(&flip) && given_back(UUID));
        // Nor when it got too old in a stall of the bot task.
        let opened = start(&flip, &quiet());
        assert!(!may_send(&old));
        assert!(view_refusal(&good).is_some(), "not opened yet");
        drop(opened);
        assert!(given_back(UUID));

        // Not sent means it is free again.
        assert!(take(&flip, &quiet(), |_, _| true));
        let opened = start(&flip, &quiet());
        // An earlier purchase is not its business.
        mark(Step::Escrow);
        note_answer("earlier");
        assert!(opened.is_some() && checks_view() && may_send(&flip));
        let escrow = |o: &Opening| o.reached(Step::Escrow);
        assert!(!OPENING.read().as_ref().is_some_and(escrow));
        assert_eq!(view_refusal(&good), None);
        assert!(view_refusal(&wrong).is_some());
        mark(Step::Escrow);
        note_answer("first");
        note_answer("second");
        {
            let opening = OPENING.read();
            let opening = opening.as_ref().expect("open");
            assert_eq!(opening.answer.lock().as_deref(), Some("first"));
            let times = opening.times();
            assert!(times.starts_with("command "), "{times}");
            let rest = ", view -, buy click -, confirm click -, confirm window -, escrow ";
            assert!(times.contains(rest), "{times}");
        }
        drop(opened);
        let in_the_hour = || BOOK.lock().buys_this_hour(now_ms() / 1000);
        assert_eq!(in_the_hour(), 0, "refused after the escrow line: refunded");
        assert!(!given_back(UUID), "Hypixel refused it, it is gone");

        // Its view can still open: nobody buys it, and the next purchase has to
        // show its own auction.
        assert!(checks_view() && view_refusal(&good).is_some());
        let next = coflnets("§6Next Artifact", 9_000_000);
        assert!(may_send(&next) && view_refusal(&good).is_some());
        assert_eq!(view_refusal(&view("Next Artifact", 9_000_000)), None);

        // Refused at the open auction: Coflnet's copy may come, and when it is
        // bought for the same price that is no own buy.
        let open_and = |view: &View, clicked: bool| {
            assert!(take(&flip, &quiet(), |_, _| true));
            let opened = start(&flip, &quiet());
            assert!(may_send(&flip));
            if clicked {
                mark(Step::BuyClick);
            }
            note_refused(view, "a test");
            drop(opened);
            given_back(UUID)
        };
        assert!(open_and(&wrong, false));
        note_bought(&flip.item_name, 8_000_000);
        assert!(BOOK.lock().buys.is_empty());
        // Not when it is sold or our own, nor after a buy click.
        let sold = View {
            button: Some("Collect Auction".to_string()),
            ..good.clone()
        };
        assert!(!open_and(&sold, false));
        assert!(!open_and(&wrong, true));

        // Paid: it counts, once, also before the chat names it.
        assert!(take(&flip, &quiet(), |_, _| true));
        let opened = start(&flip, &quiet());
        assert!(may_send(&flip));
        assert!(view_refusal(&wrong).is_some() && view_refusal(&good).is_none());
        mark(Step::Escrow);
        assert!(paid(UUID) && !paid("another"));
        drop(opened);
        assert_eq!(in_the_hour(), 1);
        assert!(paid(UUID), "the chat line can come later");

        // Bought, listed under cost, sold at a loss.
        ah_ledger::record_buy(&flip.item_name, 8_000_000, None);
        note_bought(&flip.item_name, 8_000_000);
        {
            let book = BOOK.lock();
            assert_eq!(book.buys.len(), 1);
            assert_eq!(
                (book.buys[0].target, book.buys[0].listed_at),
                (16_000_000, None)
            );
            assert_eq!(book.buys[0].item.as_deref(), Some(ITEM), "from the view");
        }
        assert!(!paid(UUID) && in_the_hour() == 1);
        // Coflnet's listing of something else at another price is none of its.
        note_listed(1_000_000);
        assert_eq!(BOOK.lock().buys[0].listed_at, None);
        ah_ledger::record_listing(&flip.item_name, 7_900_000, 1);
        note_listed(7_900_000);
        assert!(BOOK.lock().buys[0].listed_at.is_some());
        let lots = ah_ledger::open_lots();
        let now = now_ms() / 1000;
        assert_eq!(BOOK.lock().last_day(&lots, now), (-258_000, 1));
        let sale = ah_ledger::observe_chat_line(
            "You collected 7,821,000 coins from selling Test Artifact Of Own Flips to Someone in an auction!",
        );
        note_sold(&sale.expect("booked"));
        assert_eq!(BOOK.lock().last_day(&[], now).0, -258_000);
        configure(&Config::default());
    }
}
