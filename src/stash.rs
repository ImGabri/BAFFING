//! Fetches goods back out of the game's stash.
//!
//! What doesn't fit into the inventory (a claim, the refund of a cancelled sell
//! offer) goes to the stash. The game then says once a minute "You have 17 items
//! stashed away!", and nothing here ever picked them up: on 2026-12-25 goods
//! worth 53M coins lay there. With room in the inventory the bot now sends
//! `/pickupstash`; `bazaar_cleanup::inventory_lister` puts the goods up for sale.
//!
//! It waits while the goods would fill the inventory, while bazaar goods already
//! hold their share of it (`bazaar_max_inventory_stacks`), during the login
//! cleanup, before a break and in the AH flip window. At most one try per
//! [`RETRY_AFTER`].

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use tracing::{info, warn};

use crate::bazaar_cleanup::{at_stack_cap, free_inventory_slots, is_active, IN_GAME, PRE_BREAK};
use crate::state::CommandQueue;
use crate::types::{CommandPriority, CommandType};

/// The game repeats its reminder every minute while something is stashed; a
/// count older than this is out of date.
const REMINDER_MAX_AGE: Duration = Duration::from_secs(150);
const RETRY_AFTER: Duration = Duration::from_secs(600);
/// Free slots that stay: with 4 or fewer the bot stops claiming AH buys.
const RESERVE: u64 = 5;
/// Inventory slots without the SkyBlock menu.
const USABLE_SLOTS: u64 = 35;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Stash {
    /// Goods that don't stack: one slot each.
    items: u64,
    /// Units of goods that stack.
    materials: u64,
}

#[derive(Default)]
struct Seen {
    items: Option<(u64, Instant)>,
    materials: Option<(u64, Instant)>,
}

static SEEN: Lazy<Mutex<Seen>> = Lazy::new(|| Mutex::new(Seen::default()));

/// "You have 1,324 materials stashed away!" → (1324, true); the flag says
/// whether they are materials.
fn parse_reminder(clean: &str) -> Option<(u64, bool)> {
    let (count, kind) = clean
        .trim()
        .strip_prefix("You have ")?
        .strip_suffix(" stashed away!")?
        .split_once(' ')?;
    let count = count.replace(',', "").parse().ok()?;
    match kind {
        "item" | "items" => Some((count, false)),
        "material" | "materials" => Some((count, true)),
        _ => None,
    }
}

/// Remember what the game's reminder says. `clean` is one chat line without
/// colour codes.
pub fn note_chat(clean: &str) {
    if let Some((count, materials)) = parse_reminder(clean) {
        let mut seen = SEEN.lock();
        let entry = Some((count, Instant::now()));
        if materials {
            seen.materials = entry;
        } else {
            seen.items = entry;
        }
    }
}

fn current(now: Instant) -> Stash {
    let seen = SEEN.lock();
    let fresh = |e: Option<(u64, Instant)>| {
        e.filter(|(_, at)| now.saturating_duration_since(*at) < REMINDER_MAX_AGE)
            .map_or(0, |(n, _)| n)
    };
    Stash { items: fresh(seen.items), materials: fresh(seen.materials) }
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    /// Too little room right now.
    Wait,
    PickUp(&'static str),
    /// Needs more slots than the inventory has.
    TooBig(u64),
}

fn decide(stash: Stash, free_slots: usize) -> Step {
    if stash == Stash::default() {
        return Step::Nothing;
    }
    // Several kinds of material can each leave a stack half full.
    let material_slots = match stash.materials {
        0 => 0,
        n => n.div_ceil(64) + 3.min(n - 1),
    };
    let need = stash.items + material_slots + RESERVE;
    if need > USABLE_SLOTS {
        Step::TooBig(need - RESERVE)
    } else if need > free_slots as u64 {
        Step::Wait
    } else if stash.items > 0 {
        // On 2026-12-25 this brought the materials along too.
        Step::PickUp("/pickupstash item")
    } else {
        Step::PickUp("/pickupstash material")
    }
}

/// Picks the stash up whenever its goods fit. Runs for the whole session.
pub async fn collector(
    queue: CommandQueue,
    inventory: impl Fn() -> Option<String>,
    idle: impl Fn() -> bool,
    in_ah_window: impl Fn() -> bool,
) {
    let mut last_try: Option<Instant> = None;
    let mut warned: Option<Instant> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(20)).await;
        if !IN_GAME.load(Ordering::Relaxed)
            || !crate::bazaar_cleanup::BAZAAR_FLIPS_ON.load(Ordering::Relaxed)
            || PRE_BREAK.load(Ordering::Relaxed)
            || is_active()
            || last_try.is_some_and(|t| t.elapsed() < RETRY_AFTER)
        {
            continue;
        }
        let stash = current(Instant::now());
        if stash == Stash::default() {
            continue;
        }
        let Some(inv) = inventory() else { continue };
        let Some(free) = free_inventory_slots(&inv) else { continue };
        let command = match decide(stash, free) {
            Step::PickUp(command) => command,
            Step::TooBig(need) => {
                if warned.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
                    warn!(
                        "[Stash] {} items and {} materials need about {} slots, more than the inventory has — pick them up by hand with /viewstash",
                        stash.items, stash.materials, need
                    );
                    warned = Some(Instant::now());
                }
                continue;
            }
            Step::Nothing | Step::Wait => continue,
        };
        if at_stack_cap(Some(&inv)).is_some() || in_ah_window() || !idle() || !queue.is_empty() {
            continue;
        }
        info!(
            "[Stash] {} items and {} materials are stashed, {} slots free — picking them up",
            stash.items, stash.materials, free
        );
        queue.enqueue(
            CommandType::SendChat { message: command.to_string() },
            CommandPriority::Normal,
            true,
        );
        last_try = Some(Instant::now());
        *SEEN.lock() = Seen::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_games_own_reminder_counts() {
        assert_eq!(
            parse_reminder("                    You have 17 items stashed away!"),
            Some((17, false))
        );
        assert_eq!(parse_reminder("You have 1 item stashed away!"), Some((1, false)));
        assert_eq!(parse_reminder("You have 1,324 materials stashed away!"), Some((1324, true)));
        assert_eq!(parse_reminder("[MVP+] Bob: You have 17 items stashed away!"), None);
        assert_eq!(parse_reminder("Guild > Bob: You have 9 items stashed away!"), None);
        assert_eq!(parse_reminder("(This totals 4 types of materials stashed!)"), None);
        assert_eq!(parse_reminder("You have 3 pets stashed away!"), None);
    }

    #[test]
    fn picked_up_only_when_everything_fits() {
        let s = |items, materials| Stash { items, materials };
        assert_eq!(decide(s(0, 0), 35), Step::Nothing);
        // 2026-12-25: 17 items and 324 materials went into 32 free slots.
        assert_eq!(decide(s(17, 324), 32), Step::PickUp("/pickupstash item"));
        assert_eq!(decide(s(17, 324), 30), Step::Wait);
        assert_eq!(decide(s(0, 7), 10), Step::PickUp("/pickupstash material"));
        // A single unit needs a single slot.
        assert_eq!(decide(s(0, 1), 6), Step::PickUp("/pickupstash material"));
        assert_eq!(decide(s(0, 1), 5), Step::Wait);
        // Never fits, whatever is sold first.
        assert_eq!(decide(s(40, 0), 35), Step::TooBig(40));
    }
}
