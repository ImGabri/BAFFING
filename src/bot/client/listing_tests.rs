//! A listing in a game without a network (see `craft_visit_tests`): a price that
//! can't be right never gets as far as the item.

use super::craft_visit_tests::{play, wait, Game};
use super::tests::ORDER_CLICK_TESTS;
use super::*;
use crate::listing_guard::{held_items, without_refused};
use crate::types::CommandType;
use serde_json::{json, Value};

const GOOD: &str = "Listing Test Golemheart";
/// The player's slot 38 in a window of 54.
const WINDOW_SLOT: usize = 83;

fn page() -> Value {
    let mut slots = vec![json!({"empty": true}); 90];
    slots[WINDOW_SLOT] = json!({"count": 15, "displayName": GOOD, "tag": "LISTING_TEST"});
    json!({ "slots": slots })
}

fn clicked() -> Vec<(u8, i16)> {
    CLICKED.with_borrow(|clicks| {
        clicks
            .iter()
            .map(|(window, slot, _)| (*window, *slot))
            .collect()
    })
}

/// Asked to list the 15 at `price`, the bot has the window for it open.
async fn asked(g: &Game, price: u64, priced_count: u32) {
    CLICKED.take();
    g.run(CommandType::SellToAuction {
        item_name: GOOD.into(),
        starting_bid: price,
        duration_hours: 48,
        item_slot: Some(38),
        item_id: None,
        priced_count,
    });
    g.until("the command", || g.said() == ["ah"]).await;
    g.open(5, "Auction House", &page()).await;
    g.until("the first click", || g.menu_and_clicks().1 == 1)
        .await;
    g.open(6, "Create BIN Auction", &page()).await;
}

/// Whether Coflnet still gets to see the good.
fn shown_to_coflnet(g: &Game) -> bool {
    let inventory = g.state.cached_inventory_json.read().clone();
    held_items(&without_refused(inventory.expect("the inventory was read")))
        .iter()
        .any(|h| h.name.as_deref() == Some(GOOD))
}

fn refusals(g: &Game) -> Vec<(String, u64, u32)> {
    let refusal = |e| match e {
        BotEvent::AuctionRefusedPrice {
            item_name,
            price,
            count,
            ..
        } => Some((item_name, price, count)),
        _ => None,
    };
    g.events().into_iter().filter_map(refusal).collect()
}

async fn refused(g: Game) {
    // The bot hasn't read its inventory yet.
    asked(&g, 4_630_000, 1).await;
    g.idle().await;
    assert_eq!(clicked(), [(5, 15)], "the item was not touched");
    let refusal = [(GOOD.to_string(), 69_450_000, 15)];
    assert_eq!(refusals(&g), refusal);

    // Now it knows the stack, and opens nothing when it is asked again. Coflnet may
    // still name a better price than a script did; its own wrong one would come again
    // and again.
    for (price, priced_count, all) in [
        (4_630_000, 1, 69_450_000),
        (90_000_000, COFLNET_PRICE, 90_000_000),
    ] {
        assert!(shown_to_coflnet(&g));
        g.run(CommandType::SellToAuction {
            item_name: GOOD.into(),
            starting_bid: price,
            duration_hours: 48,
            item_slot: Some(38),
            item_id: None,
            priced_count,
        });
        wait(300).await;
        assert_eq!(refusals(&g), [(GOOD.to_string(), all, 15)]);
        assert_eq!(
            (g.state(), g.said().len(), clicked().len()),
            (BotState::Idle, 1, 1)
        );
    }
    assert!(!shown_to_coflnet(&g));
}

/// The item and the button for the price are clicked, and what went up is told
/// with its count.
async fn listed(g: Game, price: u64, priced_count: u32, all: u64) {
    asked(&g, price, priced_count).await;
    g.until("the clicks", || g.menu_and_clicks().1 == 3).await;
    assert_eq!(clicked(), [(5, 15), (6, WINDOW_SLOT as i16), (6, 31)]);
    g.chat(&format!("BIN Auction started for {GOOD}!")).await;
    let went_up = g.events().into_iter().find_map(|e| match e {
        BotEvent::AuctionListed {
            starting_bid,
            count,
            ..
        } => Some((starting_bid, count)),
        _ => None,
    });
    assert_eq!(went_up, Some((all, 15)));
}

/// The real case of 2026-12-28 (`listing_guard::too_dear`).
#[test]
fn a_wrong_price_never_reaches_the_item() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    crate::ah_ledger::record_buy(&format!("15x {GOOD}"), 1_800_000, Some(4_000_000));
    play(refused);
    play(|g| listed(g, 245_000, 1, 3_675_000));
    play(|g| listed(g, 3_675_000, 15, 3_675_000));
    // Coflnet's message of 2026-12-27, 21:23:55. Were it the price of one, the other.
    play(|g| listed(g, 3_599_000, COFLNET_PRICE, 3_599_000));
    play(|g| listed(g, 245_000, COFLNET_PRICE, 3_675_000));
}
