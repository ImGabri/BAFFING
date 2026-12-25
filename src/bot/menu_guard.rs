//! What a menu must show before the bot clicks in it.
//!
//! The 30-day Watchdog ban of 2026-12-01 followed a click into a window that
//! never opened. A [`MenuStep`] names the exact menu, slot and item of one
//! click; [`MenuStep::refusal`] compares it with what the client has open.
//! `client.rs` does that and sends the click under one lock on the client's
//! state, so nothing can open, close or change in between. Anything that does
//! not match means no click.
//!
//! Only pure functions live here.

/// The menu the client has open right now.
pub struct MenuView<'a> {
    /// 0 = no container open.
    pub window_id: i32,
    pub title: &'a str,
    /// Slots of the container itself, without the player's 36.
    pub container_slots: usize,
    /// Nothing is on the cursor.
    pub cursor_empty: bool,
    /// Name and lore of the item in the slot to be clicked, colour codes removed.
    pub item: Option<(&'a str, &'a [String])>,
}

/// One click, and the menu it belongs to.
#[derive(Debug, Clone, Copy)]
pub struct MenuStep<'a> {
    /// The whole window title.
    pub title: &'a str,
    pub container_slots: usize,
    pub slot: i16,
    /// The whole name of the item in the slot.
    pub item: &'a str,
    /// Lore that has to be there, "" for none.
    pub lore_needs: &'a str,
    /// Lore that forbids the click: locked, missing ingredients, no room.
    pub lore_forbids: &'a [&'a str],
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn mentions(lore: &[String], text: &str) -> bool {
    let text = text.to_lowercase();
    lore.iter().any(|line| line.to_lowercase().contains(&text))
}

impl MenuStep<'_> {
    /// Why the click must not go out, None when everything matches.
    pub fn refusal(&self, view: &MenuView) -> Option<String> {
        if view.window_id == 0 {
            return Some(format!("no menu is open, expected \"{}\"", self.title));
        }
        if !same(view.title, self.title) {
            return Some(format!("\"{}\" is open, expected \"{}\"", view.title, self.title));
        }
        if view.container_slots != self.container_slots {
            return Some(format!(
                "\"{}\" has {} slots, expected {}",
                self.title, view.container_slots, self.container_slots
            ));
        }
        if self.slot < 0 || self.slot as usize >= view.container_slots {
            return Some(format!("slot {} is not part of \"{}\"", self.slot, self.title));
        }
        if !view.cursor_empty {
            return Some("an item is on the cursor".to_string());
        }
        // Also covers a menu whose items have not arrived yet.
        let Some((name, lore)) = view.item else {
            return Some(format!("slot {} is empty, expected \"{}\"", self.slot, self.item));
        };
        if !same(name, self.item) {
            return Some(format!("slot {} holds \"{}\", expected \"{}\"", self.slot, name, self.item));
        }
        if let Some(bad) = self.lore_forbids.iter().find(|text| mentions(lore, text)) {
            return Some(format!("\"{}\" says \"{}\"", self.item, bad));
        }
        if !self.lore_needs.is_empty() && !mentions(lore, self.lore_needs) {
            return Some(format!("\"{}\" does not say \"{}\"", self.item, self.lore_needs));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: MenuStep = MenuStep {
        title: "Test Recipe",
        container_slots: 54,
        slot: 32,
        item: "Supercraft",
        lore_needs: "click to craft",
        lore_forbids: &["missing", "not unlocked"],
    };

    fn refusal(change: impl Fn(&mut MenuView)) -> Option<String> {
        let lore = vec!["Uses your items.".to_string(), "Click to craft!".to_string()];
        let mut view = MenuView {
            window_id: 7,
            title: "Test Recipe",
            container_slots: 54,
            cursor_empty: true,
            item: Some(("Supercraft", &lore)),
        };
        change(&mut view);
        STEP.refusal(&view)
    }

    #[test]
    fn a_click_goes_out_only_into_the_menu_it_was_meant_for() {
        assert_eq!(refusal(|_| {}), None);
        let why = |change: fn(&mut MenuView)| refusal(change).expect("must be refused");
        assert!(why(|v| v.window_id = 0).contains("no menu is open"));
        assert!(why(|v| v.title = "BIN Auction View").contains("is open, expected"));
        // A longer title is another menu.
        assert!(why(|v| v.title = "Test Recipe (2/2)").contains("is open, expected"));
        assert!(why(|v| v.container_slots = 27).contains("27 slots"));
        assert!(why(|v| v.cursor_empty = false).contains("cursor"));
    }

    #[test]
    fn the_button_must_be_there_and_ready() {
        // Items not loaded yet.
        assert!(refusal(|v| v.item = None).unwrap().contains("is empty"));
        assert!(refusal(|v| v.item = Some(("Close", &[]))).unwrap().contains("holds \"Close\""));
        assert!(refusal(|v| v.item = Some(("Supercraft", &[]))).unwrap().contains("does not say"));
        let locked = vec!["Click to craft!".to_string(), "Recipe NOT UNLOCKED".to_string()];
        let view = MenuView {
            window_id: 7,
            title: "Test Recipe",
            container_slots: 54,
            cursor_empty: true,
            item: Some(("Supercraft", &locked)),
        };
        assert!(STEP.refusal(&view).unwrap().contains("not unlocked"));
    }

    #[test]
    fn a_slot_outside_the_menu_is_refused() {
        for slot in [-1, 54, 60] {
            let step = MenuStep { slot, ..STEP };
            let view = MenuView {
                window_id: 7,
                title: "Test Recipe",
                container_slots: 54,
                cursor_empty: true,
                item: Some(("Supercraft", &[])),
            };
            assert!(step.refusal(&view).unwrap().contains("not part of"));
        }
    }
}
