//! The clicks that flip a filled buy order (rules, counts and the open flip:
//! `src/bazaar_flip.rs`): right click on the order, "Flip Order" in its options,
//! the price on the sign. A part of the client, whose click helpers are private.
//!
//! A flip reads the windows of its command itself: from the right click on every
//! other window handler of that command ends at once ([`owns`]). It is the last
//! thing its command does. Whatever goes wrong, the order is claimed in a later
//! pass: after a click nothing here knows for sure what the menu shows.
//!
//! An AH buy takes over at every settled point before the sign, as from a claim,
//! and waits while the sign is open ([`sign_open`]).

use super::*;
use crate::bazaar_flip::{self as flip, Look, Mode, Offer, Order, Outcome, Pending};
use crate::bazaar_ledger::{item_key, BazaarChatLine, LedgerChatEvent};
use crate::bazaar_night::ShownBuy;
use azalea_inventory::ItemStack;
use parking_lot::Mutex;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

// Longest waits in ms. With the pause before the second click they fit into
// `bazaar_flip::FLIP_MAX_SECS`.
/// For "Order options" after the right click.
const OPTIONS_MAX_MS: u64 = 3_000;
/// For its items.
const BUTTON_MAX_MS: u64 = 1_000;
/// For the sign.
const SIGN_MAX_MS: u64 = 3_000;
/// For the price to go out: longer than typing ever takes, or the writer would
/// find the pass over and leave the sign open.
const SENT_MAX_MS: u64 = 3_000;
/// For Hypixel's answer.
const ANSWER_MAX_MS: u64 = 4_000;
/// The orders came back after the right click: how long after that the line of a
/// claim may still come.
const CLAIM_LINE_MS: u64 = 400;
const POLL: Duration = Duration::from_millis(50);

const BUTTON_SLOT: usize = 15;

/// Generation of the last command that flipped an order or looked at its options.
/// Never set back: the next command has another one.
static FLIP_OWNS: AtomicU64 = AtomicU64::new(0);
/// The [`SIGN_OPEN_SINCE_MS`] of the last sign that a flip opened.
static FLIP_SIGN_MS: AtomicU64 = AtomicU64::new(0);
/// When the last right click went out (`mono_ms`).
static RIGHT_CLICK_AT_MS: AtomicU64 = AtomicU64::new(0);

/// Whether the windows of this command belong to a flip.
pub(super) fn owns(generation: u64) -> bool {
    generation != 0 && FLIP_OWNS.load(Ordering::SeqCst) == generation
}

/// Whether a window opened since the last click, or since the price went out.
fn window_opened() -> bool {
    WINDOWS_OPENED.load(Ordering::SeqCst) != ORDER_CLICK_WINDOWS.load(Ordering::SeqCst)
}

// ── The sign ────────────────────────────────────────────────────────────────

/// The price that a flip waits to type.
struct Awaited {
    generation: u64,
    text: String,
    pending: Pending,
    stage: Stage,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// The sign has not opened.
    NotYet,
    Open,
    Sent,
}

static AWAITED: Mutex<Option<Awaited>> = Mutex::new(None);

fn stage(generation: u64) -> Option<Stage> {
    AWAITED
        .lock()
        .as_ref()
        .filter(|a| a.generation == generation)
        .map(|a| a.stage)
}

/// What to write on the sign that opened during this command, None when no flip
/// waits for one.
pub(super) fn awaited_text(generation: u64) -> Option<String> {
    let text = {
        let mut awaited = AWAITED.lock();
        let waits = |a: &&mut Awaited| a.generation == generation && a.stage == Stage::NotYet;
        awaited.as_mut().filter(waits).map(|a| {
            a.stage = Stage::Open;
            a.text.clone()
        })
    };
    match &text {
        Some(text) => info!("[BzFlip] Sign opened — writing {}", text),
        // Passed over in silence before there were flips.
        None if flip::mode() == Mode::Off => {}
        None => warn!("[ManageOrders] Unexpected sign opened"),
    }
    text
}

/// The price goes out right after this. The record first: from the packet on
/// only Hypixel knows what becomes of the order.
pub(super) fn about_to_send(generation: u64) {
    let pending = {
        let awaited = AWAITED.lock();
        awaited
            .as_ref()
            .filter(|a| a.generation == generation)
            .map(|a| a.pending.clone())
    };
    let Some(pending) = pending else { return };
    flip::note_sent(Pending {
        sent_unix: unix_now(),
        ..pending
    });
    let mut awaited = AWAITED.lock();
    if let Some(awaited) = awaited.as_mut().filter(|a| a.generation == generation) {
        awaited.stage = Stage::Sent;
    }
}

/// The flip gives up on its sign. False when that opened just now: it is typed.
fn take_back(generation: u64) -> bool {
    let unopened = |a: &mut Awaited| a.generation == generation && a.stage == Stage::NotYet;
    AWAITED.lock().take_if(unopened).is_some()
}

/// The sign of a flip opened at `since`, the new [`SIGN_OPEN_SINCE_MS`].
pub(super) fn note_sign(since: u64) {
    FLIP_SIGN_MS.store(since, Ordering::SeqCst);
}

/// Whether the open sign is a flip's. The stamp alone doesn't tell: that of a
/// bazaar order cut off at its sign stays set.
pub(super) fn sign_open() -> bool {
    let since = FLIP_SIGN_MS.load(Ordering::SeqCst);
    since != 0 && SIGN_OPEN_SINCE_MS.load(Ordering::SeqCst) == since
}

/// The sign that opened at `since` is not answered any more.
pub(super) fn sign_given_up(since: u64) {
    let _ = SIGN_OPEN_SINCE_MS.compare_exchange(since, 0, Ordering::SeqCst, Ordering::SeqCst);
}

/// An AH buy takes over: an open sign is left to it.
pub(super) fn yielded() {
    sign_given_up(FLIP_SIGN_MS.load(Ordering::SeqCst));
}

// ── Chat ────────────────────────────────────────────────────────────────────

/// The last "[Bazaar]" line, and item key and units of the last claimed buy
/// order, each with its time (`mono_ms`).
#[derive(Default)]
struct Heard {
    line: Option<(u64, String)>,
    claim: Option<(u64, String, u64)>,
}

static HEARD: Lazy<Mutex<Heard>> = Lazy::new(Default::default);

/// Every chat line, without colour codes. "Order Flipped!" books the open flip,
/// whoever has the bot by then.
pub(super) fn note_chat(state: &BotClientState, line: &str) {
    let line = line.trim();
    if !line.starts_with("[Bazaar]") {
        return;
    }
    let claim = match crate::bazaar_ledger::parse_chat_line(line) {
        Some(BazaarChatLine::BuyClaim { item, count, .. }) => Some((item, count)),
        _ => None,
    };
    {
        let now = mono_ms();
        let mut heard = HEARD.lock();
        heard.line = Some((now, line.to_string()));
        if let Some((item, units)) = &claim {
            heard.claim = Some((now, item_key(item), *units));
        }
    }
    if let Some((item, _)) = claim {
        flip::note_claimed(&item);
    }
    let Some((units, item)) = flip::parse_flipped(line) else {
        return;
    };
    let Some((p, late)) = flip::take_answered(units, &item) else {
        warn!("[BzFlip] an unexpected flip in chat, not booked: {}", line);
        return;
    };
    if late {
        warn!("[BzFlip] late answer, booked after all: {}", line);
    }
    book(state, &p, Some(line));
}

/// The last "[Bazaar]" line since the right click.
fn last_line() -> Option<String> {
    let clicked = RIGHT_CLICK_AT_MS.load(Ordering::SeqCst);
    HEARD
        .lock()
        .line
        .clone()
        .filter(|(at, _)| *at >= clicked)
        .map(|(_, line)| line)
}

// ── Bookkeeping ─────────────────────────────────────────────────────────────

/// The buy order became its offer, by Hypixel's `line` or by a look at the
/// orders. Book the purchase as src/main.rs does for a claim, then the offer as
/// a new one; the events do the rest there.
fn book(state: &BotClientState, p: &Pending, line: Option<&str>) {
    let (name, units) = (&p.name, p.units);
    crate::bazaar_ledger::record_buy_claim(name, units, p.buy_price);
    info!(
        "[BazaarLedger] BUY {} — {} x {:.1} coins/unit",
        name, units, p.buy_price
    );
    craft_engine::note_ledger_event(&LedgerChatEvent::BuyClaim {
        item: name.clone(),
        count: units,
        price_each: p.buy_price,
    });
    let value = units as f64 * p.sell_price;
    let today = crate::bazaar_limit::note_flipped(value);
    note_sell_offer_placed(name, units, p.sell_price);
    log_bazaar_order_placed(false, name, value);
    let seen = match line {
        Some(_) => {
            let clicked = RIGHT_CLICK_AT_MS.load(Ordering::SeqCst);
            format!(
                "{} ms after the right click",
                mono_ms().saturating_sub(clicked)
            )
        }
        None => "seen in the orders window".to_string(),
    };
    info!(
        "[BzFlip] FLIPPED {} x{} @ {:.1} (paid {:.1}, {}, flipped today {:.2}B){}",
        name,
        units,
        p.sell_price,
        p.buy_price,
        seen,
        today / 1e9,
        line.map_or(String::new(), |l| format!(": {l}"))
    );
    let _ = state.event_tx.send(BotEvent::BazaarOrderCollected {
        item_name: name.clone(),
        is_buy_order: true,
        claimed_amount: Some(units),
    });
    let _ = state.event_tx.send(BotEvent::BazaarOrderPlaced {
        item_name: name.clone(),
        amount: units,
        price_per_unit: p.sell_price,
        is_buy_order: false,
    });
}

/// Every look at the orders window, before anything acts on it: what became of
/// the flip that has no answer.
pub(super) fn settle(state: &BotClientState, sells: &[Offer], buys: &[ShownBuy]) {
    let Some((outcome, p)) = flip::take_seen(sells, buys) else {
        return;
    };
    match outcome {
        Outcome::Worked => book(state, &p, None),
        Outcome::Failed => {
            let why = "no answer to the sign, and the buy order is still there";
            count_failure(&p.order_key(), &p.name, why, "it is claimed now");
        }
        Outcome::Unclear => {
            warn!(
                "[BzFlip] UNKNOWN: neither the buy order nor the offer of {} x{} @ {:.1} in {} looks, not booked",
                p.name, p.units, p.sell_price, p.looks
            );
            count_failure(
                &p.order_key(),
                &p.name,
                "its result is unknown",
                "nothing is booked",
            );
        }
    }
}

fn count_failure(order: &str, item: &str, why: &str, then: &str) {
    let failures = flip::with_session(|s| s.failed(order));
    let heard = last_line().map_or(String::new(), |l| format!(" (last line: {l})"));
    warn!(
        "[BzFlip] failed ({} of {}) on {}: {}; {}{}",
        failures,
        flip::MAX_FAILURES,
        item,
        why,
        then,
        heard
    );
    if failures >= flip::MAX_FAILURES {
        warn!("[BzFlip] off until the next start: {}", why);
    }
}

// ── The visit ───────────────────────────────────────────────────────────────

/// A filled buy order that a pass is about to claim.
pub(super) struct Found<'a> {
    pub window_id: u8,
    pub slot: usize,
    /// The item, see [`clean_order_item_name`].
    pub name: String,
    pub price: f64,
    /// All slots of the orders window, and the orders in them.
    pub slots: &'a [ItemStack],
    pub sells: &'a [Offer],
    pub buys: &'a [ShownBuy],
}

/// How a visit ended after its first click was due.
enum End {
    /// The bot is somebody else's, or goes offline. Before the price went out.
    GaveWay,
    /// The same after that: the chat line or the next look books it.
    Left,
    /// The orders were no longer as they were read, so nothing was clicked.
    Moved(String),
    Probed,
    /// The right click claimed so many units.
    Claimed(u64),
    Failed {
        why: String,
        close: bool,
    },
    NoAnswer,
    Flipped,
}

fn failed(why: impl Into<String>) -> End {
    End::Failed {
        why: why.into(),
        close: true,
    }
}

fn is_options(title: &str) -> bool {
    title.to_lowercase().contains("order options")
}

/// Flip the order, or look at its options. True: the pass is over. False: it is
/// claimed as always, nothing was clicked.
pub(super) async fn visit(
    bot: &Client,
    state: &BotClientState,
    generation: u64,
    found: Found<'_>,
) -> bool {
    let mode = flip::mode();
    if mode == Mode::Off {
        return false;
    }
    let visit = Visit::new(bot, state, generation, mode, found);
    let steps = std::panic::AssertUnwindSafe(visit.steps());
    let end = match futures::FutureExt::catch_unwind(steps).await {
        Ok(None) => return false,
        Ok(Some(end)) => end,
        // Left to the window's task, it would keep the bot in this state until
        // the queue's timeout, at every filled order.
        Err(e) => {
            error!("[BzFlip] Panic: {}", crate::utils::panic_text(&*e));
            let why = "a panic, see above";
            if !owns(generation) {
                count_failure(
                    &visit.order.key(),
                    &visit.order.name,
                    why,
                    "it is claimed now",
                );
                return false;
            }
            if stage(generation).is_some_and(|s| s != Stage::Sent) {
                let _ = visit.sign_sent().await;
            }
            End::Failed {
                why: why.to_string(),
                close: false,
            }
        }
    };
    visit.finish(end);
    true
}

struct Visit<'a> {
    bot: &'a Client,
    state: &'a BotClientState,
    generation: u64,
    mode: Mode,
    found: Found<'a>,
    /// Name and text of the order in its slot.
    shown: String,
    lore: Vec<String>,
    units: Option<u64>,
    order: Order,
}

impl<'a> Visit<'a> {
    fn new(
        bot: &'a Client,
        state: &'a BotClientState,
        generation: u64,
        mode: Mode,
        found: Found<'a>,
    ) -> Self {
        let item = found.slots.get(found.slot);
        let lore = item.map(get_item_lore_from_slot).unwrap_or_default();
        let units = flip::full_units(&lore);
        let order = Order {
            name: found.name.clone(),
            tag: crate::bazaar_market::tag_for_name(&found.name),
            units: units.unwrap_or(0),
            price: found.price,
        };
        let shown = item
            .and_then(get_item_display_name_from_slot)
            .unwrap_or_default();
        Self {
            bot,
            state,
            generation,
            mode,
            found,
            shown,
            lore,
            units,
            order,
        }
    }

    /// None: the order is not flipped.
    async fn steps(&self) -> Option<End> {
        let price = self.decide()?;
        Some(self.run(price).await.unwrap_or_else(|end| end))
    }

    /// The price to flip the order at, if this pass is to click on it.
    fn decide(&self) -> Option<f64> {
        let (order, mode, key) = (&self.order, self.mode, self.order.key());
        if mode != Mode::On && flip::with_session(|s| s.wants_lore(&order.name)) {
            let lines: Vec<&str> = self
                .lore
                .iter()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect();
            info!(
                "[BzFlip] order \"{}\" (slot {}): {}",
                self.shown,
                self.found.slot,
                lines.join(" | ")
            );
        }
        let look = self.look();
        let price = match flip::verdict(&look) {
            Ok(price) => price,
            Err(why) => {
                if flip::with_session(|s| s.is_news(&key, why)) {
                    info!("[BzFlip] not flipping {}: {}", order.name, why);
                }
                return None;
            }
        };
        let what = if mode == Mode::On {
            "flipping"
        } else {
            "WOULD FLIP"
        };
        info!("[BzFlip] {} {}", what, flip::describe(order, price, &look));
        look.clicks.then_some(price)
    }

    fn look(&self) -> Look {
        let (name, tag) = (self.order.name.as_str(), self.order.tag.as_deref());
        let (key, order) = (item_key(name), self.order.key());
        let (clicks, tried) =
            flip::with_session(|s| (s.clicks(self.mode), s.tried(&order, self.mode)));
        let ordered_here = self.units.is_some_and(|units| {
            let log = std::fs::read_to_string(bazaar_order_log_path()).unwrap_or_default();
            // The window rounds the price per unit, the log the value.
            let (units, price) = (units as f64, self.order.price);
            logged_buy(&log, name, units * price, units * 0.06 + 1.0)
        });
        // Right in any open menu.
        rebuild_cached_inventory_json(self.bot, self.state);
        let inventory = self
            .state
            .cached_inventory_json
            .read()
            .clone()
            .unwrap_or_default();
        Look {
            flips_enabled: self.state.enable_bazaar_flips.load(Ordering::Relaxed),
            clicks,
            has_time: flip::visit_has_time(),
            cleanup_or_break: crate::bazaar_cleanup::ignores_ah_window(),
            pending: flip::is_pending(),
            tried,
            units: self.units,
            ordered_here,
            never_sold: crate::bazaar_pricing::never_sell(name, tag),
            craft_waits: craft_engine::keeps_order(name),
            for_later: crate::bazaar_stock::leaves_alone(name)
                || crate::bazaar_stock::sells_now(name)
                || tag.is_some_and(crate::bazaar_stock::holds),
            // A cancelled offer too: the flipped one would pass for its relist.
            more_waits: crate::bazaar_sell_hold::holds(name)
                || crate::bazaar_pricing::awaits_relist(|k| item_key(k) == key),
            more_here: crate::bazaar_cleanup::lies_in_inventory(&inventory, name, tag),
            quote: crate::bazaar_pricing::fresh_quote(name, tag),
            floor: crate::bazaar_pricing::new_lot_floor(name, self.order.price),
        }
    }

    /// The clicks. An early end comes as an error.
    async fn run(&self, price: f64) -> Result<End, End> {
        let (state, generation, order) = (self.state, self.generation, &self.order);
        FLIP_OWNS.store(generation, Ordering::SeqCst);
        // Or a late options window acts on the order of an earlier pass.
        *state.managing_order_context.write() = None;
        *state.manage_orders_deadline.write() =
            Some(tokio::time::Instant::now() + Duration::from_secs(flip::FLIP_MAX_SECS));

        if self.lost() || !begin_order_click(state, generation) {
            return Err(End::GaveWay);
        }
        // The AH countdown lets it end, like a claim.
        state.order_click_in_flight.store(true, Ordering::Release);
        let probes = flip::with_session(|s| s.right_click(&order.key(), self.mode));
        if self.mode == Mode::Probe {
            info!(
                "[BzFlip] probe {}/{}: right click on \"{}\" (slot {})",
                probes,
                flip::MAX_PROBES,
                self.shown,
                self.found.slot
            );
        }
        let clicked = mono_ms();
        RIGHT_CLICK_AT_MS.store(clicked, Ordering::SeqCst);
        self.right_click()?;

        let options = self.options(clicked).await?;
        order_click_done();
        if self.mode == Mode::Probe {
            self.write_down(&options);
            self.pause(clicked).await?;
            return Ok(End::Probed);
        }
        self.pause(clicked).await?;

        // What is read here has to prove itself, and still be there at the click.
        let options = self
            .window()
            .filter(|w| w.id == options.id)
            .ok_or_else(|| failed("the options closed"))?;
        let (name, lore) = button(&options);
        flip::button_fits(&name, &lore, order).map_err(|why| failed(format!("slot 15: {why}")))?;
        *AWAITED.lock() = Some(Awaited {
            generation,
            text: flip::sign_text(price),
            pending: Pending::new(order, price, self.found.sells, self.found.buys),
            stage: Stage::NotYet,
        });
        if self.lost() || !begin_order_click(state, generation) {
            take_back(generation);
            return Err(End::GaveWay);
        }
        info!("[BzFlip] clicking \"{}\" (slot {})", name, BUTTON_SLOT);
        let sent = self.click(
            &options,
            &options.slots,
            BUTTON_SLOT,
            Button::Left,
            &[flip::REFUSAL],
        );
        if let Err(why) = sent {
            order_click_done();
            take_back(generation);
            return Err(failed(why));
        }
        self.sign_sent().await?;
        self.answer(options.id).await
    }

    /// The bot is no longer this visit's, or it goes offline.
    fn lost(&self) -> bool {
        !owns_manage_orders(self.state, self.generation)
            || self.state.disconnect_requested.load(Ordering::Acquire)
    }

    /// What ends the visit at any time before the second click.
    async fn go_on(&self, clicked: u64) -> Result<(), End> {
        let key = item_key(&self.order.name);
        let claim = HEARD.lock().claim.clone();
        // Before the owner: it is a claim whoever has the bot by now.
        if let Some((at, _, units)) = claim.filter(|(at, item, _)| *at >= clicked && *item == key) {
            self.orders_reopen(at).await;
            return Err(End::Claimed(units));
        }
        if self.lost() {
            return Err(End::GaveWay);
        }
        // Nothing opens after this line (4 of 4 on 2026-12-27).
        if CLAIM_REFUSED_AT_MS.load(Ordering::SeqCst) >= clicked {
            return Err(failed("no room to claim it"));
        }
        Ok(())
    }

    /// Hypixel tells of a claim (here at `told`) before it opens the orders again:
    /// 86 ms before at the median of 1,753 claims, never after. A pass that ends
    /// in between sends the next command out while that window is opening. Counted
    /// from the line: 26 of them came over half a second after their click.
    async fn orders_reopen(&self, told: u64) {
        while !window_opened() && !self.lost() && mono_ms() - told < ORDER_CLICK_SETTLE_MAX_MS {
            tokio::time::sleep(POLL).await;
        }
    }

    /// The menu the client has open, once the bot tracks it as well.
    fn window(&self) -> Option<OpenWindow> {
        open_window(self.bot).filter(|w| w.id == *self.state.last_window_id.read())
    }

    /// One click, only while the menu is as it was read.
    fn click(
        &self,
        window: &OpenWindow,
        read: &[ItemStack],
        slot: usize,
        button: Button,
        lore_forbids: &[&str],
    ) -> std::result::Result<(), String> {
        let item = read
            .get(slot)
            .and_then(get_item_display_name_from_slot)
            .unwrap_or_default();
        let step = MenuStep {
            title: &window.title,
            container_slots: window_content_slot_count(read.len()),
            slot: slot as i16,
            item: &item,
            lore_needs: "",
            lore_forbids,
        };
        send_click_if_open(
            self.bot,
            window.id,
            slot as i16,
            Some((&step, read)),
            button,
        )
    }

    /// Into the slots that the pass read. Refused, the claim must not follow
    /// either: another order may be in that slot by now.
    fn right_click(&self) -> Result<(), End> {
        let sent = match self.window().filter(|w| w.id == self.found.window_id) {
            Some(orders) => self.click(
                &orders,
                self.found.slots,
                self.found.slot,
                Button::Right,
                &[],
            ),
            None => Err("the orders closed".to_string()),
        };
        sent.map_err(|why| {
            order_click_done();
            if why == CLICK_NOT_SENT {
                failed(why)
            } else {
                End::Moved(why)
            }
        })
    }

    /// The order's options, once "Flip Order" may be there.
    async fn options(&self, clicked: u64) -> Result<OpenWindow, End> {
        let mut deadline = clicked + OPTIONS_MAX_MS;
        let mut empty: Option<OpenWindow> = None;
        let mut orders_since = None;
        loop {
            tokio::time::sleep(POLL).await;
            self.go_on(clicked).await?;
            let now = mono_ms();
            match self.window().filter(|w| w.id != self.found.window_id) {
                Some(w) if is_options(&w.title) => {
                    if w.slots.get(BUTTON_SLOT).is_some_and(|i| i.is_present()) {
                        return Ok(w);
                    }
                    if empty.is_none() {
                        deadline = now + BUTTON_MAX_MS;
                    }
                    empty = Some(w);
                }
                // As after a claim: its line comes a moment later.
                Some(w) if is_bazaar_orders_window_title(&w.title) => {
                    if now - *orders_since.get_or_insert(now) >= CLAIM_LINE_MS {
                        return Err(failed("the orders opened again, but nothing was claimed"));
                    }
                }
                Some(w) => return Err(failed(format!("\"{}\" opened", w.title))),
                None => {}
            }
            if now >= deadline {
                let Some(options) = empty else {
                    return Err(failed("no window opened"));
                };
                if self.mode == Mode::Probe {
                    self.write_down(&options);
                }
                return Err(failed("slot 15 of the options is empty"));
            }
        }
    }

    /// The options in the log, for whoever has to check `button_fits`.
    fn write_down(&self, options: &OpenWindow) {
        let own = window_content_slot_count(options.slots.len());
        info!(
            "[BzFlip] options of {}: window \"{}\", {} slots",
            self.order.name, options.title, own
        );
        for (i, item) in options.slots.iter().take(own).enumerate() {
            // The filler glass has a blank name.
            let name = get_item_display_name_from_slot(item).unwrap_or_default();
            if !name.trim().is_empty() {
                let lore = get_item_lore_from_slot(item).join(" | ");
                info!(
                    "[BzFlip] options slot {}: \"{}\" x{}: {}",
                    i,
                    name.trim(),
                    item.count(),
                    lore
                );
            }
        }
        let (name, lore) = button(options);
        match flip::button_fits(&name, &lore, &self.order) {
            Ok(()) => info!("[BzFlip] probe: slot 15 fits"),
            Err(why) => info!("[BzFlip] probe: slot 15 does not fit: {}", why),
        }
    }

    /// A player reads the menu before the next click.
    async fn pause(&self, clicked: u64) -> Result<(), End> {
        let until = tokio::time::Instant::now() + human_pause(BAZAAR_CLICK_PAUSE_MS);
        loop {
            self.go_on(clicked).await?;
            let left = until.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            tokio::time::sleep(left.min(POLL)).await;
        }
    }

    /// Until the price went out. The sign is typed where it opens (the packet
    /// handler), whether or not this one is still there.
    async fn sign_sent(&self) -> Result<(), End> {
        let deadline = mono_ms() + SIGN_MAX_MS;
        while stage(self.generation) == Some(Stage::NotYet) {
            if self.lost() {
                return Err(End::GaveWay);
            }
            if mono_ms() >= deadline && take_back(self.generation) {
                return Err(failed("no sign opened"));
            }
            tokio::time::sleep(POLL).await;
        }
        let deadline = mono_ms() + SENT_MAX_MS;
        while stage(self.generation) != Some(Stage::Sent) {
            if !owns_manage_orders(self.state, self.generation) {
                return Err(End::GaveWay);
            }
            if mono_ms() >= deadline {
                return Err(End::Failed {
                    why: "the sign was not sent".into(),
                    close: false,
                });
            }
            tokio::time::sleep(POLL).await;
        }
        Ok(())
    }

    /// Until Hypixel's line booked the flip, and what it opens after that is
    /// there: the next command would come in between.
    async fn answer(&self, options: u8) -> Result<End, End> {
        let deadline = mono_ms() + ANSWER_MAX_MS;
        let mut answered = None;
        let mut shown = options;
        loop {
            if let Some(w) = open_window(self.bot).filter(|w| w.id != shown) {
                // Nobody has seen yet what comes after the sign.
                info!("[BzFlip] after the sign: window \"{}\"", w.title);
                shown = w.id;
            }
            if !owns_manage_orders(self.state, self.generation) {
                return Err(End::Left);
            }
            let now = mono_ms();
            if answered.is_none() && !flip::is_pending() {
                answered = Some(now);
            }
            if let Some(at) = answered {
                if window_opened() || now - at >= ORDER_CLICK_SETTLE_MAX_MS || now >= deadline {
                    return Ok(End::Flipped);
                }
            } else if now >= deadline {
                return Err(End::NoAnswer);
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// Set the bot free and queue the next pass, for this order if it is still to
    /// be claimed. Nothing is touched once the bot is somebody else's.
    fn finish(&self, end: End) {
        let (state, generation) = (self.state, self.generation);
        let (item, key) = (&self.order.name, self.order.key());
        let (close, claim) = match end {
            End::GaveWay => {
                info!("[BzFlip] {}: gave way before the sign", item);
                return end_manage_orders(state, generation);
            }
            End::Left => {
                info!("[BzFlip] {}: gave way before the answer, chat or the next look at the orders decides", item);
                return;
            }
            End::Moved(why) => {
                info!(
                    "[BzFlip] {}: no right click, {}; it is claimed on the next pass",
                    item, why
                );
                flip::with_session(|s| s.done(&key));
                (true, true)
            }
            End::Probed => {
                info!("[BzFlip] probe done, {} is claimed on the next pass", item);
                flip::with_session(|s| s.done(&key));
                (true, true)
            }
            End::Claimed(units) => {
                count_failure(
                    &key,
                    item,
                    "the right click claimed it",
                    "it is booked as a claim",
                );
                let _ = state.event_tx.send(BotEvent::BazaarOrderCollected {
                    item_name: item.clone(),
                    is_buy_order: true,
                    // Only what had room.
                    claimed_amount: Some(units),
                });
                state.bazaar_at_limit.store(false, Ordering::Relaxed);
                // The orders are left to the leftover-window closer, as after any
                // claim: they opened just now.
                (false, false)
            }
            End::Failed { why, close } => {
                count_failure(&key, item, &why, "it is claimed on the next pass");
                (close, true)
            }
            End::NoAnswer => {
                let line = last_line().unwrap_or("none".to_string());
                warn!(
                    "[BzFlip] no answer to the sign for {} in {} s (last line: {}), the next look at the orders decides",
                    item,
                    ANSWER_MAX_MS / 1_000,
                    line
                );
                flip::with_session(|s| s.done(&key));
                (false, true)
            }
            End::Flipped => (false, false),
        };
        if !owns_manage_orders(state, generation) {
            return;
        }
        if close {
            self.close();
        }
        end_manage_orders(state, generation);
        let claims = ORDERS_LEFT_TO_CLAIM.load(Ordering::SeqCst) + usize::from(claim);
        let cancels = ORDERS_LEFT_TO_CANCEL.load(Ordering::SeqCst);
        if let Some((left, what)) = next_order_pass(claims, cancels, None) {
            requeue_orders(state, left, what);
        }
    }

    /// Shut the orders or the options, whichever is open. Any other menu is left
    /// to the leftover-window closer. Nothing is sent when the client has another
    /// one open than the bot tracks, or none: no client closes a menu that is gone.
    fn close(&self) {
        let ours = |w: &OpenWindow| is_options(&w.title) || is_bazaar_orders_window_title(&w.title);
        if let Some(window) = self.window().filter(ours) {
            send_raw_close(self.bot, window.id, &self.state.handlers);
        }
    }
}

/// Name and text of slot 15 in the options.
fn button(options: &OpenWindow) -> (String, Vec<String>) {
    let item = options.slots.get(BUTTON_SLOT);
    (
        item.and_then(get_item_display_name_from_slot)
            .unwrap_or_default()
            .trim()
            .to_string(),
        item.map(get_item_lore_from_slot).unwrap_or_default(),
    )
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// For the cases of `order_flip_tests`: no flip has run yet.
    pub(in crate::bot::client) fn reset() {
        for state in [
            &FLIP_OWNS,
            &FLIP_SIGN_MS,
            &RIGHT_CLICK_AT_MS,
            &SIGN_OPEN_SINCE_MS,
        ] {
            state.store(0, Ordering::SeqCst);
        }
        *AWAITED.lock() = None;
        *HEARD.lock() = Heard::default();
    }

    #[test]
    fn all_steps_fit_into_the_time() {
        let (_, pause) = human_timing::pause_bounds_ms(BAZAAR_CLICK_PAUSE_MS);
        let all =
            OPTIONS_MAX_MS + BUTTON_MAX_MS + pause + SIGN_MAX_MS + SENT_MAX_MS + ANSWER_MAX_MS;
        assert!(all <= flip::FLIP_MAX_SECS * 1_000, "{all} ms");
        // An AH buy, and the flip itself, wait for the typing.
        let typing = human_timing::TYPING_MAX_MS;
        assert!(typing < SIGN_SETTLE_MAX_MS && typing < SENT_MAX_MS);
    }
}
