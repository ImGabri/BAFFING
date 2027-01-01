//! The clicks that buy enchanted books on the bazaar's "Instant Buy" page and
//! combine them on the anvil (`/av`). What is bought and when: src/book_combine.rs,
//! what a page must show for a click: src/book_pages.rs. A part of the client,
//! whose click helpers are private.
//!
//! Every click goes the same way: pause like a player, take one look at the open
//! window, decide by that look alone, and send the click under the lock that also
//! checks that the window is still the same ([`BookVisit::press`]). Then nothing is
//! clicked until the click has proved itself; without a proof the visit takes our
//! books out of the anvil, closes the window and ends. A server that says nothing at
//! all gets no further click, not even that one ([`silent`]).
//!
//! An AH buy comes first everywhere, except while a book lies in the anvil: then the
//! visit finishes, which takes a few seconds.

use super::*;
use crate::book_combine::{self as books, End, Page as Which, Plan};
use crate::book_pages::{self as pages, Cell, Move, Pair, Press, Progress, View};
use azalea::entity::inventory::Inventory;
use azalea_client::inventory::ClickPrediction;
use azalea_inventory::ItemStack;
use std::sync::atomic::AtomicU64;
use std::time::Duration;
use tokio::time::Instant;

#[cfg(test)]
#[path = "book_visit_tests.rs"]
mod tests;

/// Longest a click waits for its proof. The answers of the bazaar took 0.2 s.
const PROOF_MAX: Duration = Duration::from_secs(5);
/// A move of a book stands when the server still speaks this long after the click and
/// hasn't taken it back: like vanilla, it need not repeat what the client foretold.
const UNCHALLENGED: Duration = Duration::from_millis(1_500);
/// After this long without a word the connection is dead or the server hangs, as on
/// 2026-12-27 from 16:44:51 to 16:45:58. A vanilla server sends the time every second.
/// That Hypixel does is assumed: the log says how long its pauses are ([`pauses`]).
const SILENT_AFTER: Duration = Duration::from_secs(3);
/// An unread line on "Combine Items" has to stay this long: the slots of a window may
/// come one after the other.
const UNREAD_STAYS: Duration = Duration::from_secs(1);
/// No further purchase starts after this time, so that the visit ends long before
/// the queue's limit of 60 s.
const BUY_FOR: Duration = Duration::from_secs(25);
const SILENT: &str = "the server says nothing any more";
/// Looks that may be out of date by the time of their click.
const MAX_LATE_LOOKS: u32 = 3;
/// A visit of the anvil never needs as many clicks.
const MAX_PRESSES: u32 = 10;

// ── What the server said last ───────────────────────────────────────────────

/// [`mono_ms`] of the last packet of any kind, of the last one that filled slots, and
/// of the one that the cached inventory shows. 0 = none yet.
static HEARD_MS: AtomicU64 = AtomicU64::new(0);
static FILLED_MS: AtomicU64 = AtomicU64::new(0);
static INVENTORY_MS: AtomicU64 = AtomicU64::new(0);
/// The longest time between two packets, and how often it was over [`SILENT_AFTER`].
static PAUSES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Every packet of the server, when the client has applied it.
pub(super) fn heard(packet: &ClientboundGamePacket) {
    let now = mono_ms().max(1);
    let before = HEARD_MS.swap(now, Ordering::SeqCst);
    let pause = now.saturating_sub(before);
    if before > 0 {
        PAUSES[0].fetch_max(pause, Ordering::SeqCst);
    }
    if before > 0 && pause > SILENT_AFTER.as_millis() as u64 {
        PAUSES[1].fetch_add(1, Ordering::SeqCst);
    }
    if matches!(
        packet,
        ClientboundGamePacket::ContainerSetContent(_) | ClientboundGamePacket::ContainerSetSlot(_)
    ) {
        FILLED_MS.store(now, Ordering::SeqCst);
    }
}

/// Read this before the slots, and give it to [`inventory_cached`] afterwards.
pub(super) fn slots_as_of() -> u64 {
    FILLED_MS.load(Ordering::SeqCst)
}

/// The cached inventory now shows the slots of then. It may be built again without a
/// new packet, which makes it no newer.
pub(super) fn inventory_cached(as_of: u64) {
    INVENTORY_MS.store(as_of, Ordering::SeqCst);
}

/// Time since the server's packet that the cached inventory shows.
pub fn inventory_age() -> Option<Duration> {
    let as_of = INVENTORY_MS.load(Ordering::SeqCst);
    (as_of > 0).then(|| Duration::from_millis(mono_ms().saturating_sub(as_of)))
}

/// The pauses between packets since the last call, for the log.
pub fn pauses() -> String {
    let [longest, silences] = [0, 1].map(|i| PAUSES[i].swap(0, Ordering::SeqCst));
    format!(
        "{:.1} s the longest, {silences} over {} s",
        longest as f64 / 1e3,
        SILENT_AFTER.as_secs()
    )
}

/// Whether the server has stopped speaking, or the connection is gone.
pub fn silent() -> bool {
    let heard = HEARD_MS.load(Ordering::SeqCst);
    mono_ms().saturating_sub(heard) > SILENT_AFTER.as_millis() as u64
}

// ── The clicks ──────────────────────────────────────────────────────────────

/// The open window at one moment, as a vanilla client shows it: what the server
/// sent, and on top the moves of the last clicks that it hasn't answered yet.
struct Look {
    id: u8,
    title: String,
    slots: Vec<ItemStack>,
    carried: ItemStack,
    /// Slots that show such a move.
    guessed: Vec<u16>,
}

impl Look {
    fn take(ecs: &bevy_ecs::world::World, entity: bevy_ecs::entity::Entity) -> Option<Self> {
        let inventory = ecs.get::<Inventory>(entity)?;
        let id = u8::try_from(inventory.id).ok().filter(|id| *id != 0)?;
        let prediction = ecs.get::<ClickPrediction>(entity);
        let shown = prediction.map(|p| p.view(inventory));
        let shown = shown.as_ref().unwrap_or(inventory);
        Some(Self {
            id,
            title: menu_title(inventory),
            slots: shown.menu().slots(),
            carried: shown.carried.clone(),
            guessed: prediction
                .map(|p| p.slots.keys().copied().collect())
                .unwrap_or_default(),
        })
    }

    /// Whether a click that was decided by this look still finds the same window. In
    /// the player's own slots only the clicked one has to be exactly the same: the
    /// texts of others change by themselves.
    fn holds(&self, now: &Look, slot: usize) -> bool {
        self.id == now.id
            && self.title == now.title
            && self.carried == now.carried
            && self.slots.get(slot).is_some()
            && self.slots.get(slot) == now.slots.get(slot)
            && same_menu(&now.slots, &self.slots)
    }

    fn view(&self) -> View {
        let own = window_content_slot_count(self.slots.len());
        let (own, bag) = self.slots.split_at(own);
        View {
            title: self.title.clone(),
            own: own.iter().map(cell).collect(),
            bag: bag.iter().map(cell).collect(),
            cursor: cell(&self.carried),
        }
    }
}

fn cell(item: &ItemStack) -> Option<Cell> {
    use azalea_inventory::components::CustomData;
    let data = item.as_present()?;
    let custom = data.component_patch.get::<CustomData>();
    let custom = custom.and_then(|c| serde_json::to_value(&c.nbt).ok());
    Some(Cell {
        name: get_item_display_name_from_slot(item).unwrap_or_default(),
        lore: get_item_lore_from_slot(item),
        id: custom
            .and_then(|c| pages::book_id(&c))
            .or_else(|| extract_skyblock_tag_from_custom_data(data)),
        count: i64::from(data.count),
    })
}

/// A shift-click on `slot`, the way [`write_click_with`] sends a plain one: from the
/// state in `ecs`, under the caller's lock. Only for menus of the chest kind.
fn write_shift_click(
    ecs: &mut bevy_ecs::world::World,
    entity: bevy_ecs::entity::Entity,
    window_id: u8,
    slot: i16,
) -> Result<u32, ClickNotSent> {
    use azalea_client::local_player::WorldHolder;
    use azalea_protocol::packets::game::s_container_click::ServerboundContainerClick;

    match ecs.get::<RawConnection>(entity) {
        None => return Err(ClickNotSent::Unavailable),
        Some(conn) if !raw_game_write_allowed(conn.state, "shift-click") => {
            return Err(ClickNotSent::NotInGame)
        }
        Some(_) => {}
    }
    let index = u16::try_from(slot).map_err(|_| ClickNotSent::Unavailable)?;
    let mut query = ecs.query::<(&Inventory, &mut ClickPrediction)>();
    let Ok((inventory, mut prediction)) = query.get_mut(ecs, entity) else {
        return Err(ClickNotSent::Unavailable);
    };
    let view = prediction.view(inventory);
    if inventory.id != i32::from(window_id)
        || !super::super::vanilla_menu::is_chest_menu(view.menu())
    {
        return Err(ClickNotSent::Unavailable);
    }
    if !click_gate(window_id, slot) {
        return Err(ClickNotSent::Gated);
    }
    let before = view.menu().slots();
    let own = *view.menu().player_slots_range().start();
    let mut after = before.clone();
    super::super::vanilla_menu::chest_shift_click(&mut after, own, usize::from(index));
    let changed = before
        .iter()
        .zip(&after)
        .enumerate()
        .filter(|(_, (old, new))| old != new);
    let changed: Vec<(u16, ItemStack)> = changed
        .map(|(i, (_, new))| (i as u16, new.clone()))
        .collect();
    prediction.slots.extend(changed.iter().cloned());
    prediction.carried = Some(view.carried.clone());
    let state_id = inventory.state_id;

    let Some(world_holder) = ecs.get::<WorldHolder>(entity) else {
        return Err(ClickNotSent::Unavailable);
    };
    let packet = {
        let world = world_holder.shared.read();
        let hashed = |item: &ItemStack| vanilla_stack::hashed_stack(item, &world.registries);
        ServerboundContainerClick {
            container_id: i32::from(window_id),
            state_id,
            slot_num: slot,
            button_num: 0,
            click_type: ClickType::QuickMove,
            changed_slots: changed.iter().map(|(i, item)| (*i, hashed(item))).collect(),
            carried_item: hashed(&view.carried),
        }
    };
    let Some(mut conn) = ecs.get_mut::<RawConnection>(entity) else {
        return Err(ClickNotSent::Unavailable);
    };
    if let Err(e) = conn.write(packet) {
        error!("raw shift-click write failed (window {window_id} slot {slot}): {e}");
    }
    #[cfg(test)]
    CLICKED.with_borrow_mut(|clicks| clicks.push((window_id, slot, Button::Left)));
    Ok(state_id)
}

/// Begin what the engine asked for. The caller has set `BotState::Crafting`.
pub(super) fn start(bot: &Client, state: &BotClientState, id: u64, plan: Plan) {
    let visit = BookVisit {
        bot: bot.clone(),
        state: state.clone(),
        id,
        generation: state.command_generation.load(Ordering::SeqCst),
        opened: WINDOWS_OPENED.load(Ordering::SeqCst),
        started: Instant::now(),
    };
    match &plan {
        Plan::LookAtPrice { name } | Plan::Buy { name, .. } => {
            let term = crate::utils::bazaar_search_term(name, None);
            info!("[Books] Opening the bazaar's pages of {name}");
            send_chat_command(bot, &format!("/bz {term}"));
        }
        Plan::LookAtAnvil | Plan::Combine(_) | Plan::Rescue(_) => {
            info!("[Books] Opening the anvil");
            send_chat_command(bot, "/av");
        }
    }
    tokio::spawn(visit.run(plan));
}

/// One visit of the pages, a task of its own because no window may trigger it:
/// `handle_window_interaction` does nothing in `Crafting`.
struct BookVisit {
    bot: Client,
    state: BotClientState,
    /// Its number in the engine.
    id: u64,
    generation: u64,
    /// [`WINDOWS_OPENED`] right before its command.
    opened: u64,
    started: Instant,
}

impl BookVisit {
    async fn run(self, plan: Plan) {
        let steps = std::panic::AssertUnwindSafe(self.steps(&plan));
        let end = futures::FutureExt::catch_unwind(steps)
            .await
            .unwrap_or_else(|e| End::Odd(format!("panic: {}", crate::utils::panic_text(&*e))));
        self.close().await;
        end_flow(&self.state, BotState::Crafting, self.generation);
        books::visit_over(self.id, end);
    }

    async fn steps(&self, plan: &Plan) -> End {
        let end = match plan {
            Plan::LookAtPrice { name } => self.buy(name, 0).await,
            Plan::Buy { name, want } => self.buy(name, *want).await,
            Plan::LookAtAnvil => self.look_at_anvil().await,
            Plan::Combine(pair) => self.combine(pair).await,
            Plan::Rescue(ours) => self.rescue(ours).await,
        };
        end.err().unwrap_or(End::Fine)
    }

    // ── The bazaar ──────────────────────────────────────────────────────────

    /// Buy `want` books one by one, with 0 only read the page that would sell them.
    async fn buy(&self, name: &str, want: u64) -> Result<(), End> {
        let search = pages::search_title(&crate::utils::bazaar_search_term(name, None));
        let results = |v: &View| {
            if v.title.trim().eq_ignore_ascii_case(&search) {
                pages::search_result(v, name)
            } else {
                Err(format!("\"{}\" opened instead of \"{search}\"", v.title))
            }
        };
        let from = self.click_on(None, "search", results).await?;
        let from = self
            .click_on(Some(from), "product", |v| pages::buy_button(v, name))
            .await?;
        let read = self
            .page(Some(from), "instant-buy", |v| pages::price_of_one(v, name))
            .await;
        if let Ok((_, view, _)) = &read {
            self.keep("instant-buy", view, false);
        }
        if want == 0 {
            let read = match read {
                Ok((_, _, price)) => Ok(format!("{name} for {price:.0} coins")),
                Err(End::Refused(why)) => Err(why),
                Err(end) => return Err(end),
            };
            books::page_read(self.id, Which::Buy, &read);
            return Ok(());
        }
        read?;
        let (mut left, mut late) = (want, 0);
        while left > 0 {
            // The one moment between two purchases.
            self.pause(MENU_READ_PAUSE_MS, true).await?;
            if self.started.elapsed() > BUY_FOR {
                return Err(End::GaveWay);
            }
            let (look, view, price) = self
                .page(None, "instant-buy", |v| pages::price_of_one(v, name))
                .await?;
            books::about_to_buy(self.id, price, &view.bag_books()).await?;
            if let Err(why) = self.press(&look, pages::BUY_SLOT, false) {
                books::not_clicked();
                late += 1;
                if late >= MAX_LATE_LOOKS {
                    return Err(End::NoPage(why));
                }
                continue;
            }
            self.bought(name).await?;
            left -= 1;
        }
        Ok(())
    }

    /// Wait for the book and the bazaar's word on its price.
    async fn bought(&self, name: &str) -> Result<(), End> {
        let clicked = Instant::now();
        loop {
            tokio::time::sleep(FLOW_POLL).await;
            if self.lost() {
                return Err(End::GaveWay);
            }
            if let Some(look) = self.look() {
                let view = look.view();
                // The page comes back after every purchase. Anything else is a
                // question to the player, such as the one about a high price.
                if !view
                    .title
                    .trim()
                    .eq_ignore_ascii_case(&pages::buy_title(name))
                {
                    self.keep("after-buy", &view, true);
                    return Err(End::Odd(format!(
                        "\"{}\" opened after \"Buy only one!\"",
                        view.title
                    )));
                }
                // A page that is still empty has no books in it either.
                let filled = view.bag.iter().any(Option::is_some);
                if filled && books::after_buy(self.id, &view.bag_books()).map_err(End::Odd)? {
                    return Ok(());
                }
            }
            if clicked.elapsed() > PROOF_MAX {
                return Err(match silent() {
                    true => End::NoPage(SILENT.to_string()),
                    false => End::Odd("no answer to \"Buy only one!\"".to_string()),
                });
            }
        }
    }

    /// Click what `button` finds on the page that opens, once. The window's id.
    async fn click_on(
        &self,
        after: Option<u8>,
        what: &str,
        button: impl Fn(&View) -> Result<usize, String>,
    ) -> Result<u8, End> {
        let (_, view, _) = self.page(after, what, &button).await?;
        self.keep(what, &view, false);
        self.pause(MENU_READ_PAUSE_MS, true).await?;
        let (look, _, slot) = self.page(after, what, &button).await?;
        self.press(&look, slot, false).map_err(End::NoPage)?;
        Ok(look.id)
    }

    /// Wait until a window other than `after` shows what `read` looks for.
    async fn page<T>(
        &self,
        after: Option<u8>,
        what: &str,
        read: impl Fn(&View) -> Result<T, String>,
    ) -> Result<(Look, View, T), End> {
        let asked = Instant::now();
        // Not even for an AH buy: a second command over an opening window is how
        // clicks go astray.
        let look = loop {
            if self.lost() {
                return Err(End::GaveWay);
            }
            let opened = WINDOWS_OPENED.load(Ordering::SeqCst) != self.opened;
            if let Some(look) = self.look().filter(|look| opened && Some(look.id) != after) {
                break look;
            }
            if asked.elapsed() > PAGE_OPEN_MAX {
                return Err(End::NoPage(format!("no {what} page")));
            }
            tokio::time::sleep(FLOW_POLL).await;
        };
        let opened = Instant::now();
        let mut look = Some(look);
        loop {
            let Some(look) = look.take().or_else(|| self.look()) else {
                return Err(End::NoPage(format!("the {what} page closed")));
            };
            let view = look.view();
            match read(&view) {
                Ok(found) => return Ok((look, view, found)),
                Err(why) if opened.elapsed() > PAGE_READ_MAX => {
                    self.keep(what, &view, true);
                    return Err(End::Refused(why));
                }
                Err(_) => {}
            }
            tokio::time::sleep(FLOW_POLL).await;
            if self.lost() {
                return Err(End::GaveWay);
            }
        }
    }

    // ── The anvil ───────────────────────────────────────────────────────────

    async fn anvil(&self) -> Result<View, End> {
        let filled = |v: &View| {
            if pages::anvil_filled(v) {
                Ok(())
            } else {
                Err(format!("\"{}\" stays empty", v.title))
            }
        };
        let (_, view, ()) = self.page(None, "anvil", filled).await?;
        self.keep("anvil", &view, false);
        Ok(view)
    }

    async fn look_at_anvil(&self) -> Result<(), End> {
        let view = self.anvil().await?;
        let read = pages::empty_anvil(&view, &books::allowed_lines());
        books::page_read(
            self.id,
            Which::Anvil,
            &read.map(|()| "empty, no costs".to_string()),
        );
        Ok(())
    }

    async fn combine(&self, pair: &Pair) -> Result<(), End> {
        let view = self.anvil().await?;
        if view.bag_books().get(&pair.low).copied().unwrap_or(0) < 2 {
            return Err(End::NoPage(format!("fewer than two {} are here", pair.low)));
        }
        let had = view.bag_books().get(&pair.high).copied().unwrap_or(0);
        let mut done = Progress {
            had,
            ..Progress::default()
        };
        let result = self.combine_steps(pair, &mut done).await;
        // The books that a silent server leaves in the anvil are looked for later.
        if result.is_err() && done.puts > 0 && !self.lost() && !silent() {
            let ours = [pair.low.clone(), pair.high.clone()];
            if let Err(why) = self.take_out(&ours).await {
                warn!("[Books] The anvil may still hold a book: {why:?}");
            }
        }
        result
    }

    async fn combine_steps(&self, pair: &Pair, done: &mut Progress) -> Result<(), End> {
        let allowed = books::allowed_lines();
        let mut late = 0;
        for _ in 0..MAX_PRESSES {
            let free = done.puts == 0;
            self.pause(MENU_READ_PAUSE_MS, free).await?;
            let (since, mut unread) = (Instant::now(), None);
            // The next step, once the window shows what it needs.
            let (look, view, press) = loop {
                let Some(look) = self.look() else {
                    return Err(End::NoPage("the anvil closed".to_string()));
                };
                let view = look.view();
                match pages::next_move(&view, pair, done, &allowed) {
                    Move::Press(press) => break (look, view, press),
                    Move::Done => {
                        self.keep("anvil-done", &view, false);
                        books::after_combine(self.id, &view.bag_books());
                        return Ok(());
                    }
                    Move::Stop(why) => {
                        self.keep("anvil-odd", &view, true);
                        return Err(End::Refused(why));
                    }
                    Move::Unread(why) => {
                        if unread.get_or_insert_with(Instant::now).elapsed() > UNREAD_STAYS {
                            self.keep("anvil-odd", &view, true);
                            return Err(End::Hopeless(why));
                        }
                    }
                    Move::Wait(what) if since.elapsed() > PROOF_MAX => {
                        self.keep("anvil-odd", &view, true);
                        return Err(End::Odd(format!("{what} didn't come")));
                    }
                    Move::Wait(_) => {}
                }
                tokio::time::sleep(FLOW_POLL).await;
                if self.lost() {
                    return Err(End::GaveWay);
                }
            };
            if matches!(press, Press::Put(_) | Press::Combine) && !books::may_combine(self.id) {
                return Err(End::Refused("this pair may not be combined".to_string()));
            }
            if press == Press::Combine {
                self.keep("anvil-full", &view, false);
            }
            let (slot, shift) = press.target();
            if let Err(why) = self.press(&look, slot, shift) {
                late += 1;
                if late >= MAX_LATE_LOOKS {
                    return Err(End::NoPage(why));
                }
                continue;
            }
            done.note(press);
            let proved = self.proof(press, &view).await?;
            // A shift-click on the finished book may do nothing: then it is picked
            // up, see `next_move`.
            if !proved && press != Press::Take {
                if let Some(look) = self.look() {
                    self.keep("anvil-odd", &look.view(), true);
                }
                return Err(End::Odd(format!("no sign that {press:?} did anything")));
            }
        }
        Err(End::Odd("too many clicks in the anvil".to_string()))
    }

    async fn rescue(&self, ours: &[String]) -> Result<(), End> {
        self.anvil().await?;
        self.take_out(ours).await
    }

    /// Bring our books back from the cursor and the anvil. No AH buy ends this.
    async fn take_out(&self, ours: &[String]) -> Result<(), End> {
        let ours: Vec<&str> = ours.iter().map(String::as_str).collect();
        let mut took_back = false;
        for _ in 0..MAX_PRESSES {
            self.pause(MENU_READ_PAUSE_MS, false).await?;
            if silent() {
                return Err(End::NoPage(SILENT.to_string()));
            }
            let Some(look) = self.look() else {
                return Err(End::NoPage("the anvil closed".to_string()));
            };
            let view = look.view();
            let press = match pages::way_back(&view, &ours) {
                // What two books would have made may still be shown.
                Move::Press(Press::Take) if took_back => return Ok(()),
                Move::Press(press) => press,
                Move::Stop(why) | Move::Unread(why) => return Err(End::Refused(why)),
                Move::Done | Move::Wait(_) => return Ok(()),
            };
            let (slot, shift) = press.target();
            took_back |= matches!(press, Press::TakeBack(_));
            if self.press(&look, slot, shift).is_ok() && !self.proof(press, &view).await? {
                return Err(End::Odd(format!("no sign that {press:?} did anything")));
            }
        }
        Err(End::Odd("too many clicks in the anvil".to_string()))
    }

    /// Wait until the window shows what a click was for. False when it never does.
    async fn proof(&self, press: Press, before: &View) -> Result<bool, End> {
        let (clicked, clicked_ms) = (Instant::now(), mono_ms());
        let stands_at = clicked_ms + UNCHALLENGED.as_millis() as u64;
        let slot = press.target().0 as u16;
        loop {
            tokio::time::sleep(FLOW_POLL).await;
            if self.lost() {
                return Err(End::GaveWay);
            }
            let Some(look) = self.look() else {
                return Err(End::NoPage("the anvil closed after a click".to_string()));
            };
            // As long as only the client says so it is no proof. What "Combine
            // Items" does no client can foretell.
            let answered = press == Press::Combine
                || !look.guessed.contains(&slot)
                || HEARD_MS.load(Ordering::SeqCst) >= stands_at;
            if answered && press.proved(before, &look.view()) {
                return Ok(true);
            }
            if clicked.elapsed() >= PROOF_MAX {
                return match silent() {
                    true => Err(End::NoPage(SILENT.to_string())),
                    false => Ok(false),
                };
            }
        }
    }

    // ── Shared ──────────────────────────────────────────────────────────────

    fn look(&self) -> Option<Look> {
        Look::take(&self.bot.ecs.read(), self.bot.entity)
    }

    /// Send the click that was decided by `look`, unless the window differs from it
    /// at this very moment.
    fn press(&self, look: &Look, slot: usize, shift: bool) -> Result<(), String> {
        let number = i16::try_from(slot).map_err(|e| e.to_string())?;
        if silent() {
            return Err(SILENT.to_string());
        }
        let mut ecs = self.bot.ecs.write();
        let now = Look::take(&ecs, self.bot.entity).ok_or("no window is open")?;
        if !look.holds(&now, slot) {
            return Err(format!("\"{}\" changed since it was read", look.title));
        }
        let result = if shift {
            write_shift_click(&mut ecs, self.bot.entity, look.id, number)
        } else {
            write_click_with(&mut ecs, self.bot.entity, look.id, number, Button::Left)
        };
        drop(ecs);
        report_click(look.id, number, result)
            .then_some(())
            .ok_or(CLICK_NOT_SENT.to_string())
    }

    /// Wait like a player who reads. `gives_way`: end for an AH buy.
    async fn pause(&self, median_ms: u64, gives_way: bool) -> Result<(), End> {
        let until = Instant::now() + human_pause(median_ms);
        loop {
            if self.lost() || (gives_way && ah_buy_pending(&self.state)) {
                return Err(End::GaveWay);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            tokio::time::sleep(left.min(FLOW_POLL)).await;
        }
    }

    /// Whether the bot is no longer this visit's, or no longer in the game.
    fn lost(&self) -> bool {
        let now_state = *self.state.bot_state.read();
        let now_generation = self.state.command_generation.load(Ordering::SeqCst);
        !flow_owns_bot(
            now_state,
            BotState::Crafting,
            (now_generation, self.generation),
        ) || self.state.disconnect_requested.load(Ordering::Acquire)
            || open_menu_id(&self.bot).is_none()
    }

    /// Close the window that the visit left, if it still is the bot's.
    async fn close(&self) {
        if !ah_buy_pending(&self.state) {
            tokio::time::sleep(human_pause(MENU_READ_PAUSE_MS / 2)).await;
        }
        if self.lost() {
            return;
        }
        let tracked = self.state.handlers.current_window_id();
        if let Some(id) = tracked.filter(|id| open_menu_id(&self.bot) == Some(i32::from(*id))) {
            send_raw_close(&self.bot, id, &self.state.handlers);
        }
    }

    fn keep(&self, what: &str, view: &View, odd: bool) {
        books::keep(what, view, odd);
    }
}
