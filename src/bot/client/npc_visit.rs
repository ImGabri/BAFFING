//! One visit of the window that `/trades` opens, to sell goods to the NPC (what,
//! how much and the books: `src/npc_sell.rs`). A part of the client, whose click
//! helpers are private.
//!
//! The visit is a task of its own, because no window may trigger it:
//! `handle_window_interaction` does nothing in `SellingToNpc`. Only
//! [`NpcVisit::click`] clicks, and only on a stack in the player's own slots. Slots
//! 0 to 53 belong to the window, a click there would trade.
//!
//! An AH buy takes over between two clicks. The leftover-window closer or the
//! next command shuts the window.

use super::*;
use crate::npc_sell::{self, Answer, Click, Stack, VisitEnd, WindowView};
use std::time::Duration;
use tokio::time::Instant;

#[cfg(test)]
#[path = "npc_visit_tests.rs"]
mod tests;

/// No new click after this, the next visit goes on.
const CLICKS_MAX: Duration = Duration::from_secs(10);
/// Longest wait for Hypixel's line after a click, and then for the stack to go.
const LINE_MAX: Duration = Duration::from_secs(3);
const EMPTY_MAX: Duration = Duration::from_millis(1_500);
const POLL: Duration = Duration::from_millis(50);
/// Median time between a sale and the click on the next stack.
const NEXT_STACK_MS: u64 = 550;

pub(super) struct NpcVisit {
    bot: Client,
    state: BotClientState,
    generation: u64,
    /// [`WINDOWS_OPENED`] right before the command went out.
    opened: u64,
}

/// The command [`crate::types::CommandType::NpcSell`].
pub(super) fn begin(bot: &Client, state: &BotClientState) {
    // With a menu open ours may not come, and no other may be taken for it.
    if open_menu_id(bot) != Some(0) {
        npc_sell::not_begun();
        return;
    }
    if !npc_sell::permit() {
        return;
    }
    let visit = NpcVisit {
        bot: bot.clone(),
        state: state.clone(),
        generation: state.command_generation.load(Ordering::SeqCst),
        opened: WINDOWS_OPENED.load(Ordering::SeqCst),
    };
    *state.bot_state.write() = BotState::SellingToNpc;
    info!("[NpcSell] Opening /trades");
    send_chat_command(bot, "/trades");
    tokio::spawn(visit.run());
}

impl NpcVisit {
    async fn run(self) {
        let steps = std::panic::AssertUnwindSafe(self.steps());
        let end = futures::FutureExt::catch_unwind(steps)
            .await
            .unwrap_or_else(|e| {
                VisitEnd::Refused(format!(
                    "panic in the window: {}",
                    crate::utils::panic_text(&*e)
                ))
            });
        // The sellers read this copy, and it doesn't follow an open window.
        self.read_inventory();
        npc_sell::visit_over(end);
        end_flow(&self.state, BotState::SellingToNpc, self.generation);
    }

    /// Read the inventory again for the rest of the bot. That panics when the
    /// connection drops at this very moment, and the visit still has to end.
    fn read_inventory(&self) {
        let read = || rebuild_cached_inventory_json(&self.bot, &self.state);
        if open_menu_id(&self.bot).is_none()
            || std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).is_err()
        {
            npc_sell::note_inventory_old();
        }
    }

    async fn steps(&self) -> VisitEnd {
        // Not even for an AH buy: a second command over an opening window is
        // how clicks go astray.
        let deadline = Instant::now() + PAGE_OPEN_MAX;
        while WINDOWS_OPENED.load(Ordering::SeqCst) == self.opened
            || open_window(&self.bot).is_none()
        {
            if self.lost() {
                return VisitEnd::GaveWay;
            }
            if Instant::now() >= deadline {
                return VisitEnd::NoWindow;
            }
            tokio::time::sleep(FLOW_POLL).await;
        }

        // Its items come a moment later. Another window never gets right.
        let deadline = Instant::now() + PAGE_READ_MAX;
        while let Some(why) = self.window_refusal() {
            if self.gives_way() {
                return VisitEnd::GaveWay;
            }
            if Instant::now() >= deadline {
                return VisitEnd::Refused(why);
            }
            tokio::time::sleep(FLOW_POLL).await;
        }

        // A player looks at the window first.
        let look = crate::stealth::lognormal_clamped(1.3, 0.35, 0.8, 2.6);
        if self.pause(Duration::from_secs_f64(look)).await {
            return VisitEnd::GaveWay;
        }
        let begun = Instant::now();
        while begun.elapsed() < CLICKS_MAX {
            let stacks = self.stacks();
            let Some(click) = npc_sell::next_click(&stacks) else {
                break;
            };
            match self.sell(&click, units(&stacks, &click.tag)).await {
                Ok(true) => {}
                Ok(false) => break,
                Err(end) => return end,
            }
            if self.pause(human_pause(NEXT_STACK_MS)).await {
                return VisitEnd::GaveWay;
            }
            if let Err(end) = surprise() {
                return end;
            }
        }
        VisitEnd::Done
    }

    /// Sell one stack. True when it was paid as listed and the next may follow.
    async fn sell(&self, click: &Click, before: u64) -> std::result::Result<bool, VisitEnd> {
        let sold = npc_sell::last_sold();
        if let Err(why) = npc_sell::about_to_click(click, before).await {
            return Err(VisitEnd::Refused(why));
        }
        let gone = self.gives_way();
        let sent = if gone {
            Err(String::new())
        } else if let Some(why) = npc_sell::stopped() {
            Err(why)
        } else {
            self.click(click, sold.as_deref())
        };
        if let Err(why) = sent {
            npc_sell::not_clicked();
            // Lost at this very moment: the window is not ours to judge.
            return Err(if gone || self.gives_way() {
                VisitEnd::GaveWay
            } else {
                VisitEnd::Refused(why)
            });
        }

        // From here on the click is on record: whatever ends the visit, a late
        // line or the count of the inventory settles it.
        let clicked = Instant::now();
        let paid = loop {
            tokio::time::sleep(POLL).await;
            surprise()?;
            match npc_sell::answer() {
                Answer::Paid => break true,
                Answer::GoodOut => break false,
                Answer::None => {}
            }
            if clicked.elapsed().as_millis() as u64 >= ORDER_CLICK_SETTLE_MAX_MS && self.gives_way()
            {
                return Err(VisitEnd::GaveWay);
            }
            if self.lost() {
                return Err(VisitEnd::GaveWay);
            }
            if clicked.elapsed() >= LINE_MAX {
                let why = format!("no line came for {} x{}", click.tag, click.count);
                return Err(VisitEnd::Refused(why));
            }
        };

        // The server's own word that the stack has left the slot.
        let sold_at = Instant::now();
        while open_window(&self.bot)
            .is_none_or(|w| w.slots.get(click.slot).is_none_or(|i| i.is_present()))
            || !predicted_cursor_empty(&self.bot)
        {
            // One click can bring a second line, too.
            surprise()?;
            if self.gives_way() {
                return Err(VisitEnd::GaveWay);
            }
            if sold_at.elapsed() >= EMPTY_MAX {
                return Err(VisitEnd::Refused(format!(
                    "slot {} is not empty after the sale",
                    click.slot
                )));
            }
            tokio::time::sleep(POLL).await;
        }
        self.read_inventory();
        if let Some(button) = open_window(&self.bot)
            .as_ref()
            .and_then(|w| w.slots.get(npc_sell::BUTTON_SLOT))
        {
            let name = get_item_display_name_from_slot(button).unwrap_or_default();
            npc_sell::show_button(&name, &get_item_lore_from_slot(button));
        }
        Ok(paid)
    }

    /// The only click: a plain left click on the chosen stack. Window and stack are
    /// checked under the same lock on the client's state that sends it.
    fn click(&self, click: &Click, sold: Option<&str>) -> std::result::Result<(), String> {
        let window_id = *self.state.last_window_id.read();
        let mut ecs = self.bot.ecs.write();
        let refusal = match ecs.get::<azalea::entity::inventory::Inventory>(self.bot.entity) {
            None => Some("the client has no inventory".to_string()),
            Some(inventory) if inventory.id != i32::from(window_id) || window_id == 0 => {
                Some(format!("window {} is open, not {window_id}", inventory.id))
            }
            Some(inventory) => {
                let slots = inventory.menu().slots();
                let cursor_empty = !inventory.carried.is_present();
                let there = slots
                    .get(click.slot)
                    .and_then(|item| own_stack(click.slot, item));
                shop_refusal(&menu_title(inventory), &slots, cursor_empty, sold)
                    .or_else(|| npc_sell::stack_refusal(click, there.as_ref()))
            }
        };
        if let Some(why) = refusal {
            return Err(why);
        }
        let slot = click.slot as i16;
        let result = write_click_with(&mut ecs, self.bot.entity, window_id, slot, Button::Left);
        drop(ecs);
        if report_click(window_id, slot, result) {
            Ok(())
        } else {
            Err(CLICK_NOT_SENT.to_string())
        }
    }

    fn window_refusal(&self) -> Option<String> {
        let Some(window) = open_window(&self.bot) else {
            return Some("the window closed".to_string());
        };
        let cursor_empty = predicted_cursor_empty(&self.bot);
        shop_refusal(
            &window.title,
            &window.slots,
            cursor_empty,
            npc_sell::last_sold().as_deref(),
        )
    }

    /// What lies in the player's own slots of the window.
    fn stacks(&self) -> Vec<Stack> {
        let slots = open_window(&self.bot).map(|w| w.slots).unwrap_or_default();
        let own = slots.iter().enumerate().skip(npc_sell::WINDOW_SLOTS);
        own.filter_map(|(slot, item)| own_stack(slot, item))
            .collect()
    }

    /// Wait like a player. True when the visit has to end.
    async fn pause(&self, time: Duration) -> bool {
        let until = Instant::now() + time;
        loop {
            if self.gives_way() {
                return true;
            }
            let now = Instant::now();
            if now >= until {
                return false;
            }
            tokio::time::sleep_until(until.min(now + FLOW_POLL)).await;
        }
    }

    /// Whether the bot is no longer this visit's, or no longer in the game.
    fn lost(&self) -> bool {
        let now_state = *self.state.bot_state.read();
        let now_generation = self.state.command_generation.load(Ordering::SeqCst);
        !flow_owns_bot(
            now_state,
            BotState::SellingToNpc,
            (now_generation, self.generation),
        ) || self.state.disconnect_requested.load(Ordering::Acquire)
            || open_menu_id(&self.bot).is_none()
    }

    /// Whether to end here. For an AH buy the window is closed at once, if the
    /// client still has it open.
    fn gives_way(&self) -> bool {
        if self.lost() {
            return true;
        }
        if !ah_buy_pending(&self.state) {
            return false;
        }
        let tracked = self.state.handlers.current_window_id();
        if let Some(id) = tracked.filter(|id| open_menu_id(&self.bot) == Some(i32::from(*id))) {
            send_raw_close(&self.bot, id, &self.state.handlers);
        }
        true
    }
}

/// The end of the visit when something came that ends the day, see
/// [`npc_sell::stopped`].
fn surprise() -> std::result::Result<(), VisitEnd> {
    npc_sell::stopped().map_or(Ok(()), |why| Err(VisitEnd::Refused(why)))
}

/// [`npc_sell::window_refusal`] of these slots.
fn shop_refusal(
    title: &str,
    slots: &[azalea_inventory::ItemStack],
    cursor_empty: bool,
    sold: Option<&str>,
) -> Option<String> {
    let button = slots
        .get(npc_sell::BUTTON_SLOT)
        .filter(|item| item.is_present());
    let name = button.map(|i| get_item_display_name_from_slot(i).unwrap_or_default());
    let lore = button.map(get_item_lore_from_slot).unwrap_or_default();
    npc_sell::window_refusal(&WindowView {
        title,
        slots: slots.len(),
        cursor_empty,
        button: name.as_deref().map(|n| (n, lore.as_slice())),
        sold,
    })
}

/// A thing without a product id is never sold, so it isn't listed.
fn own_stack(slot: usize, item: &azalea_inventory::ItemStack) -> Option<Stack> {
    use azalea_inventory::components::CustomData;
    let present = item.as_present()?;
    let tag = extract_skyblock_tag_from_custom_data(present)?;
    let data = present.component_patch.get::<CustomData>()?;
    let data = serde_json::to_value(&data.nbt).ok()?;
    let uuid = crate::listing_guard::uuid_in_custom_data(&data).is_some();
    Some(Stack {
        slot,
        tag,
        count: u64::try_from(item.count()).ok()?,
        uuid,
    })
}

fn units(stacks: &[Stack], tag: &str) -> u64 {
    stacks
        .iter()
        .filter(|s| s.tag == tag)
        .map(|s| s.count)
        .sum()
}
