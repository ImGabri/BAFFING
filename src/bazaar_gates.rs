//! Bazaar BUY decision: should a Coflnet buy recommendation be placed, at
//! what price and size? Pure function over market data so it is testable.
//!
//! Backed by /root/backtest/bazaar (2026-12-21):
//! - pnl-forensics.md: +83.9M over Dec 17-21, 639 wins / 13 losses; the
//!   losses were items bought while unsold units were held (Packmaster: 17
//!   buys, never a sell recommendation) and thin-margin items.
//! - strategy-research.md: orders were ~1.5% of an item's hourly volume, so a
//!   whole buy/claim/sell/claim cycle earned ~0.1-0.15M. Sizing to 5% of
//!   hourly volume (cap 15M) took the model from 2.5 to 6.4M per online hour;
//!   net margin 2-40% after tax, turnover >= 20M/h, no buying >10% above the
//!   24 h median.
//!
//! No buying >15% above the weekly level: of 1,197 real buys from 12-22 to 12-26
//! those made 150k per slot-hour, the others 523k (/root/backtest/bz20/spike7.py).

use crate::bazaar_market::{MarketQuote, Usual};

/// Tunables (config keys `bazaar_buy_*`).
#[derive(Clone, Debug)]
pub struct BuyGateConfig {
    pub tax_percent: f64,
    pub min_margin_percent: f64,
    pub max_margin_percent: f64,
    pub min_turnover_per_hour: f64,
    pub max_spike_percent: f64,
    /// Highest price of an order, in % above [`Usual::week`]
    /// (`bazaar_buy_max_over_week_percent`). 0 = off.
    pub max_over_week_percent: f64,
    /// Order size as a share of the item's hourly instasell volume (0.05).
    pub volume_share: f64,
    pub max_order_value: f64,
    pub min_order_value: f64,
    /// Smallest expected profit of one order, see [`expected_profit`]
    /// (`bazaar_min_order_profit`). 0 = off.
    pub min_order_profit: f64,
    /// The same while fewer than [`BUSY_FREE_SLOTS`] order slots are free
    /// (`bazaar_min_order_profit_busy`); the higher of the two counts then.
    pub min_order_profit_busy: f64,
    /// Lower-case item names or upper-case product ids never bought.
    pub skip_items: Vec<String>,
}

impl Default for BuyGateConfig {
    fn default() -> Self {
        Self {
            tax_percent: 1.125,
            min_margin_percent: 2.0,
            max_margin_percent: 40.0,
            min_turnover_per_hour: 20_000_000.0,
            max_spike_percent: 10.0,
            max_over_week_percent: 15.0,
            volume_share: 0.05,
            max_order_value: 15_000_000.0,
            min_order_value: 250_000.0,
            min_order_profit: 250_000.0,
            min_order_profit_busy: 500_000.0,
            skip_items: default_skip_items(),
        }
    }
}

/// With fewer free order slots than this a small order takes one from a better
/// one. 972 real orders (2026-12-22 to 12-25): under 6 free slots, those with
/// less than 500k expected made 183k less per slot-hour than the others; with
/// more free slots they cost nothing.
pub const BUSY_FREE_SLOTS: usize = 6;

/// Most units of a good that doesn't stack in one order. A lot of 31 filled the
/// inventory, could not be taken back to lower its price, and was too big to
/// come out of the stash again.
pub const MAX_UNSTACKABLE_LOT: u64 = 24;

impl BuyGateConfig {
    /// The gates for a book with this many free order slots.
    pub fn for_free_slots(&self, free_slots: usize) -> Self {
        let mut cfg = self.clone();
        if free_slots < BUSY_FREE_SLOTS {
            cfg.min_order_profit = cfg.min_order_profit.max(cfg.min_order_profit_busy);
        }
        cfg
    }
}

/// Items the backtest and the Dec 17-21 trades found weak (2-4% net,
/// 0.2-0.5M/h per slot), too volatile, or without a sell recommendation.
pub fn default_skip_items() -> Vec<String> {
    [
        "REFINED_TUNGSTEN",
        "REFINED_UMBER",
        "REFINED_DIAMOND",
        "REFINED_MITHRIL",
        "TUNGSTEN_KEY",
        "UMBER_KEY",
        "SUMMONING_EYE",
        "BOOSTER_COOKIE",
        "RECOMBOBULATOR_3000",
        "WET_SPONGE",
        "ENCHANTMENT_ULTIMATE_WISE_5",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

static NO_EXIT: once_cell::sync::Lazy<parking_lot::Mutex<std::collections::HashMap<String, std::time::Instant>>> =
    once_cell::sync::Lazy::new(Default::default);
const NO_EXIT_BLOCK: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

fn no_exit_key(name: &str) -> String {
    crate::bazaar_cleanup::norm(name).to_lowercase()
}

/// Block BUYs of an item for 24 h: a lot of it got no Coflnet sell
/// recommendation and had to be listed by the bot itself (Packmaster Shard:
/// 17 buys over 4 days, never one sell recommendation).
pub fn block_no_exit(name: &str) {
    NO_EXIT.lock().insert(no_exit_key(name), std::time::Instant::now());
}

pub fn is_no_exit(name: &str) -> bool {
    let mut m = NO_EXIT.lock();
    m.retain(|_, t| t.elapsed() < NO_EXIT_BLOCK);
    m.contains_key(&no_exit_key(name))
}

/// What the bot already has in this item.
#[derive(Clone, Copy, Debug, Default)]
pub struct Exposure {
    /// An open BUY order for the same item.
    pub open_buy: bool,
    /// Units bought and not yet sold (inventory or on offer), with or
    /// without a known cost.
    pub held_units: u64,
    /// Average cost of those units, if known.
    pub avg_cost: Option<f64>,
    /// Blocked because an earlier lot got no sell recommendation.
    pub no_exit: bool,
    /// Kept for a craft: more of it could not be sold before the job ends.
    pub reserved: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BuyDecision {
    Skip(String),
    Buy { price_per_unit: f64, amount: u64 },
}

pub(crate) fn is_skipped(name: &str, tag: Option<&str>, cfg: &BuyGateConfig) -> Option<String> {
    let lname = crate::bazaar_cleanup::norm(name).to_lowercase();
    let utag = tag.map(|t| t.to_uppercase());
    for s in &cfg.skip_items {
        if utag.as_deref() == Some(s.as_str()) || lname == s.to_lowercase() {
            return Some(format!("{} is on the skip list", name.trim()));
        }
    }
    if utag.as_deref().is_some_and(|t| t.starts_with("ESSENCE_")) || lname.starts_with("essence") || lname.ends_with(" essence") {
        return Some("essences are skipped".into());
    }
    if is_attribute_shard(name, tag) {
        return Some("attribute shards are skipped".into());
    }
    None
}

/// Bazaar products whose name ends in "Shard" but that are ordinary items,
/// not attribute shards (ids from Hypixel's product list, 2026-12-21).
const PLAIN_SHARDS: [&str; 5] = [
    "glacite shard",
    "prismarine shard",
    "enchanted prismarine shard",
    "meteor shard",
    "spooky shard",
];

/// Attribute shards (Packmaster etc.: no sell recommendations, -10.65M on
/// 2026-12-21) are skipped. Their product ids all start with `SHARD_`; the
/// dragon shards among them (`SHARD_POWER_DRAGON`, `SHARD_APEX_DRAGON`,
/// `SHARD_KOMODO_DRAGON`) stay buyable, and so do plain items such as
/// `GLACITE_SHARD`. With an id the id decides; the name is only the fallback
/// when the id is unknown.
pub fn is_attribute_shard(name: &str, tag: Option<&str>) -> bool {
    if let Some(t) = tag.map(str::to_uppercase) {
        return t.starts_with("SHARD_") && !t.ends_with("_DRAGON");
    }
    let lname = crate::bazaar_cleanup::norm(name).to_lowercase();
    lname.ends_with(" shard")
        && !lname.ends_with(" dragon shard")
        && !PLAIN_SHARDS.contains(&lname.as_str())
}

/// Highest top bid, as a multiple of Coflnet's price, that is still joined.
/// Recommendations are at most a minute old.
const MAX_BID_OVER_RECOMMENDATION: f64 = 1.3;

/// Net margin after tax (0.05 = 5%) at a spread, see
/// [`MarketQuote::spread_ratio`].
pub fn net_margin(spread_ratio: f64, tax_percent: f64) -> f64 {
    spread_ratio * (1.0 - tax_percent / 100.0) - 1.0
}

/// What an order is expected to earn after tax: its value times the lower of
/// the margin now and the 24 h median margin, so a spread that is only wide
/// this minute doesn't count. Of 487 real orders since 12-18, the fifth with
/// the lowest such value made 126k per slot-hour, the others 180-250k
/// (/root/backtest/profit3/bzown.md). Without a median yet the margin now
/// decides alone: the real figure can only be lower.
pub fn expected_profit(price: f64, amount: u64, net_now: f64, net_median: Option<f64>) -> f64 {
    price * amount as f64 * net_median.map_or(net_now, |m| m.min(net_now))
}

/// Decide a buy. `coflnet_price`/`coflnet_amount` are the recommendation;
/// `market` the live quote (None = no data yet: only the static rules apply
/// and Coflnet's price/amount are kept); `usual` what is usual for the item;
/// `max_units` its stack/slot cap.
#[allow(clippy::too_many_arguments)]
pub fn decide_buy(
    name: &str,
    tag: Option<&str>,
    coflnet_price: f64,
    coflnet_amount: u64,
    market: Option<MarketQuote>,
    usual: Usual,
    exposure: Exposure,
    max_units: u64,
    cfg: &BuyGateConfig,
) -> BuyDecision {
    if let Some(why) = is_skipped(name, tag, cfg) {
        return BuyDecision::Skip(why);
    }
    if exposure.no_exit {
        return BuyDecision::Skip("an earlier lot got no sell recommendation (blocked 24 h)".into());
    }
    if exposure.reserved {
        return BuyDecision::Skip("it is kept for a craft".into());
    }
    if exposure.open_buy {
        return BuyDecision::Skip("a buy order for it is already open".into());
    }
    if exposure.held_units > 0 {
        // Averaging down into a falling market lost money; a fresh buy at
        // about the same price is fine.
        let ok = exposure
            .avg_cost
            .is_some_and(|c| coflnet_price >= c * 0.98);
        if !ok {
            return BuyDecision::Skip(format!(
                "{} unsold unit(s) still held{}",
                exposure.held_units,
                exposure
                    .avg_cost
                    .map(|c| format!(" (cost {:.1} vs new {:.1})", c, coflnet_price))
                    .unwrap_or_default()
            ));
        }
    }

    // The value cap holds for a single unit too: six orders over it on
    // 2026-12-21/22 (Chimera I, First Master Star, Perfect Jade) tied up the
    // most coins for the least profit.
    let over_cap = |price: f64| {
        (price > cfg.max_order_value).then(|| {
            BuyDecision::Skip(format!(
                "one unit costs {:.1}M, over the {:.0}M order cap",
                price / 1e6,
                cfg.max_order_value / 1e6
            ))
        })
    };
    if let Some(skip) = over_cap(coflnet_price) {
        return skip;
    }
    let Some(q) = market else {
        let by_value = (cfg.max_order_value / coflnet_price.max(0.1)).floor() as u64;
        return BuyDecision::Buy {
            price_per_unit: coflnet_price,
            amount: coflnet_amount.min(max_units.max(1)).min(by_value.max(1)),
        };
    };
    if q.best_bid <= 0.0 || q.best_ask <= 0.0 {
        return BuyDecision::Skip("no bids or no offers on the book".into());
    }
    // A top bid far over the recommendation is not this item's book (a wrong
    // product id) or a manipulated one: never follow it up.
    if q.best_bid > coflnet_price * MAX_BID_OVER_RECOMMENDATION {
        return BuyDecision::Skip(format!(
            "top bid {:.1} does not fit the recommendation at {:.1}",
            q.best_bid, coflnet_price
        ));
    }
    // Someone already bid above Coflnet's price: join the top instead of
    // queueing behind (the margin check below still applies).
    let price = if q.best_bid > coflnet_price + 0.05 {
        q.best_bid + 0.1
    } else {
        coflnet_price
    };
    if let Some(skip) = over_cap(price) {
        return skip;
    }
    let net = (q.best_ask - 0.1) * (1.0 - cfg.tax_percent / 100.0) / price - 1.0;
    if net * 100.0 < cfg.min_margin_percent {
        return BuyDecision::Skip(format!("net margin {:.2}% < {:.1}%", net * 100.0, cfg.min_margin_percent));
    }
    if net * 100.0 > cfg.max_margin_percent {
        return BuyDecision::Skip(format!("net margin {:.0}% looks manipulated", net * 100.0));
    }
    if q.turnover_per_hour() < cfg.min_turnover_per_hour {
        return BuyDecision::Skip(format!(
            "turnover {:.1}M/h < {:.0}M/h",
            q.turnover_per_hour() / 1e6,
            cfg.min_turnover_per_hour / 1e6
        ));
    }
    if let Some(why) = spike(q, usual.mid, cfg.max_spike_percent)
        .or_else(|| over_week(price, usual.week, cfg.max_over_week_percent))
    {
        return BuyDecision::Skip(why);
    }
    // Size: a share of the hourly instasell volume, at least Coflnet's
    // amount, capped by value and by stacks/slots.
    let by_volume = (q.instasells_per_hour() * cfg.volume_share).floor() as u64;
    let by_value = (cfg.max_order_value / price).floor() as u64;
    let amount = by_volume.max(coflnet_amount).min(by_value).min(max_units.max(1)).max(1);
    if price * amount as f64 + 1e-6 < cfg.min_order_value {
        return BuyDecision::Skip(format!("order worth {:.0}k < {:.0}k", price * amount as f64 / 1e3, cfg.min_order_value / 1e3));
    }
    let net_median = usual.spread.map(|r| net_margin(r, cfg.tax_percent));
    let profit = expected_profit(price, amount, net, net_median);
    if profit < cfg.min_order_profit {
        return BuyDecision::Skip(format!(
            "expected profit {:.0}k < {:.0}k (x{} @ {:.1}, net margin {:.1}% now, {} in 24 h)",
            profit / 1e3,
            cfg.min_order_profit / 1e3,
            amount,
            price,
            net * 100.0,
            net_median.map_or("unknown".to_string(), |m| format!("{:.1}%", m * 100.0))
        ));
    }
    BuyDecision::Buy {
        price_per_unit: (price * 10.0).round() / 10.0,
        amount,
    }
}

fn spike(q: MarketQuote, median_24h: Option<f64>, max_percent: f64) -> Option<String> {
    let med = median_24h.filter(|med| *med > 0.0 && q.mid() > med * (1.0 + max_percent / 100.0))?;
    Some(format!("price {:.0}% above its 24 h median", (q.mid() / med - 1.0) * 100.0))
}

/// A price far above the level of the week falls more often than others. Once it
/// has been there for a day the 24 h median shows nothing any more.
fn over_week(price: f64, week: Option<f64>, max_percent: f64) -> Option<String> {
    let over = (price / week.filter(|w| *w > 0.0)? - 1.0) * 100.0;
    (max_percent > 0.0 && over > max_percent + 1e-6)
        .then(|| format!("price {over:.0}% above its weekly level"))
}

/// Decide a buy for the craft engine. It has checked what the craft earns, so
/// margin, turnover, profit, order value, units held and the lists of
/// [`decide_buy`] don't count. `most` = the highest price of a unit, `amount` =
/// the units it asked for, `market` = a quote at most 2 min old. The order may
/// have waited while its job ended: then nothing is kept for it any more.
pub fn decide_craft_buy(
    most: f64,
    amount: u64,
    market: Option<MarketQuote>,
    median_24h: Option<f64>,
    exposure: Exposure,
    max_units: u64,
    max_spike_percent: f64,
) -> BuyDecision {
    if !exposure.reserved {
        return BuyDecision::Skip("no craft needs it any more".into());
    }
    if exposure.open_buy {
        return BuyDecision::Skip("a buy order for it is already open".into());
    }
    let Some(q) = market.filter(|q| q.best_bid > 0.0 && q.best_ask > 0.0) else {
        return BuyDecision::Skip("no fresh price, no bids or no offers".into());
    };
    let price = ((q.best_bid + 0.1) * 10.0).round() / 10.0;
    if price > most + 1e-6 {
        return BuyDecision::Skip(format!("it costs {price:.1}, the craft can pay {most:.1}"));
    }
    if let Some(why) = spike(q, median_24h, max_spike_percent) {
        return BuyDecision::Skip(why);
    }
    BuyDecision::Buy { price_per_unit: price, amount: amount.min(max_units) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(bid: f64, ask: f64, week_units: f64) -> MarketQuote {
        MarketQuote {
            best_bid: bid,
            best_ask: ask,
            sell_moving_week: week_units,
            buy_moving_week: week_units,
        }
    }
    fn cfg() -> BuyGateConfig {
        // The profit minimum has its own test.
        BuyGateConfig { min_order_profit: 0.0, ..BuyGateConfig::default() }
    }

    #[test]
    fn upsizes_to_five_percent_of_hourly_volume_capped_at_15m() {
        // 168k units/week = 1000/h; 5% = 50 units; 50 x 100k = 5M < 15M.
        let d = decide_buy("Glacite Jewel", Some("GLACITE_JEWEL"), 100_000.0, 10, Some(q(99_999.9, 110_000.0, 168_000.0)), Usual::default(), Exposure::default(), 128, &cfg());
        assert_eq!(d, BuyDecision::Buy { price_per_unit: 100_000.0, amount: 50 });
        // Expensive item: value cap 15M / 1M = 15 units.
        let d = decide_buy("Precursor Gear", None, 1_000_000.0, 1, Some(q(999_999.9, 1_100_000.0, 168_000.0)), Usual::default(), Exposure::default(), 128, &cfg());
        assert_eq!(d, BuyDecision::Buy { price_per_unit: 1_000_000.0, amount: 15 });
    }

    #[test]
    fn thin_margin_and_low_turnover_and_spikes_are_skipped() {
        // ask 101k: net = 100.9k*0.98875/100k - 1 = -0.2%.
        assert!(matches!(decide_buy("X", None, 100_000.0, 10, Some(q(99_000.0, 101_000.0, 168_000.0)), Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Skip(_)));
        // 168 units/week = 1/h * 100k = 0.1M/h turnover.
        assert!(matches!(decide_buy("X", None, 100_000.0, 10, Some(q(99_000.0, 110_000.0, 168.0)), Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Skip(_)));
        // mid 104.5k vs median 90k = +16%.
        assert!(matches!(decide_buy("X", None, 100_000.0, 10, Some(q(99_000.0, 110_000.0, 168_000.0)), Usual { mid: Some(90_000.0), ..Default::default() }, Exposure::default(), 128, &cfg()), BuyDecision::Skip(_)));
    }

    #[test]
    fn a_price_far_above_the_weekly_level_is_not_paid() {
        let buy = |coflnet: f64, week: Option<f64>, max_over_week_percent: f64| {
            let cfg = BuyGateConfig { max_over_week_percent, ..cfg() };
            let usual = Usual { week, ..Default::default() };
            decide_buy("X", None, coflnet, 10, Some(q(114_999.9, 126_500.0, 168_000.0)), usual, Exposure::default(), 128, &cfg)
        };
        let bought = BuyDecision::Buy { price_per_unit: 115_000.0, amount: 50 };
        let skipped = |over: u32| BuyDecision::Skip(format!("price {over}% above its weekly level"));
        assert_eq!(BuyGateConfig::default().max_over_week_percent, 15.0);
        assert_eq!(buy(115_000.0, Some(100_000.0), 15.0), bought, "15.0%");
        assert_eq!(buy(115_000.0, Some(99_990.0), 15.0), skipped(15), "15.01%");
        assert_eq!(buy(115_000.0, Some(87_100.0), 15.0), skipped(32));
        assert_eq!(buy(115_000.0, Some(87_100.0), 33.0), bought);
        // Our price counts, not Coflnet's: we join the top bid.
        assert_eq!(buy(100_000.0, Some(99_000.0), 15.0), skipped(16));
        // No level known, or 0: no rule.
        assert_eq!(buy(115_000.0, None, 15.0), bought);
        assert_eq!(buy(115_000.0, Some(1_000.0), 0.0), bought);
        assert_eq!(buy(115_000.0, Some(0.0), 15.0), bought);
    }

    #[test]
    fn orders_under_the_profit_minimum_are_skipped() {
        assert_eq!(BuyGateConfig::default().min_order_profit, 250_000.0);
        let cfg = BuyGateConfig { min_order_profit: 500_000.0, ..BuyGateConfig::default() };
        let buy = |units_per_week: f64, ask: f64, spread: Option<f64>, cfg: &BuyGateConfig| {
            let usual = Usual { spread, ..Default::default() };
            decide_buy("X", None, 100_000.0, 10, Some(q(99_999.9, ask, units_per_week)), usual, Exposure::default(), 128, cfg)
        };
        let skipped = |d: BuyDecision| matches!(d, BuyDecision::Skip(why) if why.contains("expected profit"));
        // 50 units = 5M at 8.8% net: 438k. Twice the volume: 100 units, 875k.
        assert!(skipped(buy(168_000.0, 110_000.0, None, &cfg)));
        assert_eq!(buy(336_000.0, 110_000.0, None, &cfg), BuyDecision::Buy { price_per_unit: 100_000.0, amount: 100 });
        // The spread is usually 5% (3.8% net): 382k, however wide it is now.
        assert!(skipped(buy(336_000.0, 110_000.0, Some(1.05), &cfg)));
        // Usually wider than now: the margin now counts.
        assert!(matches!(buy(336_000.0, 110_000.0, Some(1.3), &cfg), BuyDecision::Buy { .. }));
        assert!(skipped(buy(168_000.0, 110_000.0, Some(1.3), &cfg)));
        // No market data, so no expected profit: placed as before. 0 = off.
        assert!(matches!(decide_buy("X", None, 100_000.0, 10, None, Usual::default(), Exposure::default(), 128, &cfg), BuyDecision::Buy { .. }));
        let off = BuyGateConfig { min_order_profit: 0.0, ..cfg };
        assert!(matches!(buy(168_000.0, 110_000.0, Some(1.05), &off), BuyDecision::Buy { .. }));
    }

    #[test]
    fn craft_orders_pass_the_gate() {
        // One unit an hour and 0.6% between bid and ask; 14 of them cost 25.7M.
        let book = Some(q(1_839_004.1, 1_850_000.0, 168.0));
        let by_others = |exposure: Exposure, book| {
            decide_buy("Wither Catalyst", None, 1_839_004.2, 14, book, Usual::default(), exposure, 128, &cfg())
        };
        assert!(matches!(by_others(Exposure::default(), book), BuyDecision::Skip(_)));
        let reserved = Exposure { reserved: true, ..Default::default() };
        let order = |exposure, most, book, median, max_units| {
            decide_craft_buy(most, 14, book, median, exposure, max_units, cfg().max_spike_percent)
        };
        let part = |most, book, median, open_buy, max_units| {
            order(Exposure { open_buy, ..reserved }, most, book, median, max_units)
        };
        let buy = |amount| BuyDecision::Buy { price_per_unit: 1_839_004.2, amount };
        assert_eq!(part(1_894_174.1, book, None, false, 128), buy(14));
        assert_eq!(part(1_839_004.2, book, Some(1_800_000.0), false, 128), buy(14));
        // One slot under the stack cap, for a part that doesn't stack.
        assert_eq!(part(1_894_174.1, book, None, false, 1), buy(1));
        let refused = [
            ("the craft can pay", part(1_839_004.1, book, None, false, 128)),
            ("already open", part(1_894_174.1, book, None, true, 128)),
            ("no fresh price", part(1_894_174.1, None, None, false, 128)),
            ("no bids", part(1_894_174.1, Some(q(0.0, 1_850_000.0, 168.0)), None, false, 128)),
            ("no offers", part(1_894_174.1, Some(q(1_839_004.1, 0.0, 168.0)), None, false, 128)),
            ("24 h median", part(1_894_174.1, book, Some(1_500_000.0), false, 128)),
            ("no craft needs it", order(Exposure::default(), 1_894_174.1, book, None, 128)),
        ];
        for (why, decision) in refused {
            assert!(matches!(&decision, BuyDecision::Skip(says) if says.contains(why)), "{decision:?}");
        }
        // What the craft needs, nobody else buys, however good it looks.
        let good = Some(q(1_839_004.1, 2_100_000.0, 168_000.0));
        assert!(matches!(by_others(Exposure::default(), good), BuyDecision::Buy { .. }));
        let decision = by_others(reserved, good);
        assert!(matches!(&decision, BuyDecision::Skip(says) if says.contains("for a craft")), "{decision:?}");
    }

    #[test]
    fn small_orders_need_free_slots() {
        let cfg = BuyGateConfig::default();
        assert_eq!(cfg.for_free_slots(6).min_order_profit, 250_000.0);
        assert_eq!(cfg.for_free_slots(5).min_order_profit, 500_000.0);
        // The busy minimum never lowers the normal one; 0 = no extra minimum.
        let strict = BuyGateConfig { min_order_profit: 800_000.0, ..cfg.clone() };
        assert_eq!(strict.for_free_slots(0).min_order_profit, 800_000.0);
        let off = BuyGateConfig { min_order_profit_busy: 0.0, ..cfg };
        assert_eq!(off.for_free_slots(0).min_order_profit, 250_000.0);
    }

    #[test]
    fn outbid_recommendation_joins_the_top_bid() {
        let d = decide_buy("X", None, 100_000.0, 10, Some(q(100_500.0, 110_000.0, 168_000.0)), Usual::default(), Exposure::default(), 128, &cfg());
        assert_eq!(d, BuyDecision::Buy { price_per_unit: 100_500.1, amount: 50 });
    }

    #[test]
    fn skip_list_shards_essences_and_exposure() {
        let m = Some(q(99_000.0, 110_000.0, 168_000.0));
        for (name, tag) in [("Refined Tungsten", Some("REFINED_TUNGSTEN")), ("Packmaster Shard", None), ("Wither Essence", Some("ESSENCE_WITHER"))] {
            assert!(matches!(decide_buy(name, tag, 100_000.0, 10, m, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Skip(_)), "{name}");
        }
        // Dragon shards are normal bazaar items, by name and by id.
        assert!(matches!(decide_buy("Power Dragon Shard", None, 100_000.0, 10, m, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Buy { .. }));
        assert!(matches!(decide_buy("Power Dragon Shard", Some("SHARD_POWER_DRAGON"), 100_000.0, 10, m, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Buy { .. }));
        let held = Exposure { held_units: 4, avg_cost: Some(120_000.0), ..Default::default() };
        assert!(matches!(decide_buy("X", None, 100_000.0, 10, m, Usual::default(), held, 128, &cfg()), BuyDecision::Skip(_)));
        let held_same_price = Exposure { held_units: 4, avg_cost: Some(100_500.0), ..Default::default() };
        assert!(matches!(decide_buy("X", None, 100_000.0, 10, m, Usual::default(), held_same_price, 128, &cfg()), BuyDecision::Buy { .. }));
        let open = Exposure { open_buy: true, ..Default::default() };
        assert!(matches!(decide_buy("X", None, 100_000.0, 10, m, Usual::default(), open, 128, &cfg()), BuyDecision::Skip(_)));
    }

    #[test]
    fn only_attribute_shards_are_skipped_real_product_ids() {
        // Product ids from Hypixel's /v2/skyblock/bazaar (2026-12-21).
        for tag in ["SHARD_POWER_DRAGON", "SHARD_APEX_DRAGON", "SHARD_KOMODO_DRAGON"] {
            assert!(!is_attribute_shard("Some Dragon Shard", Some(tag)), "{tag}: dragon shard, kept");
        }
        for tag in ["GLACITE_SHARD", "PRISMARINE_SHARD", "ENCHANTED_PRISMARINE_SHARD", "METEOR_SHARD", "SPOOKY_SHARD"] {
            assert!(!is_attribute_shard("Glacite Shard", Some(tag)), "{tag}: plain item, kept");
        }
        for tag in ["SHARD_PACKMASTER", "SHARD_DRAGONFLY", "SHARD_DRACONIC", "SHARD_ZEALOT", "shard_packmaster"] {
            assert!(is_attribute_shard("Packmaster Shard", Some(tag)), "{tag}: attribute shard, skipped");
        }
        // Without an id: the name decides, the same way.
        assert!(is_attribute_shard("§5Packmaster Shard", None));
        assert!(is_attribute_shard("Dragonfly Shard", None));
        assert!(!is_attribute_shard("Apex Dragon Shard", None));
        assert!(!is_attribute_shard("Glacite Shard", None));
        assert!(!is_attribute_shard("Enchanted Prismarine Shard", None));
        assert!(!is_attribute_shard("Enchanted Diamond", None));
        // Through decide_buy with the id the live path resolves.
        let m = Some(q(99_000.0, 110_000.0, 168_000.0));
        assert!(matches!(decide_buy("Apex Dragon Shard", Some("SHARD_APEX_DRAGON"), 100_000.0, 10, m, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Buy { .. }));
        assert!(matches!(decide_buy("Glacite Shard", Some("GLACITE_SHARD"), 100_000.0, 10, m, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Buy { .. }));
        assert!(matches!(decide_buy("Packmaster Shard", Some("SHARD_PACKMASTER"), 100_000.0, 10, m, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Skip(_)));
    }

    #[test]
    fn one_unit_over_the_order_cap_is_not_bought() {
        let m = Some(q(15_700_000.0, 17_000_000.0, 168_000.0));
        assert!(matches!(decide_buy("First Master Star", None, 15_730_000.0, 1, m, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Skip(_)));
        assert!(matches!(decide_buy("First Master Star", None, 15_730_000.0, 1, None, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Skip(_)));
        // Outbid to just over the cap: skipped too.
        let m = Some(q(15_000_000.0, 17_000_000.0, 168_000.0));
        assert!(matches!(decide_buy("X", None, 14_900_000.0, 1, m, Usual::default(), Exposure::default(), 128, &cfg()), BuyDecision::Skip(_)));
        // Just under it: one unit.
        let m = Some(q(14_000_000.0, 15_500_000.0, 168_000.0));
        assert_eq!(
            decide_buy("X", None, 14_000_000.0, 1, m, Usual::default(), Exposure::default(), 128, &cfg()),
            BuyDecision::Buy { price_per_unit: 14_000_000.0, amount: 1 }
        );
        // No market data: Coflnet's amount, cut to the cap.
        assert_eq!(
            decide_buy("X", None, 4_000_000.0, 10, None, Usual::default(), Exposure::default(), 128, &cfg()),
            BuyDecision::Buy { price_per_unit: 4_000_000.0, amount: 3 }
        );
    }

    #[test]
    fn a_book_that_does_not_fit_the_recommendation_is_not_followed() {
        // 2M recommended, but the quote is another product's at 10M.
        let m = Some(q(10_000_000.0, 11_000_000.0, 168_000.0));
        assert!(matches!(decide_buy("Legion I", None, 2_000_000.0, 1, m, Usual::default(), Exposure::default(), 30, &cfg()), BuyDecision::Skip(_)));
    }

    #[test]
    fn without_market_data_coflnet_price_and_amount_are_kept() {
        let d = decide_buy("X", None, 100_000.0, 10, None, Usual::default(), Exposure::default(), 128, &cfg());
        assert_eq!(d, BuyDecision::Buy { price_per_unit: 100_000.0, amount: 10 });
    }
}
