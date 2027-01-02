//! Lists what the own finder bought.
//!
//! Every other good is listed by Coflnet: it reads the uploaded inventory and
//! names a price. What it has no price for stays in the inventory for days. The
//! finder knows what its flips are worth, so the bot lists them itself, at the
//! finder's target and never under the 5% loss limit.
//!
//! - The good is found again by its own uuid, read from the auction that passed
//!   the check before the buy, or by its name if nothing else could be meant. What
//!   has no uuid can be a stack, and its price would be for one: left to Coflnet.
//! - Never for more than [`MAX_TIMES_COST`] times what it cost, nor over
//!   [`MAX_LIST_PRICE`]. Coflnet and the relist service price such a good.
//! - It goes up through the usual [`CommandType::SellToAuction`], which looks the
//!   item up once more. No window is opened or clicked here.
//! - One listing at a time, and only with a free place in the auction house. The
//!   place of an auction that was cancelled to be listed again is not free, and
//!   dearer goods that wait go first ([`PATIENCE_SECS`]).
//! - After three failed tries the good is left to Coflnet for an hour.
//! - One that came back unsold is left to Coflnet and the relist service first,
//!   and goes up again at its last price if nobody lists it.
//!
//! Coflnet asks for one good per upload, and again for the same one as long as it
//! is there: an item kept back by `ah_hold.json` hid all goods behind it. So the
//! ones listed here are left out of the uploads, and with `ah_hide_held_goods` the
//! held ones too ([`without_hidden_goods`]). The same goes for what Hypixel refused
//! to auction: on 01-01 a hat of 12k coins hid goods of 20M for half an hour.

use std::collections::BTreeMap;

use tracing::debug;

use super::*;
use crate::bot::BotClient;
use crate::listing_guard::{self, HeldItem, MAX_LIST_PRICE};
use crate::new_item_pricing::{listing_hours, max_loss_floor};
use crate::state::CommandQueue;
use crate::types::{CommandPriority, CommandType};

/// Between two looks at the goods.
const TICK: Duration = Duration::from_secs(15);
/// A listing that is not up after this long has failed. One waits for its turn in
/// the queue and takes about 10 s.
const TRY_SECS: u64 = 180;
const MAX_FAILS: u32 = 3;
/// So long a good is left to Coflnet after [`MAX_FAILS`].
const REST_SECS: u64 = HOUR;
/// And so long one that came back unsold.
const BACK_SECS: u64 = 600;
/// A buy is claimed within a minute or two; until then it is not in the inventory.
const CLAIM_SECS: u64 = 15 * 60;
/// So long a free place is left to dearer goods. Coflnet's next listing came a
/// median of 162 s after a collected sale (35 sales, 12-26 and 12-27); what it has
/// not listed by then it has no price for.
const PATIENCE_SECS: u64 = 600;
/// A listing costs up to 2.5% of its price, and a wrong price costs that at every
/// relist: on 12-28 one at 15 times its worth burnt 341M.
const MAX_TIMES_COST: u64 = 3;

/// An item in the inventory.
#[derive(Debug, Clone)]
pub(super) struct Good {
    item: HeldItem,
    /// SkyBlock id.
    tag: Option<String>,
    /// `ah_hold.json` keeps it back.
    held: bool,
}

impl Good {
    /// Whether Hypixel already refused to auction it ("You may only auction common
    /// items at 5x their NPC sell price!"): then nobody can list it.
    fn is_refused(&self) -> bool {
        let uuid = self.item.uuid.as_deref();
        uuid.is_some_and(crate::bot::is_unauctionable)
    }

    /// Whether it needs no place in the auction house: kept back, or nobody can list it.
    fn stays_here(&self) -> bool {
        self.held || self.is_refused()
    }

    /// The chat names a stack with its count ("15x Golemheart"), the inventory
    /// without.
    fn is_called(&self, name: &str) -> bool {
        let same = |n: &str| same_item(n, name);
        !item_key(name).is_empty() && self.item.name.as_deref().is_some_and(same)
    }
}

pub(super) fn goods(inventory_json: &str) -> Vec<Good> {
    goods_in(inventory_json, |tag| {
        crate::ah_hold::held_until(tag).is_some()
    })
}

fn goods_in(inventory_json: &str, held: impl Fn(&str) -> bool) -> Vec<Good> {
    let all: serde_json::Value = serde_json::from_str(inventory_json).unwrap_or_default();
    listing_guard::held_items(inventory_json)
        .into_iter()
        .map(|item| {
            let tag = all["slots"][item.slot]["tag"].as_str().map(str::to_string);
            Good {
                held: tag.as_deref().is_some_and(&held),
                tag,
                item,
            }
        })
        .collect()
}

/// The lots that are not listed, each with its good in the inventory. None = not
/// there, or the same stack as an earlier lot.
fn unlisted<'a>(lots: &'a [AhLot], goods: &'a [Good]) -> Vec<(&'a AhLot, Option<&'a Good>)> {
    let mut there: Vec<&Good> = goods.iter().collect();
    lots.iter()
        .filter(|lot| lot.listed_price.is_none())
        .map(|lot| {
            let i = there.iter().position(|good| good.is_called(&lot.name));
            (lot, i.map(|i| there.remove(i)))
        })
        .collect()
}

/// Not what was bought for next to nothing, nor what nobody has listed for a day.
fn wants_a_place(lot: &AhLot, now: u64) -> bool {
    // Listed once, it is only back: its age says nothing.
    let recent = lot.fees > 0 || now.saturating_sub(lot.touched_unix) < DAY;
    recent && lot.cost.is_none_or(|cost| cost >= JUNK)
}

/// The goods that need a place in the auction house: what the ledger has as not
/// listed and what is there. Not the ones kept back. `goods` None = not known: all
/// count.
pub(super) fn waiting(lots: &[AhLot], goods: Option<&[Good]>, now: u64) -> Waiting {
    let mut found = Waiting::default();
    for (lot, good) in unlisted(lots, goods.unwrap_or_default()) {
        let wanted = usize::from(wants_a_place(lot, now));
        match good {
            Some(good) if good.stays_here() => {}
            Some(_) => found.for_a_place += wanted,
            None if goods.is_none() => found.for_a_place += wanted,
            None if now.saturating_sub(lot.touched_unix) < CLAIM_SECS => {
                found.for_a_place += wanted;
                found.unclaimed += 1;
            }
            None => {}
        }
    }
    found
}

/// What a waiting good leaves after all fees at its expected price. None, less than
/// anything else, when that or its cost is not known.
fn would_leave(lot: &AhLot) -> Option<i64> {
    let (price, cost) = (lot.target?, lot.cost?);
    let fees = listing_fee(price) + lot.fees;
    Some(after_claim_tax(price) as i64 - fees as i64 - cost as i64)
}

/// How many goods in the inventory wait for a place and would leave more than `lot`.
fn dearer(lot: &AhLot, lots: &[AhLot], goods: &[Good], now: u64) -> usize {
    let waits = |(other, good): &(&AhLot, Option<&Good>)| {
        good.is_some_and(|good| !good.stays_here())
            && wants_a_place(other, now)
            && would_leave(other) > would_leave(lot)
    };
    unlisted(lots, goods).iter().filter(|o| waits(o)).count()
}

/// The bought good in the inventory, with a uuid of its own: such an item never
/// stacks. Without the uuid from the auction only when the inventory and the ledger
/// have exactly one of that name: another copy has another price.
fn find<'a>(buy: &Buy, goods: &'a [Good], lots: &[AhLot]) -> Option<&'a Good> {
    let single = |g: &&Good| g.item.uuid.is_some() && g.item.count == 1;
    if let Some(uuid) = &buy.item {
        let same = |u: &str| u.eq_ignore_ascii_case(uuid);
        return goods
            .iter()
            .find(|g| g.item.uuid.as_deref().is_some_and(same))
            .filter(single);
    }
    let mut named = goods.iter().filter(|g| g.is_called(&buy.name));
    let good = named.next().filter(single)?;
    let copies = lots
        .iter()
        .filter(|l| same_item(&l.name, &buy.name))
        .count();
    (named.next().is_none() && copies == 1).then_some(good)
}

/// What the bot lists it for: the finder's target, after an unsold auction the last
/// price if that is lower, and never under the loss limit. None = more than it may.
fn own_price(buy: &Buy, lot: &AhLot, limits: &Limits) -> Option<u64> {
    let target = (buy.target as f64 * limits.list_percent / 100.0) as u64;
    let wanted = match buy.listed_at {
        None => target,
        // After an unsold auction the ledger has its price here.
        Some(_) => lot.target.map_or(target, |last| last.min(target)),
    };
    let price = wanted.max(max_loss_floor(buy.price, 0));
    let most = buy.price.saturating_mul(MAX_TIMES_COST).min(MAX_LIST_PRICE);
    (price <= most).then_some(price)
}

/// What became of the tries to list a good. Lost with a restart: three new ones.
#[derive(Debug, Clone, Default)]
struct Tries {
    asked_at: Option<u64>,
    fails: u32,
    rests_until: u64,
    /// First seen in the inventory again after a listing.
    back_since: Option<u64>,
    /// The log has that it is worth more than we list it for.
    too_dear: bool,
}

/// By auction uuid.
type AllTries = BTreeMap<String, Tries>;
static TRIES: Mutex<AllTries> = parking_lot::const_mutex(BTreeMap::new());

/// A listing to be made.
#[derive(Debug, Clone, PartialEq)]
struct Listing {
    auction: String,
    item_name: String,
    price: u64,
    hours: u64,
    slot: u64,
    item_id: Option<String>,
}

/// The unsold buys that are not up, with their lots.
fn not_listed<'a>(book: &'a Book, lots: &'a [AhLot]) -> impl Iterator<Item = (&'a Buy, &'a AhLot)> {
    let lots = book.lots_of_buys(lots).into_iter();
    book.buys
        .iter()
        .zip(lots)
        .filter_map(|(buy, lot)| Some((buy, lot?)))
        .filter(|(_, lot)| lot.listed_price.is_none())
}

/// What is there to be listed, and where.
struct House<'a> {
    lots: &'a [AhLot],
    goods: &'a [Good],
    /// Places nobody has, at least one.
    free: usize,
    /// One has been free for [`PATIENCE_SECS`]: who else wanted it can't list.
    left_over: bool,
}

/// The next listing, the oldest buy first. `keep` = why a good must not go up now.
fn next(
    book: &Book,
    house: &House,
    all: &mut AllTries,
    limits: &Limits,
    now: u64,
    keep: impl Fn(&Buy, &Good) -> Option<String>,
) -> Option<Listing> {
    let (lots, goods) = (house.lots, house.goods);
    let open: Vec<_> = not_listed(book, lots).collect();
    all.retain(|uuid, _| open.iter().any(|(buy, _)| buy.uuid == *uuid));
    for (buy, lot) in open {
        // Not claimed yet, or in the auction window.
        let Some(good) = find(buy, goods, lots) else {
            continue;
        };
        let tries = all.entry(buy.uuid.clone()).or_default();
        if let Some(at) = tries.asked_at {
            if now.saturating_sub(at) < TRY_SECS {
                return None;
            }
            tries.asked_at = None;
            tries.fails += 1;
            if tries.fails >= MAX_FAILS {
                tries.fails = 0;
                tries.rests_until = now + REST_SECS;
                warn!(
                    "[OwnFlip] {} could not be listed {} times, left to Coflnet for an hour | {}",
                    buy.uuid, MAX_FAILS, buy.name
                );
            }
        }
        if now < tries.rests_until || good.held {
            continue;
        }
        if buy.listed_at.is_some() {
            let since = *tries.back_since.get_or_insert(now);
            if now.saturating_sub(since) < BACK_SECS {
                continue;
            }
        }
        if let Some(why) = keep(buy, good) {
            debug!("[OwnFlip] {} not listed: {}", buy.uuid, why);
            continue;
        }
        let Some(price) = own_price(buy, lot, limits) else {
            if !std::mem::replace(&mut tries.too_dear, true) {
                warn!(
                    "[OwnFlip] {} left to Coflnet: its target {} is over {} times its cost {} or over {} | {}",
                    buy.uuid,
                    coins(buy.target),
                    MAX_TIMES_COST,
                    coins(buy.price),
                    coins(MAX_LIST_PRICE),
                    buy.name
                );
            }
            continue;
        };
        if !house.left_over && dearer(lot, lots, goods, now) >= house.free {
            debug!("[OwnFlip] {} waits: dearer goods go first", buy.uuid);
            continue;
        }
        tries.asked_at = Some(now);
        return Some(Listing {
            auction: buy.uuid.clone(),
            item_name: good.item.name.clone().unwrap_or_default(),
            price,
            hours: listing_hours(price, max_loss_floor(buy.price, 0), limits.list_hours),
            slot: good.item.slot as u64,
            item_id: good.item.uuid.clone(),
        });
    }
    None
}

/// Whether this buy goes up through [`run`] and nobody else may list it: until its
/// first listing, unless that failed or its price is none for us.
fn is_ours(buy: &Buy, lot: &AhLot, all: &AllTries, limits: &Limits, now: u64) -> bool {
    let rests = |tries: &Tries| now < tries.rests_until;
    buy.listed_at.is_none()
        && !all.get(&buy.uuid).is_some_and(rests)
        && own_price(buy, lot, limits).is_some()
}

/// The inventory slots of the goods [`run`] lists.
fn our_slots(
    book: &Book,
    lots: &[AhLot],
    goods: &[Good],
    all: &AllTries,
    limits: &Limits,
    now: u64,
) -> Vec<usize> {
    not_listed(book, lots)
        .filter(|(buy, lot)| is_ours(buy, lot, all, limits, now))
        .filter_map(|(buy, _)| find(buy, goods, lots))
        .map(|good| good.item.slot)
        .collect()
}

/// Whether Coflnet asks to list a good that the bot lists itself. Its message can
/// rest on an inventory from before the good was left out.
pub fn lists_itself(inventory_json: Option<&str>, slot: Option<u64>) -> bool {
    let (Some(json), Some(slot)) = (inventory_json, slot) else {
        return false;
    };
    if !anything_unsold() {
        return false;
    }
    let (lots, goods, now) = (ah_ledger::open_lots(), goods(json), now_ms() / 1000);
    let slots = our_slots(&BOOK.lock(), &lots, &goods, &TRIES.lock(), &limits(), now);
    slots.contains(&(slot as usize))
}

fn anything_unsold() -> bool {
    BOOK.lock().buys.iter().any(|buy| buy.sold.is_none())
}

/// An `uploadInventory` message for Coflnet without the goods it must not ask for.
/// None = any other message, or nothing to leave out.
pub fn without_hidden_goods(message: &str) -> Option<String> {
    if !message.contains("\"uploadInventory\"") {
        return None;
    }
    let mut message: serde_json::Value = serde_json::from_str(message).ok()?;
    if message["type"] != "uploadInventory" {
        return None;
    }
    let inventory = message["data"].as_str()?;
    let (lots, now) = (ah_ledger::open_lots(), now_ms() / 1000);
    let (goods, limits) = (goods(inventory), limits());
    let ours = our_slots(&BOOK.lock(), &lots, &goods, &TRIES.lock(), &limits, now);
    let held = goods
        .iter()
        .filter(|good| (good.held && limits.hide_held) || good.is_refused())
        .map(|good| good.item.slot);
    let left_out = leave_out(inventory, held.chain(ours))?;
    message["data"] = left_out.into();
    Some(message.to_string())
}

/// The inventory with these slots empty. None = there are none.
fn leave_out(inventory_json: &str, slots: impl Iterator<Item = usize>) -> Option<String> {
    let mut inventory: serde_json::Value = serde_json::from_str(inventory_json).ok()?;
    let mut names = Vec::new();
    for slot in slots {
        let Some(item) = inventory["slots"].get_mut(slot).filter(|i| !i.is_null()) else {
            continue;
        };
        names.push(item["displayName"].as_str().unwrap_or("?").to_string());
        *item = serde_json::Value::Null;
    }
    if names.is_empty() {
        return None;
    }
    debug!(
        "[OwnFlip] Left out of the inventory for Coflnet: {:?}",
        names
    );
    Some(inventory.to_string())
}

/// Lists the goods, one after the other. It also runs with `finder_buy_flips` off:
/// what was bought before has to be sold.
pub async fn run(
    bot: BotClient,
    queue: CommandQueue,
    config: Config,
    scene: impl Fn() -> Scene + Send,
) {
    let mut free_since: Option<u64> = None;
    loop {
        tokio::time::sleep(TICK).await;
        if !anything_unsold() {
            continue;
        }
        let (scene, now) = (scene(), now_ms() / 1000);
        if scene.busy().is_some() {
            // Nobody can list now, so no place has been left over.
            free_since = None;
            continue;
        }
        // Buys go first, and a listing that is on its way: Coflnet's, or the one of
        // a slot swap, which is queued together with its cancel.
        let later = scene.listing_blocked
            || bot.bazaar_flips_paused.load(Ordering::Relaxed)
            || queue.critical_queued()
            || queue.has_listing();
        let Some(inventory) = scene.inventory.as_deref().filter(|_| !later) else {
            continue;
        };
        let lots = ah_ledger::open_lots();
        let goods = goods(inventory);
        let auctions = auction_count(bot.get_cached_my_auctions_json().as_deref());
        let free = free_places(&lots, &goods, auctions);
        if bot.is_auction_at_limit() || free == 0 {
            free_since = None;
            // Not the good's fault: that try doesn't count.
            TRIES.lock().values_mut().for_each(|t| t.asked_at = None);
            continue;
        }
        let since = *free_since.get_or_insert(now);
        let house = House {
            lots: &lots,
            goods: &goods,
            free,
            left_over: now.saturating_sub(since) >= PATIENCE_SECS,
        };
        let keep = |buy: &Buy, good: &Good| why_not(&config, buy, good);
        let limits = limits();
        let listing = next(&BOOK.lock(), &house, &mut TRIES.lock(), &limits, now, keep);
        let Some(listing) = listing else { continue };
        info!(
            "[OwnFlip] {} listing | {} at {} for {} h",
            listing.auction,
            listing.item_name,
            coins(listing.price),
            listing.hours
        );
        queue.enqueue(
            CommandType::SellToAuction {
                item_name: listing.item_name,
                starting_bid: listing.price,
                duration_hours: listing.hours,
                item_slot: Some(listing.slot),
                item_id: listing.item_id,
                priced_count: 1,
            },
            CommandPriority::High,
            false,
        );
    }
}

/// Places nobody has. Both counts can be behind: the window's until it is opened
/// again, the ledger's when a sale was collected by hand. Hypixel says so if there
/// is none.
///
/// The relist service and the panel cancel an auction and list its good again 2 to
/// 40 s later: its place is taken as long as [`listing_guard`] holds the good.
fn free_places(lots: &[AhLot], goods: &[Good], auctions: Option<usize>) -> usize {
    let listed = lots.iter().filter(|l| l.listed_price.is_some()).count();
    let up = auctions.map_or(listed, |shown| shown.min(listed));
    let comes_back = |(lot, good): &(&AhLot, Option<&Good>)| {
        let uuid = good.and_then(|good| good.item.uuid.as_deref());
        listing_guard::hold_left(&lot.name, uuid).is_some()
    };
    let back = unlisted(lots, goods)
        .iter()
        .filter(|l| comes_back(l))
        .count();
    AH_SLOTS.saturating_sub(up + back)
}

/// The owner's rules for listings, and Hypixel's.
fn why_not(config: &Config, buy: &Buy, good: &Good) -> Option<String> {
    let name = good.item.name.as_deref().unwrap_or_default();
    let profit = after_claim_tax(buy.target) as i64 - buy.price as i64;
    let ids = [good.item.uuid.as_deref(), good.tag.as_deref()];
    if ids.into_iter().flatten().any(crate::bot::is_unauctionable) {
        return Some("Hypixel refused to auction it".to_string());
    }
    let by_id = ids
        .into_iter()
        .find_map(|id| config.relist_block_reason(id, Some(FINDER), Some(profit)));
    // Cancelled or listed in the web panel a moment ago.
    let by_hand = listing_guard::hold_left(name, good.item.uuid.as_deref());
    by_id.or(by_hand.map(|_| "the web panel has it".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own_flips::tests::{lot, NOW};
    use serde_json::json;

    const HELMET: &str = "0d703744-71f6-4932-aa7b-6ee092b36dd1";
    const OTHER: &str = "1d703744-71f6-4932-aa7b-6ee092b36dd2";
    const PANEL: &str = "2d703744-71f6-4932-aa7b-6ee092b36dd3";
    const NAME: &str = "Mantid Helianthus Helmet";

    /// Bought for 10M, worth 14M.
    fn bought(auction: &str, item: Option<&str>) -> Buy {
        Buy {
            uuid: auction.to_string(),
            name: format!("\u{e068} {NAME}"),
            price: 10_000_000,
            at: NOW - 60,
            sold: None,
            target: 14_000_000,
            item: item.map(str::to_string),
            listed_at: None,
        }
    }

    fn book(buys: Vec<Buy>) -> Book {
        Book {
            buys,
            ..Book::default()
        }
    }

    /// The inventory as the bot caches it, with these (slot, name, uuid, tag).
    fn inventory(items: &[(usize, &str, Option<&str>, &str)]) -> String {
        let mut slots = vec![serde_json::Value::Null; 46];
        for (slot, name, uuid, tag) in items {
            slots[*slot] = json!({
                "displayName": name,
                "count": 1,
                "tag": tag,
                "nbt": {"minecraft:custom_data": {"nbt": {"uuid": uuid, "id": tag}}},
            });
        }
        json!({"id": 0, "inventoryStart": 9, "slots": slots}).to_string()
    }

    fn goods_of(items: &[(usize, &str, Option<&str>, &str)]) -> Vec<Good> {
        goods_in(&inventory(items), |tag| tag == "PET_BAT")
    }

    fn limits_at(percent: f64) -> Limits {
        Limits::from_config(&Config {
            own_flips_list_percent: percent,
            ..Config::default()
        })
    }

    fn next_at(
        book: &Book,
        lots: &[AhLot],
        goods: &[Good],
        all: &mut AllTries,
        now: u64,
    ) -> Option<Listing> {
        next(
            book,
            &empty(lots, goods),
            all,
            &limits_at(100.0),
            now,
            |_, _| None,
        )
    }

    /// Nothing is up.
    fn empty<'a>(lots: &'a [AhLot], goods: &'a [Good]) -> House<'a> {
        House {
            lots,
            goods,
            free: AH_SLOTS,
            left_over: false,
        }
    }

    #[test]
    fn a_fresh_buy_goes_up_at_the_finders_target() {
        let book = book(vec![bought("a", Some(HELMET))]);
        let lots = [lot(NAME, 10_000_000, None)];
        // A held Bat lies in front of it: it hides nothing here.
        let goods = goods_of(&[
            (9, "[Lvl 100] Bat", Some(OTHER), "PET_BAT"),
            (36, NAME, Some(HELMET), "MANTID_HELMET"),
        ]);
        let listing = next_at(&book, &lots, &goods, &mut AllTries::new(), NOW).expect("listed");
        assert_eq!(
            listing,
            Listing {
                auction: "a".to_string(),
                item_name: NAME.to_string(),
                price: 14_000_000,
                hours: Config::default().auction_duration_hours,
                slot: 36,
                item_id: Some(HELMET.to_string()),
            }
        );
        let at = |percent| {
            let mut all = AllTries::new();
            let limits = limits_at(percent);
            let house = empty(&lots, &goods);
            let listing = next(&book, &house, &mut all, &limits, NOW, |_, _| None);
            listing.expect("listed").price
        };
        assert_eq!(at(98.5), 13_790_000);
        // Nonsense in the config never makes it cheap.
        assert_eq!((at(5.0), at(f64::NAN)), (11_200_000, 14_000_000));
    }

    /// Losing coins: a target under what it cost.
    #[test]
    fn no_listing_goes_under_the_loss_limit() {
        let floor = max_loss_floor(10_000_000, 0);
        assert!(floor > 9_500_000);
        let goods = goods_of(&[(36, NAME, Some(HELMET), "MANTID_HELMET")]);
        for (target, listed_at, last, price) in [
            (1_000_000, None, None, floor),
            (0, None, None, floor),
            // Back unsold, and last listed for next to nothing.
            (14_000_000, Some(NOW - 2 * DAY), Some(3_000_000), floor),
            // Its last price is not known: no reason to sell it at a loss.
            (14_000_000, Some(NOW - 2 * DAY), None, 14_000_000),
        ] {
            let buy = Buy {
                target,
                listed_at,
                ..bought("a", Some(HELMET))
            };
            let mut back = lot(NAME, 10_000_000, None);
            back.target = last;
            let mut all = AllTries::new();
            let (book, lots) = (book(vec![buy]), [back]);
            let now = next_at(&book, &lots, &goods, &mut all, NOW);
            assert_eq!(now.is_some(), listed_at.is_none());
            let later = || next_at(&book, &lots, &goods, &mut all, NOW + BACK_SECS);
            let listing = now.or_else(later).expect("listed");
            assert_eq!(listing.price, price, "{target} {last:?}");
        }
    }

    /// Selling the wrong thing: a copy with the same name, worth something else.
    #[test]
    fn only_the_bought_item_itself_is_listed() {
        let lots = [lot(NAME, 10_000_000, None), lot(NAME, 60_000_000, None)];
        let slot = |item: Option<&str>, lots: &[AhLot], goods: &[Good]| {
            let book = book(vec![bought("a", item)]);
            next_at(&book, lots, goods, &mut AllTries::new(), NOW).map(|l| l.slot)
        };
        let two = goods_of(&[
            (12, NAME, Some(OTHER), "MANTID_HELMET"),
            (36, NAME, Some(HELMET), "MANTID_HELMET"),
        ]);
        assert_eq!(slot(Some(HELMET), &lots, &two), Some(36));
        // Only the other copy is there: ours is still in the claim bin.
        let other = goods_of(&[(12, NAME, Some(OTHER), "MANTID_HELMET")]);
        assert_eq!(slot(Some(HELMET), &lots, &other), None);
        // Its auction showed no uuid: the name decides, if nothing else has it.
        assert_eq!(slot(None, &lots, &two), None);
        assert_eq!(slot(None, &lots, &other), None, "two in the ledger");
        assert_eq!(slot(None, &lots[..1], &two), None, "two in the inventory");
        assert_eq!(slot(None, &lots[..1], &other), Some(12));
        let stranger = goods_of(&[(20, "Helmet of the Pack", None, "PACK_HELMET")]);
        assert_eq!(slot(None, &lots[..1], &stranger), None);
        // Sold, or not in the ledger any more: nothing to list.
        assert_eq!(slot(Some(HELMET), &[], &two), None);
    }

    #[test]
    fn a_held_good_and_a_forbidden_one_stay() {
        let bat = Buy {
            name: "[Lvl 100] Bat".to_string(),
            ..bought("bat", Some(OTHER))
        };
        let book = book(vec![bat, bought("a", Some(HELMET))]);
        let lots = [
            lot("[Lvl 100] Bat", 10_000_000, None),
            lot(NAME, 10_000_000, None),
        ];
        let goods = goods_of(&[
            (9, "[Lvl 100] Bat", Some(OTHER), "PET_BAT"),
            (36, NAME, Some(HELMET), "MANTID_HELMET"),
        ]);
        let mut all = AllTries::new();
        let first = next_at(&book, &lots, &goods, &mut all, NOW).expect("listed");
        assert_eq!(first.auction, "a", "the one behind the held one goes up");
        let config = Config {
            do_not_relist_ids: vec!["MANTID_HELMET".to_string()],
            ..Config::default()
        };
        let (limits, mut all) = (limits_at(100.0), AllTries::new());
        let house = empty(&lots, &goods);
        let keep = |buy: &Buy, good: &Good| why_not(&config, buy, good);
        assert_eq!(next(&book, &house, &mut all, &limits, NOW, keep), None);
        let keep = |buy: &Buy, good: &Good| why_not(&Config::default(), buy, good);
        assert!(next(&book, &house, &mut all, &limits, NOW, keep).is_some());
    }

    #[test]
    fn one_listing_at_a_time_and_three_tries() {
        let book = book(vec![bought("a", Some(HELMET)), bought("b", Some(OTHER))]);
        let lots = [lot(NAME, 10_000_000, None), lot(NAME, 10_000_000, None)];
        let goods = goods_of(&[
            (9, NAME, Some(HELMET), "MANTID_HELMET"),
            (10, NAME, Some(OTHER), "MANTID_HELMET"),
        ]);
        let mut all = AllTries::new();
        let mut now = NOW;
        for _ in 0..MAX_FAILS {
            let listing = next_at(&book, &lots, &goods, &mut all, now);
            assert_eq!(listing.map(|l| l.auction).as_deref(), Some("a"));
            // Still on its way: neither it nor the next one is sent.
            assert_eq!(next_at(&book, &lots, &goods, &mut all, now + 60), None);
            now += TRY_SECS;
        }
        // It never went up: Coflnet may try, and the next good goes on.
        let limits = limits_at(100.0);
        let ours = |all: &AllTries, i: usize, now: u64| {
            is_ours(&book.buys[i], &lots[i], all, &limits, now)
        };
        assert!(ours(&all, 0, now - 1));
        let listing = next_at(&book, &lots, &goods, &mut all, now);
        assert_eq!(listing.map(|l| l.auction).as_deref(), Some("b"));
        assert!(!ours(&all, 0, now) && ours(&all, 1, now));
        assert_eq!(our_slots(&book, &lots, &goods, &all, &limits, now), [10]);
        // After an hour it is tried again.
        assert!(ours(&all, 0, now + REST_SECS));
        // With a full auction house the try was not its fault.
        all.values_mut().for_each(|t| t.asked_at = None);
        let listing = next_at(&book, &lots, &goods, &mut all, now + 60);
        assert_eq!(listing.map(|l| l.auction).as_deref(), Some("b"));
        assert_eq!(all["b"].fails, 0);
    }

    #[test]
    fn a_listed_good_is_left_alone_and_one_that_came_back_waits() {
        let back = Buy {
            listed_at: Some(NOW - 2 * DAY),
            ..bought("a", Some(HELMET))
        };
        let book = book(vec![back]);
        let goods = goods_of(&[(9, NAME, Some(HELMET), "MANTID_HELMET")]);
        let mut all = AllTries::new();
        let slots = |lots: &[AhLot], all: &AllTries| {
            our_slots(&book, lots, &goods, all, &limits_at(100.0), NOW)
        };
        // The inventory still shows it for a moment after the listing.
        let up = [lot(NAME, 10_000_000, Some(14_000_000))];
        assert_eq!(next_at(&book, &up, &goods, &mut all, NOW), None);
        assert!(slots(&up, &all).is_empty());
        let mut unsold = lot(NAME, 10_000_000, None);
        unsold.target = Some(12_500_000);
        let mut unsold = [unsold];
        // Coflnet and the relist service see it and go first.
        assert_eq!(next_at(&book, &unsold, &goods, &mut all, NOW), None);
        assert!(slots(&unsold, &all).is_empty());
        assert_eq!(
            next_at(&book, &unsold, &goods, &mut all, NOW + BACK_SECS - 1),
            None
        );
        let again = next_at(&book, &unsold, &goods, &mut all, NOW + BACK_SECS);
        assert_eq!(again.map(|l| l.price), Some(12_500_000));
        // Somebody listed it meanwhile: the wait starts anew the next time.
        next_at(&book, &up, &goods, &mut all, NOW + BACK_SECS + 1);
        assert!(all.is_empty());
        // Coflnet had it up for more than it is worth to us: not again.
        unsold[0].target = Some(16_000_000);
        next_at(&book, &unsold, &goods, &mut all, NOW);
        let again = next_at(&book, &unsold, &goods, &mut all, NOW + BACK_SECS);
        assert_eq!(again.map(|l| l.price), Some(14_000_000));
    }

    #[test]
    fn free_places_are_counted_carefully() {
        let listed = vec![lot(NAME, 1, Some(2)); 20];
        let free = |lots: &[AhLot], shown| free_places(lots, &[], shown);
        assert_eq!((free(&listed, Some(20)), free(&listed, None)), (0, 0));
        // Sold and collected since the window was read, or by hand.
        assert_eq!(
            (free(&listed[..19], Some(20)), free(&listed, Some(19))),
            (1, 1)
        );
        assert_eq!((free(&[], None), free(&listed[..5], Some(5))), (20, 15));
    }

    /// Full house. The relist service, or a swap of the panel, has cancelled the
    /// Golden Dragon to put it up again some seconds later: its place is not free.
    #[test]
    fn the_place_of_a_good_that_is_being_relisted_is_not_taken() {
        const DRAGON: &str = "[Lvl 200] Relisted Test Dragon";
        let mut lots = vec![lot("Something Else", 5_000_000, Some(8_000_000)); 19];
        let mut dragon = lot(DRAGON, 800_000_000, None);
        (dragon.target, dragon.fees) = (Some(883_757_545), 22_093_938);
        lots.extend([dragon, lot(NAME, 10_000_000, None)]);
        let goods = goods_of(&[
            (9, DRAGON, Some(OTHER), "PET_TEST_DRAGON"),
            (10, NAME, Some(HELMET), "MANTID_HELMET"),
        ]);
        let free = || free_places(&lots, &goods, Some(20));
        assert_eq!(free(), 1, "nobody lists it again");
        // /api/cancel_auction, then "You canceled your auction for ...".
        listing_guard::note_panel_cancel(DRAGON);
        listing_guard::note_cancelled(DRAGON);
        assert_eq!(free(), 0);
        // The inventory can be older than the cancel.
        assert_eq!(free_places(&lots, &goods[1..], None), 0);
        // Another good that only waits has no place.
        lots[19].name = "[Lvl 200] Waiting Test Dragon".to_string();
        assert_eq!(free_places(&lots, &goods, Some(20)), 1);
        // A listing of the panel is held by its uuid.
        listing_guard::note_panel_listing("Panel Test Boots", Some(PANEL));
        lots[19].name = "Panel Test Boots".to_string();
        let boots = goods_of(&[(9, "Panel Test Boots", Some(PANEL), "TEST_BOOTS")]);
        assert_eq!(free_places(&lots, &boots, Some(20)), 0);
    }

    /// Places are scarce: Coflnet's Rose Dragon (+38M) has waited 75 minutes, the
    /// finder's helmet (+3M) came a minute ago.
    #[test]
    fn a_dearer_good_gets_the_free_place_first() {
        const DRAGON: &str = "[Lvl 200] Rose Dragon";
        let book = book(vec![bought("a", Some(HELMET))]);
        let mut dragon = lot(DRAGON, 530_000_000, None);
        (dragon.target, dragon.touched_unix) = (Some(590_000_000), NOW - 75 * 60);
        let mut helmet = lot(NAME, 10_000_000, None);
        helmet.target = Some(14_000_000);
        let lots = [dragon, helmet];
        let goods = goods_of(&[
            (9, DRAGON, Some(OTHER), "PET_ROSE_DRAGON"),
            (10, NAME, Some(HELMET), "MANTID_HELMET"),
        ]);
        let listed = |lots: &[AhLot], goods: &[Good], free: usize, left_over: bool| {
            let house = House {
                free,
                left_over,
                ..empty(lots, goods)
            };
            let (mut all, limits) = (AllTries::new(), limits_at(100.0));
            next(&book, &house, &mut all, &limits, NOW, |_, _| None).is_some()
        };
        assert!(!listed(&lots, &goods, 1, false));
        // Room for both, or nobody has listed the dragon in ten minutes.
        assert!(listed(&lots, &goods, 2, false) && listed(&lots, &goods, 1, true));
        // Not there, or kept back: it doesn't want the place.
        assert!(listed(&lots, &goods[1..], 1, false));
        let held = goods_of(&[
            (9, DRAGON, Some(OTHER), "PET_BAT"),
            (10, NAME, Some(HELMET), "MANTID_HELMET"),
        ]);
        assert!(listed(&lots, &held, 1, false));
        // Worth less, worth nothing to sell, or nobody listed it for a day.
        let other = |change: fn(&mut AhLot)| {
            let mut lots = lots.clone();
            change(&mut lots[0]);
            listed(&lots, &goods, 1, false)
        };
        assert!(other(|l| l.target = Some(550_000_000)));
        assert!(other(|l| (l.cost, l.target) = (Some(350), Some(4_984_682))));
        assert!(other(|l| l.touched_unix = NOW - DAY));
        assert!(!other(|l| (l.touched_unix, l.fees) = (NOW - DAY, 1)));
    }

    /// Each listing costs a part of its price, whatever it is worth.
    #[test]
    fn nothing_is_listed_for_more_than_three_times_its_cost() {
        let goods = goods_of(&[(36, NAME, Some(HELMET), "MANTID_HELMET")]);
        let price = |cost: u64, target: u64, last: Option<u64>| {
            let buy = Buy {
                price: cost,
                target,
                listed_at: last.map(|_| NOW - 2 * DAY),
                ..bought("a", Some(HELMET))
            };
            let mut lot = lot(NAME, cost, None);
            lot.target = last;
            let (book, lots) = (book(vec![buy]), [lot]);
            let (mut all, limits) = (AllTries::new(), limits_at(100.0));
            next_at(&book, &lots, &goods, &mut all, NOW);
            all.values_mut().for_each(|t| t.asked_at = None);
            let later = next_at(&book, &lots, &goods, &mut all, NOW + BACK_SECS);
            let ours = our_slots(&book, &lots, &goods, &all, &limits, NOW);
            // What we don't list Coflnet must see.
            assert!(last.is_some() || ours.is_empty() == later.is_none());
            later.map(|l| l.price)
        };
        assert_eq!(price(10_000_000, 30_000_000, None), Some(30_000_000));
        assert_eq!(price(10_000_000, 30_000_001, None), None);
        assert_eq!(price(270_000, 6_280_000, None), None);
        assert_eq!(price(600_000_000, 1_500_000_000, None), Some(1_500_000_000));
        assert_eq!(price(600_000_000, 1_500_000_001, None), None);
        // 12-29: the ledger had the price of a stack times 15.
        assert_eq!(
            price(9_200_000, 12_000_000, Some(180_000_000)),
            Some(12_000_000)
        );
        assert_eq!(price(9_200_000, 180_000_000, Some(180_000_000)), None);
    }

    /// The price is for one, and the bot would multiply it with the stack.
    #[test]
    fn a_stack_is_left_to_coflnet() {
        let stack = |count: i64, uuid: Option<&str>| {
            let mut goods = goods_of(&[(9, "Reassembled Golemheart", uuid, "GOLEMHEART")]);
            goods[0].item.count = count;
            goods
        };
        for (name, item) in [
            ("15x Reassembled Golemheart", None),
            ("Reassembled Golemheart", None),
            ("Reassembled Golemheart", Some(HELMET)),
        ] {
            let buy = Buy {
                name: name.to_string(),
                ..bought("a", item)
            };
            let (book, lots) = (book(vec![buy]), [lot(name, 10_000_000, None)]);
            let listed =
                |goods: &[Good]| next_at(&book, &lots, goods, &mut AllTries::new(), NOW).is_some();
            // One without an id can be joined by others before the click.
            for goods in [stack(15, None), stack(1, None), stack(15, Some(HELMET))] {
                assert!(!listed(&goods), "{name} {item:?} {goods:?}");
                let (all, limits) = (AllTries::new(), limits_at(100.0));
                assert!(our_slots(&book, &lots, &goods, &all, &limits, NOW).is_empty());
            }
            assert!(listed(&stack(1, Some(HELMET))), "{name} {item:?}");
        }
    }

    #[test]
    fn goods_wait_for_a_place_unless_they_are_kept_or_forgotten() {
        let old = |name: &str, fees: u64| AhLot {
            touched_unix: NOW - 3 * DAY,
            fees,
            ..lot(name, 1_300_000, None)
        };
        let lots = [
            lot("Rose Dragon", 530_000_000, None),
            old("Runeblade Talisman", 0),
            old("Glacite Boots", 25_000),
            lot("[Lvl 100] Bat", 13_000_000, None),
            lot(NAME, 10_000_000, Some(14_000_000)),
            lot("Bought Just Now", 8_000_000, None),
        ];
        let goods = goods_of(&[
            (9, "[Lvl 100] Bat", Some(OTHER), "PET_BAT"),
            (10, "Rose Dragon", None, "ROSE"),
            (11, "§aRuneblade Talisman", None, "RUNEBLADE"),
            (12, "Glacite Boots", None, "GLACITE_BOOTS"),
        ]);
        // The dragon, the boots that came back unsold and the fresh buy.
        let all = waiting(&lots, Some(&goods), NOW);
        assert_eq!((all.for_a_place, all.unclaimed), (3, 1));
        // A quarter of an hour later it is not to be claimed any more.
        let later = waiting(&lots, Some(&goods), NOW + CLAIM_SECS);
        assert_eq!((later.for_a_place, later.unclaimed), (2, 0));
        // Two of a kind need two places; an unknown inventory hides nothing.
        let twice = [lots[0].clone(), lots[0].clone()];
        assert_eq!(waiting(&twice, Some(&goods), NOW).for_a_place, 2);
        assert_eq!(waiting(&lots, None, NOW).for_a_place, 4);
    }

    /// As the profit watchdog counts since 01-01: one place for a stack, none for
    /// talismans at 350 coins and for what left the inventory days ago. The names
    /// are from the live ledger.
    #[test]
    fn a_stack_waits_for_one_place_and_junk_for_none() {
        let long_ago = |name: &str, cost: u64| AhLot {
            touched_unix: NOW - 1800,
            ..lot(name, cost, None)
        };
        let phones = vec![long_ago("Abiphone Contacts Trio", 9_200_000); 3];
        let goods = goods_of(&[
            (9, "Reassembled Golemheart", None, "GOLEMHEART"),
            (10, "Abiphone Contacts Trio", None, "ABIPHONE_TRIO"),
            (11, "Talisman of Coins", Some(OTHER), "COIN_TALISMAN"),
        ]);
        let count = |lots: &[AhLot]| waiting(lots, Some(&goods), NOW).for_a_place;
        // Chat names a stack with its count, the inventory without.
        assert_eq!(
            count(&[long_ago("15x Reassembled Golemheart", 1_800_000)]),
            1
        );
        assert_eq!(count(&phones), 1);
        assert_eq!(count(&[long_ago("Talisman of Coins", 350)]), 0);
        assert_eq!(count(&[long_ago("Gilded Midas Staff", 165_065_000)]), 0);
        // Just bought, junk still needs its slot in the inventory.
        let fresh = waiting(&[lot("Scavenger Talisman", 1_000, None)], Some(&goods), NOW);
        assert_eq!((fresh.for_a_place, fresh.unclaimed), (0, 1));
    }

    #[test]
    fn goods_that_hypixel_refused_are_hidden_from_coflnet() {
        let refused = "0c1d2e3f-0000-4000-8000-00000000hat1";
        let items = [
            (9, "Netherrack-Looking Sunshade", Some(refused), "NETHERRACK_LOOKING_SUNSHADE"),
            (10, "[Lvl 25] Hound", Some(OTHER), "PET_HOUND"),
        ];
        let upload = json!({"type": "uploadInventory", "data": inventory(&items)}).to_string();
        assert_eq!(without_hidden_goods(&upload), None, "nothing refused yet");
        crate::bot::mark_unauctionable(refused);
        let sent = without_hidden_goods(&upload).expect("left out");
        let sent: serde_json::Value = serde_json::from_str(&sent).unwrap();
        let left: serde_json::Value =
            serde_json::from_str(sent["data"].as_str().unwrap()).unwrap();
        assert!(left["slots"][9].is_null(), "the hat is gone");
        assert_eq!(left["slots"][10]["tag"], "PET_HOUND", "the pet stays");
    }

    /// An Espresso Machine for 199,998 that Hypixel refused would have taken one of the
    /// two waiting places for a day.
    #[test]
    fn a_refused_good_does_not_wait_for_a_place() {
        let refused = "0c1d2e3f-0000-4000-8000-0000000cafe1";
        let goods = goods_of(&[(9, "Pocket Espresso Machine", Some(refused), "ESPRESSO")]);
        let unlisted = |name: &str, cost: u64, target: u64| AhLot {
            target: Some(target),
            ..lot(name, cost, None)
        };
        let lots = [unlisted("Pocket Espresso Machine", 199_998, 5_000_000)];
        let mine = unlisted(NAME, 10_000_000, 14_000_000);
        let count = || {
            let waiting = waiting(&lots, Some(&goods), NOW).for_a_place;
            (waiting, dearer(&mine, &lots, &goods, NOW))
        };
        assert_eq!(count(), (1, 1), "nothing refused yet");
        crate::bot::mark_unauctionable(refused);
        assert_eq!(count(), (0, 0));
    }

    /// Coflnet must not get another item's slot wrong: the others stay where they are.
    #[test]
    fn hidden_goods_leave_the_other_slots_as_they_are() {
        let items = [
            (9, "[Lvl 100] Bat", Some(OTHER), "PET_BAT"),
            (10, "Glacite Boots", None, "GLACITE_BOOTS"),
            (36, NAME, Some(HELMET), "MANTID_HELMET"),
        ];
        let whole: serde_json::Value = serde_json::from_str(&inventory(&items)).unwrap();
        let left = leave_out(&inventory(&items), [9, 36].into_iter()).expect("left out");
        let left: serde_json::Value = serde_json::from_str(&left).unwrap();
        assert!(left["slots"][9].is_null() && left["slots"][36].is_null());
        assert_eq!(left["slots"][10], whole["slots"][10]);
        assert_eq!(left["slots"].as_array().map(Vec::len), Some(46));
        assert_eq!(left["inventoryStart"], 9);
        // Nothing to hide: the message goes out as it is.
        assert_eq!(leave_out(&inventory(&items), std::iter::empty()), None);
        assert_eq!(leave_out(&inventory(&items), [20, 99].into_iter()), None);
        for other in [
            json!({"type": "chat", "data": "\"uploadInventory\""}).to_string(),
            json!({"type": "uploadInventory", "data": inventory(&items[1..2])}).to_string(),
            "no json \"uploadInventory\"".to_string(),
        ] {
            assert_eq!(without_hidden_goods(&other), None);
        }
    }
}
