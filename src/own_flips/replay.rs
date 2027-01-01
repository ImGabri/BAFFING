//! The finder's logged picks through the bot's real rules, without a connection:
//! what would have been bought, when, and how many coins that ties up.
//!
//! `OWN_FLIPS_REPLAY=picks.json cargo test --lib own_flips::replay -- --ignored --nocapture`
//!
//! Measured: the picks, whether somebody else was faster than the bot's click, and
//! when the bot was online. Modelled: when a place frees and when a good sells.

use super::tests::NOW;
use super::*;

/// One pick, times in Unix seconds.
#[derive(Debug, Clone, Deserialize)]
struct Pick {
    uuid: String,
    name: String,
    price: u64,
    target: u64,
    at: f64,
    /// The bot could buy at that moment: online, no short pause, no cleanup.
    awake: bool,
    /// Nobody was faster than the bot's click.
    won: bool,
    /// When the session's rest break was due.
    #[serde(default)]
    break_at: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
struct Model {
    /// A place in the auction house frees every so many seconds of play.
    place_every: f64,
    /// Goods of Coflnet's flips that wait for a place all the time.
    others: usize,
    /// Seconds from the listing to the sale, None = nothing sells.
    sells_after: Option<u64>,
}

#[derive(Debug, Default)]
struct Outcome {
    /// (time, name, price, coins in unsold ones after it)
    bought: Vec<(u64, String, u64, u64)>,
    tried: usize,
    refused: std::collections::BTreeMap<String, usize>,
    most_coins: u64,
    most_waiting: usize,
}

/// `minutes` = the minutes the bot was awake, for the places that free.
fn replay(picks: &[Pick], minutes: &[u64], limits: &Limits, model: Model) -> Outcome {
    let mut out = Outcome::default();
    let mut book = Book::default();
    let mut lots: Vec<AhLot> = Vec::new();
    let mut picks = picks.iter().peekable();
    let (mut turns, mut played) = (0usize, 0.0);
    let last = picks.clone().last().map_or(0, |p| p.at as u64);
    for &minute in minutes.iter().filter(|m| **m * 60 <= last + 60) {
        let now = minute * 60;
        // Sold: the money is there, the lot is closed.
        let sold = |l: &AhLot| {
            let up = l.listed_price.is_some();
            up && model
                .sells_after
                .is_some_and(|after| now >= l.touched_unix + after)
        };
        for lot in lots.iter().filter(|l| sold(l)) {
            let (price, cost) = (lot.listed_price.unwrap_or(0), lot.cost.unwrap_or(0));
            let left = after_claim_tax(price) as i64 - lot.fees as i64 - cost as i64;
            book.sold(&lot.name, cost, left, now);
        }
        lots.retain(|l| !sold(l));
        // A place frees: the goods that wait take turns, Coflnet's come first.
        played += 60.0;
        while played >= model.place_every {
            played -= model.place_every;
            turns += 1;
            if turns <= model.others {
                continue;
            }
            let waits = |l: &&mut AhLot| l.listed_price.is_none();
            if let Some(lot) = lots.iter_mut().find(waits) {
                let price = lot.target.unwrap_or(0);
                (lot.listed_price, lot.fees, lot.touched_unix) =
                    (Some(price), listing_fee(price), now);
                turns = 0;
            }
        }
        while let Some(pick) = picks.next_if(|p| p.at < (now + 60) as f64) {
            let at = pick.at as u64;
            let waiting = lots.iter().filter(|l| l.listed_price.is_none()).count();
            let scene = Scene {
                on_break: !pick.awake,
                break_at: pick.break_at,
                free_slots: 14,
                ..Scene::default()
            };
            let facts = Facts {
                scene: &scene,
                lots: &lots,
                ours: false,
                waiting: Waiting {
                    for_a_place: waiting + model.others,
                    unclaimed: 0,
                },
                now_ms: (pick.at * 1000.0) as u64,
            };
            let flip = Flip {
                item_name: pick.name.clone(),
                starting_bid: pick.price,
                target: pick.target,
                finder: Some(FINDER.to_string()),
                profit_perc: None,
                purchase_at_ms: None,
                uuid: Some(pick.uuid.clone()),
                list_at: None,
                received_at: None,
            };
            if let Some(why) = book.refusal(&flip, limits, &facts) {
                let kind: String = why
                    .chars()
                    .filter(|c| !c.is_ascii_digit() && *c != ',')
                    .collect();
                *out.refused.entry(kind.trim().to_string()).or_default() += 1;
                continue;
            }
            book.take(&flip, at);
            book.coming_flip(&pick.uuid).expect("on its way").opened = true;
            out.tried += 1;
            if !pick.won {
                book.lost(&pick.uuid);
                continue;
            }
            assert!(book.bought(&pick.name, pick.price, at).is_some());
            lots.push(AhLot {
                name: pick.name.clone(),
                cost: Some(pick.price),
                target: Some(pick.target),
                touched_unix: at,
                ..AhLot::default()
            });
            let open = book.open_coins(&lots, at);
            // What the limits promise, whatever comes.
            assert!(open <= limits.max_open_coins && pick.price <= limits.max_price);
            assert!(book.buys_this_hour(at) <= limits.buys_per_hour);
            assert!(((waiting + model.others) as u64) < limits.max_waiting);
            out.bought.push((at, pick.name.clone(), pick.price, open));
            out.most_coins = out.most_coins.max(open);
            out.most_waiting = out.most_waiting.max(waiting + 1 + model.others);
        }
    }
    out
}

fn limits_on() -> Limits {
    Limits::from_config(&Config {
        finder_buy_flips: true,
        ..Config::default()
    })
}

/// A finder gone wrong: a flip every minute for two days, all of them won.
#[test]
fn a_flood_of_flips_stays_inside_every_limit() {
    let start = NOW / 60;
    let picks: Vec<Pick> = (0..2880u64)
        .map(|i| Pick {
            uuid: format!("{i:032x}"),
            name: format!("Thing {i}"),
            price: 18_000_000,
            target: 30_000_000,
            at: (NOW + i * 60) as f64,
            awake: true,
            won: true,
            break_at: None,
        })
        .collect();
    let minutes: Vec<u64> = (start..start + 2880).collect();
    let run = |others, sells_after| {
        let model = Model {
            place_every: 1800.0,
            others,
            sells_after,
        };
        replay(&picks, &minutes, &limits_on(), model)
    };
    // Nothing sells: eleven goods for 18M, and not one more.
    let stuck = run(0, None);
    assert_eq!((stuck.bought.len(), stuck.most_coins), (11, 198_000_000));
    // Everything sells within an hour: three an hour are the end.
    let fast = run(0, Some(3600));
    assert!(fast.bought.len() > 60 && fast.bought.len() <= 48 * 3);
    // Two goods of Coflnet wait: nothing is bought.
    assert!(run(2, Some(3600)).bought.is_empty());
}

/// Name, limits and model of a run.
#[derive(Debug, Deserialize)]
struct Run {
    name: String,
    per_hour: u64,
    max_waiting: u64,
    minutes_before_break: u64,
    place_every: f64,
    others: usize,
    sells_after: Option<u64>,
}

#[test]
#[ignore = "needs the picks of replay.py in OWN_FLIPS_REPLAY"]
fn replay_the_logged_picks() {
    #[derive(Deserialize)]
    struct Logged {
        picks: Vec<Pick>,
        minutes: Vec<u64>,
        runs: Vec<Run>,
    }
    let path = std::env::var("OWN_FLIPS_REPLAY").expect("OWN_FLIPS_REPLAY");
    let json = std::fs::read_to_string(path).expect("picks");
    let logged: Logged = serde_json::from_str(&json).expect("picks");
    for run in logged.runs {
        let limits = Limits {
            buys_per_hour: run.per_hour,
            max_waiting: run.max_waiting,
            before_break_secs: run.minutes_before_break * 60,
            ..limits_on()
        };
        let model = Model {
            place_every: run.place_every,
            others: run.others,
            sells_after: run.sells_after,
        };
        let out = replay(&logged.picks, &logged.minutes, &limits, model);
        println!(
            "RUN {}",
            serde_json::json!({
                "name": run.name, "bought": out.bought, "tried": out.tried, "refused": out.refused,
                "most_coins": out.most_coins, "most_waiting": out.most_waiting,
            })
        );
    }
}
