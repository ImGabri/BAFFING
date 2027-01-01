//! [`CraftVisit`] in a game without a network: packets of the server go through
//! azalea and [`event_handler`] like real ones, and what the bot sends is noted.
//! The clocks are real, so each case takes its seconds. `order_flip_tests` and
//! `npc_visit_tests` play in the same [`Game`], `book_visit_tests` too.

use super::*;
use crate::craft_engine::tests as craft;
use crate::craft_page::tests as pages;
use crate::types::{CommandPriority, CommandType, Flip};
use azalea::entity::inventory::Inventory;
use azalea::registry::builtin::{ItemKind, MenuKind};
use azalea_chat::FormattedText;
use azalea_client::inventory::{ClickPrediction, InventoryPlugin};
use azalea_client::local_player::WorldHolder;
use azalea_client::packet::game::{process_packet, SendGamePacketEvent};
use azalea_inventory::components::{CustomData, CustomName, Lore};
use azalea_inventory::ItemStack;
use azalea_protocol::packets::game::{
    c_container_close::ClientboundContainerClose,
    c_container_set_content::ClientboundContainerSetContent, c_open_screen::ClientboundOpenScreen,
    c_start_configuration::ClientboundStartConfiguration, ClientboundGamePacket as Packet,
    ServerboundGamePacket,
};
use azalea_protocol::simdnbt::owned::{BaseNbt, Nbt, NbtCompound, NbtTag};
use bevy_ecs::prelude::On;
use serde_json::Value;
use std::time::Duration;

const GOBBLER: &str = "CATACOMBS_GOBBLER";
const TITLE: &str = "Catacombs Gobbler";
const BAZAAR: &str = "Bazaar ➜ Combat";

pub(super) struct Game {
    pub(super) bot: Client,
    pub(super) state: BotClientState,
    commands: mpsc::UnboundedSender<QueuedCommand>,
    said: Arc<parking_lot::Mutex<Vec<String>>>,
    /// The first line of each sign the bot sent.
    signs: Arc<parking_lot::Mutex<Vec<String>>>,
    /// What the bot told the main program, see [`Game::events`].
    events: parking_lot::Mutex<mpsc::UnboundedReceiver<BotEvent>>,
    /// [`CLICKS_SENT`] when it began.
    clicks: u64,
}

impl Game {
    fn new() -> Self {
        let mut app = bevy_app::App::new();
        app.add_plugins(InventoryPlugin);
        let mut ecs = std::mem::take(app.world_mut());
        let said = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let signs = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let (note, note_sign) = (said.clone(), signs.clone());
        ecs.add_observer(move |sent: On<SendGamePacketEvent>| match &sent.packet {
            ServerboundGamePacket::ChatCommand(chat) => note.lock().push(chat.command.clone()),
            ServerboundGamePacket::SignUpdate(sign) => note_sign.lock().push(sign.lines[0].clone()),
            _ => {}
        });
        let connection = RawConnection::new_networkless(ConnectionProtocol::Game);
        let entity = ecs.spawn((Inventory::default(), ClickPrediction::default(), connection)).id();
        ecs.entity_mut(entity).insert(WorldHolder::new(entity, Default::default()));
        let bot = Client::new(entity, Arc::new(RwLock::new(ecs)));

        let (commands, command_rx) = mpsc::unbounded_channel();
        let (event_tx, events) = mpsc::unbounded_channel();
        let state = BotClientState {
            event_tx,
            command_rx: Arc::new(tokio::sync::Mutex::new(command_rx)),
            command_queue: Arc::new(RwLock::new(Some(CommandQueue::new()))),
            command_processor_started: Arc::new(AtomicBool::new(true)),
            ..BotClientState::default()
        };
        *state.bot_state.write() = BotState::Idle;
        tokio::spawn(command_processor(bot.clone(), state.clone()));
        tokio::spawn(leftover_window_closer(bot.clone(), state.clone()));
        let clicks = CLICKS_SENT.load(Ordering::SeqCst);
        Self {
            bot,
            state,
            commands,
            said,
            signs,
            events: events.into(),
            clicks,
        }
    }

    /// A packet of the server.
    pub(super) async fn receive(&self, packet: Packet) {
        process_packet(&mut self.bot.ecs.write(), self.bot.entity, &packet);
        let event = Event::Packet(Arc::new(packet));
        event_handler(self.bot.clone(), event, self.state.clone()).await.unwrap();
    }

    pub(super) async fn open(&self, container_id: i32, title: &str, page: &Value) {
        self.receive(screen(container_id, title, page)).await;
        self.fill(container_id, page).await;
    }

    pub(super) async fn fill(&self, container_id: i32, page: &Value) {
        self.receive(content(container_id, page)).await;
    }

    /// The queue hands a command to the bot.
    pub(super) fn run(&self, command_type: CommandType) {
        let command = QueuedCommand {
            id: uuid::Uuid::new_v4(),
            priority: CommandPriority::High,
            command_type,
            queued_at: std::time::Instant::now(),
            interruptible: false,
        };
        self.commands.send(command).unwrap();
    }

    /// The visit the engine asked for, up to its chat command.
    async fn visit(&self, click: bool) {
        self.run(CommandType::Supercraft { recipe: GOBBLER.to_string(), click });
        self.until("the command", || self.said() == ["viewrecipe CATACOMBS_GOBBLER"]).await;
        assert_eq!(self.state(), BotState::Crafting);
    }

    /// A visit that is looking at the full page.
    async fn looking(&self) {
        craft::run_job(14);
        self.visit(true).await;
        self.open(5, TITLE, &full()).await;
        wait(300).await;
        assert_eq!((self.state(), self.menu_and_clicks()), (BotState::Crafting, (Some(5), 0)));
    }

    /// The page has proved itself, the click is about to go out.
    async fn proven(&self) {
        self.looking().await;
        self.until("the proof", || craft::told().starts_with("Clicked")).await;
        wait(50).await;
        assert_eq!(self.clicks(), 0);
    }

    async fn clicked(&self) {
        self.looking().await;
        self.until("the click", || self.clicks() == 1).await;
    }

    pub(super) fn flip_comes(&self) {
        let flip = Flip {
            item_name: "Hyperion".into(),
            starting_bid: 1,
            target: 2,
            finder: None,
            profit_perc: None,
            purchase_at_ms: None,
            uuid: None,
            list_at: None,
            received_at: None,
        };
        let queue = self.state.command_queue.read().clone().unwrap();
        queue.enqueue(CommandType::PurchaseAuction { flip }, CommandPriority::Critical, false);
    }

    pub(super) fn said(&self) -> Vec<String> {
        self.bot.ecs.write().flush();
        self.said.lock().clone()
    }

    pub(super) fn signs(&self) -> Vec<String> {
        self.bot.ecs.write().flush();
        self.signs.lock().clone()
    }

    /// The events since the last call.
    pub(super) fn events(&self) -> Vec<BotEvent> {
        let mut events = self.events.lock();
        std::iter::from_fn(|| events.try_recv().ok()).collect()
    }

    fn clicks(&self) -> u64 {
        CLICKS_SENT.load(Ordering::SeqCst) - self.clicks
    }

    pub(super) fn state(&self) -> BotState {
        *self.state.bot_state.read()
    }

    /// The menu the client has open and the clicks so far.
    pub(super) fn menu_and_clicks(&self) -> (Option<i32>, u64) {
        (open_menu_id(&self.bot), self.clicks())
    }

    pub(super) async fn until(&self, what: &str, happened: impl Fn() -> bool) {
        let start = std::time::Instant::now();
        while !happened() {
            assert!(start.elapsed().as_secs() < 20, "no sign of {what}: {}", craft::told());
            wait(10).await;
        }
    }

    /// When the visit is over: what it told the engine.
    async fn end(&self) -> String {
        self.until("the end", || !craft::told().ends_with("runs")).await;
        craft::told()
    }

    /// The visit ended without a click for an AH buy, and shut the page itself.
    async fn gave_way(&self) {
        assert_eq!(self.end().await, "Gather, 0 refused, 0 booked; open true, 0 missed");
        assert_eq!((self.state(), self.menu_and_clicks()), (BotState::Idle, (Some(0), 0)));
    }

    /// Everything is to be sold, and the game asks for a yes in a window whose
    /// items aren't there yet.
    async fn asked_to_confirm(&self) {
        self.run(CommandType::SellInventoryBz);
        self.until("the command", || self.said() == ["bz"]).await;
        self.open(5, BAZAAR, &window(47, "Sell Inventory Now")).await;
        self.until("the first click", || self.clicks() == 1).await;
        self.open(6, "Are you sure?", &window(0, " ")).await;
    }

    pub(super) async fn idle(&self) {
        self.until("the end", || self.state() == BotState::Idle).await;
        self.until("the close", || open_menu_id(&self.bot) == Some(0)).await;
    }

    /// The bot is free and shuts the menu that the visit left.
    pub(super) async fn closes(&self) {
        assert_eq!(self.state(), BotState::Idle);
        self.until("the close", || open_menu_id(&self.bot) == Some(0)).await;
        assert_eq!(self.state.handlers.current_window_id(), None);
    }
}

pub(super) async fn wait(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// A window opens. A page has its slots and the 36 of the player.
pub(super) fn screen(container_id: i32, title: &str, page: &Value) -> Packet {
    let menu_type = match page["slots"].as_array().unwrap().len() {
        72 => MenuKind::Generic9x4,
        _ => MenuKind::Generic9x6,
    };
    let title = title.into();
    Packet::OpenScreen(ClientboundOpenScreen {
        container_id,
        menu_type,
        title,
    })
}

/// What it shows.
pub(super) fn content(container_id: i32, page: &Value) -> Packet {
    Packet::ContainerSetContent(ClientboundContainerSetContent {
        container_id,
        state_id: 1,
        items: page["slots"].as_array().unwrap().iter().map(item).collect(),
        carried_item: ItemStack::Empty,
    })
}

/// A slot of a saved page as the server sends it.
pub(super) fn item(slot: &Value) -> ItemStack {
    if slot["empty"] == true {
        return ItemStack::Empty;
    }
    // Books don't stack.
    let book = slot["enchantments"].as_object();
    let kind = if book.is_some() { ItemKind::EnchantedBook } else { ItemKind::Stone };
    let text = |v: &Value| FormattedText::from(v.as_str().unwrap_or_default());
    let mut item = ItemStack::new(kind, slot["count"].as_i64().unwrap() as i32)
        .with_component::<CustomName>(CustomName { name: text(&slot["displayName"]) });
    if let Some(lore) = slot["lore"].as_array() {
        item = item.with_component::<Lore>(Lore { lines: lore.iter().map(text).collect() });
    }
    if let Some(tag) = slot["tag"].as_str() {
        let mut data = vec![("id".into(), NbtTag::String(tag.into()))];
        if let Some(uuid) = slot["uuid"].as_str() {
            data.push(("uuid".into(), NbtTag::String(uuid.into())));
        }
        if let Some(book) = book {
            let level = |(name, level): (&String, &Value)| {
                (name.as_str().into(), NbtTag::Int(level.as_i64().unwrap() as i32))
            };
            let levels = NbtCompound::from_values(book.iter().map(level).collect());
            data.push(("enchantments".into(), NbtTag::Compound(levels)));
        }
        let data = NbtCompound::from_values(data);
        item = item.with_component::<CustomData>(CustomData { nbt: Nbt::Some(BaseNbt::new("", data)) });
    }
    item
}

/// The Gobbler's page with all parts in the inventory.
fn full() -> Value {
    pages::full(&pages::saved_page(GOBBLER).1)
}

/// A window with one item in it.
fn window(slot: usize, name: &str) -> Value {
    let mut slots = vec![serde_json::json!({"empty": true}); 90];
    slots[slot] = serde_json::json!({"count": 1, "displayName": name});
    serde_json::json!({ "slots": slots })
}

/// The page after the craft.
fn made() -> Value {
    let mut page = pages::saved_page(GOBBLER).1;
    pages::put(&mut page, GOBBLER, 1);
    page
}

/// One case, in a game of its own.
pub(super) fn play<F: std::future::Future<Output = ()>>(case: impl FnOnce(Game) -> F) {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async { case(Game::new()).await });
}

/// Ban class of 2026-12-01 again: whatever comes in between, a permit sends one
/// click at most, only into the page that proved itself, and the bot is free
/// afterwards without an open menu.
#[test]
fn one_visit_sends_one_click() {
    // Clicks and windows are counted for the whole program.
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    play(a_craft);
    play(a_page_that_comes_back_unchanged);
    play(a_buy_before_the_page_opens);
    play(a_buy_during_the_look);
    play(a_buy_right_before_the_click);
    play(a_buy_after_the_click);
    play(a_newer_command);
    play(a_server_switch);
    play(a_server_switch_after_the_click);
    play(a_rest_break);
    play(a_page_that_changes_before_the_click);
    play(a_new_page_before_the_click);
    play(a_page_that_closes_before_the_click);
    play(another_menu_after_the_click);
}

async fn a_craft(g: Game) {
    g.clicked().await;
    // The game shows the page again as a new window.
    g.open(6, TITLE, &made()).await;
    assert_eq!(g.end().await, "Made, 0 refused, 1 booked; open true, 0 missed");
    assert_eq!(g.menu_and_clicks(), (Some(6), 1));
    g.closes().await;
    // The permit is used up.
    g.run(CommandType::Supercraft { recipe: GOBBLER.to_string(), click: true });
    wait(300).await;
    assert_eq!((g.state(), g.said().len(), g.menu_and_clicks()), (BotState::Idle, 1, (Some(0), 1)));
}

async fn a_page_that_comes_back_unchanged(g: Game) {
    g.clicked().await;
    for id in 6..10 {
        g.open(id, TITLE, &full()).await;
        wait(500).await;
    }
    // The next ticks go on counting.
    assert_eq!(g.end().await, "Clicked, 0 refused, 0 booked; open true, 0 missed");
    assert_eq!(g.clicks(), 1);
    g.closes().await;
}

async fn a_buy_before_the_page_opens(g: Game) {
    craft::run_job(14);
    g.visit(true).await;
    g.flip_comes();
    wait(500).await;
    // No /viewauction while the page may still open.
    assert_eq!(g.state(), BotState::Crafting);
    g.open(5, TITLE, &full()).await;
    g.gave_way().await;
}

async fn a_buy_during_the_look(g: Game) {
    g.looking().await;
    g.flip_comes();
    g.gave_way().await;
}

async fn a_buy_right_before_the_click(g: Game) {
    g.proven().await;
    g.flip_comes();
    g.gave_way().await;
}

async fn a_buy_after_the_click(g: Game) {
    g.clicked().await;
    let clicked = std::time::Instant::now();
    g.flip_comes();
    assert_eq!(g.end().await, "Clicked, 0 refused, 0 booked; open true, 0 missed");
    // The answer gets half a second, then the bot is free for the buy.
    assert!((400..3_000).contains(&clicked.elapsed().as_millis()), "{:?}", clicked.elapsed());
    assert_eq!(g.clicks(), 1);
    g.closes().await;
}

/// After a queue timeout, for example.
async fn a_newer_command(g: Game) {
    g.looking().await;
    g.state.command_generation.fetch_add(1, Ordering::SeqCst);
    *g.state.bot_state.write() = BotState::Purchasing;
    assert_eq!(g.end().await, "Gather, 0 refused, 0 booked; open true, 0 missed");
    // The bot and its window belong to the other one.
    assert_eq!((g.state(), g.menu_and_clicks()), (BotState::Purchasing, (Some(5), 0)));
}

async fn a_server_switch(g: Game) {
    g.looking().await;
    g.receive(Packet::StartConfiguration(ClientboundStartConfiguration)).await;
    assert_eq!(g.end().await, "Gather, 0 refused, 0 booked; open true, 0 missed");
    assert_eq!((g.state(), g.menu_and_clicks()), (BotState::Idle, (None, 0)));
}

async fn a_server_switch_after_the_click(g: Game) {
    g.clicked().await;
    g.receive(Packet::StartConfiguration(ClientboundStartConfiguration)).await;
    assert_eq!(g.end().await, "Clicked, 0 refused, 0 booked; open true, 0 missed");
    assert_eq!((g.state(), g.menu_and_clicks()), (BotState::Idle, (None, 1)));
}

async fn a_rest_break(g: Game) {
    g.proven().await;
    g.state.disconnect_requested.store(true, Ordering::Release);
    assert_eq!(g.end().await, "Gather, 0 refused, 0 booked; open true, 0 missed");
    assert_eq!((g.state(), g.clicks()), (BotState::Idle, 0));
}

/// A Gobbler arrives, so the units noted before the click are wrong.
async fn a_page_that_changes_before_the_click(g: Game) {
    g.proven().await;
    let mut page = full();
    pages::put(&mut page, GOBBLER, 1);
    g.fill(5, &page).await;
    assert_eq!(g.end().await, "Gather, 1 refused, 0 booked; open true, 0 missed");
    assert_eq!(g.clicks(), 0);
    g.closes().await;
}

async fn a_new_page_before_the_click(g: Game) {
    g.proven().await;
    g.open(6, TITLE, &full()).await;
    assert_eq!(g.end().await, "Gather, 1 refused, 0 booked; open true, 0 missed");
    assert_eq!(g.clicks(), 0);
    g.closes().await;
}

/// The ban itself: a click now would go into a menu that isn't open.
async fn a_page_that_closes_before_the_click(g: Game) {
    g.proven().await;
    let close = ClientboundContainerClose { container_id: 5 };
    g.receive(Packet::ContainerClose(close)).await;
    assert_eq!(g.end().await, "Gather, 1 refused, 0 booked; open true, 0 missed");
    assert_eq!((g.state(), g.menu_and_clicks()), (BotState::Idle, (Some(0), 0)));
}

/// Nobody knows that menu, so the engine stops until the owner has looked.
async fn another_menu_after_the_click(g: Game) {
    g.clicked().await;
    g.open(6, "Confirm", &full()).await;
    assert_eq!(g.end().await, "halted, Clicked, 0 refused, 0 booked; open true, 0 missed");
    assert_eq!(g.clicks(), 1);
    g.closes().await;
}

/// Nothing but the page is ever clicked, not even with the same button at the
/// same place, and the page is not taken for granted.
#[test]
fn other_windows_are_ignored() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    play(a_late_window_before_the_page);
    play(a_window_over_the_page);
    play(a_menu_the_bot_does_not_know);
    play(a_page_that_never_opens);
    play(a_page_that_stays_empty);
    play(a_locked_recipe);
    play(a_page_read);
    play(selling_everything_with_parts_here);
}

async fn a_late_window_before_the_page(g: Game) {
    craft::run_job(14);
    g.visit(true).await;
    g.open(4, BAZAAR, &full()).await;
    wait(1_000).await;
    assert_eq!((g.state(), g.menu_and_clicks()), (BotState::Crafting, (Some(4), 0)));
    g.open(5, TITLE, &full()).await;
    g.until("the click", || g.clicks() == 1).await;
    g.open(6, TITLE, &made()).await;
    assert_eq!(g.end().await, "Made, 0 refused, 1 booked; open true, 0 missed");
    g.closes().await;
}

async fn a_window_over_the_page(g: Game) {
    g.looking().await;
    g.open(6, BAZAAR, &full()).await;
    assert_eq!(g.end().await, "Gather, 1 refused, 0 booked; open true, 0 missed");
    assert_eq!(g.clicks(), 0);
    g.closes().await;
}

/// It opened just now, so nobody has closed it.
async fn a_menu_the_bot_does_not_know(g: Game) {
    craft::run_job(14);
    let menu_type = MenuKind::Generic9x6;
    let open = ClientboundOpenScreen { container_id: 3, menu_type, title: TITLE.into() };
    process_packet(&mut g.bot.ecs.write(), g.bot.entity, &Packet::OpenScreen(open));
    g.run(CommandType::Supercraft { recipe: GOBBLER.to_string(), click: true });
    assert_eq!(g.end().await, "Gather, 0 refused, 0 booked; open true, 0 missed");
    assert_eq!((g.state(), g.said().len(), g.clicks()), (BotState::Idle, 0, 0));
}

async fn a_page_that_never_opens(g: Game) {
    craft::run_job(14);
    g.visit(true).await;
    assert_eq!(g.end().await, "Gather, 0 refused, 0 booked; open true, 1 missed");
    // It comes after all.
    g.open(5, TITLE, &full()).await;
    g.closes().await;
    assert_eq!(g.clicks(), 0);
}

async fn a_page_that_stays_empty(g: Game) {
    craft::run_job(14);
    g.visit(true).await;
    let mut page = full();
    page["slots"].as_array_mut().unwrap().iter_mut().for_each(|s| *s = serde_json::json!({"empty": true}));
    g.open(5, TITLE, &page).await;
    assert_eq!(g.end().await, "Gather, 0 refused, 0 booked; open true, 1 missed");
    assert_eq!(g.clicks(), 0);
    g.closes().await;
}

async fn a_locked_recipe(g: Game) {
    craft::run_page_read();
    g.visit(false).await;
    craft_engine::observe_chat_line("You haven't unlocked this recipe!");
    assert_eq!(g.end().await, "no job; open false, 0 missed");
    assert_eq!((g.state(), g.menu_and_clicks()), (BotState::Idle, (Some(0), 0)));
}

async fn a_page_read(g: Game) {
    craft::run_page_read();
    g.visit(false).await;
    g.open(5, TITLE, &full()).await;
    assert_eq!(g.end().await, "no job; open true, 0 missed");
    assert_eq!(g.clicks(), 0);
    g.closes().await;
}

/// "Sell Inventory Now" takes no goods out.
async fn selling_everything_with_parts_here(g: Game) {
    craft::run_job(9);
    g.run(CommandType::SellInventoryBz);
    wait(300).await;
    assert_eq!((g.state(), g.said().len()), (BotState::Idle, 0));
}

/// "Sell Inventory Now" is confirmed by its own button only, however late that
/// comes.
#[test]
fn everything_is_sold_with_the_right_button() {
    let _one_at_a_time = tests::ORDER_CLICK_TESTS.lock();
    play(a_button_that_comes_late);
    play(a_window_without_the_button);
}

async fn a_button_that_comes_late(g: Game) {
    g.asked_to_confirm().await;
    wait(700).await;
    g.fill(6, &window(11, "Selling whole inventory")).await;
    g.until("the sale", || g.clicks() == 2).await;
    // The game shows the bazaar again, with another button at the same place.
    g.open(7, BAZAAR, &window(11, "Wood")).await;
    g.idle().await;
    assert_eq!(g.clicks(), 2);
}

async fn a_window_without_the_button(g: Game) {
    g.asked_to_confirm().await;
    g.idle().await;
    assert_eq!(g.clicks(), 1);
}
