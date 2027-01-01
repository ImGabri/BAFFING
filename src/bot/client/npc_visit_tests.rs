//! [`NpcVisit`] in a game without a network (see `craft_visit_tests`): whatever the
//! server shows or says, a click goes only on the marked goods in the player's own
//! slots, one at a time, and the bot is free afterwards.

use super::super::craft_visit_tests::{content, play, wait, Game};
use super::super::tests::ORDER_CLICK_TESTS;
use super::*;
use crate::npc_sell::tests as npc;
use crate::types::CommandType;
use azalea_protocol::packets::game::{
    c_container_close::ClientboundContainerClose,
    c_start_configuration::ClientboundStartConfiguration, ClientboundGamePacket as Packet,
};
use serde_json::{json, Value};

const FISH: &str = "NPC_VISIT_FISH";
const CLAW: &str = "NPC_VISIT_CLAW";

/// 100 fish on two stacks and 10 claws were bought for the NPC.
fn buy() {
    npc::bought(&[
        (FISH, "Npc Visit Fish", 1_000, 100),
        (CLAW, "Npc Visit Claw", 5, 10),
    ]);
}

fn good(tag: &str, name: &str, count: u64) -> Value {
    json!({"count": count, "displayName": name, "tag": tag})
}

fn button() -> Value {
    json!({"count": 1, "displayName": "Sell Item",
           "lore": ["Click items in your inventory to sell", "them to this Shop!"]})
}

/// The saved window: trades in 10 to 37, "Go Back", the button and our things,
/// among them a sword and fish of the auction side.
fn shop() -> Value {
    let mut slots = vec![json!({"empty": true}); 90];
    slots[10..38].fill(json!({
        "count": 64, "displayName": "Npc Visit Fish", "tag": FISH, "lore": ["Click to trade!"]
    }));
    slots[48] = json!({"count": 1, "displayName": "Go Back"});
    slots[49] = button();
    slots[54] = json!({"count": 1, "displayName": "Hyperion", "tag": "HYPERION", "uuid": "c0ffee"});
    slots[55] = json!({"count": 1, "displayName": "Npc Visit Fish", "tag": FISH, "uuid": "c0ffee"});
    slots[60] = good(FISH, "Npc Visit Fish", 64);
    slots[61] = good(FISH, "Npc Visit Fish", 36);
    slots[70] = good(CLAW, "Npc Visit Claw", 10);
    slots[71] = good("NPC_VISIT_OTHER", "Npc Visit Other", 64);
    slots[89] = json!({"count": 1, "displayName": "SkyBlock Menu (Click)", "tag": "SKYBLOCK_MENU"});
    json!({ "slots": slots })
}

fn with(mut page: Value, slot: usize, thing: Value) -> Value {
    page["slots"][slot] = thing;
    page
}

/// What the window shows once the stack in `slot` is sold.
fn sold(page: &Value, slot: usize) -> Value {
    let name = page["slots"][slot]["displayName"]
        .as_str()
        .unwrap()
        .to_string();
    let back = json!({"count": 1, "displayName": name, "lore": ["Click to buyback!"]});
    with(
        with(page.clone(), slot, json!({"empty": true})),
        npc_sell::BUTTON_SLOT,
        back,
    )
}

/// Slots clicked in these windows, all with the left button.
fn clicked() -> Vec<(u8, i16)> {
    let left = |(window, slot, button): &(u8, i16, Button)| {
        assert_eq!(*button, Button::Left);
        (*window, *slot)
    };
    CLICKED.with_borrow(|clicks| clicks.iter().map(left).collect())
}

async fn command(g: &Game) {
    g.run(CommandType::NpcSell);
    g.until("the command", || g.said() == ["trades"]).await;
    assert_eq!(g.state(), BotState::SellingToNpc);
}

/// The shop is open and the bot looks at it.
async fn looking(g: &Game) {
    command(g).await;
    g.open(5, "Trades", &shop()).await;
    wait(300).await;
    assert_eq!((g.state(), clicked()), (BotState::SellingToNpc, vec![]));
}

async fn clicks_are(g: &Game, clicks: &[(u8, i16)]) {
    g.until("the click", || clicked().len() >= clicks.len())
        .await;
    assert_eq!(clicked(), clicks);
}

/// Up to the first click.
async fn first_click(g: &Game) {
    looking(g).await;
    clicks_are(g, &[(5, 60)]).await;
    assert!(npc::told().1, "it is on record");
}

/// The end of the visit; the bot is free and closes what is open.
async fn over(g: &Game) {
    g.until("the end", || !npc::visiting()).await;
    g.closes().await;
}

/// Over, and nothing more is sold today for a reason like this.
async fn stopped(g: &Game, why: &str) {
    over(g).await;
    let told = npc::told().2.unwrap_or_default();
    assert!(told.contains(why), "{told}");
    assert_eq!(npc::sold(FISH), None, "the goods are free");
}

fn case<F: std::future::Future<Output = ()>>(steps: impl FnOnce(Game) -> F) {
    CLICKED.take();
    buy();
    play(steps);
}

const PAID: &str = "You sold Npc Visit Fish x64 for 64,000 Coins!";

#[test]
fn each_stack_is_sold_with_one_click() {
    // Clicks and windows are counted for the whole program.
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    case(|g| async move {
        first_click(&g).await;
        // Nothing more before the answer.
        wait(1_000).await;
        assert_eq!(clicked().len(), 1);
        g.chat(PAID).await;
        let page = sold(&shop(), 60);
        g.fill(5, &page).await;
        clicks_are(&g, &[(5, 60), (5, 61)]).await;
        g.chat("You sold Npc Visit Fish x36 for 36,000 Coins!")
            .await;
        // The server may show the window anew.
        let page = sold(&page, 61);
        g.open(6, "Trades", &page).await;
        clicks_are(&g, &[(5, 60), (5, 61), (6, 70)]).await;
        g.chat("You sold Npc Visit Claw x10 for 50 Coins!").await;
        g.fill(6, &sold(&page, 70)).await;
        over(&g).await;
        assert_eq!(npc::told(), (100_050, false, None));
        assert_eq!((npc::sold(FISH), npc::sold(CLAW)), (Some(100), Some(10)));
        assert_eq!((clicked().len(), g.said().len()), (3, 1));
        // The sellers see what is left.
        let inventory = g.state.cached_inventory_json.read().clone().unwrap();
        assert!(!inventory.contains(CLAW) && inventory.contains("NPC_VISIT_OTHER"));
    });
}

#[test]
fn no_click_into_a_window_that_is_not_the_shop() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    let opened = |title: &'static str, page: Value, why: &'static str| {
        case(|g| async move {
            command(&g).await;
            g.open(5, title, &page).await;
            stopped(&g, why).await;
            assert_eq!(clicked(), []);
        });
    };
    opened("Bazaar", shop(), "the open window is \"Bazaar\"");
    // Without the cookie buff the button is missing.
    opened(
        "Trades",
        with(shop(), 49, json!({"empty": true})),
        "slot 49 is empty",
    );
    opened(
        "Trades",
        with(shop(), 49, json!({"count": 1, "displayName": "Close"})),
        "shows \"Close\"",
    );
    let mut small = shop();
    small["slots"].as_array_mut().unwrap().drain(18..36);
    opened("Trades", small, "72 slots");
    // Another one takes its place while the bot looks at it.
    case(|g| async move {
        looking(&g).await;
        g.open(6, "Your Equipment and Stats", &shop()).await;
        stopped(&g, "Your Equipment and Stats").await;
        assert_eq!(clicked(), []);
    });
    // Something is on the cursor: the click would put it down.
    case(|g| async move {
        command(&g).await;
        let Packet::ContainerSetContent(mut full) = content(5, &shop()) else {
            panic!()
        };
        full.carried_item = full.items[54].clone();
        g.receive(super::super::craft_visit_tests::screen(
            5,
            "Trades",
            &shop(),
        ))
        .await;
        g.receive(Packet::ContainerSetContent(full)).await;
        stopped(&g, "cursor").await;
        assert_eq!(clicked(), []);
    });
}

#[test]
fn a_window_that_does_not_open_or_closes_gets_no_click() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    case(|g| async move {
        command(&g).await;
        g.until("the end", || !npc::visiting()).await;
        assert_eq!((g.state(), npc::told().2), (BotState::Idle, None));
        // It comes after all.
        g.open(5, "Trades", &shop()).await;
        g.closes().await;
        assert_eq!(clicked(), []);
    });
    // The ban itself: a click now would go into a menu that isn't open.
    case(|g| async move {
        looking(&g).await;
        g.receive(Packet::ContainerClose(ClientboundContainerClose {
            container_id: 5,
        }))
        .await;
        g.until("the end", || !npc::visiting()).await;
        wait(300).await;
        assert_eq!((g.state(), clicked()), (BotState::Idle, vec![]));
    });
    // Another menu is open already: not even the command.
    case(|g| async move {
        g.open(3, "Trades", &shop()).await;
        g.bot.ecs.write().flush();
        *g.state.bot_state.write() = BotState::GracePeriod;
        super::begin(&g.bot, &g.state);
        assert!(!npc::visiting());
        assert_eq!((g.said().len(), clicked()), (0, vec![]));
    });
    // The click can't be written down first.
    case(|g| async move {
        looking(&g).await;
        npc::DISK_FULL.set(true);
        stopped(&g, "could not be saved").await;
        npc::DISK_FULL.set(false);
        assert_eq!((clicked(), npc::told().1), (vec![], false));
    });
    // Nothing may be sold today.
    case(|g| async move {
        npc_sell::visit_over(VisitEnd::Refused("a test".into()));
        g.run(CommandType::NpcSell);
        wait(300).await;
        assert_eq!(
            (g.state(), g.said().len(), clicked()),
            (BotState::Idle, 0, vec![])
        );
    });
}

/// Right before the click everything is checked once more, on the client's own
/// state.
#[test]
fn a_click_that_is_not_right_any_more_is_refused() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    case(|g| async move {
        g.open(5, "Trades", &shop()).await;
        let visit = NpcVisit {
            bot: g.bot.clone(),
            state: g.state.clone(),
            generation: 0,
            opened: 0,
        };
        let click = |slot, tag: &str, count| {
            let click = Click {
                slot,
                tag: tag.into(),
                count,
                coins: 1,
            };
            visit.click(&click, None).unwrap_err()
        };
        // A trade that shows the very good, the window's buttons, no slot at all.
        for slot in [10, 37, 48, 49, 53, 90] {
            assert!(click(slot, FISH, 64).contains("not our own"), "{slot}");
        }
        // The stack has changed, moved, or is the auction side's.
        assert!(click(60, FISH, 63).contains("instead of"));
        assert!(click(62, FISH, 64).contains("empty"));
        assert!(click(71, FISH, 64).contains("instead of"));
        assert!(click(55, FISH, 1).contains("instead of"));
        // The window isn't the one the bot knows of.
        *g.state.last_window_id.write() = 4;
        assert!(click(60, FISH, 64).contains("window 5 is open"));
        *g.state.last_window_id.write() = 5;
        g.fill(
            5,
            &with(
                shop(),
                49,
                json!({"count": 1, "displayName": "Sell Inventory"}),
            ),
        )
        .await;
        assert!(click(60, FISH, 64).contains("Sell Inventory"));
        assert_eq!(clicked(), []);
        g.fill(5, &shop()).await;
        let right = Click {
            slot: 60,
            tag: FISH.into(),
            count: 64,
            coins: 64_000,
        };
        assert_eq!(visit.click(&right, None), Ok(()));
        // It lies on the cursor until the server answers.
        assert!(visit.window_refusal().unwrap().contains("cursor"));
        assert_eq!(clicked(), [(5, 60)]);
    });
}

#[test]
fn an_answer_that_is_not_right_ends_the_visit() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    // No line at all. Whether it was sold is counted later.
    case(|g| async move {
        first_click(&g).await;
        stopped(&g, "no line came").await;
        assert!(npc::told().1);
        assert_eq!(clicked().len(), 1);
    });
    // Another price than listed for a good that is new: only that one is out.
    case(|g| async move {
        first_click(&g).await;
        g.chat("You sold Npc Visit Fish x64 for 64 Coins!").await;
        g.fill(5, &sold(&shop(), 60)).await;
        over(&g).await;
        assert_eq!(npc::told(), (64, false, None));
        assert!(npc::is_out(FISH) && npc::sold(FISH).is_none() && npc::sold(CLAW) == Some(0));
        assert_eq!(clicked().len(), 1);
    });
    // Something else went.
    case(|g| async move {
        first_click(&g).await;
        g.chat("You sold Hyperion for 1,000 Coins!").await;
        stopped(&g, "something else was sold").await;
        assert_eq!(clicked().len(), 1);
    });
    // The right line, and a moment later one for a thing nobody chose.
    case(|g| async move {
        first_click(&g).await;
        g.chat(PAID).await;
        wait(200).await;
        g.chat("You sold Hyperion for 1,000 Coins!").await;
        g.fill(5, &sold(&shop(), 60)).await;
        stopped(&g, "something else was sold").await;
        assert_eq!((clicked().len(), npc::told().0), (1, 64_000));
    });
    // The same once the slot is empty, in the pause before the next click.
    case(|g| async move {
        first_click(&g).await;
        g.chat(PAID).await;
        g.fill(5, &sold(&shop(), 60)).await;
        wait(100).await;
        g.chat("You sold Hyperion for 1,000 Coins!").await;
        stopped(&g, "something else was sold").await;
        assert_eq!(clicked().len(), 1);
    });
    // The day's limit of Hypixel.
    case(|g| async move {
        first_click(&g).await;
        g.chat("You've reached the daily limit of coins you may earn from NPC shops.")
            .await;
        stopped(&g, "daily limit").await;
        assert_eq!((clicked().len(), npc::told().0), (1, 0));
    });
    // Paid, but the stack stays where it is.
    case(|g| async move {
        first_click(&g).await;
        g.chat(PAID).await;
        stopped(&g, "not empty").await;
        assert_eq!((clicked().len(), npc::told().0), (1, 64_000));
    });
    // Paid, and then a menu nobody knows.
    case(|g| async move {
        first_click(&g).await;
        g.open(6, "Confirm", &sold(&shop(), 60)).await;
        g.chat(PAID).await;
        stopped(&g, "the open window is \"Confirm\"").await;
        assert_eq!((clicked().len(), npc::told().0), (1, 64_000));
        assert!(!npc::told().1, "the second click was taken back");
    });
}

#[test]
fn an_auction_buy_goes_first() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    // Not while the window may still open.
    case(|g| async move {
        command(&g).await;
        g.flip_comes();
        wait(500).await;
        assert_eq!(g.state(), BotState::SellingToNpc);
        g.open(5, "Trades", &shop()).await;
        over(&g).await;
        assert_eq!((clicked(), npc::told()), (vec![], (0, false, None)));
    });
    // The visit closes the window itself.
    case(|g| async move {
        looking(&g).await;
        g.flip_comes();
        g.until("the end", || !npc::visiting()).await;
        assert_eq!(
            (g.state(), g.menu_and_clicks().0),
            (BotState::Idle, Some(0))
        );
        assert_eq!((clicked(), npc::sold(FISH)), (vec![], Some(0)));
    });
    // After a click its answer gets half a second. The late line still counts.
    case(|g| async move {
        first_click(&g).await;
        let clicked_at = Instant::now();
        g.flip_comes();
        g.until("the end", || !npc::visiting()).await;
        assert!((400..2_000).contains(&clicked_at.elapsed().as_millis()));
        assert_eq!(
            (g.state(), g.menu_and_clicks().0),
            (BotState::Idle, Some(0))
        );
        g.chat(PAID).await;
        assert_eq!(
            (npc::told(), npc::sold(FISH)),
            ((64_000, false, None), Some(64))
        );
        assert_eq!(clicked().len(), 1);
    });
}

#[test]
fn a_visit_that_lost_the_bot_clicks_no_more() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    // After a queue timeout, for example.
    case(|g| async move {
        looking(&g).await;
        g.state.command_generation.fetch_add(1, Ordering::SeqCst);
        *g.state.bot_state.write() = BotState::Purchasing;
        g.until("the end", || !npc::visiting()).await;
        // The bot and its window belong to the other one.
        assert_eq!(
            (g.state(), g.menu_and_clicks().0, clicked()),
            (BotState::Purchasing, Some(5), vec![])
        );
    });
    case(|g| async move {
        first_click(&g).await;
        g.receive(Packet::StartConfiguration(ClientboundStartConfiguration))
            .await;
        g.until("the end", || !npc::visiting()).await;
        assert_eq!(
            (g.state(), clicked().len(), npc::told().2),
            (BotState::Idle, 1, None)
        );
        assert!(npc::told().1, "counted after the login");
    });
    // A rest break.
    case(|g| async move {
        looking(&g).await;
        g.state.disconnect_requested.store(true, Ordering::Release);
        g.until("the end", || !npc::visiting()).await;
        assert_eq!(
            (g.state(), clicked(), npc::told().2),
            (BotState::Idle, vec![], None)
        );
    });
}

/// Without a line the inventory tells what a click did: not the one from before it.
#[test]
fn a_click_without_an_answer_is_counted_in_a_new_inventory() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    let count = |g: &Game| {
        let inventory = g.state.cached_inventory_json.read().clone();
        npc::settled_by(inventory.as_deref(), 11);
        (npc::told().0, npc::told().1)
    };
    // No answer at all, not even another slot: nothing was sold.
    case(|g| async move {
        first_click(&g).await;
        stopped(&g, "no line came").await;
        assert_eq!(count(&g), (0, false));
    });
    // Kicked right after the click.
    case(|g| async move {
        first_click(&g).await;
        g.receive(Packet::StartConfiguration(ClientboundStartConfiguration))
            .await;
        g.until("the end", || !npc::visiting()).await;
        assert_eq!(count(&g), (0, true), "nobody knows yet");
        // Back in the game, the stack is gone.
        g.bot
            .ecs
            .write()
            .entity_mut(g.bot.entity)
            .insert(azalea::entity::inventory::Inventory::default());
        let mut slots = vec![json!({"empty": true}); 46];
        // As before the click, the auction side's fish too.
        slots[10] = shop()["slots"][55].clone();
        slots[16] = good(FISH, "Npc Visit Fish", 36);
        slots[44] =
            json!({"count": 1, "displayName": "SkyBlock Menu (Click)", "tag": "SKYBLOCK_MENU"});
        g.fill(0, &json!({ "slots": slots })).await;
        wait(100).await;
        assert_eq!(count(&g), (64_000, false));
    });
}

/// "Sell Inventory Now" takes no goods out.
#[test]
fn the_whole_inventory_is_not_sold_while_goods_wait() {
    let _one_at_a_time = ORDER_CLICK_TESTS.lock();
    case(|g| async move {
        g.run(CommandType::SellInventoryBz);
        wait(300).await;
        assert_eq!((g.state(), g.said().len()), (BotState::Idle, 0));
    });
}
