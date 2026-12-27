//! Sell offers that wait for an order slot, or for the rest of their lot.
//!
//! On 2026-12-22 12:42-12:47 the book was full (21 orders) and the bot walked
//! the whole sell GUI eight times to be refused, while slots went to offers for
//! tiny partial claims (2 gemstones worth 60k). Two rules now:
//!
//! - **Book full:** a sell waits here until a slot frees; then the most
//!   valuable waiting lot goes first.
//! - **Lot still filling:** a lot worth under [`SMALL_LOT_VALUE`] whose buy
//!   order is still open waits for the rest, at most [`FILLING_HOLD`].
//!
//! Every sell order passes [`intercept`] right before it would run, whoever
//! asked for it. Held lots stay in the inventory, and [`release_loop`] offers
//! them. Nothing is lost for good: an entry goes away only once its offer is up
//! or the item left the inventory; one that fails [`MAX_SENDS`] times goes back
//! to `bazaar_cleanup::inventory_lister`, which also picks lots up again after
//! a restart (as does the login cleanup). Small lots are not held at the
//! stack cap, with little inventory room, in the login cleanup or before a
//! break ([`settle_before_break`]).
//!
//! Buys leave an order slot free for every lot that will need one soon, also
//! before its sell is asked for: [`lots_waiting`] counts them.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use tracing::{info, warn};

use crate::bazaar_ledger::item_key;
use crate::bazaar_night::good_key;
use crate::bazaar_tracker::{BazaarOrderTracker, BAZAAR_ORDER_LIMIT};
use crate::state::CommandQueue;
use crate::types::{CommandPriority, CommandType};

/// A partial lot worth this much gets its own offer at once. (1M and 10 min
/// until 2026-12-25: 205 part-lot offers under 5M took 54 slot-hours in 3 days.)
pub const SMALL_LOT_VALUE: f64 = 5_000_000.0;
/// Longest wait for the rest of a lot.
pub const FILLING_HOLD: Duration = Duration::from_secs(1200);
/// How long a count of the open orders is trusted without a new look at the
/// orders window (visited every 150 s or so).
const COUNT_MAX_AGE: Duration = Duration::from_secs(600);
/// With the book full by our count for this long and no refusal in that time,
/// one offer is tried anyway, in case the count is wrong.
const PROBE_AFTER: Duration = Duration::from_secs(600);
/// Recommendations older than this are repriced from the market.
const PRICE_MAX_AGE: Duration = Duration::from_secs(90);
/// Pause before the same lot is tried again (an AH buy cut the first try off).
const RETRY_AFTER: Duration = Duration::from_secs(20);
/// Tries per lot before the leftover lister takes over.
const MAX_SENDS: u32 = 5;
/// A held item missing from the inventory is forgotten after this long; a
/// fresh claim or refund can take a moment to show up.
const GONE_AFTER: Duration = Duration::from_secs(10);
/// With an order slot free a lot gets its offer within minutes. One without after
/// this long is a ghost: units that the ledger has and we don't.
const GHOST_AFTER: Duration = Duration::from_secs(600);
/// Longest time counted between two looks: nobody knows what was in between.
const LOOK_GAP: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldReason {
    BookFull,
    /// Its buy order is still open and the lot is small.
    Filling,
}

#[derive(Clone, Debug)]
struct Held {
    name: String,
    tag: Option<String>,
    price: f64,
    units: u64,
    since: Instant,
    priced_at: Instant,
    /// What it waits for; None = may be offered now.
    reason: Option<HoldReason>,
    full_since: Option<Instant>,
    sends: u32,
    sent_at: Option<Instant>,
}

impl Held {
    fn value(&self) -> f64 {
        self.price * self.units as f64
    }
}

/// The situation of one lot when it is judged.
#[derive(Clone, Copy, Debug, Default)]
struct Lot {
    units: u64,
    /// A buy order for the item is still open and small lots may wait.
    filling: bool,
}

#[derive(Default)]
struct SellHold {
    held: HashMap<String, Held>,
    /// Order slots in use and when that was last seen in game.
    used: Option<(usize, Instant)>,
    refused_at: Option<Instant>,
}

impl SellHold {
    /// Free order slots, None when not known.
    fn free_slots(&self, limit: usize, now: Instant) -> Option<usize> {
        self.used
            .filter(|(_, at)| now.saturating_duration_since(*at) < COUNT_MAX_AGE)
            .map(|(n, _)| limit.saturating_sub(n))
    }

    fn refused(&mut self, limit: usize, now: Instant) {
        self.used = Some((limit, now));
        self.refused_at = Some(now);
    }

    /// Why the lot `key` has to wait, if it has to. Of the free slots, one
    /// each belongs to the more valuable lots waiting for one.
    fn reason(&self, key: &str, lot: Lot, price: f64, limit: usize, now: Instant) -> Option<HoldReason> {
        let value = price * lot.units as f64;
        let entry = self.held.get(key);
        let ahead = self
            .held
            .iter()
            .filter(|(k, h)| {
                *k != key
                    && h.full_since.is_some()
                    && h.reason != Some(HoldReason::Filling)
                    && h.value() > value
            })
            .count();
        if self.free_slots(limit, now).is_some_and(|free| free <= ahead) {
            let long = |t: Option<Instant>| {
                t.is_some_and(|t| now.saturating_duration_since(t) >= PROBE_AFTER)
            };
            let probe = ahead == 0
                && long(entry.and_then(|h| h.full_since))
                && (self.refused_at.is_none() || long(self.refused_at));
            if !probe {
                return Some(HoldReason::BookFull);
            }
        }
        let waited = entry.map_or(Duration::ZERO, |h| now.saturating_duration_since(h.since));
        (lot.filling && value < SMALL_LOT_VALUE && waited < FILLING_HOLD)
            .then_some(HoldReason::Filling)
    }

    /// Judge a sell order about to run. Some(reason) = it now waits here (true
    /// when that is news). None = let it run.
    fn offer(
        &mut self,
        name: &str,
        tag: Option<&str>,
        price: f64,
        lot: Lot,
        limit: usize,
        now: Instant,
    ) -> Option<(HoldReason, bool)> {
        let key = item_key(name);
        let reason = self.reason(&key, lot, price, limit, now);
        if reason.is_none() && !self.held.contains_key(&key) {
            return None;
        }
        let h = self.held.entry(key).or_insert_with(|| Held {
            name: name.to_string(),
            tag: None,
            price,
            units: 0,
            since: now,
            priced_at: now,
            reason: None,
            full_since: None,
            sends: 0,
            sent_at: None,
        });
        h.price = price;
        h.priced_at = now;
        h.units = lot.units;
        h.tag = tag.map(str::to_string).or(h.tag.take());
        let news = h.reason != reason;
        Self::set_reason(h, reason, now);
        match reason {
            Some(r) => Some((r, news)),
            None => {
                h.sent_at = Some(now);
                None
            }
        }
    }

    fn set_reason(h: &mut Held, reason: Option<HoldReason>, now: Instant) {
        h.reason = reason;
        if reason == Some(HoldReason::BookFull) {
            h.full_since.get_or_insert(now);
        }
    }

    /// Judge every held lot again (`lots`: key -> situation) and return the
    /// most valuable one that may be offered now, with its age.
    fn next(&mut self, lots: &HashMap<String, Lot>, limit: usize, now: Instant) -> Option<(Held, Duration)> {
        self.held.retain(|k, h| {
            let gone = lots.get(k).is_some_and(|l| l.units == 0)
                && now.saturating_duration_since(h.since) >= GONE_AFTER;
            !gone
        });
        for (k, h) in self.held.iter_mut() {
            if let Some(l) = lots.get(k).filter(|l| l.units > 0) {
                h.units = l.units;
            }
        }
        let reasons: Vec<(String, Option<HoldReason>)> = self
            .held
            .iter()
            .filter_map(|(k, h)| Some((k.clone(), self.reason(k, *lots.get(k)?, h.price, limit, now))))
            .collect();
        for (k, r) in reasons {
            if let Some(h) = self.held.get_mut(&k) {
                Self::set_reason(h, r, now);
            }
        }
        self.held
            .values_mut()
            .filter(|h| {
                h.reason.is_none()
                    && h.units > 0
                    && h.sent_at.is_none_or(|t| now.saturating_duration_since(t) >= RETRY_AFTER)
            })
            .max_by(|a, b| a.value().total_cmp(&b.value()))
            .map(|h| {
                h.sends += 1;
                h.sent_at = Some(now);
                (h.clone(), now.saturating_duration_since(h.since))
            })
    }
}

static STATE: Lazy<Mutex<SellHold>> = Lazy::new(Default::default);
/// Set once [`release_loop`] runs: nothing is held without it.
static RUNNING: AtomicBool = AtomicBool::new(false);
/// [`settle_before_break`] is offering what is held.
static SETTLING: AtomicBool = AtomicBool::new(false);

fn limit() -> usize {
    BAZAAR_ORDER_LIMIT.load(Ordering::Relaxed)
}

// ── Order slots ─────────────────────────────────────────────────────────────

/// The orders window showed `orders` orders. An empty read (window not filled
/// yet) proves nothing.
pub fn note_window(orders: usize) {
    if orders > 0 {
        STATE.lock().used = Some((orders, Instant::now()));
    }
}

/// An order went up; a sell offer's item no longer waits.
pub fn note_placed(item_name: &str, is_buy: bool) {
    let mut s = STATE.lock();
    if let Some((n, _)) = s.used.as_mut() {
        *n += 1;
    }
    if !is_buy {
        s.held.remove(&item_key(item_name));
    }
}

/// An order was cancelled or fully collected.
pub fn note_freed() {
    let mut s = STATE.lock();
    if let Some((n, _)) = s.used.as_mut() {
        *n = n.saturating_sub(1);
    }
}

/// Hypixel refused an order: the book is full, whatever the count said.
pub fn note_refused() {
    STATE.lock().refused(limit(), Instant::now());
}

/// Hold the sell offer that was just refused at the limit.
pub fn hold_refused(item_name: &str, amount: u64, price_per_unit: f64) {
    if !RUNNING.load(Ordering::Relaxed) || item_key(item_name).is_empty() {
        return;
    }
    let lot = Lot { units: amount, filling: false };
    let mut s = STATE.lock();
    // The refusal may not have been noted yet.
    s.refused(limit(), Instant::now());
    s.offer(item_name, None, price_per_unit, lot, limit(), Instant::now());
    if let Some(h) = s.held.get_mut(&item_key(item_name)) {
        h.sends = h.sends.saturating_sub(1); // not the lot's fault
    }
}

/// Free order slots by the last look at the orders window, None when unknown.
pub fn free_slots() -> Option<usize> {
    STATE.lock().free_slots(limit(), Instant::now())
}

/// Whether a lot of this item waits here.
pub fn holds(item_name: &str) -> bool {
    STATE.lock().held.contains_key(&item_key(item_name))
}

// ── Lots that will need a slot ──────────────────────────────────────────────

/// A good in the ledger that has no sell offer up.
struct Wait {
    units: u64,
    /// For how long an order slot was free meanwhile. A full book is no reason
    /// to give a lot up.
    waited: Duration,
    looked_at: Instant,
}

/// By [`good_key`].
static WAITS: Lazy<Mutex<HashMap<String, Wait>>> = Lazy::new(Default::default);

/// Lots that will need an order slot soon: goods the bot has in its hands and not
/// on offer, claimed or back from a cancelled offer, and goods to be sold now that
/// still lie in their orders (`bazaar_stock`). Buys leave as many slots free
/// (`BazaarOrderTracker::slots_for_sells`).
pub fn lots_waiting(tracker: &BazaarOrderTracker) -> usize {
    // All tests share one ledger: there each says how many lots wait.
    #[cfg(test)]
    if let Some(lots) = tests::WAITING.get() {
        return lots;
    }
    goods_waiting(tracker, Instant::now()).len()
}

fn goods_waiting(tracker: &BazaarOrderTracker, now: Instant) -> HashSet<String> {
    let orders = tracker.get_orders();
    let goods_of = |buys: bool| -> Vec<String> {
        let side = orders.iter().filter(|o| o.is_buy_order == buys);
        side.map(|o| good_key(&o.item_name)).collect()
    };
    let (ordered, offered) = (goods_of(true), goods_of(false));
    let goods = without_offer(&offered);
    let mut waiting = not_ghosts(&mut WAITS.lock(), goods, orders.len() < limit(), now);
    for h in STATE.lock().held.values() {
        let key = good_key(&h.name);
        if h.reason == Some(HoldReason::Filling) && ordered.contains(&key) {
            // It goes up when its buy order is done, and that frees a slot.
            waiting.remove(&key);
        } else {
            // No ghost, and it needs a slot even with another offer of the good up.
            waiting.insert(key);
        }
    }
    waiting.extend(crate::bazaar_stock::to_claim(&offered));
    waiting
}

/// The goods in the ledger that have no offer up and will get one, with their
/// units. A buy order that is still open changes nothing: what it has handed out
/// needs a slot next to it.
fn without_offer(offered: &[String]) -> HashMap<String, u64> {
    let mut goods = HashMap::new();
    for name in crate::bazaar_ledger::held_names() {
        let key = good_key(&name);
        let tag = crate::bazaar_market::tag_for_name(&name);
        if !offered.contains(&key)
            && !crate::bazaar_pricing::never_sell(&name, tag.as_deref())
            && !crate::bazaar_cleanup::lister_leaves_alone(&name)
        {
            *goods.entry(key).or_default() += crate::bazaar_ledger::held_units(&name);
        }
    }
    goods
}

/// Those of `goods` that have not waited too long.
fn not_ghosts(
    waits: &mut HashMap<String, Wait>,
    goods: HashMap<String, u64>,
    slot_free: bool,
    now: Instant,
) -> HashSet<String> {
    waits.retain(|key, _| goods.contains_key(key));
    for (key, units) in goods {
        let new = Wait { units, waited: Duration::ZERO, looked_at: now };
        let w = waits.entry(key).or_insert(new);
        if units > w.units {
            w.waited = Duration::ZERO; // another lot came in
        } else if slot_free {
            w.waited += now.saturating_duration_since(w.looked_at).min(LOOK_GAP);
        }
        (w.units, w.looked_at) = (units, now);
    }
    let real = waits.iter().filter(|(_, w)| w.waited < GHOST_AFTER);
    real.map(|(key, _)| key.clone()).collect()
}

// ── The gate and the release ────────────────────────────────────────────────

/// Units of an item in the inventory (slots 9..=44). Enchanted books don't
/// carry their bazaar name there; for them what the bot bought and has not on
/// offer counts.
fn units_waiting(
    name: &str,
    tag: Option<&str>,
    inventory: &serde_json::Value,
    tracker: &BazaarOrderTracker,
) -> u64 {
    let key = item_key(name);
    let units: u64 = inventory
        .get("slots")
        .and_then(|s| s.as_array())
        .map(|slots| {
            slots
                .iter()
                .skip(9)
                .take(36)
                .filter(|s| {
                    let text = |k: &str| s.get(k).and_then(|t| t.as_str());
                    text("displayName").is_some_and(|n| item_key(n) == key)
                        || (tag.is_some() && text("tag") == tag)
                })
                .filter_map(|s| s.get("count").and_then(|c| c.as_u64()))
                .sum()
        })
        .unwrap_or(0);
    if units > 0 || crate::bazaar_market::book_list_name(&key).is_none() {
        return units;
    }
    let offered: u64 = tracker
        .get_orders()
        .iter()
        .filter(|o| !o.is_buy_order && item_key(&o.item_name) == key)
        .map(|o| o.amount)
        .sum();
    crate::bazaar_ledger::held_units(name).saturating_sub(offered)
}

fn situation(
    name: &str,
    tag: Option<&str>,
    inventory: &serde_json::Value,
    tracker: &BazaarOrderTracker,
    need_room: bool,
) -> Lot {
    let key = item_key(name);
    Lot {
        units: units_waiting(name, tag, inventory, tracker),
        // "Filled" orders too: their rest is claimed in a moment. Not a lot
        // that comes back from a cancel: it was on the market a minute ago.
        filling: !need_room
            && !crate::bazaar_cleanup::ignores_ah_window()
            && !crate::bazaar_pricing::awaits_relist(|k| item_key(k) == key)
            && tracker
                .get_orders()
                .iter()
                .any(|o| o.is_buy_order && item_key(&o.item_name) == key),
    }
}

/// Called with every sell order right before it would open the bazaar. True:
/// it waits here now, don't run it. `need_room`: inventory space matters more
/// than one offer per lot.
pub fn intercept(
    item_name: &str,
    item_tag: Option<&str>,
    price_per_unit: f64,
    inventory_json: Option<&str>,
    tracker: &BazaarOrderTracker,
    need_room: bool,
) -> bool {
    if !RUNNING.load(Ordering::Relaxed) || item_key(item_name).is_empty() {
        return false;
    }
    let Some(inv) = inventory_json.and_then(|j| serde_json::from_str(j).ok()) else {
        return false;
    };
    let lot = situation(item_name, item_tag, &inv, tracker, need_room);
    if lot.units == 0 {
        return false; // already on offer: the bot skips it without a click
    }
    let held = STATE
        .lock()
        .offer(item_name, item_tag, price_per_unit, lot, limit(), Instant::now());
    let Some((reason, news)) = held else { return false };
    if news {
        info!(
            "[BzHold] Holding the sell offer for {} x{} ({:.2}M): {}",
            item_name.trim(),
            lot.units,
            price_per_unit * lot.units as f64 / 1e6,
            match reason {
                HoldReason::BookFull => "no free order slot, the most valuable lot goes first",
                HoldReason::Filling => "small part of a lot, its buy order is still filling (20 min at most)",
            }
        );
    }
    true
}

/// The price to ask for: the recommendation while fresh, else the market's.
fn release_price(h: &Held, now: Instant) -> f64 {
    if now.saturating_duration_since(h.priced_at) < PRICE_MAX_AGE {
        return h.price;
    }
    crate::bazaar_pricing::fresh_quote(&h.name, h.tag.as_deref())
        .and_then(|q| crate::bazaar_pricing::market_ceiling(q.best_ask, q.best_bid))
        .unwrap_or(h.price)
}

/// Background loop: every 2 s, with the queue empty and `hold_off()` false (AH
/// flip window over, no pause), offer the most valuable held lot that no
/// longer has to wait. One at a time, so each offer sees the slots the last
/// one left.
pub async fn release_loop(
    queue: CommandQueue,
    tracker: std::sync::Arc<BazaarOrderTracker>,
    inventory: impl Fn() -> Option<String>,
    hold_off: impl Fn() -> bool,
    need_room: impl Fn() -> bool,
) {
    use crate::bazaar_cleanup as cleanup;
    RUNNING.store(true, Ordering::Relaxed);
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let held: Vec<(String, String, Option<String>)> = STATE
            .lock()
            .held
            .iter()
            .map(|(k, h)| (k.clone(), h.name.clone(), h.tag.clone()))
            .collect();
        if held.is_empty() || !cleanup::BAZAAR_FLIPS_ON.load(Ordering::Relaxed) || cleanup::is_active() {
            continue;
        }
        let before_break = cleanup::PRE_BREAK.load(Ordering::Relaxed);
        let wait = if before_break { !SETTLING.load(Ordering::Relaxed) } else { hold_off() };
        if wait || !queue.is_empty() {
            continue;
        }
        let Some(inv) = inventory().and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok()) else {
            continue;
        };
        let room = need_room();
        let lots: HashMap<String, Lot> = held
            .into_iter()
            .map(|(k, name, tag)| {
                let lot = situation(&name, tag.as_deref(), &inv, &tracker, room);
                (k, lot)
            })
            .collect();
        let now = Instant::now();
        let next = STATE.lock().next(&lots, limit(), now);
        let Some((h, age)) = next else { continue };
        if h.sends > MAX_SENDS {
            warn!(
                "[BzHold] {} x{} could not be offered in {} tries — left to the leftover lister",
                h.name.trim(), h.units, MAX_SENDS
            );
            STATE.lock().held.remove(&item_key(&h.name));
            continue;
        }
        let price = release_price(&h, now);
        info!(
            "[BzHold] Offering {} x{} @ {:.1} after {} s ({} more held)",
            h.name.trim(), h.units, price, age.as_secs(), lots.len() - 1
        );
        let id = queue.enqueue(
            CommandType::BazaarSellOrder {
                item_name: h.name.clone(),
                item_tag: h.tag.clone(),
                amount: h.units,
                price_per_unit: price,
            },
            CommandPriority::High,
            true,
        );
        let deadline = Instant::now() + Duration::from_secs(60);
        while queue.contains_command_id(&id) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
}

/// Before a break: offer what is held while slots are free, small lots
/// included. Offers keep selling while the bot is away. At most `max`.
pub async fn settle_before_break(max: Duration) {
    let pending = || {
        let s = STATE.lock();
        !s.held.is_empty() && s.free_slots(limit(), Instant::now()) != Some(0)
    };
    if !RUNNING.load(Ordering::Relaxed) || !pending() {
        return;
    }
    info!("[BzHold] Offering the held bazaar lots before the break");
    SETTLING.store(true, Ordering::Relaxed);
    let deadline = Instant::now() + max;
    while pending() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    SETTLING.store(false, Ordering::Relaxed);
    let left = STATE.lock().held.len();
    if left > 0 {
        warn!("[BzHold] {} lot(s) stay in the inventory over the break; the login cleanup offers them", left);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local!(
        /// For the tests of other modules: how many lots wait for their offer.
        pub(crate) static WAITING: std::cell::Cell<Option<usize>> =
            const { std::cell::Cell::new(Some(0)) }
    );

    const LIMIT: usize = 21;

    fn lot(units: u64, filling: bool) -> Lot {
        Lot { units, filling }
    }
    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }
    fn lots(v: &[(&str, Lot)]) -> HashMap<String, Lot> {
        v.iter().map(|(k, l)| (k.to_string(), *l)).collect()
    }

    #[test]
    fn a_full_book_holds_sells_and_the_most_valuable_goes_first() {
        let t0 = Instant::now();
        let mut s = SellHold::default();
        // Nothing known about the slots: as before.
        assert_eq!(s.offer("Golden Tooth", None, 189_800.0, lot(3, false), LIMIT, t0), None);
        assert!(s.held.is_empty());
        s.refused(LIMIT, t0);
        let full = Some((HoldReason::BookFull, true));
        assert_eq!(s.offer("Golden Tooth", None, 189_800.0, lot(3, false), LIMIT, t0), full);
        assert_eq!(s.offer("§6Precursor Gear", None, 425_323.0, lot(1, false), LIMIT, t0), full);
        assert_eq!(s.offer("Scorched Power Crystal", None, 674_607.0, lot(9, false), LIMIT, t0), full);
        // Recommended again: still held, no second log line.
        assert_eq!(
            s.offer("Golden Tooth", None, 189_799.0, lot(3, false), LIMIT, t0),
            Some((HoldReason::BookFull, false))
        );
        let inv = lots(&[
            ("golden tooth", lot(3, false)),
            ("precursor gear", lot(1, false)),
            ("scorched power crystal", lot(9, false)),
        ]);
        assert!(s.next(&inv, LIMIT, t0 + secs(5)).is_none(), "still full");
        // One slot frees: 6.1M before 0.57M and 0.43M, also when a cheaper one
        // is recommended right then.
        s.used = Some((20, t0 + secs(30)));
        let t = t0 + secs(31);
        assert!(s.offer("Golden Tooth", None, 189_799.0, lot(3, false), LIMIT, t).is_some());
        assert_eq!(s.offer("Scorched Power Crystal", None, 674_607.0, lot(9, false), LIMIT, t), None);
        let (h, age) = s.next(&inv, LIMIT, t0 + secs(60)).unwrap();
        assert_eq!((h.name.as_str(), h.units, age), ("Scorched Power Crystal", 9, secs(60)));
        // Not sent twice while the first try runs.
        assert!(s.next(&inv, LIMIT, t0 + secs(62)).is_none());
        // It went up: full again.
        s.held.remove("scorched power crystal");
        s.used = Some((21, t0 + secs(65)));
        assert!(s.next(&inv, LIMIT, t0 + secs(66)).is_none());
        // Two slots: both go, the dearer first.
        s.used = Some((19, t0 + secs(90)));
        assert_eq!(s.next(&inv, LIMIT, t0 + secs(91)).unwrap().0.name, "Golden Tooth");
        assert_eq!(s.next(&inv, LIMIT, t0 + secs(93)).unwrap().0.name, "§6Precursor Gear");
    }

    #[test]
    fn a_small_part_of_a_filling_lot_waits_for_the_rest_or_twenty_minutes() {
        let t0 = Instant::now();
        let mut s = SellHold { used: Some((15, t0)), ..Default::default() };
        let offer = |s: &mut SellHold, units, filling, at| {
            s.offer("\u{e008} Fine Amethyst Gemstone", None, 30_431.0, lot(units, filling), LIMIT, at)
                .map(|(r, _)| r)
        };
        assert_eq!(offer(&mut s, 2, true, t0), Some(HoldReason::Filling));
        assert_eq!(offer(&mut s, 9, true, t0 + secs(300)), Some(HoldReason::Filling));
        let key = "fine amethyst gemstone";
        let next = |s: &mut SellHold, l, at| s.next(&lots(&[(key, l)]), LIMIT, at).map(|(h, _)| h.units);
        s.used = Some((15, t0 + secs(1_000)));
        assert_eq!(next(&mut s, lot(9, true), t0 + secs(1_199)), None);
        // Twenty minutes after the first part: sold in one offer.
        let mut late = SellHold { used: s.used, held: s.held.clone(), refused_at: None };
        assert_eq!(next(&mut late, lot(9, true), t0 + secs(1_200)), Some(9));
        // Sooner when the lot is worth it, or the buy order is done or gone.
        let mut rest = SellHold { used: s.used, held: s.held.clone(), refused_at: None };
        assert_eq!(next(&mut rest, lot(128, true), t0 + secs(1_010)), None, "3.9M: still small");
        assert_eq!(next(&mut rest, lot(165, true), t0 + secs(1_010)), Some(165));
        assert_eq!(next(&mut s, lot(9, false), t0 + secs(1_010)), Some(9));
        // A big part is never held.
        assert_eq!(s.offer("Ruby", None, 5_000_000.0, lot(1, true), LIMIT, t0), None);
    }

    #[test]
    fn held_lots_are_not_stranded() {
        let t0 = Instant::now();
        let mut s = SellHold::default();
        s.refused(LIMIT, t0);
        s.offer("Jaderald", None, 1_142_166.0, lot(2, false), LIMIT, t0);
        let inv = lots(&[("jaderald", lot(2, false))]);
        // The window keeps showing 21 orders (a wrong count): one try after
        // ten minutes without a refusal, and again ten minutes after the next.
        s.used = Some((21, t0 + secs(590)));
        assert!(s.next(&inv, LIMIT, t0 + secs(599)).is_none());
        assert!(s.next(&inv, LIMIT, t0 + secs(600)).is_some());
        assert_eq!(s.offer("Jaderald", None, 1_142_166.0, lot(2, false), LIMIT, t0 + secs(601)), None);
        s.refused(LIMIT, t0 + secs(605));
        s.used = Some((21, t0 + secs(1_190)));
        assert!(s.next(&inv, LIMIT, t0 + secs(1_200)).is_none());
        assert!(s.next(&inv, LIMIT, t0 + secs(1_205)).is_some());
        // No look at the orders window for 10 min: the count no longer blocks.
        let mut blind = SellHold { used: s.used, held: s.held.clone(), refused_at: Some(t0 + secs(1_195)) };
        assert!(blind.next(&inv, LIMIT, t0 + secs(1_795)).is_some());
        // Sold or listed by other means: forgotten.
        assert!(s.next(&lots(&[("jaderald", lot(0, false))]), LIMIT, t0 + secs(1_300)).is_none());
        assert!(s.held.is_empty());
    }

    #[test]
    fn a_lot_needs_a_slot_until_its_offer_is_up() {
        let tracker = BazaarOrderTracker::new_in_memory();
        let waiting = || {
            let goods = goods_waiting(&tracker, Instant::now()).into_iter();
            let mut goods: Vec<String> = goods.filter(|g| g.starts_with("slot test")).collect();
            goods.sort();
            goods
        };
        let claim = |name: &str| crate::bazaar_ledger::record_buy_claim(name, 4, 1_000.0);
        assert!(waiting().is_empty());
        // Claimed from an order that is still open for the rest of it.
        tracker.add_order("Slot Test Gem".into(), 128, 1_000.0, true);
        claim("\u{e003} Slot Test Gem");
        assert_eq!(waiting(), ["slot test gem"]);
        // Coflnet's name for a book lacks the "Ultimate".
        claim("Ultimate Slot Test V");
        assert_eq!(waiting(), ["slot test gem", "slot test v"]);
        tracker.add_order("Slot Test V".into(), 4, 1_100.0, false);
        assert_eq!(waiting(), ["slot test gem"]);
        // Its offer comes down to go back up at a lower price.
        tracker.remove_order("Slot Test V", false);
        assert_eq!(waiting(), ["slot test gem", "slot test v"]);
        tracker.add_order("Slot Test V".into(), 4, 1_050.0, false);

        // Collected to be sold later: what is claimed waits in the inventory until
        // then, or goes on offer like other goods if it doesn't stack.
        use crate::bazaar_stock::tests::collected;
        collected("SLOT_TEST_STOCK", "Slot Test Stock", 1);
        collected("ENCHANTMENT_SLOT_TEST_1", "Slot Test I", 1);
        assert_eq!(waiting(), ["slot test gem"], "all of it lies in its order");
        claim("Slot Test Stock");
        assert_eq!(waiting(), ["slot test gem"]);
        claim("Slot Test I");
        assert_eq!(waiting(), ["slot test gem", "slot test i"]);
        tracker.add_order("Slot Test I".into(), 4, 1_100.0, false);

        // Goods that get no offer now: on the never-sell list, parts of a craft, or
        // with units of the user among them.
        crate::bazaar_pricing::configure_sell_lists(&[], &["NIGHT_TEST_KEPT".to_string()]);
        crate::craft_engine::tests::run_job(9);
        crate::bazaar_cleanup::tests::leave_alone("Slot Test Mixed");
        for name in ["Night Test Kept", "Devourer", "Slot Test Mixed"] {
            claim(name);
            assert_eq!(crate::bazaar_ledger::held_units(name), 4, "{name}");
            assert!(!goods_waiting(&tracker, Instant::now()).contains(&good_key(name)), "{name}");
        }

        // Held until a slot is free: also with another offer of the good up.
        let hold = |name: &str, filling: bool| {
            let mut s = SellHold::default();
            if !filling {
                s.refused(LIMIT, Instant::now());
            }
            assert!(s.offer(name, None, 1_100.0, lot(4, filling), LIMIT, Instant::now()).is_some());
            STATE.lock().held.extend(s.held);
        };
        hold("Slot Test V", false);
        assert_eq!(waiting(), ["slot test gem", "slot test v"]);
        note_placed("Slot Test V", false);
        assert_eq!(waiting(), ["slot test gem"]);
        // Held for its rest: the slot of its buy order will do, once that is done.
        hold("Slot Test Gem", true);
        assert!(waiting().is_empty());
        tracker.remove_order("Slot Test Gem", true);
        assert_eq!(waiting(), ["slot test gem"]);
        note_placed("Slot Test Gem", false);
        // Sold: nothing is left to offer.
        crate::bazaar_ledger::record_sale("Slot Test Gem", 4, 4_400.0);
        assert!(waiting().is_empty());
    }

    #[test]
    fn goods_to_be_sold_from_their_orders_need_a_slot_before_the_claim() {
        let tracker = BazaarOrderTracker::new_in_memory();
        let need = || goods_waiting(&tracker, Instant::now()).contains("sale test good");
        let sale = |hours| {
            crate::bazaar_stock::tests::collected("SALE_TEST_GOOD", "Sale Test Good", hours)
        };
        sale(1);
        assert!(!need(), "not its time yet");
        sale(-1);
        assert!(need());
        // The next claim comes while fewer offers are up than the plan allows: two.
        tracker.add_order("Sale Test Good".into(), 30, 1_100.0, false);
        assert!(need());
        tracker.add_order("Sale Test Good".into(), 30, 1_100.0, false);
        assert!(!need());
    }

    #[test]
    fn a_ghost_of_the_ledger_loses_its_slot_after_ten_minutes() {
        let t0 = Instant::now();
        let mut waits = HashMap::new();
        let mut counts = |units: u64, slot_free: bool, at: u64| {
            let goods = HashMap::from([("ghost".to_string(), units)]);
            !not_ghosts(&mut waits, goods, slot_free, t0 + secs(at)).is_empty()
        };
        // In a full book nothing can be offered, however long that lasts.
        assert!((0..=60).all(|i| counts(5, false, 60 * i)));
        // Ten minutes with a slot free are enough. Nobody looked for an hour: that
        // counts as one minute.
        assert!((61..=65).all(|i| counts(5, true, 60 * i)));
        assert!((125..=128).all(|i| counts(5, true, 60 * i)));
        assert!(!counts(5, true, 60 * 129));
        assert!(!counts(3, false, 60 * 130), "fewer units, or a full book, change nothing");
        // Another lot of the good comes in.
        assert!(counts(7, true, 60 * 131));
        assert!((132..=140).all(|i| counts(7, true, 60 * i)));
        assert!(!counts(7, true, 60 * 141));
        // Its offer goes up. When it comes down again, that is a new wait.
        assert!(not_ghosts(&mut waits, HashMap::new(), true, t0 + secs(9_000)).is_empty());
        assert!(waits.is_empty());
    }

    #[test]
    fn inventory_units_count_by_name_or_id() {
        let mut slots = vec![serde_json::Value::Null; 45];
        slots[9] = serde_json::json!({"tag":"FINE_AMETHYST_GEM","count":2,"displayName":"\u{e008} Fine Amethyst Gemstone"});
        slots[12] = serde_json::json!({"tag":"FINE_AMETHYST_GEM","count":64,"displayName":"odd name"});
        slots[5] = serde_json::json!({"tag":"FINE_AMETHYST_GEM","count":7}); // armor
        let inv = serde_json::json!({ "slots": slots });
        let tracker = BazaarOrderTracker::new_in_memory();
        let units = |name, tag| units_waiting(name, tag, &inv, &tracker);
        assert_eq!(units("Fine Amethyst Gemstone", None), 2);
        assert_eq!(units("Fine Amethyst Gemstone", Some("FINE_AMETHYST_GEM")), 66);
        assert_eq!(units("Golden Tooth", None), 0);
        tracker.add_order("Fine Amethyst Gemstone".into(), 128, 27_326.0, true);
        assert!(situation("Fine Amethyst Gemstone", None, &inv, &tracker, false).filling);
        assert!(!situation("Fine Amethyst Gemstone", None, &inv, &tracker, true).filling, "room is short");
        assert!(!situation("Golden Tooth", None, &inv, &tracker, false).filling);
        // A relist goes straight back up, whatever is still filling.
        tracker.add_order("Hold Test's Relist".into(), 128, 27_326.0, true);
        let relist = || situation("Hold Test's Relist", None, &inv, &tracker, false).filling;
        assert!(relist());
        let book = |f: &dyn Fn(&mut crate::bazaar_pricing::SellBook)| {
            crate::bazaar_pricing::with_sell_book(|b| (f(b), true))
        };
        book(&|b| {
            b.placed("hold test's relist", 30_000.0, 1_000);
            b.cancelled("hold test's relist", 30_000.0, 3_000);
        });
        assert!(!relist());
        book(&|b| {
            b.placed("hold test's relist", 29_000.0, 3_100);
        });
        assert!(relist(), "back up: a new part is a part again");
    }
}
