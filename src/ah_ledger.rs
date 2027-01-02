//! Auction house cost basis and realised profit.
//!
//! `ah_total` used to be the profit *expected* when an item was bought, never
//! corrected afterwards, and read about 43% too high. This ledger books a flip
//! when its money arrives instead:
//!
//! - `You purchased X for N coins!` opens a lot (one lot per copy of an item, one
//!   for a stack bought as such, "15x Golemheart").
//! - Every listing, relists included, adds its listing fee to the lot. Single
//!   buys that lay in one slot and go up as one auction become one lot.
//! - `You collected N coins from selling X to Y in an auction!` closes it:
//!   realised = coins − buy price − all its listing fees. Hypixel's figure is
//!   already after the 1% claim tax. The line is also sent when a sale made
//!   while the bot was offline is claimed at the next login.
//!
//! A sale without a known buy price is counted on its own (`unknown_cost_*`)
//! and never added to the profit.
//!
//! The lots and the session totals live in one file, `ah_ledger.json` next to
//! the executable, so a restart can't separate a booked sale from its total.
//! Callers only change memory; a background thread writes the file (temp file +
//! rename).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

/// File name of the persisted ledger, next to the executable.
const LEDGER_FILE: &str = "ah_ledger.json";
/// Lots neither bought nor listed for this long are dropped (30 days): the item
/// left some other way.
const MAX_LOT_AGE_SECS: u64 = 30 * 24 * 3600;
/// How long the name in "BIN Auction started for X!" waits for its listing
/// event, which follows in the same chat handler.
const LISTED_NAME_TTL: Duration = Duration::from_secs(10);
/// How long a cancel takes at most from its first click to Hypixel's chat line.
const CANCELLING_TTL: Duration = Duration::from_secs(30);

// ── Fees ────────────────────────────────────────────────────────────────────

/// Fee paid when a BIN goes up at `price`.
pub fn listing_fee(price: u64) -> u64 {
    if price < 10_000_000 {
        price / 100
    } else if price < 100_000_000 {
        price * 2 / 100
    } else {
        price * 25 / 1000
    }
}

/// Coins Hypixel pays out for a sale at `price`: 1% claim tax from 1M up.
pub fn after_claim_tax(price: u64) -> u64 {
    if price < 1_000_000 {
        price
    } else {
        price - price / 100
    }
}

// ── Names and chat lines ────────────────────────────────────────────────────

/// Normalised item name: ASCII letters, digits and stars (✪, ➊–➎), lowercased,
/// everything else collapsed to one space. Icons in front of a name come and go
/// between chat lines; the stars stay, because a ✪✪ and a ✪✪✪✪✪ copy of one
/// item can be held together.
pub fn item_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut chars = name.chars();
    let mut gap = false;
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
            gap = true;
        } else if c.is_ascii_alphanumeric() || c == '✪' || ('➊'..='➎').contains(&c) {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c.to_ascii_lowercase());
        } else {
            gap = true;
        }
    }
    out
}

/// The pieces a name speaks of and the name without them. Hypixel names a stack
/// "15x Reassembled Golemheart" when it is bought, but not when it is listed,
/// cancelled or sold.
fn split_count(name: &str) -> (u32, String) {
    let clean = crate::utils::remove_minecraft_colors(name);
    let clean = clean.trim();
    clean
        .split_once("x ")
        .filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit()))
        .and_then(|(n, plain)| Some((n.parse().ok()?, plain.trim().to_string())))
        .filter(|(n, _)| *n > 0)
        .unwrap_or_else(|| (1, clean.to_string()))
}

/// What the lots are matched by. [`item_key`] keeps the count: new_item_pricing
/// compares other people's auctions with it, and a stack's price is not a piece's.
fn lot_key(name: &str) -> String {
    item_key(&split_count(name).1)
}

#[derive(Debug, Clone, PartialEq)]
enum AhChatLine {
    /// Money for a sold auction, after the claim tax.
    Collected { item: String, coins: u64 },
    /// Our listing went up. Hypixel's own spelling of the name.
    Listed { item: String },
    /// Cancelled, or claimed back unsold: the item is in the inventory again.
    Returned { item: String },
}

/// Parse a colour-stripped chat line. All patterns are anchored at the start of
/// the line, so a player typing the same text (`[MVP+] Name: …`) is ignored.
fn parse_chat_line(clean: &str) -> Option<AhChatLine> {
    let line = clean.trim();
    if let Some(rest) = line.strip_prefix("You collected ") {
        let (coins, rest) = rest.split_once(" coins from selling ")?;
        let (item, _buyer) = rest.strip_suffix(" in an auction!")?.rsplit_once(" to ")?;
        return Some(AhChatLine::Collected {
            item: item.trim().to_string(),
            coins: coins.replace(',', "").parse().ok()?,
        });
    }
    if let Some(rest) = line.strip_prefix("BIN Auction started for ") {
        return Some(AhChatLine::Listed {
            item: rest.strip_suffix('!')?.trim().to_string(),
        });
    }
    if let Some(rest) = line.strip_prefix("You canceled your auction for ") {
        return Some(AhChatLine::Returned {
            item: rest.strip_suffix('!')?.trim().to_string(),
        });
    }
    if let Some(rest) = line.strip_prefix("You claimed ") {
        let (item, _) = rest.split_once(" back from your expired auction")?;
        return Some(AhChatLine::Returned {
            item: item.trim().to_string(),
        });
    }
    None
}

// ── The book ────────────────────────────────────────────────────────────────

/// One bought (or only listed) item that has not been sold yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AhLot {
    pub name: String,
    /// Buy price. None when the bot never saw the purchase.
    #[serde(default)]
    pub cost: Option<u64>,
    /// Expected price while it is not listed: Coflnet's target, after a cancel
    /// the last list price.
    #[serde(default)]
    pub target: Option<u64>,
    /// Listing fees paid so far, relists included.
    #[serde(default)]
    pub fees: u64,
    /// Price of the current listing, None while in the inventory.
    #[serde(default)]
    pub listed_price: Option<u64>,
    /// When it was bought or last listed.
    #[serde(default)]
    pub touched_unix: u64,
    /// The craft it comes from (src/craft_engine.rs); `cost` is that of its parts.
    #[serde(default)]
    pub job: Option<u64>,
    /// How many pieces, when it is a stack; all prices here are for the whole of
    /// it. 0 = a single one, or from an older file with the count in its name.
    #[serde(default)]
    pub count: u32,
    /// The expected price before its first listing. `target` follows the list
    /// price, so a wrong one would soon look right.
    #[serde(default)]
    pub first_target: Option<u64>,
}

impl AhLot {
    pub fn pieces(&self) -> u32 {
        self.count.max(split_count(&self.name).0)
    }

    /// What it was to bring when it was bought. Without a purchase the target is
    /// only our own last list price.
    fn expected(&self) -> Option<u64> {
        self.first_target
            .or(self.target.filter(|_| self.cost.is_some()))
    }
}

/// Realised results since the profit session started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionStats {
    /// Coins received − buy price − listing fees, over sales with a known cost.
    pub realised_profit: i64,
    /// Sales behind `realised_profit`.
    pub sales: u32,
    pub wins: u32,
    pub losses: u32,
    /// Sales whose buy price is unknown. Not part of `realised_profit`.
    pub unknown_cost_sales: u32,
    /// Coins received from those, after the claim tax and known listing fees.
    pub unknown_cost_proceeds: i64,
}

/// What the unsold lots are worth.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct HeldSummary {
    /// Unsold items with a known buy price.
    pub items: u32,
    /// Their buy cost.
    pub cost: u64,
    /// Listing fees already paid on them; booked when they sell.
    pub fees_paid: u64,
    /// Profit if each sells at its list price (Coflnet's target until listed),
    /// after all fees. Not realised.
    pub expected_profit: i64,
    /// Unsold items without a known buy price; in none of the sums above.
    pub unknown_cost_items: u32,
}

/// A booked sale.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectReport {
    pub item: String,
    /// Coins received, after the claim tax.
    pub coins: u64,
    pub fees: u64,
    pub cost: Option<u64>,
    /// None when the buy price is unknown.
    pub profit: Option<i64>,
    /// The craft it came from.
    pub job: Option<u64>,
}

/// Lots in purchase order plus the session totals. Pure data: the module-level
/// functions wrap one shared instance.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Ledger {
    #[serde(default)]
    lots: Vec<AhLot>,
    #[serde(default)]
    session: SessionStats,
}

impl Ledger {
    fn buy(&mut self, name: &str, price: u64, target: Option<u64>, now: u64) {
        let (count, name) = split_count(name);
        self.lots.push(AhLot {
            name,
            count,
            cost: Some(price),
            target: target.filter(|t| *t > 0),
            touched_unix: now,
            ..AhLot::default()
        });
    }

    /// A crafted item. One lot per `job`, so booking it again changes nothing.
    fn craft(&mut self, name: &str, cost: u64, target: u64, job: u64, now: u64) {
        if self.lots.iter().any(|l| l.job == Some(job)) {
            return;
        }
        self.buy(name, cost, Some(target), now);
        if let Some(lot) = self.lots.last_mut() {
            lot.job = Some(job);
        }
    }

    /// Cost and paid listing fees of the open copy that needs the highest price
    /// to stay within the loss cap. None without a crafted copy.
    fn crafted_cost(&self, name: &str) -> Option<(u64, u64)> {
        let key = lot_key(name);
        let same = || self.lots.iter().filter(|l| lot_key(&l.name) == key);
        if !same().any(|l| l.job.is_some()) {
            return None;
        }
        same()
            .filter_map(|l| Some((l.cost?, l.fees)))
            .max_by_key(|(cost, fees)| cost - cost * crate::new_item_pricing::MAX_LOSS_PERCENT / 100 + fees)
    }

    /// Oldest copy of `key` that satisfies `pred`.
    fn find(&self, key: &str, pred: impl Fn(&AhLot) -> bool) -> Option<usize> {
        self.lots
            .iter()
            .position(|l| pred(l) && lot_key(&l.name) == key)
    }

    /// For one piece: the prices it is compared with are for one.
    fn highest_cost(&self, name: &str) -> Option<u64> {
        let key = lot_key(name);
        let costs: Option<Vec<u64>> = self
            .lots
            .iter()
            .filter(|l| lot_key(&l.name) == key)
            .map(|l| Some(l.cost?.div_ceil(l.pieces().into())))
            .collect();
        costs?.into_iter().max()
    }

    /// What `count` pieces cost or were expected to bring when they were bought,
    /// whichever is more, going by the dearest copy. None = the ledger has neither,
    /// or a copy is crafted: then the craft engine knows the price.
    fn worth(&self, name: &str, count: u32) -> Option<u64> {
        let key = lot_key(name);
        let same = || self.lots.iter().filter(|l| lot_key(&l.name) == key);
        if same().any(|l| l.job.is_some()) {
            return None;
        }
        same()
            .filter_map(|l| {
                let all = u128::from(l.cost.max(l.expected())?) * u128::from(count);
                u64::try_from(all.div_ceil(l.pieces().into())).ok()
            })
            .max()
    }

    /// What a stack of `count` goes up at, all of it, when Coflnet names `price`: see
    /// `listing_guard::price_for_all`. Like a single good it loses 5% at most; only
    /// the lowest BIN of comparable goods could tell that it crashed, and stacks have
    /// none.
    fn stack_price(&self, name: &str, price: u64, count: u32) -> u64 {
        // What these very pieces are worth says more than the dearest copy.
        let lots = self.in_slot(name, count);
        let worth: Option<u64> = lots.iter().map(|l| l.cost.max(l.expected())).sum();
        let worth = worth.filter(|w| *w > 0).or_else(|| self.worth(name, count));
        let price = crate::listing_guard::price_for_all(price, count, worth);
        price.max(self.stack_cost(name, count).map_or(0, |cost| {
            crate::new_item_pricing::max_loss_floor(cost, 0)
        }))
    }

    /// The copies in the inventory that are the `count` pieces in one slot: bought as
    /// such, or else one by one. Of several such stacks the dearest, which keeps each
    /// of them inside the loss limit.
    fn in_slot(&self, name: &str, count: u32) -> Vec<&AhLot> {
        let key = lot_key(name);
        let whole = |l: &&AhLot| {
            l.listed_price.is_none() && l.pieces() == count && lot_key(&l.name) == key
        };
        let bought = self.lots.iter().filter(whole).filter(|l| l.cost.is_some());
        match bought.max_by_key(|l| l.cost) {
            Some(stack) => vec![stack],
            None => {
                let parts = self.parts(&key, count).unwrap_or_default();
                parts.into_iter().map(|i| &self.lots[i]).collect()
            }
        }
    }

    /// What the `count` pieces in one slot cost, None when that isn't known for all.
    fn stack_cost(&self, name: &str, count: u32) -> Option<u64> {
        let cost: Option<u64> = self.in_slot(name, count).iter().map(|l| l.cost).sum();
        cost.filter(|c| *c > 0)
    }

    /// The copy in the inventory of a size that `fits` whose expected price is
    /// closest to `price`, the oldest on a tie. Copies of one item can differ a lot
    /// in value (enchants).
    fn unlisted_lot(&self, key: &str, price: u64, fits: impl Fn(u32) -> bool) -> Option<usize> {
        self.lots
            .iter()
            .enumerate()
            .filter(|(_, l)| l.listed_price.is_none() && fits(l.pieces()) && lot_key(&l.name) == key)
            .min_by_key(|(_, l)| l.target.map_or(price, |t| t.abs_diff(price)))
            .map(|(i, _)| i)
    }

    /// The oldest copies in the inventory that are exactly `count` pieces together,
    /// None = no choice of them is. Crafts stay apart, each has its own job.
    fn parts(&self, key: &str, count: u32) -> Option<Vec<usize>> {
        let free: Vec<(usize, usize)> = self
            .lots
            .iter()
            .enumerate()
            .filter(|(_, l)| l.listed_price.is_none() && l.job.is_none() && lot_key(&l.name) == key)
            .map(|(i, l)| (i, l.pieces() as usize))
            .collect();
        let count = count as usize;
        if free.iter().map(|(_, pieces)| pieces).sum::<usize>() < count {
            return None;
        }
        // For every number of pieces up to `count` the first choice that has it.
        let mut choices: Vec<Option<Vec<usize>>> = vec![None; count + 1];
        choices[0] = Some(Vec::new());
        for (i, pieces) in free {
            for sum in (pieces..=count).rev() {
                if choices[sum].is_none() {
                    choices[sum] = choices[sum - pieces].clone().map(|mut lots| {
                        lots.push(i);
                        lots
                    });
                }
            }
        }
        choices.pop()?
    }

    /// Make one lot of these [`parts`](Self::parts): bought one by one, they lie in one
    /// slot and are sold as one auction.
    fn join(&mut self, key: &str, count: u32) -> Option<usize> {
        let parts = self.parts(key, count)?;
        let (first, rest) = parts.split_first()?;
        // From the back, so the places of the others stay right.
        for i in rest.iter().rev() {
            let part = self.lots.remove(*i);
            let lot = &mut self.lots[*first];
            let sum = |a: Option<u64>, b: Option<u64>| Some(a? + b?);
            lot.first_target = sum(lot.expected(), part.expected());
            lot.cost = sum(lot.cost, part.cost);
            lot.target = sum(lot.target, part.target);
            lot.fees += part.fees;
        }
        let lot = &mut self.lots[*first];
        lot.name = split_count(&lot.name).1;
        lot.count = count;
        info!(
            "[AhLedger] {} buys of {} are one stack of {} now, cost {:?}",
            parts.len(),
            lot.name,
            count,
            lot.cost
        );
        Some(*first)
    }

    /// Add the fee of one listing of `count` pieces. It belongs to the best fitting
    /// copy in the inventory, or to the single ones that make up the stack; when
    /// every copy looks listed, the oldest came back unnoticed.
    fn list(&mut self, name: &str, price: u64, count: u32, now: u64) {
        let key = lot_key(name);
        let count = count.max(split_count(name).0);
        let found = self
            .unlisted_lot(&key, price, |pieces| pieces == count)
            .or_else(|| self.join(&key, count))
            .or_else(|| self.find(&key, |l| l.pieces() == count))
            // Some pieces came without a purchase the bot saw.
            .or_else(|| self.unlisted_lot(&key, price, |pieces| pieces < count))
            .or_else(|| self.find(&key, |l| l.pieces() < count));
        let i = match found {
            Some(i) => i,
            None => {
                self.lots.push(AhLot {
                    name: split_count(name).1,
                    count,
                    ..AhLot::default()
                });
                self.lots.len() - 1
            }
        };
        let lot = &mut self.lots[i];
        lot.first_target = lot.expected();
        lot.fees += listing_fee(price);
        lot.listed_price = Some(price);
        lot.touched_unix = now;
    }

    /// The item is back in the inventory: the listing at `price` when that is known,
    /// else the oldest one. Returns whether a lot changed.
    fn unlist(&mut self, name: &str, price: Option<u64>) -> bool {
        let key = lot_key(name);
        let at_price = price.and_then(|p| self.find(&key, |l| l.listed_price == Some(p)));
        match at_price.or_else(|| self.find(&key, |l| l.listed_price.is_some())) {
            Some(i) => {
                let lot = &mut self.lots[i];
                lot.target = lot.listed_price.take();
                true
            }
            None => false,
        }
    }

    /// The copy a sale that paid `coins` belongs to: the listing at that price,
    /// else the oldest listed copy, else the oldest one.
    fn sold_lot(&self, key: &str, coins: u64) -> Option<usize> {
        // Rounding only; two listings of one item 0.1% apart cost the same.
        let slack = coins / 1000 + 2;
        self.find(key, |l| {
            l.listed_price
                .is_some_and(|p| after_claim_tax(p).abs_diff(coins) <= slack)
        })
        .or_else(|| self.find(key, |l| l.listed_price.is_some()))
        .or_else(|| self.find(key, |_| true))
    }

    /// Close the lot of a sale and add it to the session.
    fn collect(&mut self, name: &str, coins: u64) -> CollectReport {
        let lot = self
            .sold_lot(&lot_key(name), coins)
            .map(|i| self.lots.remove(i))
            .unwrap_or_default();
        let after_fees = coins as i64 - lot.fees as i64;
        let profit = lot.cost.map(|c| after_fees - c as i64);
        let s = &mut self.session;
        match profit {
            Some(p) => {
                s.realised_profit += p;
                s.sales += 1;
                if p >= 0 {
                    s.wins += 1;
                } else {
                    s.losses += 1;
                }
            }
            None => {
                s.unknown_cost_sales += 1;
                s.unknown_cost_proceeds += after_fees;
            }
        }
        CollectReport {
            item: name.trim().to_string(),
            coins,
            fees: lot.fees,
            cost: lot.cost,
            profit,
            job: lot.job,
        }
    }

    fn held(&self) -> HeldSummary {
        let mut h = HeldSummary::default();
        for lot in &self.lots {
            let Some(cost) = lot.cost else {
                h.unknown_cost_items += 1;
                continue;
            };
            h.items += 1;
            h.cost += cost;
            h.fees_paid += lot.fees;
            let payout = match (lot.listed_price, lot.target) {
                (Some(p), _) => after_claim_tax(p) as i64,
                (None, Some(t)) => after_claim_tax(t) as i64 - listing_fee(t) as i64,
                // No price to go by: count it at cost.
                (None, None) => cost as i64,
            };
            h.expected_profit += payout - cost as i64 - lot.fees as i64;
        }
        h
    }

    fn prune(&mut self, now: u64) {
        self.lots.retain_mut(|l| {
            if l.touched_unix == 0 {
                // Hand-written entry without a date.
                l.touched_unix = now;
            }
            now.saturating_sub(l.touched_unix) <= MAX_LOT_AGE_SECS
        });
    }
}

// ── Shared instance ─────────────────────────────────────────────────────────

static LEDGER: Lazy<Mutex<Ledger>> = Lazy::new(|| Mutex::new(load()));
/// Memory is ahead of the file.
static DIRTY: AtomicBool = AtomicBool::new(false);
/// One writer at a time, so an older snapshot can't land over a newer one.
static WRITE_LOCK: Mutex<()> = parking_lot::const_mutex(());
/// Name from the last "BIN Auction started for X!".
static LISTED_NAME: Mutex<Option<(String, Instant)>> = parking_lot::const_mutex(None);

/// Name and price of the listing the bot is taking down, see [`expect_cancel`].
static CANCELLING: Mutex<Option<(String, u64, Instant)>> = parking_lot::const_mutex(None);

/// Thread that writes the file; `unpark` it after a change.
static WRITER: Lazy<Option<std::thread::Thread>> = Lazy::new(|| {
    std::thread::Builder::new()
        .name("ah-ledger".to_string())
        .spawn(writer_loop)
        .map(|handle| handle.thread().clone())
        .map_err(|e| warn!("[AhLedger] No writer thread: {}", e))
        .ok()
});

fn writer_loop() {
    loop {
        flush();
        std::thread::park();
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn ledger_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(LEDGER_FILE))
}

fn load() -> Ledger {
    let Some(path) = ledger_path() else {
        return Ledger::default();
    };
    let mut ledger = match std::fs::read_to_string(&path) {
        Ok(json) => match serde_json::from_str::<Ledger>(&json) {
            Ok(l) => l,
            Err(e) => {
                warn!(
                    "[AhLedger] {} is unreadable ({}), starting empty",
                    path.display(),
                    e
                );
                let _ = std::fs::rename(&path, path.with_extension("json.bad"));
                Ledger::default()
            }
        },
        Err(_) => Ledger::default(),
    };
    ledger.prune(now_unix());
    let held = ledger.held();
    info!(
        "[AhLedger] Loaded {} unsold items, {} coins at cost ({} more with unknown cost)",
        held.items, held.cost, held.unknown_cost_items
    );
    ledger
}

fn mark_dirty() {
    DIRTY.store(true, Ordering::Release);
    if let Some(thread) = &*WRITER {
        thread.unpark();
    }
}

/// Write pending changes now. Called by the writer thread, once a minute and
/// before the process exits or restarts.
pub fn flush() {
    let _writing = WRITE_LOCK.lock();
    if !DIRTY.swap(false, Ordering::AcqRel) {
        return;
    }
    let Some(path) = ledger_path() else {
        return;
    };
    let snapshot = LEDGER.lock().clone();
    let json = match serde_json::to_string_pretty(&snapshot) {
        Ok(j) => j,
        Err(e) => {
            warn!("[AhLedger] Failed to serialize: {}", e);
            return;
        }
    };
    let tmp = path.with_extension("json.tmp");
    if let Err(e) = std::fs::write(&tmp, json).and_then(|_| std::fs::rename(&tmp, &path)) {
        warn!("[AhLedger] Failed to write {}: {}", path.display(), e);
        // Tried again at the next flush.
        DIRTY.store(true, Ordering::Release);
    }
}

/// Load the ledger at startup. `resume` keeps the session totals of the last
/// run, otherwise they start at 0; unsold items are kept either way. Returns the
/// session's realised profit.
pub fn begin_session(resume: bool) -> i64 {
    let realised = {
        let mut ledger = LEDGER.lock();
        if !resume {
            ledger.session = SessionStats::default();
        }
        ledger.session.realised_profit
    };
    mark_dirty();
    realised
}

/// An auction was bought.
pub fn record_buy(name: &str, price: u64, target: Option<u64>) {
    LEDGER.lock().buy(name, price, target, now_unix());
    mark_dirty();
}

/// An item was crafted from parts worth `cost`; `target` = the price it should
/// bring. Call [`flush`] after it.
pub fn record_craft(name: &str, cost: u64, target: u64, job: u64) {
    LEDGER.lock().craft(name, cost, target, job, now_unix());
    mark_dirty();
}

/// See [`Ledger::crafted_cost`].
pub fn crafted_cost(name: &str) -> Option<(u64, u64)> {
    LEDGER.lock().crafted_cost(name)
}

/// A listing (or relist) of `count` pieces went up at `price` for all of them. The
/// name in Hypixel's "BIN Auction started" line wins over `name`, which can be
/// Coflnet's abbreviated spelling.
pub fn record_listing(name: &str, price: u64, count: u32) {
    let hypixel_name = LISTED_NAME.lock().take();
    let name = match &hypixel_name {
        Some((n, at)) if at.elapsed() < LISTED_NAME_TTL => n.as_str(),
        _ => name,
    };
    LEDGER.lock().list(name, price, count, now_unix());
    mark_dirty();
}

/// The bot is about to take down its listing of `name` at `price`. Hypixel's chat line
/// names only the item, and two of the same can be up at different prices.
pub fn expect_cancel(name: &str, price: u64) {
    *CANCELLING.lock() = Some((name.to_string(), price, Instant::now()));
}

/// The price [`expect_cancel`] named for `name`, once.
fn cancelled_price(name: &str) -> Option<u64> {
    let (_, price, at) = CANCELLING
        .lock()
        .take_if(|(expected, ..)| lot_key(expected) == lot_key(name))?;
    (at.elapsed() < CANCELLING_TTL).then_some(price)
}

/// Feed one colour-stripped chat line. Returns the booked sale for a "You
/// collected" line.
pub fn observe_chat_line(clean: &str) -> Option<CollectReport> {
    match parse_chat_line(clean)? {
        AhChatLine::Collected { item, coins } => {
            let report = LEDGER.lock().collect(&item, coins);
            mark_dirty();
            Some(report)
        }
        AhChatLine::Listed { item } => {
            *LISTED_NAME.lock() = Some((item, Instant::now()));
            None
        }
        AhChatLine::Returned { item } => {
            let price = cancelled_price(&item);
            let changed = LEDGER.lock().unlist(&item, price);
            if changed {
                mark_dirty();
            }
            None
        }
    }
}

/// `(profit, buy price)` an item just sold at `price` will book once collected,
/// None when its buy price is unknown.
pub fn preview_sale(name: &str, price: u64) -> Option<(i64, u64)> {
    let coins = after_claim_tax(price);
    let ledger = LEDGER.lock();
    let lot = &ledger.lots[ledger.sold_lot(&lot_key(name), coins)?];
    let cost = lot.cost?;
    Some((coins as i64 - cost as i64 - lot.fees as i64, cost))
}

/// The highest buy price of one piece among the unsold copies of `name`. `None`
/// when there is none or one copy's buy price is unknown.
pub fn highest_open_cost(name: &str) -> Option<u64> {
    LEDGER.lock().highest_cost(name)
}

/// See [`Ledger::worth`].
pub fn worth(name: &str, count: u32) -> Option<u64> {
    LEDGER.lock().worth(name, count.max(1))
}

/// See [`Ledger::stack_price`]. Of a single good Coflnet's price stays as it is.
pub fn stack_price(name: &str, price: u64, count: u32) -> u64 {
    if count <= 1 {
        return price;
    }
    LEDGER.lock().stack_price(name, price, count)
}

/// See [`Ledger::stack_cost`].
pub fn stack_cost(name: &str, count: u32) -> Option<u64> {
    LEDGER.lock().stack_cost(name, count)
}

/// The unsold items, in purchase order.
pub fn open_lots() -> Vec<AhLot> {
    LEDGER.lock().lots.clone()
}

/// Realised totals of this session.
pub fn session_stats() -> SessionStats {
    LEDGER.lock().session
}

/// Unsold items and the profit expected from them.
pub fn held_summary() -> HeldSummary {
    LEDGER.lock().held()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_797_939_270;

    #[test]
    fn parses_real_lines() {
        assert_eq!(
            parse_chat_line("You collected 62,468,010 coins from selling Fabled Giant's Sword ✪✪ to [MVP+] L4X0S in an auction!"),
            Some(AhChatLine::Collected {
                item: "Fabled Giant's Sword ✪✪".to_string(),
                coins: 62_468_010
            })
        );
        // Buyer without a rank, and " to " inside the item name.
        assert_eq!(
            parse_chat_line(
                "You collected 6,039,000 coins from selling Key to Nowhere to poika424 in an auction!"
            ),
            Some(AhChatLine::Collected {
                item: "Key to Nowhere".to_string(),
                coins: 6_039_000
            })
        );
        assert_eq!(
            parse_chat_line("BIN Auction started for [Lvl 100] Jerry!"),
            Some(AhChatLine::Listed {
                item: "[Lvl 100] Jerry".to_string()
            })
        );
        assert_eq!(
            parse_chat_line("You canceled your auction for Midas' Sword!"),
            Some(AhChatLine::Returned {
                item: "Midas' Sword".to_string()
            })
        );
        assert_eq!(
            parse_chat_line("You claimed Midas' Sword back from your expired auction!"),
            Some(AhChatLine::Returned {
                item: "Midas' Sword".to_string()
            })
        );
        for other in [
            "[MVP+] Name: You collected 5 coins from selling X to Y in an auction!",
            "You claimed Rooted Blossom Belt from [MVP+] Someone's auction!",
            "You collected 12 coins!",
        ] {
            assert_eq!(parse_chat_line(other), None, "{other}");
        }
    }

    #[test]
    fn a_craft_is_one_lot_per_job() {
        let mut l = Ledger::default();
        for job in [7, 7, 8] {
            // Two of one catalyst order cost the same, coin for coin.
            l.craft("Catacombs Gobbler", 25_767_453, 31_530_000, job, NOW);
        }
        assert_eq!(l.lots.iter().map(|l| l.job).collect::<Vec<_>>(), [Some(7), Some(8)]);
        l.list("Catacombs Gobbler", 31_530_000, 1, NOW);
        let sale = l.collect("Catacombs Gobbler", 31_214_700);
        assert_eq!((sale.job.is_some(), sale.fees, sale.cost), (true, 630_600, Some(25_767_453)));
        assert_eq!(l.lots.len(), 1);
        l.buy("Hyperion", 900_000_000, None, NOW);
        assert_eq!(l.collect("Hyperion", 950_000_000).job, None);
    }

    #[test]
    fn the_second_copy_keeps_its_floor() {
        use crate::new_item_pricing::{max_loss_floor, unprofitable_flip_price};
        let mut l = Ledger::default();
        l.buy("Catacombs Gobbler", 26_000_000, None, NOW);
        assert_eq!(l.crafted_cost("Catacombs Gobbler"), None, "a bought flip has its own way");
        let cost = 25_767_453;
        l.craft("Catacombs Gobbler", cost, 31_530_000, 7, NOW);
        l.lots.push(AhLot { name: "Catacombs Gobbler".to_string(), ..AhLot::default() });
        assert_eq!(l.crafted_cost("§5Catacombs Gobbler"), Some((26_000_000, 0)), "the dearest copy");
        l.lots.remove(0);
        assert_eq!(l.crafted_cost("Catacombs Gobbler"), Some((cost, 0)));
        assert!((max_loss_floor(cost, 0) as i64 - 25_240_000).abs() < 10_000);

        // Each listing goes up at the floor of its time or above, and costs a fee.
        for price in [31_530_000, 28_377_000, 26_500_000] {
            l.list("Catacombs Gobbler", price, 1, NOW);
            let (paid, fees) = l.crafted_cost("Catacombs Gobbler").unwrap();
            let floor = max_loss_floor(paid, fees);
            let left = floor - floor * 2 / 100 - floor / 100 - fees;
            assert!(left as f64 >= 0.95 * paid as f64 - 2.0, "{left} left of {paid}");
            if price == 28_377_000 {
                assert!((floor as i64 - 26_470_000).abs() < 10_000, "{floor}");
                // The crash rule looks at the bare cost: 20% of it is 20.61M.
                assert_eq!(unprofitable_flip_price(20_000_000, paid, fees, Some(21_000_000)), floor);
                assert_eq!(unprofitable_flip_price(20_000_000, paid, fees, Some(20_600_000)), 20_000_000);
            }
            l.unlist("Catacombs Gobbler", None);
        }
    }

    #[test]
    fn new_item_pricing_gets_the_dearest_copy_s_cost() {
        let mut l = Ledger::default();
        assert_eq!(l.highest_cost("Snowflake Dye"), None);
        l.buy("Snowflake Dye", 20_000_000, None, NOW);
        l.buy("Snowflake Dye", 26_000_000, None, NOW);
        l.buy("Holly Dye", 90_000_000, None, NOW);
        assert_eq!(l.highest_cost("§fSnowflake Dye"), Some(26_000_000));
        // Listed without a known buy.
        l.lots.push(AhLot {
            name: "Snowflake Dye".to_string(),
            ..AhLot::default()
        });
        assert_eq!(l.highest_cost("Snowflake Dye"), None);
    }

    #[test]
    fn key_ignores_icons_and_keeps_stars() {
        assert_eq!(
            item_key("§6\u{e068} Ancient Maxor's Boots §6✪✪"),
            item_key("✿ Ancient Maxor's Boots ✪✪")
        );
        assert_ne!(item_key("Giant's Sword ✪✪"), item_key("Giant's Sword ✪✪✪"));
        assert_ne!(item_key("Hyperion ✪✪➊"), item_key("Hyperion ✪✪➋"));
    }

    #[test]
    fn realised_profit_has_every_fee() {
        let mut l = Ledger::default();
        l.buy("Midas' Sword", 9_000_000, Some(24_000_000), NOW);
        l.list("Midas' Sword", 20_000_000, 1, NOW); // fee 400,000
        assert!(l.unlist("Midas' Sword", None));
        l.list("Midas' Sword", 18_000_000, 1, NOW); // fee 360,000
        let r = l.collect("Midas' Sword", 17_820_000); // 18M − 1%
        assert_eq!(r.fees, 760_000);
        assert_eq!(r.profit, Some(17_820_000 - 9_000_000 - 760_000));
        assert_eq!(l.session.realised_profit, 8_060_000);
        assert_eq!((l.session.sales, l.session.wins), (1, 1));
        assert!(l.lots.is_empty());
    }

    #[test]
    fn two_copies_are_matched_by_list_price() {
        let mut l = Ledger::default();
        l.buy("Snowflake Dye", 20_000_000, None, NOW);
        l.buy("Snowflake Dye", 26_000_000, None, NOW + 1);
        l.list("Snowflake Dye", 30_000_000, 1, NOW + 2);
        l.list("Snowflake Dye", 35_000_000, 1, NOW + 3);
        // The second copy sells first.
        let r = l.collect("Snowflake Dye", after_claim_tax(35_000_000));
        assert_eq!(r.cost, Some(26_000_000));
        assert_eq!(r.fees, 700_000);
        let r = l.collect("Snowflake Dye", after_claim_tax(30_000_000));
        assert_eq!(r.cost, Some(20_000_000));
        assert_eq!(l.session.sales, 2);
        // A third sale has no lot left.
        assert_eq!(l.collect("Snowflake Dye", 1_000_000).profit, None);
    }

    /// Real case, 2026-12-27: bought as "15x", listed and sold without the count. The
    /// lot never matched, and 341M of fees stood under "buy price unknown".
    #[test]
    fn a_stack_is_found_without_its_count() {
        let mut l = Ledger::default();
        l.buy("15x Reassembled Golemheart", 1_800_000, Some(4_000_000), NOW);
        assert_eq!((l.lots[0].name.as_str(), l.lots[0].pieces()), ("Reassembled Golemheart", 15));
        // Prices are compared for one piece.
        assert_eq!(l.highest_cost("Reassembled Golemheart"), Some(120_000));
        for (price, fee) in [(5_145_000, 51_450), (69_450_000, 1_389_000), (3_675_000, 36_750)] {
            let before = l.lots[0].fees;
            l.list("Reassembled Golemheart", price, 15, NOW);
            assert_eq!((l.lots.len(), l.lots[0].fees - before), (1, fee));
            assert!(price == 3_675_000 || l.unlist("Reassembled Golemheart", None));
        }
        let sale = l.collect("Reassembled Golemheart", 3_638_250);
        assert_eq!((sale.cost, sale.fees), (Some(1_800_000), 1_477_200));
        assert_eq!(sale.profit, Some(361_050));
        assert!(l.lots.is_empty(), "no dead lot stays open");
    }

    /// Real case, 2026-12-29 and 2027-01-01: three phones bought one by one lay in
    /// one slot and went up as one auction.
    #[test]
    fn single_buys_in_one_slot_are_sold_as_one() {
        let name = "Abiphone Contacts Trio";
        let mut l = Ledger::default();
        l.buy("Midas' Sword", 9_000_000, None, NOW);
        for at in 0..3 {
            l.buy(name, 9_200_000, Some(12_022_079), NOW + at);
        }
        l.buy("Hyperion", 900_000_000, None, NOW);
        l.list(name, 19_000_000, 3, NOW + 9);
        let names: Vec<_> = l.lots.iter().map(|l| (l.name.as_str(), l.pieces())).collect();
        assert_eq!(names, [("Midas' Sword", 1), (name, 3), ("Hyperion", 1)]);
        let lot = &l.lots[1];
        assert_eq!((lot.cost, lot.target), (Some(27_600_000), Some(36_066_237)));
        assert_eq!((lot.fees, lot.listed_price), (380_000, Some(19_000_000)));

        // It comes back as a stack, one more is bought, and all four go up.
        assert!(l.unlist(name, None));
        l.buy(name, 6_000_000, Some(8_000_000), NOW + 10);
        l.list(name, 24_000_000, 4, NOW + 11);
        let sale = l.collect(name, after_claim_tax(24_000_000));
        assert_eq!((sale.cost, sale.fees), (Some(33_600_000), 860_000));
        assert_eq!(sale.profit, Some(23_760_000 - 33_600_000 - 860_000));
        assert_eq!((l.lots.len(), l.session.sales), (2, 1));
    }

    /// Real case, 2027-01-01 23:03: two Carmine Dyes were up, the dearer buy at 213.6M
    /// came down and went up again at 197.9M. The ledger took the other one.
    #[test]
    fn a_cancelled_listing_is_the_one_at_that_price() {
        let name = "Carmine Dye";
        let mut l = Ledger::default();
        l.buy(name, 175_000_000, Some(215_800_000), NOW);
        l.list(name, 215_800_000, 1, NOW);
        l.buy(name, 180_000_000, Some(213_600_000), NOW);
        l.list(name, 213_600_000, 1, NOW);
        assert!(l.unlist(name, Some(213_600_000)));
        l.list(name, 197_900_000, 1, NOW);
        let sale = l.collect(name, after_claim_tax(197_900_000));
        assert_eq!(sale.cost, Some(180_000_000));
        assert_eq!(l.lots[0].listed_price, Some(215_800_000));
        // A price that no listing has: the oldest, as without one.
        assert!(l.unlist(name, Some(1)));
        assert_eq!(l.lots[0].listed_price, None);
    }

    #[test]
    fn the_price_of_a_cancel_counts_once_and_for_that_item() {
        expect_cancel("Test Dye Of Nobody", 213_600_000);
        assert_eq!(cancelled_price("Another Dye"), None);
        assert_eq!(cancelled_price("Test Dye Of Nobody"), Some(213_600_000));
        assert_eq!(cancelled_price("Test Dye Of Nobody"), None);
    }

    #[test]
    fn a_stack_takes_only_what_lies_in_it() {
        let lots = |l: &Ledger| -> Vec<_> {
            l.lots.iter().map(|l| (l.pieces(), l.cost, l.listed_price)).collect()
        };
        // One piece of a stack is not the stack, and a listed copy is not in the slot.
        let mut l = Ledger::default();
        l.buy("15x Golem", 15, None, NOW);
        l.list("Golem", 7, 1, NOW);
        assert_eq!(lots(&l), [(15, Some(15), None), (1, None, Some(7))]);
        l.buy("Golem", 1, None, NOW);
        l.list("Golem", 32, 16, NOW);
        assert_eq!(lots(&l), [(16, Some(16), Some(32)), (1, None, Some(7))]);

        // Too few are known: one lot takes the fee, as ever.
        let mut l = Ledger::default();
        l.buy("Golem", 1, None, NOW);
        l.buy("Golem", 2, None, NOW);
        l.list("Golem", 9, 3, NOW);
        assert_eq!(lots(&l), [(1, Some(1), Some(9)), (1, Some(2), None)]);

        // A cost that isn't known makes that of the stack unknown.
        let mut l = Ledger::default();
        l.lots.push(AhLot { name: "Golem".to_string(), ..AhLot::default() });
        l.buy("Golem", 2, None, NOW);
        l.list("Golem", 9, 2, NOW);
        assert_eq!(lots(&l), [(2, None, Some(9))]);

        // Crafts stay apart: the craft engine waits for the sale of each job.
        let mut l = Ledger::default();
        l.craft("Golem", 1, 5, 7, NOW);
        l.craft("Golem", 1, 5, 8, NOW);
        l.list("Golem", 9, 2, NOW);
        assert_eq!(l.lots.iter().map(|l| l.job).collect::<Vec<_>>(), [Some(7), Some(8)]);
    }

    /// Taking the oldest first, the 3 would leave one piece missing.
    #[test]
    fn a_stack_is_made_of_the_lots_that_fit() {
        let mut l = Ledger::default();
        for (name, cost) in [("3x Golem", 3_000_000), ("2x Golem", 2_000_000), ("2x Golem", 2_000_000)] {
            l.buy(name, cost, None, NOW);
        }
        assert_eq!(l.stack_cost("Golem", 4), Some(4_000_000));
        l.list("Golem", 8_000_000, 4, NOW);
        let lots: Vec<_> = l.lots.iter().map(|l| (l.pieces(), l.cost, l.listed_price)).collect();
        assert_eq!(lots, [(3, Some(3_000_000), None), (4, Some(4_000_000), Some(8_000_000))]);
        // Of several choices the one that is complete first, oldest lots first.
        let mut l = Ledger::default();
        for name in ["Golem", "2x Golem", "Golem", "3x Golem", "Golem"] {
            l.buy(name, 1, None, NOW);
        }
        assert_eq!(l.parts("golem", 3), Some(vec![0, 1]));
        assert_eq!(l.parts("golem", 4), Some(vec![0, 1, 2]));
        assert_eq!(l.parts("golem", 8), Some(vec![0, 1, 2, 3, 4]));
        assert_eq!((l.parts("golem", 9), l.parts("golem", u32::MAX)), (None, None));
    }

    /// Coflnet's price for a stack, with the purchases as the ledger has them.
    #[test]
    fn coflnets_price_for_a_stack() {
        let mut l: Ledger = serde_json::from_str(
            r#"{"lots":[
                {"name":"24x Wilted Berberis Bunch","cost":2000000,"target":4537124},
                {"name":"Wilted Berberis Bunch","cost":null,"target":107760000,"fees":2694000}]}"#,
        )
        .unwrap();
        let name = "Wilted Berberis Bunch";
        assert_eq!(l.stack_price(name, 4_490_000, 24), 4_490_000, "2027-01-01: went up at 107.76M");
        // Should Coflnet ever name the price of one.
        assert_eq!(l.stack_price(name, 190_000, 24), 4_560_000);
        // Fallen under the cost: 5% loss at most, 1.9M after the fee and the tax.
        assert_eq!(l.stack_price(name, 1_200_000, 24), 1_938_774);
        // One bought dearly some day says nothing about these 24.
        l.buy(name, 1_000_000, None, NOW);
        assert_eq!(l.worth(name, 24), Some(24_000_000));
        assert_eq!(l.stack_price(name, 4_490_000, 24), 4_490_000);

        // Bought one by one, they cost what all of them did.
        for cost in [9_200_000, 9_200_000, 6_000_000] {
            l.buy("Phone", cost, Some(12_022_079), NOW);
        }
        assert_eq!(l.stack_cost("Phone", 3), Some(24_400_000));
        assert_eq!(l.stack_price("Phone", 11_900_000, 3), 35_700_000);
        assert_eq!(l.stack_price("Phone", 33_000_000, 3), 33_000_000);
        // Nothing known of it: Coflnet's price, for all of them.
        assert_eq!(l.stack_cost("Omelette", 3), None);
        assert_eq!(l.stack_price("Omelette", 19_200_000, 3), 19_200_000);
    }

    /// What `place_listing_item` asks before it clicks.
    fn refused(l: &Ledger, name: &str, price: u64, count: u32) -> bool {
        crate::listing_guard::too_dear(price, l.worth(name, count)).is_some()
    }

    #[test]
    fn a_price_for_the_stack_is_not_one_for_each() {
        // 2026-12-27 to 12-29, each price as it went up.
        let name = "Reassembled Golemheart";
        let mut l = Ledger::default();
        l.buy("15x Reassembled Golemheart", 1_800_000, Some(4_000_000), NOW);
        assert!(!refused(&l, name, 343_000 * 15, 15));
        l.list(name, 5_145_000, 15, NOW);
        assert!(l.unlist(name, None));
        // The script meant 4,630,000 for all of them.
        for price in [4_630_000 * 15, 62_500_000 * 15, 843_750_000 * 15] {
            assert!(refused(&l, name, price, 15), "{price}");
        }
        assert!(!refused(&l, name, 4_630_000, 15));
        assert!(!refused(&l, name, 245_000 * 15, 15), "Coflnet's price for each");

        // 2027-01-01: Coflnet's price was for all 24.
        l.buy("24x Wilted Berberis Bunch", 2_000_000, Some(4_537_124), NOW);
        assert!(refused(&l, "Wilted Berberis Bunch", 4_490_000 * 24, 24));

        // Three buys in one slot are worth three times one, also once they are one lot.
        let phone = "Abiphone Contacts Trio";
        for _ in 0..3 {
            l.buy(phone, 9_200_000, Some(12_022_079), NOW);
        }
        let check = |l: &Ledger| {
            assert!(!refused(l, phone, 36_000_000, 3) && !refused(l, phone, 108_000_000, 3));
            assert!(refused(l, phone, 109_000_000, 3) && refused(l, phone, 37_000_000, 1));
        };
        check(&l);
        l.list(phone, 19_000_000, 3, NOW);
        check(&l);
    }

    /// A stack of two or three: each wrong relist alone stays under 3 times the last.
    #[test]
    fn a_wrong_list_price_does_not_raise_the_limit() {
        let mut l = Ledger::default();
        l.buy("3x Omelette", 30_000_000, Some(40_000_000), NOW);
        let (mut price, mut listed) = (40_000_000, 0);
        while !refused(&l, "Omelette", price, 3) {
            l.list("Omelette", price, 3, NOW);
            assert!(l.unlist("Omelette", None));
            price = price * 9 / 10 * 3;
            listed += 1;
        }
        assert_eq!((listed, price), (2, 291_600_000));
    }

    /// As build 44 left it on 2027-01-01: the bought stack, and beside it the
    /// listing of the same good that found no lot.
    #[test]
    fn a_listing_without_a_purchase_says_nothing_about_the_worth() {
        let mut l: Ledger = serde_json::from_str(
            r#"{"lots":[
                {"name":"24x Wilted Berberis Bunch","cost":2000000,"target":4537124},
                {"name":"Wilted Berberis Bunch","cost":null,"target":null,"fees":2694000,
                 "listed_price":107760000}]}"#,
        )
        .unwrap();
        let name = "Wilted Berberis Bunch";
        assert!(l.unlist(name, None));
        assert_eq!((l.lots[1].target, l.worth(name, 24)), (Some(107_760_000), Some(4_537_124)));
        assert!(refused(&l, name, 96_980_000, 24) && !refused(&l, name, 4_490_000, 24));
        l.list(name, 4_490_000, 24, NOW);
        assert_eq!(l.collect(name, after_claim_tax(4_490_000)).cost, Some(2_000_000));
    }

    #[test]
    fn dear_and_cheaply_bought_goods_go_up() {
        let mut l = Ledger::default();
        l.buy("Rose Dragon", 530_000_000, None, NOW);
        assert!(!refused(&l, "Rose Dragon", 589_000_000, 1));
        // Coflnet's "CraftCost" flips: bought for next to nothing.
        l.buy("Netherrack-Looking Sunshade", 12_345, Some(4_994_612), NOW);
        assert!(!refused(&l, "Netherrack-Looking Sunshade", 4_994_612, 1));
        l.buy("Strong Dragon Helmet", 1_000, Some(45_000_000), NOW);
        assert!(!refused(&l, "Strong Dragon Helmet", 45_000_000, 1));
        assert!(refused(&l, "Strong Dragon Helmet", 136_000_000, 1));
        // Its target isn't known: 3 times the cost, from 20M on.
        l.buy("Aspect of the Dragons", 5_000_000, None, NOW);
        assert!(!refused(&l, "Aspect of the Dragons", 20_000_000, 1));
        assert!(refused(&l, "Aspect of the Dragons", 20_000_001, 1));
        // Crafted or unknown: only the limit for everything.
        l.craft("Catacombs Gobbler", 25_767_453, 31_530_000, 7, NOW);
        for name in ["Catacombs Gobbler", "Rune of Nobody"] {
            assert!(!refused(&l, name, 1_500_000_000, 1));
            assert!(refused(&l, name, 1_500_000_001, 1));
        }
        assert!(refused(&l, "Rose Dragon", 1_500_000_001, 1));
    }

    #[test]
    fn a_count_is_only_what_stands_in_front() {
        let split = |name: &str| split_count(name);
        assert_eq!(split("§f15x §5Reassembled Golemheart"), (15, "Reassembled Golemheart".into()));
        for name in ["Reassembled Golemheart", "Ax x Axe", "x 3", "0x Thing", "[Lvl 100] Bat"] {
            assert_eq!(split(name), (1, name.to_string()));
        }
        // Foreign auctions are compared with it: fifteen for a price are not one.
        assert_ne!(item_key("15x Golemheart"), item_key("Golemheart"));
    }

    #[test]
    fn a_listing_goes_to_the_copy_it_fits() {
        // Real case, 2026-12-19: Moonglade Helix Chopper ✪✪✪✪✪.
        let mut l = Ledger::default();
        l.buy("Chopper", 20_000_000, Some(30_351_212), NOW);
        l.buy("Chopper", 35_000_000, Some(56_853_036), NOW + 1);
        l.buy("Chopper", 15_700_000, Some(21_347_057), NOW + 2);
        l.list("Chopper", 56_199_999, 1, NOW + 3);
        l.list("Chopper", 21_100_000, 1, NOW + 4);
        let r = l.collect("Chopper", after_claim_tax(21_100_000));
        assert_eq!(r.cost, Some(15_700_000));
        // The cancelled copy is found again by its last price.
        assert!(l.unlist("Chopper", None));
        l.list("Chopper", 53_380_000, 1, NOW + 5);
        let r = l.collect("Chopper", after_claim_tax(53_380_000));
        assert_eq!(r.cost, Some(35_000_000));
    }

    #[test]
    fn unknown_cost_is_never_profit() {
        let mut l = Ledger::default();
        l.list("Rooted Peony Belt", 8_000_000, 1, NOW); // fee 80,000
        assert_eq!(l.held().unknown_cost_items, 1);
        assert_eq!(l.held().expected_profit, 0);
        let r = l.collect("Rooted Peony Belt", 7_920_000);
        assert_eq!(r.profit, None);
        assert_eq!(l.session.realised_profit, 0);
        assert_eq!(l.session.sales, 0);
        assert_eq!(l.session.unknown_cost_sales, 1);
        assert_eq!(l.session.unknown_cost_proceeds, 7_840_000);
    }

    #[test]
    fn held_items_are_expected_not_realised() {
        let mut l = Ledger::default();
        l.buy("A", 10_000_000, Some(20_000_000), NOW); // unlisted: target
        l.buy("B", 10_000_000, Some(50_000_000), NOW);
        l.list("B", 30_000_000, 1, NOW); // listed: list price
        l.buy("C", 5_000_000, None, NOW); // no price: at cost
        let h = l.held();
        assert_eq!((h.items, h.cost, h.fees_paid), (3, 25_000_000, 600_000));
        let a = 19_800_000 - 400_000 - 10_000_000;
        let b = 29_700_000 - 600_000 - 10_000_000;
        assert_eq!(h.expected_profit, a + b);
        assert_eq!(l.session, SessionStats::default());
    }

    #[test]
    fn survives_a_restart_and_prunes_old_lots() {
        let mut l = Ledger::default();
        l.buy("Withered Hyperion ✪✪✪✪✪", 850_000_000, None, NOW);
        l.list("Withered Hyperion ✪✪✪✪✪", 948_300_000, 1, NOW);
        l.session.realised_profit = -5;
        let json = serde_json::to_string(&l).unwrap();
        let mut back: Ledger = serde_json::from_str(&json).unwrap();
        assert_eq!(back.lots, l.lots);
        assert_eq!(back.session, l.session);
        back.prune(NOW + MAX_LOT_AGE_SECS);
        assert_eq!(back.lots.len(), 1);
        back.prune(NOW + MAX_LOT_AGE_SECS + 1);
        assert!(back.lots.is_empty());
        // Hand-written files may leave fields out.
        let mut seeded: Ledger =
            serde_json::from_str(r#"{"lots":[{"name":"X","cost":5}]}"#).unwrap();
        seeded.prune(NOW);
        assert_eq!(seeded.lots[0].cost, Some(5));
        // As the ledger of build 44 wrote it, with the count in the name.
        let mut old: Ledger = serde_json::from_str(
            r#"{"lots":[{"name":"15x Reassembled Golemheart","cost":1800000,"target":4000000,
                "fees":0,"listed_price":null,"touched_unix":1798398693,"job":null}],"session":{}}"#,
        )
        .unwrap();
        assert_eq!((old.lots[0].count, old.lots[0].pieces()), (0, 15));
        old.list("Reassembled Golemheart", 3_675_000, 15, NOW);
        assert_eq!(old.collect("Reassembled Golemheart", 3_638_250).cost, Some(1_800_000));
    }
}
