//! Hypixel's daily bazaar limit: 15 billion coins of trade per player, counted
//! anew from 0:00 UTC.
//!
//! What counts is putting an order up (buy order or sell offer, a relist
//! again) and every instant buy or sale; cancelling gives nothing back. That
//! is how the SkyHanni mod counts it, Hypixel shows no number. At the limit
//! nothing can be sold either, so buying stops at [`BUY_UNTIL`] and the rest
//! is kept for selling what the bot holds.
//!
//! On 2026-12-25 the bot used 9.4 billion. Own picks can use it up, and then
//! an order that turns much over for little costs a better one later. So a coin
//! of the limit has a [`price`], which the ranking of orders takes off: high
//! while the pace would use the limit up before the day ends, nothing while it
//! would not. In replays of 12-23 to 12-25 that made more than no price at any
//! pace of buying (0.2M an hour at 30 orders an hour, 1.7M at 72), and a fixed
//! 0.005 made less than no price on days that stay under the limit.

use std::time::Instant;

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tracing::info;

/// Coins per day.
pub const DAILY_LIMIT: f64 = 15e9;
/// No new buy orders once this much is used.
const BUY_UNTIL: f64 = 14e9;
/// A log line per this many coins.
const LOG_EVERY: f64 = 1e9;
/// Highest [`price`], and the one before anything is known.
const TOP_PRICE: f64 = 0.007;
const START_PRICE: f64 = 0.003;
/// Coins of trade per hour of play before anything is known.
const START_PACE: f64 = 1e9;
/// How much a price slows the trade: by 30% at 0.005 (replay). The outcome
/// hardly depends on it, 40 and 90 did as well.
const PRICE_BITES: f64 = 60.0;
/// The pace is an average over about this many minutes of play, and the price
/// takes about this many to follow it.
const PACE_MINUTES: f64 = 120.0;
const PRICE_MINUTES: f64 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Used {
    /// Days since 1970 (UTC).
    day: u64,
    coins: f64,
    /// Coins per hour of play lately.
    pace: f64,
    /// See [`price`].
    price: f64,
}

impl Default for Used {
    fn default() -> Self {
        Self {
            day: 0,
            coins: 0.0,
            pace: START_PACE,
            price: START_PRICE,
        }
    }
}

impl Used {
    /// The state on `day`: a new day starts at zero, at the pace of the last.
    fn on(self, day: u64) -> Self {
        if self.day == day {
            self
        } else {
            Self {
                day,
                coins: 0.0,
                ..self
            }
        }
    }

    /// `coins` were traded in the last `minutes` of play, and `hours_left`
    /// hours of play are left today.
    fn step(mut self, coins: f64, minutes: f64, hours_left: f64) -> Self {
        let share = |span: f64| (minutes / span).min(1.0);
        self.pace += (coins * 60.0 / minutes - self.pace) * share(PACE_MINUTES);
        // The pace without a price, and the one that just uses the limit up.
        let free = self.pace / (1.0 - PRICE_BITES * self.price);
        let allowed = (BUY_UNTIL - self.coins).max(0.0) / hours_left.max(0.3);
        let wanted = ((1.0 - allowed / free.max(1.0)) / PRICE_BITES).clamp(0.0, TOP_PRICE);
        self.price += (wanted - self.price) * share(PRICE_MINUTES);
        self
    }
}

struct State {
    used: Used,
    /// Coins since the last [`tick`], and when that was.
    fresh: f64,
    ticked: Option<Instant>,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| {
    let read = std::fs::read_to_string(path()).ok();
    let used: Used = read
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    Mutex::new(State {
        used: Used {
            pace: used.pace.max(0.0),
            price: used.price.clamp(0.0, TOP_PRICE),
            ..used
        },
        fresh: 0.0,
        ticked: None,
    })
});

fn path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("bazaar_limit.json")))
        .unwrap_or_else(|| std::path::PathBuf::from("bazaar_limit.json"))
}

fn today() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400)
}

/// Coins of a chat line that count: "[Bazaar] Buy Order Setup! 38x Glistening
/// Scale for 16,226,152 coins.", "Sell Offer Setup!", "Bought", "Sold".
fn coins_in(line: &str) -> Option<f64> {
    let rest = line.trim().strip_prefix("[Bazaar] ")?;
    let rest = [
        "Buy Order Setup! ",
        "Sell Offer Setup! ",
        "Bought ",
        "Sold ",
    ]
    .iter()
    .find_map(|p| rest.strip_prefix(p))?;
    let (_, coins) = rest.rsplit_once(" for ")?;
    let (number, _) = coins.split_once(" coins")?;
    number
        .replace(',', "")
        .parse()
        .ok()
        .filter(|c: &f64| *c > 0.0)
}

/// Count a chat line (without colour codes) if it is one of ours.
pub fn observe_chat_line(line: &str) {
    let Some(coins) = coins_in(line) else {
        return;
    };
    let (before, now) = {
        let mut state = STATE.lock();
        let before = state.used.on(today());
        state.used = Used {
            coins: before.coins + coins,
            ..before
        };
        state.fresh += coins;
        (before, state.used)
    };
    if (now.coins / LOG_EVERY).floor() > (before.coins / LOG_EVERY).floor() {
        info!(
            "[BzLimit] {:.1}B of Hypixel's {:.0}B coins of bazaar trade used since 0:00 UTC, {:.2}B an hour lately, price {:.4}{}",
            now.coins / 1e9,
            DAILY_LIMIT / 1e9,
            now.pace / 1e9,
            now.price,
            if now.coins >= BUY_UNTIL {
                ": no more buys today, the rest is for selling"
            } else {
                ""
            }
        );
    }
    save(&now);
}

fn save(used: &Used) {
    if let Ok(s) = serde_json::to_string(used) {
        let _ = crate::utils::write_atomic(&path(), s.as_bytes(), false);
    }
}

/// Follow the pace; called about once a minute while the bot trades.
/// `hours_left` = hours of play left before 0:00 UTC.
pub fn tick(hours_left: f64) {
    let now = {
        let mut state = STATE.lock();
        let coins = std::mem::take(&mut state.fresh);
        let last = state.ticked.replace(Instant::now());
        let minutes = last.map_or(0.0, |t| t.elapsed().as_secs_f64() / 60.0);
        // The first look, or the first after a break, has no span to go by.
        if !(0.2..=5.0).contains(&minutes) {
            return;
        }
        state.used = state.used.on(today()).step(coins, minutes, hours_left);
        state.used
    };
    save(&now);
}

/// What a coin of trade costs an order in its ranking, in coins.
pub fn price() -> f64 {
    STATE.lock().used.price
}

/// Coins used since 0:00 UTC.
pub fn used_today() -> f64 {
    #[cfg(test)]
    if let Some(coins) = tests::USED.get() {
        return coins;
    }
    STATE.lock().used.on(today()).coins
}

/// Whether buying has to stop for today.
pub fn stops_buying() -> bool {
    used_today() >= BUY_UNTIL
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local!(
        /// For the tests of other modules: the coins used today.
        pub(crate) static USED: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) }
    );

    #[test]
    fn orders_and_instant_trades_count() {
        for (line, coins) in [
            (
                "[Bazaar] Buy Order Setup! 38x Glistening Scale for 16,226,152 coins.",
                16_226_152.0,
            ),
            (
                "[Bazaar] Sell Offer Setup! 7x Hypergolic Gabagool for 38,722,026.5 coins.",
                38_722_026.5,
            ),
            (
                "[Bazaar] Bought 1x Booster Cookie for 14,000,000 coins!",
                14_000_000.0,
            ),
            ("[Bazaar] Sold 64x Book for 2 for 1,000 coins!", 1_000.0),
        ] {
            assert_eq!(coins_in(line), Some(coins), "{line}");
        }
        for line in [
            "[Bazaar] Claimed 40x Glistening Scale worth 16,912,912 coins bought for 422,822.8 each!",
            "[Bazaar] Cancelled! Refunded 16,226,152 coins from cancelling Buy Order!",
            "[Bazaar] Submitting buy order...",
            "Player: [Bazaar] Sold 1x Coal for 4.2 coins!",
        ] {
            assert_eq!(coins_in(line), None, "{line}");
        }
    }

    #[test]
    fn each_day_starts_at_zero() {
        // A file from before the pace was kept.
        let used: Used = serde_json::from_str(r#"{"day":20813,"coins":9000000000.0}"#).unwrap();
        assert_eq!((used.pace, used.price), (START_PACE, START_PRICE));
        assert_eq!(used.on(20_813), used);
        let next = used.on(20_814);
        assert_eq!((next.day, next.coins, next.price), (20_814, 0.0, START_PRICE));
    }

    #[test]
    fn the_price_follows_the_pace() {
        let play = |mut used: Used, per_hour: f64, hours: usize| {
            for _ in 0..60 * hours {
                used = used.step(per_hour / 60.0, 1.0, 10.0);
            }
            used.price
        };
        // 10B left for 10 hours: 0.8B an hour costs nothing, 1.6B the most.
        let day = Used {
            coins: 4e9,
            ..Default::default()
        };
        assert!(play(day, 0.8e9, 8) < 1e-4);
        assert!(play(day, 1.6e9, 8) > 0.0069);
        // A pace that just fits because of the price keeps the price.
        let fits = Used {
            pace: 1e9,
            price: 0.004,
            ..day
        };
        assert!((play(fits, 1e9, 8) - 0.004).abs() < 1e-6);
        // The limit used up, no trade at all, no time left: always in range.
        for (coins, traded, left) in [(15e9, 1e9, 5.0), (0.0, 0.0, 5.0), (15e9, 0.0, 0.0)] {
            let used = Used { coins, ..day }.step(traded, 1.0, left);
            assert!((0.0..=TOP_PRICE).contains(&used.price) && used.pace >= 0.0);
        }
    }
}
