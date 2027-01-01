//! [`BookVisit`] in the game without a network of `craft_visit_tests`. The clocks are
//! real here too. What the anvil does with two books is played as open mods describe
//! it, and as it might be instead.

use super::super::craft_visit_tests::{item, play, screen, wait, Game};
use super::*;
use crate::book_combine::tests::{anvil_line, price_falls, queue, told};
use crate::book_pages::tests::{anvil, instant_buy, product, results, thing};
use crate::types::CommandType;
use azalea_client::packet::game::process_packet;
use azalea_protocol::packets::game::{
    c_container_close::ClientboundContainerClose,
    c_container_set_slot::ClientboundContainerSetSlot, c_keep_alive::ClientboundKeepAlive,
    c_start_configuration::ClientboundStartConfiguration, ClientboundGamePacket as Packet,
};
use serde_json::{json, Value};

const Q3: &str = "ENCHANTMENT_QUANTUM_3";
const Q4: &str = "ENCHANTMENT_QUANTUM_4";
const NAME: &str = "Quantum III";
const SEARCH: &str = "Bazaar ➜ \"Quantum Iii\"";
const PRODUCT: &str = "Quantum ➜ Quantum III";
const BUY: &str = "Quantum III ➜ Instant Buy";

/// The clicks of this case so far, as (window, slot).
fn clicks() -> Vec<(u8, i16)> {
    CLICKED.with_borrow(|clicks| {
        clicks
            .iter()
            .map(|(window, slot, _)| (*window, *slot))
            .collect()
    })
}

/// Wait for the next click: exactly these were sent then.
async fn clicked(g: &Game, expected: &[(u8, i16)]) {
    g.until(&format!("{expected:?}, but {:?}", clicks()), || {
        clicks().len() >= expected.len()
    })
    .await;
    assert_eq!(clicks(), expected);
}

async fn begin(g: &Game, what: &str, command: &str) {
    CLICKED.take();
    g.run(CommandType::Books { visit: queue(what) });
    g.until("the command", || g.said() == [command]).await;
    assert_eq!(g.state(), BotState::Crafting);
}

/// The visit is over: the bot is free, no window is open, and nothing was clicked
/// after these.
async fn ends(g: &Game, expected: &[(u8, i16)], outcome: &str) {
    g.until("the end", || told().starts_with("over")).await;
    g.idle().await;
    wait(700).await;
    assert_eq!(clicks(), expected);
    assert_eq!(told(), format!("over, {outcome}"));
    assert_eq!((g.state(), open_menu_id(&g.bot)), (BotState::Idle, Some(0)));
}

/// One case on a server that speaks twice a second, if only of other things.
fn live<F: std::future::Future<Output = ()>>(case: impl FnOnce(Game) -> F) {
    play(|g| async {
        let (bot, state) = (g.bot.clone(), g.state.clone());
        tokio::spawn(async move {
            loop {
                let alive = Packet::KeepAlive(ClientboundKeepAlive { id: 1 });
                let event = Event::Packet(Arc::new(alive));
                event_handler(bot.clone(), event, state.clone())
                    .await
                    .unwrap();
                wait(500).await;
            }
        });
        case(g).await;
    });
}

fn chat(line: &str) {
    crate::book_combine::observe_chat_line(line);
}

// ── The bazaar ──────────────────────────────────────────────────────────────

const TO_THE_PAGE: [(u8, i16); 2] = [(5, 12), (6, 10)];

/// With two of four books in the inventory, up to the "Instant Buy" page.
async fn at_the_page(g: &Game, what: &str, price: &str) {
    begin(g, what, "bz Quantum Iii").await;
    g.open(5, SEARCH, &results(&["Quantum II", NAME], &[Q3, Q3]))
        .await;
    clicked(g, &TO_THE_PAGE[..1]).await;
    g.open(6, PRODUCT, &product(&[Q3, Q3])).await;
    clicked(g, &TO_THE_PAGE).await;
    g.open(7, BUY, &instant_buy(NAME, price, &[Q3, Q3])).await;
}

const FIRST_BOUGHT: [(u8, i16); 3] = [(5, 12), (6, 10), (7, 10)];

async fn first_bought(g: &Game) {
    at_the_page(g, "buy", "1,300,000").await;
    clicked(g, &FIRST_BOUGHT).await;
    g.open(8, BUY, &instant_buy(NAME, "1,310,000", &[Q3, Q3, Q3]))
        .await;
    chat("[Bazaar] Bought 1x Quantum III for 1,250,000 coins!");
}

#[test]
fn books_are_bought_one_click_at_a_time() {
    // Clicks are counted for the whole program.
    let _one_at_a_time = tests_lock();
    live(two_books);
    live(a_look_at_the_page);
    live(a_page_of_another_book);
    live(a_dearer_page);
    live(a_price_that_falls_meanwhile);
    live(a_question_after_the_click);
    live(another_book_comes);
    live(no_answer);
    live(an_ignored_click);
    live(a_buy_between_two_books);
    live(a_server_switch);
    live(a_menu_that_is_open_already);
    play(a_silent_server);
}

fn tests_lock() -> parking_lot::MutexGuard<'static, ()> {
    super::super::tests::ORDER_CLICK_TESTS.lock()
}

async fn two_books(g: Game) {
    first_bought(&g).await;
    let all = [&FIRST_BOUGHT[..], &[(8, 10)]].concat();
    clicked(&g, &all).await;
    assert!(
        told().contains("3 bought for 3850000, one open"),
        "{}",
        told()
    );
    // The book first, the bazaar's word later.
    g.open(9, BUY, &instant_buy(NAME, "1,320,000", &[Q3, Q3, Q3, Q3]))
        .await;
    wait(300).await;
    chat("[Bazaar] Bought 1x Quantum III for 1,260,000 coins!");
    ends(
        &g,
        &all,
        "4 bought for 5110000, 0 combined, 0 surprises, pages [true, true]",
    )
    .await;
}

async fn a_look_at_the_page(g: Game) {
    at_the_page(&g, "look-buy", "1,300,000").await;
    ends(&g, &TO_THE_PAGE, "no set, 0 surprises, pages [true, false]").await;
}

/// The ban of 12-01: never a click into a window that isn't the right one.
async fn a_page_of_another_book(g: Game) {
    begin(&g, "buy", "bz Quantum Iii").await;
    g.open(5, SEARCH, &results(&["Quantum II", NAME], &[Q3, Q3]))
        .await;
    clicked(&g, &TO_THE_PAGE[..1]).await;
    g.open(6, "Quantum ➜ Quantum II", &product(&[Q3, Q3])).await;
    let outcome = "2 bought for 2600000, 0 combined, 1 surprises, pages [true, true]";
    ends(&g, &TO_THE_PAGE[..1], outcome).await;
}

async fn a_dearer_page(g: Game) {
    at_the_page(&g, "buy", "2,300,000").await;
    ends(
        &g,
        &TO_THE_PAGE,
        "2 bought for 2600000, 0 combined, 0 surprises, pages [true, true]",
    )
    .await;
}

/// What the high book brings, while the first of two is bought.
async fn a_price_that_falls_meanwhile(g: Game) {
    at_the_page(&g, "buy", "1,300,000").await;
    clicked(&g, &FIRST_BOUGHT).await;
    price_falls();
    g.open(8, BUY, &instant_buy(NAME, "1,310,000", &[Q3, Q3, Q3]))
        .await;
    chat("[Bazaar] Bought 1x Quantum III for 1,250,000 coins!");
    ends(
        &g,
        &FIRST_BOUGHT,
        "3 bought for 3850000, 0 combined, 0 surprises, pages [true, true]",
    )
    .await;
}

/// Hypixel asks before a purchase far over the usual price.
async fn a_question_after_the_click(g: Game) {
    at_the_page(&g, "buy", "1,300,000").await;
    clicked(&g, &FIRST_BOUGHT).await;
    g.open(
        8,
        "Are you sure?",
        &instant_buy(NAME, "1,300,000", &[Q3, Q3]),
    )
    .await;
    let outcome = "2 bought for 2600000, one open, 0 combined, 1 surprises, pages [true, true]";
    ends(&g, &FIRST_BOUGHT, outcome).await;
}

async fn another_book_comes(g: Game) {
    at_the_page(&g, "buy", "1,300,000").await;
    clicked(&g, &FIRST_BOUGHT).await;
    g.open(8, BUY, &instant_buy(NAME, "1,300,000", &[Q3, Q3, Q4]))
        .await;
    let outcome =
        "2 bought for 2600000, one open, 0 combined, 0 surprises, halted, pages [true, true]";
    ends(&g, &FIRST_BOUGHT, outcome).await;
}

async fn no_answer(g: Game) {
    at_the_page(&g, "buy", "1,300,000").await;
    clicked(&g, &FIRST_BOUGHT).await;
    let outcome = "2 bought for 2600000, one open, 0 combined, 1 surprises, pages [true, true]";
    ends(&g, &FIRST_BOUGHT, outcome).await;
}

/// Nothing at all comes after the click, as on 2026-12-27 at 16:44:51.
async fn a_silent_server(g: Game) {
    at_the_page(&g, "buy", "1,300,000").await;
    clicked(&g, &FIRST_BOUGHT).await;
    let outcome = "2 bought for 2600000, one open, 0 combined, 0 surprises, pages [true, true]";
    ends(&g, &FIRST_BOUGHT, outcome).await;
}

/// Hypixel ignores about one in eleven clicks on a search result.
async fn an_ignored_click(g: Game) {
    begin(&g, "buy", "bz Quantum Iii").await;
    g.open(5, SEARCH, &results(&[NAME], &[Q3, Q3])).await;
    clicked(&g, &[(5, 11)]).await;
    ends(
        &g,
        &[(5, 11)],
        "2 bought for 2600000, 0 combined, 0 surprises, pages [true, true]",
    )
    .await;
}

async fn a_buy_between_two_books(g: Game) {
    at_the_page(&g, "buy", "1,300,000").await;
    clicked(&g, &FIRST_BOUGHT).await;
    g.flip_comes();
    // The purchase that runs is waited for, no other begins.
    wait(300).await;
    assert_eq!(g.state(), BotState::Crafting);
    g.open(8, BUY, &instant_buy(NAME, "1,310,000", &[Q3, Q3, Q3]))
        .await;
    chat("[Bazaar] Bought 1x Quantum III for 1,250,000 coins!");
    ends(
        &g,
        &FIRST_BOUGHT,
        "3 bought for 3850000, 0 combined, 0 surprises, pages [true, true]",
    )
    .await;
}

async fn a_server_switch(g: Game) {
    at_the_page(&g, "buy", "1,300,000").await;
    clicked(&g, &FIRST_BOUGHT).await;
    g.receive(Packet::StartConfiguration(ClientboundStartConfiguration))
        .await;
    g.until("the end", || told().starts_with("over")).await;
    assert_eq!((g.state(), clicks().len()), (BotState::Idle, 3));
    assert!(
        told().contains("one open"),
        "the count will tell: {}",
        told()
    );
}

/// It opened just now, so nobody has closed it.
async fn a_menu_that_is_open_already(g: Game) {
    CLICKED.take();
    let open = screen(3, "Anvil", &anvil([""; 3], &[Q3; 4]));
    process_packet(&mut g.bot.ecs.write(), g.bot.entity, &open);
    g.run(CommandType::Books {
        visit: queue("combine"),
    });
    g.until("the end", || told().starts_with("over")).await;
    assert_eq!(
        (g.state(), g.said().len(), clicks().len()),
        (BotState::Idle, 0, 0)
    );
}

// ── The anvil ───────────────────────────────────────────────────────────────

const PUTS: [(u8, i16); 2] = [(5, 54), (5, 55)];
const BOUGHT: &str = "4 bought for 5200000";

/// Up to the second book, with what the window shows then.
async fn both_in(g: &Game, full: &Value) {
    begin(g, "combine", "av").await;
    g.open(5, "Anvil", &anvil([""; 3], &[Q3; 4])).await;
    clicked(g, &PUTS[..1]).await;
    g.fill(5, &anvil([Q3, "", ""], &["", Q3, Q3, Q3])).await;
    clicked(g, &PUTS).await;
    g.fill(5, full).await;
}

fn full() -> Value {
    anvil([Q3, Q3, Q4], &["", "", Q3, Q3])
}

fn made() -> Value {
    anvil(["", "", Q4], &["", "", Q3, Q3])
}

fn taken() -> Value {
    anvil([""; 3], &["", "", Q3, Q3, Q4])
}

fn and(more: &[(u8, i16)]) -> Vec<(u8, i16)> {
    [&PUTS, more].concat()
}

/// The visit takes its books back and ends.
async fn takes_back(g: &Game, clicks: &[(u8, i16)], outcome: &str) {
    let first = [clicks, &[(5, 29)]].concat();
    clicked(g, &first).await;
    g.fill(5, &anvil(["", Q3, ""], &[Q3, "", Q3, Q3])).await;
    let both = [&first[..], &[(5, 33)]].concat();
    clicked(g, &both).await;
    g.fill(5, &anvil([""; 3], &[Q3; 4])).await;
    ends(g, &both, outcome).await;
}

#[test]
fn two_books_are_combined_and_nothing_stays_behind() {
    let _one_at_a_time = tests_lock();
    live(a_combine);
    live(a_server_that_says_little);
    live(a_result_that_has_to_be_picked_up);
    live(a_cost);
    live(another_result);
    live(a_click_without_effect);
    live(the_anvil_closes);
    live(a_buy_before_the_first_book);
    live(a_buy_with_a_book_in_the_anvil);
    live(a_foreign_item);
    live(books_that_are_not_here);
    live(a_look_at_the_anvil);
    live(a_rescue);
    live(another_window);
    play(a_silent_server_in_the_anvil);
}

async fn a_combine(g: Game) {
    both_in(&g, &full()).await;
    clicked(&g, &and(&[(5, 22)])).await;
    g.fill(5, &made()).await;
    clicked(&g, &and(&[(5, 22), (5, 13)])).await;
    g.fill(5, &taken()).await;
    let outcome = format!("{BOUGHT}, 1 combined, 0 surprises, pages [true, true]");
    ends(&g, &and(&[(5, 22), (5, 13)]), &outcome).await;
}

/// It repeats nothing of what the client foretold, as vanilla does.
async fn a_server_that_says_little(g: Game) {
    begin(&g, "combine", "av").await;
    g.open(5, "Anvil", &anvil([""; 3], &[Q3; 4])).await;
    clicked(&g, &PUTS).await;
    let set = |slot: u16, thing: &Value| {
        let slot = ClientboundContainerSetSlot {
            container_id: 5,
            state_id: 2,
            slot,
            item_stack: item(thing),
        };
        g.receive(Packet::ContainerSetSlot(slot))
    };
    set(13, &crate::book_pages::tests::book(Q4)).await;
    clicked(&g, &and(&[(5, 22)])).await;
    g.fill(5, &made()).await;
    clicked(&g, &and(&[(5, 22), (5, 13)])).await;
    let outcome = format!("{BOUGHT}, 1 combined, 0 surprises, pages [true, true]");
    ends(&g, &and(&[(5, 22), (5, 13)]), &outcome).await;
}

async fn a_result_that_has_to_be_picked_up(g: Game) {
    both_in(&g, &full()).await;
    clicked(&g, &and(&[(5, 22)])).await;
    g.fill(5, &made()).await;
    clicked(&g, &and(&[(5, 22), (5, 13)])).await;
    // Nothing happened.
    g.fill(5, &made()).await;
    clicked(&g, &and(&[(5, 22), (5, 13), (5, 13)])).await;
    // It is on the cursor, then in the first free slot.
    let all = and(&[(5, 22), (5, 13), (5, 13), (5, 54)]);
    clicked(&g, &all).await;
    g.fill(5, &anvil([""; 3], &[Q4, "", Q3, Q3])).await;
    let outcome = format!("{BOUGHT}, 1 combined, 0 surprises, pages [true, true]");
    ends(&g, &all, &outcome).await;
}

fn costs() -> Value {
    let mut page = full();
    page["slots"][22]["lore"]
        .as_array_mut()
        .unwrap()
        .push(json!("Cost: 5 Exp Levels"));
    page
}

/// The next visit would find the same line.
async fn a_cost(g: Game) {
    both_in(&g, &costs()).await;
    let outcome = format!("{BOUGHT}, 0 combined, 0 surprises, halted, pages [true, true]");
    takes_back(&g, &PUTS, &outcome).await;
}

async fn another_result(g: Game) {
    both_in(
        &g,
        &anvil([Q3, Q3, "ENCHANTMENT_QUANTUM_5"], &["", "", Q3, Q3]),
    )
    .await;
    let outcome = format!("{BOUGHT}, 0 combined, 1 surprises, pages [true, true]");
    takes_back(&g, &PUTS, &outcome).await;
}

/// No second click on "Combine Items".
async fn a_click_without_effect(g: Game) {
    both_in(&g, &full()).await;
    clicked(&g, &and(&[(5, 22)])).await;
    g.fill(5, &full()).await;
    let outcome = format!("{BOUGHT}, 0 combined, 1 surprises, pages [true, true]");
    takes_back(&g, &and(&[(5, 22)]), &outcome).await;
}

async fn the_anvil_closes(g: Game) {
    begin(&g, "combine", "av").await;
    g.open(5, "Anvil", &anvil([""; 3], &[Q3; 4])).await;
    clicked(&g, &PUTS[..1]).await;
    g.receive(Packet::ContainerClose(ClientboundContainerClose {
        container_id: 5,
    }))
    .await;
    let outcome = format!("{BOUGHT}, 0 combined, 0 surprises, pages [true, true]");
    ends(&g, &PUTS[..1], &outcome).await;
}

async fn a_buy_before_the_first_book(g: Game) {
    begin(&g, "combine", "av").await;
    g.flip_comes();
    g.open(5, "Anvil", &anvil([""; 3], &[Q3; 4])).await;
    let outcome = format!("{BOUGHT}, 0 combined, 0 surprises, pages [true, true]");
    ends(&g, &[], &outcome).await;
}

/// Now it finishes: that is quicker than to clean up.
async fn a_buy_with_a_book_in_the_anvil(g: Game) {
    begin(&g, "combine", "av").await;
    g.open(5, "Anvil", &anvil([""; 3], &[Q3; 4])).await;
    clicked(&g, &PUTS[..1]).await;
    g.flip_comes();
    g.fill(5, &anvil([Q3, "", ""], &["", Q3, Q3, Q3])).await;
    clicked(&g, &PUTS).await;
    g.fill(5, &full()).await;
    clicked(&g, &and(&[(5, 22)])).await;
    g.fill(5, &made()).await;
    clicked(&g, &and(&[(5, 22), (5, 13)])).await;
    g.fill(5, &taken()).await;
    let outcome = format!("{BOUGHT}, 1 combined, 0 surprises, pages [true, true]");
    ends(&g, &and(&[(5, 22), (5, 13)]), &outcome).await;
}

async fn a_foreign_item(g: Game) {
    begin(&g, "combine", "av").await;
    g.open(
        5,
        "Anvil",
        &anvil(["ENCHANTMENT_GROWTH_5", "", ""], &[Q3; 4]),
    )
    .await;
    let outcome = format!("{BOUGHT}, 0 combined, 1 surprises, pages [true, true]");
    ends(&g, &[], &outcome).await;
}

async fn books_that_are_not_here(g: Game) {
    begin(&g, "combine", "av").await;
    g.open(5, "Anvil", &anvil([""; 3], &[Q3, Q4])).await;
    let outcome = format!("{BOUGHT}, 0 combined, 0 surprises, pages [true, true]");
    ends(&g, &[], &outcome).await;
}

async fn a_look_at_the_anvil(g: Game) {
    begin(&g, "look-anvil", "av").await;
    g.open(5, "Anvil", &anvil([""; 3], &[Q3; 4])).await;
    ends(&g, &[], "no set, 0 surprises, pages [false, true]").await;
    // One with a line that nobody has read, then allowed.
    for (allowed, seen) in [(false, false), (true, true)] {
        CLICKED.take();
        let mut page = anvil([""; 3], &[]);
        page["slots"][22] = thing("Combine Items", &["Something new"]);
        let visit = queue("look-anvil");
        if allowed {
            anvil_line("Something new");
        }
        g.run(CommandType::Books { visit });
        wait(300).await;
        g.open(6, "Anvil", &page).await;
        ends(
            &g,
            &[],
            &format!("no set, 0 surprises, pages [false, {seen}]"),
        )
        .await;
    }
}

async fn a_rescue(g: Game) {
    begin(&g, "rescue", "av").await;
    g.open(5, "Anvil", &anvil(["", Q3, ""], &["", Q3, Q3, Q3]))
        .await;
    clicked(&g, &[(5, 33)]).await;
    g.fill(5, &anvil([""; 3], &[Q3; 4])).await;
    let outcome = format!("{BOUGHT}, 0 combined, 0 surprises, pages [true, true]");
    ends(&g, &[(5, 33)], &outcome).await;
}

/// One click without an answer, and not another one: not even for the books that may
/// lie in the anvil now.
async fn a_silent_server_in_the_anvil(g: Game) {
    begin(&g, "combine", "av").await;
    g.open(5, "Anvil", &anvil([""; 3], &[Q3; 4])).await;
    clicked(&g, &PUTS[..1]).await;
    let outcome = format!("{BOUGHT}, 0 combined, 0 surprises, pages [true, true]");
    ends(&g, &PUTS[..1], &outcome).await;
}

async fn another_window(g: Game) {
    begin(&g, "combine", "av").await;
    g.open(5, "Reforge Anvil", &anvil([""; 3], &[Q3; 4])).await;
    let outcome = format!("{BOUGHT}, 0 combined, 1 surprises, pages [true, true]");
    ends(&g, &[], &outcome).await;
}

// ── What the server said last ───────────────────────────────────────────────

/// The engine judges a purchase only by what the server showed after it.
#[test]
fn an_inventory_is_as_old_as_the_packet_it_shows() {
    let _one_at_a_time = tests_lock();
    play(an_old_inventory);
}

async fn an_old_inventory(g: Game) {
    g.open(5, "Anvil", &anvil([""; 3], &[Q3])).await;
    // It is cached in a task of its own.
    wait(300).await;
    assert!(inventory_age().unwrap() < Duration::from_secs(1) && !silent());
    wait(3_000).await;
    // Built again from the same slots, as the visits of the crafts do.
    rebuild_cached_inventory_json(&g.bot, &g.state);
    assert!(inventory_age().unwrap() >= Duration::from_secs(3) && silent());
    // Another packet proves that the server is there, but shows no slots.
    let alive = Packet::KeepAlive(ClientboundKeepAlive { id: 1 });
    pauses();
    heard(&alive);
    assert!(inventory_age().unwrap() >= Duration::from_secs(3) && !silent());
    let told = pauses();
    assert!(
        told.starts_with("3.") && told.ends_with("the longest, 1 over 3 s"),
        "{told}"
    );
    assert_eq!(pauses(), "0.0 s the longest, 0 over 3 s");
}

// ── The last check ──────────────────────────────────────────────────────────

/// Whatever changes between the look and the click, the click stays away.
#[test]
fn a_window_that_changed_is_not_clicked() {
    let _one_at_a_time = tests_lock();
    play(changed_windows);
}

async fn changed_windows(g: Game) {
    CLICKED.take();
    let page = instant_buy(NAME, "1,300,000", &[Q3]);
    let dearer = instant_buy(NAME, "1,300,001", &[Q3]);
    let visit = BookVisit {
        bot: g.bot.clone(),
        state: g.state.clone(),
        id: 0,
        generation: 0,
        opened: 0,
        started: Instant::now(),
    };
    *g.state.bot_state.write() = BotState::Crafting;
    g.open(5, BUY, &page).await;
    let look = visit.look().unwrap();

    g.fill(5, &dearer).await;
    assert!(visit
        .press(&look, 10, false)
        .unwrap_err()
        .contains("changed"));
    g.open(6, BUY, &page).await;
    assert!(
        visit
            .press(&look, 10, false)
            .unwrap_err()
            .contains("changed"),
        "the same page, a new window"
    );
    g.receive(Packet::ContainerClose(ClientboundContainerClose {
        container_id: 6,
    }))
    .await;
    assert_eq!(
        visit.press(&look, 10, false),
        Err("no window is open".to_string())
    );
    g.open(5, "Quantum II ➜ Instant Buy", &page).await;
    assert!(visit.press(&look, 10, false).is_err(), "another title");
    // The book that is to be moved is another one now, of the same kind.
    g.open(5, BUY, &instant_buy(NAME, "1,300,000", &[Q4])).await;
    assert!(visit.press(&look, 36, true).is_err());
    assert_eq!(clicks(), []);

    g.open(5, BUY, &page).await;
    assert_eq!(visit.press(&look, 10, false), Ok(()));
    // The button is on the cursor now, says the client.
    assert!(
        visit.press(&look, 10, false).is_err(),
        "never twice by one look"
    );
    assert_eq!(clicks(), [(5, 10)]);
}
