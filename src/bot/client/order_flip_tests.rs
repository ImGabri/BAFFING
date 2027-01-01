//! Filled buy orders that are flipped ([`order_flip`]), in the game without a
//! network of `craft_visit_tests`. The clocks are real here too. Ledger, sell book
//! and order log are the same for all tests, so each case has an item of its own.

use super::craft_visit_tests::{content, play, screen, wait, Game};
use super::*;
use crate::bazaar_flip::tests::{failures, open as unanswered, start};
use crate::bazaar_flip::Mode;
use crate::bazaar_market::{self as market, MarketQuote};
use crate::types::CommandType;
use azalea::BlockPos;
use azalea_client::packet::game::process_packet;
use azalea_protocol::common::sign::SignTextSlot;
use azalea_protocol::packets::game::{
    c_container_close::ClientboundContainerClose, c_open_sign_editor::ClientboundOpenSignEditor,
    c_system_chat::ClientboundSystemChat, ClientboundGamePacket as Packet,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

const PAID: f64 = 35_926.9;
/// 0.1 under the lowest offer.
const PRICE: f64 = 36_899.9;
const SIGN: &str = "36899.9";

const ORDERS: &str = "Your Bazaar Orders";
const OPTIONS: &str = "Order options";

type Click = (u8, i16, Button);
/// On the order in window 5: a flip begins, or the claim as always.
const RIGHT: Click = (5, 20, Button::Right);
const CLAIM: Click = (5, 20, Button::Left);
/// "Flip Order" in window 6.
const FLIP: Click = (6, 15, Button::Left);
/// The claim on the next visit, in window 8.
const NEXT_CLAIM: Click = (8, 20, Button::Left);

// ── What the game shows ─────────────────────────────────────────────────────

/// A menu of `own` slots with these things in it, over an empty inventory.
fn menu(own: usize, things: Vec<(usize, Value)>) -> Value {
    let mut slots = vec![json!({"empty": true}); own + 36];
    for (slot, thing) in things {
        slots[slot] = thing;
    }
    json!({ "slots": slots })
}

fn thing(name: &str, lore: &[&str]) -> Value {
    json!({"count": 1, "displayName": name, "lore": lore})
}

/// The orders window, its first order in slot 20.
fn orders(shown: &[Value]) -> Value {
    menu(54, (20..).zip(shown.iter().cloned()).collect())
}

/// The buy order of a case, full.
fn bought(item: &str) -> Value {
    let lore = [
        "Worth 431k coins",
        "",
        "Order amount: 12x",
        "Filled: 12/12 100%!",
        "",
        "Price per unit: 35,926.9 coins",
        "",
        "You have 12 items to claim!",
        "",
        "Click to claim!",
    ];
    thing(&format!("BUY {item}"), &lore)
}

/// The offer it becomes.
fn offered(item: &str) -> Value {
    let lore = [
        "Worth 443k coins",
        "",
        "Offer amount: 12x",
        "",
        "Price per unit: 36,899.9 coins",
    ];
    thing(&format!("SELL {item}"), &lore)
}

/// The options of the order, with this line for the units.
fn options_with(units: &str) -> Value {
    let flip = [
        "Turn it into a sell offer.",
        units,
        "",
        "Buy price: 35,926.9 coins",
    ];
    let cancel = ["Can't cancel it with goods in it."];
    menu(
        36,
        vec![
            (11, thing("Cancel Order", &cancel)),
            (15, thing("Flip Order", &flip)),
        ],
    )
}

fn options() -> Value {
    options_with("Amount: 12x")
}

fn flipped(item: &str) -> String {
    format!("[Bazaar] Order Flipped! 12x {item} for 11,676 coins of total expected profit.")
}

fn claimed(item: &str) -> String {
    format!("[Bazaar] Claimed 12x {item} worth 431,122 coins bought for 35,926.9 each!")
}

// ── What the bot does ───────────────────────────────────────────────────────

fn clicked() -> Vec<Click> {
    CLICKED.with_borrow(|clicks| clicks.clone())
}

/// Whether it has sent a close for any window.
fn close_sent() -> bool {
    LAST_CLOSE_SENT_AT_MS.load(Ordering::SeqCst) != 0
}

/// What to do once a line that begins like this is logged.
type AtLine = (&'static str, Box<dyn FnOnce()>);

thread_local! {
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static AT_LINE: RefCell<Option<AtLine>> = const { RefCell::new(None) };
}

/// Notes the log of a case, which runs on one thread.
struct Log;

impl<S: tracing::Subscriber> Layer<S> for Log {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        struct Text(String);
        impl tracing::field::Visit for Text {
            fn record_debug(&mut self, _: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0 += &format!("{value:?}");
            }
        }
        if *event.metadata().level() > tracing::Level::INFO {
            return;
        }
        let mut text = Text(String::new());
        event.record(&mut text);
        let now = AT_LINE.with_borrow_mut(|at| at.take_if(|(line, _)| text.0.starts_with(*line)));
        LINES.with_borrow_mut(|lines| lines.push(text.0));
        if let Some((_, act)) = now {
            act();
        }
    }
}

/// Something that happens between two steps of the bot, before it goes on.
fn at_line(line: &'static str, act: impl FnOnce() + 'static) {
    AT_LINE.set(Some((line, Box::new(act))));
}

fn logged(part: &str) -> bool {
    LINES.with_borrow(|lines| lines.iter().any(|l| l.contains(part)))
}

/// Prices of a case. Other tests go without.
struct Prices;

impl Drop for Prices {
    fn drop(&mut self) {
        market::tests::clear();
    }
}

/// One case: 12 of this item, ordered by the bot, have filled.
fn case<F: std::future::Future<Output = ()>>(
    mode: Mode,
    item: &'static str,
    case: impl FnOnce(Game, &'static str) -> F,
) {
    let tag = item.to_uppercase().replace(' ', "_");
    let quote = MarketQuote {
        best_bid: 33_000.0,
        best_ask: 36_900.0,
        ..Default::default()
    };
    market::set_for_test([(tag, quote)].into(), HashMap::new());
    let _prices = Prices;
    log_bazaar_order_placed(true, item, 12.0 * PAID);
    start(mode);
    order_flip::tests::reset();
    CLICKED.take();
    LAST_CLOSE_SENT_AT_MS.store(0, Ordering::SeqCst);
    LINES.take();
    AT_LINE.take();
    let _log = tracing::subscriber::set_default(tracing_subscriber::registry().with(Log));
    play(|g| case(g, item));
}

impl Game {
    /// A visit to the orders, as the queue starts it.
    async fn begin_visit(&self) {
        crate::bazaar_flip::visit_timeout_secs();
        let visits = self.said().len();
        self.run(CommandType::ManageOrders {
            cancel_open: false,
            target_item: None,
        });
        self.until("the /bz", || self.said().len() > visits).await;
        assert_eq!(self.said().last().unwrap(), "bz");
    }

    /// The same, and it shows these orders.
    async fn see(&self, id: i32, shown: &[Value]) {
        self.begin_visit().await;
        self.open(id, ORDERS, &orders(shown)).await;
    }

    /// The bot has made these clicks and no others.
    async fn clicks_are(&self, clicks: &[Click]) {
        self.until("the click", || clicked().len() >= clicks.len())
            .await;
        assert_eq!(clicked(), clicks);
    }

    /// The right click on the order of the case.
    async fn begin_flip(&self, item: &str) {
        self.see(5, &[bought(item)]).await;
        self.clicks_are(&[RIGHT]).await;
    }

    /// Up to the open sign.
    async fn open_sign(&self, item: &str) {
        self.begin_flip(item).await;
        self.open(6, OPTIONS, &options()).await;
        self.clicks_are(&[RIGHT, FLIP]).await;
        self.sign().await;
    }

    /// Until the price went out.
    async fn send_sign(&self, item: &str) {
        self.open_sign(item).await;
        self.until("the price", || !self.signs().is_empty()).await;
        assert_eq!(self.signs(), [SIGN]);
    }

    async fn sign(&self) {
        let sign = ClientboundOpenSignEditor {
            pos: BlockPos::new(1, 2, 3),
            slot: SignTextSlot::Front,
        };
        self.receive(Packet::OpenSignEditor(sign)).await;
    }

    pub(super) async fn chat(&self, line: &str) {
        let line = ClientboundSystemChat {
            content: line.into(),
            overlay: false,
        };
        let event = Event::Chat(ChatPacket::System(Arc::new(line)));
        event_handler(self.bot.clone(), event, self.state.clone())
            .await
            .unwrap();
    }

    async fn over(&self) {
        self.until("the end", || self.state() == BotState::Idle)
            .await;
    }

    /// Another pass waits in the queue.
    fn next_pass_waits(&self) -> bool {
        let queue = self.state.command_queue.read().clone().unwrap();
        queue.has_queued_manage_orders()
    }

    /// An AH buy gets the bot, asking for it as the queue does.
    async fn buy_comes(&self) {
        let came = mono_ms();
        while !yield_manage_orders(&self.state.bot_state) {
            assert!(mono_ms() - came < 10_000, "the buy waits too long");
            wait(2).await;
        }
        self.state.command_generation.fetch_add(1, Ordering::SeqCst);
        *self.state.bot_state.write() = BotState::Purchasing;
    }

    /// What the main program was told about orders since the last call.
    fn booked(&self) -> Vec<String> {
        let told = |event| match event {
            BotEvent::BazaarOrdersSnapshot { shown, .. } => Some(format!("{shown} shown")),
            BotEvent::BazaarOrderCollected {
                item_name,
                is_buy_order: true,
                claimed_amount,
            } => Some(format!(
                "bought {} {item_name}",
                claimed_amount.unwrap_or(0)
            )),
            BotEvent::BazaarOrderPlaced {
                item_name,
                amount,
                price_per_unit,
                is_buy_order: false,
            } => Some(format!("offered {amount} {item_name} @ {price_per_unit}")),
            BotEvent::BazaarOrderCollected { .. }
            | BotEvent::BazaarOrderPlaced { .. }
            | BotEvent::BazaarOrderCancelled { .. } => Some(format!("{event:?}")),
            _ => None,
        };
        self.events().into_iter().filter_map(told).collect()
    }
}

/// What [`Game::booked`] says about a flip.
fn flip_booked(item: &str) -> [String; 2] {
    [
        format!("bought 12 {item}"),
        format!("offered 12 {item} @ {PRICE}"),
    ]
}

// ── The cases ───────────────────────────────────────────────────────────────

#[test]
fn a_filled_order_becomes_its_offer() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Offer", |g, item| async move {
        let (used, flips) = (
            crate::bazaar_limit::used_today(),
            crate::bazaar_limit::flipped_today(),
        );
        g.see(5, &[bought(item), bought("Flip Case Neighbour")])
            .await;
        g.clicks_are(&[RIGHT]).await;
        g.open(6, OPTIONS, &options()).await;
        g.clicks_are(&[RIGHT, FLIP]).await;
        assert_eq!(unanswered(), None);
        g.sign().await;
        g.until("the price", || !g.signs().is_empty()).await;
        assert_eq!(g.signs(), [SIGN]);
        assert!(unanswered().is_some());
        g.chat(&flipped(item)).await;
        g.open(
            7,
            ORDERS,
            &orders(&[offered(item), bought("Flip Case Neighbour")]),
        )
        .await;
        g.over().await;

        assert_eq!(clicked(), [RIGHT, FLIP]);
        let [buy, offer] = flip_booked(item);
        assert_eq!(g.booked(), ["2 shown".to_string(), buy, offer]);
        assert_eq!(crate::bazaar_ledger::held_units(item), 12);
        assert_eq!(crate::bazaar_ledger::avg_cost(item), Some(PAID));
        assert!(sell_prices(item, PRICE).is_some_and(|offer| offer.relists == 0));
        assert!(last_logged_order_info(false, item).is_some());
        assert_eq!(crate::bazaar_limit::used_today(), used);
        // Or more: the sum is the same for all tests.
        assert!(crate::bazaar_limit::flipped_today() >= flips + 12.0 * PRICE - 0.01);
        assert_eq!((failures(), unanswered()), (0, None));
        assert!(logged(
            "[BzFlip] FLIPPED Flip Case Offer x12 @ 36899.9 (paid 35926.9, "
        ));
        assert!(logged(
            "[BzFlip] after the sign: window \"Your Bazaar Orders\""
        ));
        // The other order gets its turn.
        assert!(g.next_pass_waits());
    });
}

/// The visit goes on as if there were no flips: a claim, and nothing else.
async fn is_claimed(g: &Game, item: &str) {
    g.clicks_are(&[CLAIM]).await;
    g.chat(&claimed(item)).await;
    g.open(6, ORDERS, &orders(&[])).await;
    g.over().await;
    assert_eq!(clicked(), [CLAIM]);
    assert_eq!(
        g.booked(),
        ["1 shown".to_string(), format!("bought 12 {item}")]
    );
    assert_eq!(failures(), 0);
}

#[test]
fn log_mode_clicks_as_before() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::Log, "Flip Case Log", |g, item| async move {
        g.see(5, &[bought(item)]).await;
        g.sign().await;
        is_claimed(&g, item).await;
        assert!(logged(
            "[BzFlip] order \"BUY Flip Case Log\" (slot 20): Worth 431k coins | Order amount: 12x | Filled: 12/12 100%! | "
        ));
        assert!(logged(
            "[BzFlip] WOULD FLIP Flip Case Log x12 @ 36899.9 (paid 35926.9, lowest offer 36900.0, floor "
        ));
        // Nobody waits for one.
        assert!(logged("[ManageOrders] Unexpected sign opened"));
        assert_eq!(g.signs(), [""; 0]);
    });
}

#[test]
fn off_changes_nothing() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::Off, "Flip Case Off", |g, item| async move {
        g.see(5, &[bought(item)]).await;
        g.sign().await;
        assert_eq!(SIGN_OPEN_SINCE_MS.load(Ordering::SeqCst), 0);
        // The window's own updates are through by then.
        wait(50).await;
        *g.state.cached_inventory_json.write() = Some("untouched".to_string());
        g.clicks_are(&[CLAIM]).await;
        assert_eq!(
            g.state.cached_inventory_json.read().as_deref(),
            Some("untouched")
        );
        is_claimed(&g, item).await;
        assert_eq!(g.signs(), [""; 0]);
        assert!(!logged("[BzFlip]") && !logged("sign"));
    });
}

#[test]
fn no_flip_when_bazaar_flips_are_off() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Paused", |g, item| async move {
        g.state.enable_bazaar_flips.store(false, Ordering::Relaxed);
        g.see(5, &[bought(item)]).await;
        is_claimed(&g, item).await;
        assert!(logged(
            "[BzFlip] not flipping Flip Case Paused: bazaar flips are switched off"
        ));
    });
}

/// The menu changes between the look and the click: a claim could hit another
/// order, so not even that follows. The bot hears of new orders later than the
/// client; until then it must not send a close for the ones that are gone.
#[test]
fn a_refused_right_click_ends_the_pass() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Moved", |g, item| async move {
        let bot = g.bot.clone();
        let moved = content(5, &orders(&[bought("Flip Case Neighbour"), bought(item)]));
        at_line("[BzFlip] flipping", move || {
            process_packet(&mut bot.ecs.write(), bot.entity, &moved);
        });
        let why = "slot 20 holds \"BUY Flip Case Neighbour\", expected \"BUY Flip Case Moved\"";
        refused(g, item, why, true).await;
    });
    case(Mode::On, "Flip Case Replaced", |g, item| async move {
        let bot = g.bot.clone();
        let list = orders(&[bought(item)]);
        at_line("[BzFlip] flipping", move || {
            for packet in [screen(6, ORDERS, &list), content(6, &list)] {
                process_packet(&mut bot.ecs.write(), bot.entity, &packet);
            }
        });
        refused(g, item, "the orders closed", false).await;
    });
}

async fn refused(g: Game, item: &str, why: &str, closed: bool) {
    g.see(5, &[bought(item)]).await;
    g.over().await;
    assert!(
        logged(&format!("[BzFlip] {item}: no right click, {why}")),
        "{why}"
    );
    assert_eq!((clicked(), close_sent()), (vec![], closed), "{why}");
    assert_eq!(g.booked(), ["1 shown"]);
    assert_eq!(failures(), 0);
    assert!(g.next_pass_waits());
    g.see(8, &[bought(item)]).await;
    g.clicks_are(&[NEXT_CLAIM]).await;
}

#[test]
fn a_probe_only_looks() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::Probe, "Flip Case Probe", |g, item| async move {
        g.begin_flip(item).await;
        g.open(6, OPTIONS, &options()).await;
        g.over().await;
        assert_eq!(open_menu_id(&g.bot), Some(0));
        assert_eq!(clicked(), [RIGHT]);
        assert_eq!((g.booked().len(), failures()), (1, 0));
        for line in [
            "[BzFlip] probe 1/3: right click on \"BUY Flip Case Probe\" (slot 20)",
            "[BzFlip] options of Flip Case Probe: window \"Order options\", 36 slots",
            "[BzFlip] options slot 11: \"Cancel Order\" x1: Can't cancel it with goods in it.",
            // Empty lines too: the second and the fourth count.
            "[BzFlip] options slot 15: \"Flip Order\" x1: Turn it into a sell offer. | Amount: 12x |  | Buy price: 35,926.9 coins",
            "[BzFlip] probe: slot 15 fits",
            "[BzFlip] probe done, Flip Case Probe is claimed on the next pass",
        ] {
            assert!(logged(line), "{line}");
        }
        assert!(g.next_pass_waits());
        g.see(8, &[bought(item)]).await;
        g.clicks_are(&[RIGHT, NEXT_CLAIM]).await;
    });
}

/// The handler of "Order options" would cancel or claim there.
#[test]
fn the_options_window_belongs_to_the_flip() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Options", |g, item| async move {
        g.begin_flip(item).await;
        g.open(6, OPTIONS, &menu(36, Vec::new())).await;
        wait(500).await;
        assert_eq!(
            (g.state(), open_menu_id(&g.bot)),
            (BotState::ManagingOrders, Some(6))
        );
        assert_eq!(clicked(), [RIGHT]);
        g.fill(6, &options()).await;
        g.clicks_are(&[RIGHT, FLIP]).await;
    });
}

/// The flip failed, and the order is claimed on the next visit.
async fn claimed_next(g: &Game, item: &str, clicks: &[Click], why: &str) {
    g.over().await;
    assert!(
        logged(&format!("[BzFlip] failed (1 of 2) on {item}: {why}")),
        "{why}"
    );
    assert_eq!(failures(), 1, "{why}");
    assert_eq!(clicked(), clicks, "{why}");
    assert_eq!(g.booked(), ["1 shown"], "{why}");
    assert!(g.next_pass_waits(), "{why}");
    g.see(8, &[bought(item)]).await;
    g.clicks_are(&[clicks, &[NEXT_CLAIM]].concat()).await;
}

#[test]
fn a_wrong_button_is_left_alone() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    for (item, units, why) in [
        (
            "Flip Case Refused",
            "This order can't be flipped!",
            "slot 15: it says \"This order can't be flipped!\"",
        ),
        (
            "Flip Case Other Units",
            "Amount: 13x",
            "slot 15: \"Amount: 13x\" does not have the 12 units",
        ),
    ] {
        case(Mode::On, item, |g, item| async move {
            g.begin_flip(item).await;
            g.open(6, OPTIONS, &options_with(units)).await;
            g.over().await;
            assert_eq!(open_menu_id(&g.bot), Some(0));
            claimed_next(&g, item, &[RIGHT], why).await;
        });
    }
}

#[test]
fn a_flip_that_gets_stuck_is_claimed_next() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case No Window", |g, item| async move {
        g.begin_flip(item).await;
        claimed_next(&g, item, &[RIGHT], "no window opened").await;
    });
    case(Mode::On, "Flip Case Other Window", |g, item| async move {
        g.begin_flip(item).await;
        g.open(6, "Bazaar ➜ Combat", &menu(54, Vec::new())).await;
        claimed_next(&g, item, &[RIGHT], "\"Bazaar ➜ Combat\" opened").await;
    });
    case(Mode::On, "Flip Case List", |g, item| async move {
        g.begin_flip(item).await;
        g.open(6, ORDERS, &orders(&[bought(item)])).await;
        claimed_next(
            &g,
            item,
            &[RIGHT],
            "the orders opened again, but nothing was claimed",
        )
        .await;
    });
    case(Mode::On, "Flip Case No Room", |g, item| async move {
        g.begin_flip(item).await;
        g.chat("[Bazaar] You don't have the space required to claim that!")
            .await;
        claimed_next(&g, item, &[RIGHT], "no room to claim it").await;
    });
    case(Mode::On, "Flip Case Empty", |g, item| async move {
        g.begin_flip(item).await;
        g.open(6, OPTIONS, &menu(36, Vec::new())).await;
        claimed_next(&g, item, &[RIGHT], "slot 15 of the options is empty").await;
    });
    case(Mode::On, "Flip Case Options Closed", |g, item| async move {
        g.begin_flip(item).await;
        g.open(6, OPTIONS, &options()).await;
        // In the pause before the click, and only the client knows it yet.
        wait(100).await;
        let close = ClientboundContainerClose { container_id: 6 };
        process_packet(
            &mut g.bot.ecs.write(),
            g.bot.entity,
            &Packet::ContainerClose(close),
        );
        g.over().await;
        assert!(!close_sent());
        claimed_next(&g, item, &[RIGHT], "the options closed").await;
    });
    case(Mode::On, "Flip Case No Sign", |g, item| async move {
        g.begin_flip(item).await;
        g.open(6, OPTIONS, &options()).await;
        claimed_next(&g, item, &[RIGHT, FLIP], "no sign opened").await;
        assert_eq!(unanswered(), None);
    });
}

/// Hypixel tells of a claim some 90 ms before it opens the orders again (1,753
/// claims, never the other way round), and once in 70 it takes longer for that
/// than a buy waits for a click. The bot must not be free before they are open,
/// nor shut the ones that they replace.
#[test]
fn a_right_click_that_claims_is_a_claim() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    for (item, answer_ms) in [
        ("Flip Case Claimed", 0),
        ("Flip Case Claimed Late", ORDER_CLICK_SETTLE_MAX_MS + 100),
    ] {
        case(Mode::On, item, |g, item| async move {
            g.state.bazaar_at_limit.store(true, Ordering::Relaxed);
            g.begin_flip(item).await;
            wait(answer_ms).await;
            g.chat(&claimed(item)).await;
            let told = mono_ms();
            while mono_ms() - told < 90 {
                assert_eq!(g.state(), BotState::ManagingOrders, "{item}");
                assert!(answer_ms > 0 || !yield_manage_orders(&g.state.bot_state));
                wait(5).await;
            }
            g.open(6, ORDERS, &orders(&[])).await;
            g.over().await;
            right_click_claimed(&g, item, 6);
        });
    }
    case(Mode::On, "Flip Case Claimed First", |g, item| async move {
        g.state.bazaar_at_limit.store(true, Ordering::Relaxed);
        g.begin_flip(item).await;
        g.open(6, ORDERS, &orders(&[])).await;
        g.chat(&claimed(item)).await;
        g.over().await;
        right_click_claimed(&g, item, 6);
    });
    case(Mode::On, "Flip Case Claimed Only", |g, item| async move {
        g.state.bazaar_at_limit.store(true, Ordering::Relaxed);
        g.begin_flip(item).await;
        let told = mono_ms();
        g.chat(&claimed(item)).await;
        g.over().await;
        let waited = mono_ms() - told;
        let allowed = ORDER_CLICK_SETTLE_MAX_MS..2 * ORDER_CLICK_SETTLE_MAX_MS;
        assert!(allowed.contains(&waited), "{waited} ms");
        right_click_claimed(&g, item, 5);
    });
}

/// A buy takes the bot as soon as the orders are open, whether or not the flip
/// has seen the line by then. It is a claim all the same.
#[test]
fn a_buy_after_a_right_click_that_claims() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    for (item, seen_ms) in [
        ("Flip Case Claimed Unseen", 0),
        ("Flip Case Claimed Seen", 70),
    ] {
        case(Mode::On, item, |g, item| async move {
            g.state.bazaar_at_limit.store(true, Ordering::Relaxed);
            g.begin_flip(item).await;
            g.chat(&claimed(item)).await;
            wait(seen_ms).await;
            g.open(6, ORDERS, &orders(&[])).await;
            g.buy_comes().await;
            wait(200).await;
            assert_eq!(g.state(), BotState::Purchasing);
            right_click_claimed(&g, item, 6);
        });
    }
}

/// Told once, and counted as a failure. The menu is left to the closer, as after
/// any claim.
fn right_click_claimed(g: &Game, item: &str, menu: i32) {
    assert_eq!((clicked(), failures()), (vec![RIGHT], 1), "{item}");
    assert_eq!(
        g.booked(),
        ["1 shown".to_string(), format!("bought 12 {item}")]
    );
    assert_eq!(
        (open_menu_id(&g.bot), close_sent()),
        (Some(menu), false),
        "{item}"
    );
    assert!(!g.state.bazaar_at_limit.load(Ordering::Relaxed));
    assert!(!g.next_pass_waits());
}

#[test]
fn a_buy_before_the_sign_goes_first() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Buy", |g, item| async move {
        g.begin_flip(item).await;
        let clicked_at = ORDER_CLICK_AT_MS.load(Ordering::SeqCst);
        g.buy_comes().await;
        // The click gets its half second, as every click on the orders.
        let waited = mono_ms() - clicked_at;
        let allowed = ORDER_CLICK_SETTLE_MAX_MS..2 * ORDER_CLICK_SETTLE_MAX_MS;
        assert!(allowed.contains(&waited), "{waited} ms");
        g.open(6, OPTIONS, &options()).await;
        wait(1_500).await;
        assert_eq!((g.state(), clicked()), (BotState::Purchasing, vec![RIGHT]));
        assert_eq!((failures(), unanswered()), (0, None));
        assert!(logged("[BzFlip] Flip Case Buy: gave way before the sign"));
        // One more try.
        *g.state.bot_state.write() = BotState::Idle;
        g.see(8, &[bought(item)]).await;
        g.clicks_are(&[RIGHT, (8, 20, Button::Right)]).await;
    });
}

#[test]
fn a_buy_waits_for_the_open_sign() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Sign", |g, item| async move {
        g.open_sign(item).await;
        assert_eq!(g.signs(), [""; 0]);
        g.buy_comes().await;
        assert_eq!(g.signs(), [SIGN]);
        assert_eq!((clicked(), failures()), (vec![RIGHT, FLIP], 0));
        assert!(unanswered().is_some());
    });
}

/// Whoever has the bot when the answer comes: it is booked, and once.
#[test]
fn chat_books_a_flip_the_bot_left() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Left", |g, item| async move {
        g.send_sign(item).await;
        g.buy_comes().await;
        wait(200).await;
        assert!(logged(
            "[BzFlip] Flip Case Left: gave way before the answer"
        ));
        assert_eq!(g.booked(), ["1 shown"]);
        g.chat(&flipped(item)).await;
        assert_eq!(g.booked(), flip_booked(item));
        g.chat(&flipped(item)).await;
        assert_eq!(g.booked(), [""; 0]);
        assert!(logged(
            "[BzFlip] an unexpected flip in chat, not booked: [Bazaar] Order Flipped!"
        ));
        assert_eq!(crate::bazaar_ledger::held_units(item), 12);
        assert_eq!(
            (g.state(), failures(), unanswered()),
            (BotState::Purchasing, 0, None)
        );
    });
}

#[test]
fn no_answer_is_decided_by_the_next_look() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Offer There", |g, item| async move {
        no_answer(&g, item).await;
        g.see(8, &[offered(item)]).await;
        g.over().await;
        // Before the tracker hears of the offer.
        let [buy, offer] = flip_booked(item);
        assert_eq!(g.booked(), [buy, offer, "1 shown".to_string()]);
        assert_eq!((clicked(), failures()), (vec![RIGHT, FLIP], 0));
        assert_eq!(unanswered(), None);
        assert_eq!(crate::bazaar_ledger::held_units(item), 12);
    });
    case(Mode::On, "Flip Case Buy There", |g, item| async move {
        no_answer(&g, item).await;
        g.see(8, &[bought(item)]).await;
        g.clicks_are(&[RIGHT, FLIP, NEXT_CLAIM]).await;
        assert_eq!(g.booked(), ["1 shown"]);
        assert_eq!((failures(), unanswered()), (1, None));
    });
}

async fn no_answer(g: &Game, item: &str) {
    g.send_sign(item).await;
    g.over().await;
    assert!(logged(&format!(
        "[BzFlip] no answer to the sign for {item} in 4 s (last line: none)"
    )));
    assert_eq!(g.booked(), ["1 shown"]);
    assert_eq!(failures(), 0);
    assert!(unanswered().is_some() && g.next_pass_waits());
}

/// The visit asks again after 5 s if no window is open, but a flip has none
/// between the orders and their options.
#[test]
fn no_second_bz_during_a_flip() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Slow", |g, item| async move {
        g.begin_visit().await;
        let began = mono_ms();
        wait(3_000).await;
        g.open(5, ORDERS, &orders(&[bought(item)])).await;
        g.clicks_are(&[RIGHT]).await;
        g.receive(Packet::ContainerClose(ClientboundContainerClose {
            container_id: 5,
        }))
        .await;
        wait(5_300u64.saturating_sub(mono_ms() - began)).await;
        assert_eq!(*g.state.last_window_id.read(), 0);
        assert_eq!(g.said(), ["bz"]);
        g.open(6, OPTIONS, &options()).await;
        g.clicks_are(&[RIGHT, FLIP]).await;
        assert_eq!(g.said(), ["bz"]);
    });
}

#[test]
fn a_bot_that_goes_offline_clicks_no_more() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Break", |g, item| async move {
        g.begin_flip(item).await;
        g.state.disconnect_requested.store(true, Ordering::Release);
        g.open(6, OPTIONS, &options()).await;
        g.over().await;
        assert_eq!((clicked(), failures()), (vec![RIGHT], 0));
    });
}

/// A bug here must not keep the bot in this state, visit after visit.
#[test]
fn a_panic_costs_one_flip() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    case(Mode::On, "Flip Case Early Panic", |g, item| async move {
        at_line("[BzFlip] flipping", || panic!("a test"));
        g.see(5, &[bought(item)]).await;
        g.clicks_are(&[CLAIM]).await;
        assert_eq!(failures(), 1);
        assert!(logged("[BzFlip] Panic: a test"));
    });
    case(Mode::On, "Flip Case Late Panic", |g, item| async move {
        at_line("[BzFlip] clicking", || panic!("a test"));
        g.begin_flip(item).await;
        g.open(6, OPTIONS, &options()).await;
        claimed_next(&g, item, &[RIGHT], "a panic").await;
    });
}
