//! Live bazaar market data for trading decisions: best bid/ask and weekly
//! volumes per product from Hypixel's public bazaar API, item names mapped to
//! product ids via Coflnet, and a 24 h price history for spike checks, with the
//! usual price of each day of the last week.
//!
//! Refreshed once a minute, and never inside the AH flip window (parsing the
//! 3.6 MB response costs CPU the buy path would otherwise get), except when
//! [`refresh`] asks for it. Everything here is read-only for callers:
//! `quote_by_name` / `quote_by_tag` / `usual` / `day_medians` / `week_level`.
//! See research-speed.md and /root/backtest/bazaar/strategy-research.md.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use parking_lot::RwLock;
use tokio::sync::Notify;
use tracing::{debug, info, warn};

use crate::bazaar_cleanup::norm;

/// One product's market state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarketQuote {
    /// Highest buy order (what an instasell gets).
    pub best_bid: f64,
    /// Lowest sell offer (what an instabuy pays). 0 when nobody sells.
    pub best_ask: f64,
    /// Units instasold into buy orders over the last 7 days: our buy orders
    /// fill from this flow.
    pub sell_moving_week: f64,
    /// Units instabought from sell offers over the last 7 days: our sell
    /// offers fill from this flow.
    pub buy_moving_week: f64,
}

impl MarketQuote {
    /// Units per hour that fill buy orders.
    pub fn instasells_per_hour(&self) -> f64 {
        self.sell_moving_week / 168.0
    }
    /// Units per hour that fill sell offers.
    pub fn instabuys_per_hour(&self) -> f64 {
        self.buy_moving_week / 168.0
    }
    /// Coins per hour the slower side of the book turns over.
    pub fn turnover_per_hour(&self) -> f64 {
        self.instasells_per_hour().min(self.instabuys_per_hour()) * self.best_bid.max(0.0)
    }
    /// What a sell offer 0.1 under the lowest one brings over what a buy order
    /// 0.1 over the highest one pays, before tax (1.05 = 5% apart). None
    /// without bids or offers.
    pub fn spread_ratio(&self) -> Option<f64> {
        (self.best_bid > 0.0 && self.best_ask > 0.1)
            .then(|| (self.best_ask - 0.1) / (self.best_bid + 0.1))
    }
    /// Mid price, or the bid when nobody sells.
    pub fn mid(&self) -> f64 {
        if self.best_ask > 0.0 && self.best_bid > 0.0 {
            (self.best_ask + self.best_bid) / 2.0
        } else {
            self.best_bid.max(self.best_ask)
        }
    }
}

#[derive(Default)]
struct Market {
    by_tag: HashMap<String, MarketQuote>,
    /// norm(display name) -> product id.
    name_to_tag: HashMap<String, String>,
    /// product id -> the name the bazaar shows, see [`display_name`].
    tag_to_name: HashMap<String, String>,
    fetched_at: Option<Instant>,
}

static MARKET: Lazy<RwLock<Market>> = Lazy::new(|| RwLock::new(Market::default()));

/// Sell offers per product, the cheapest first: (units, price each).
type Offers = HashMap<String, Vec<(u64, f64)>>;

/// The sell offers of a few products ([`watch_offers`]). Of all others only the
/// cheapest is kept, in [`MarketQuote`].
#[derive(Default)]
struct Depth {
    watched: HashSet<String>,
    offers: Offers,
}

static DEPTH: Lazy<RwLock<Depth>> = Lazy::new(|| RwLock::new(Depth::default()));

/// Keep every sell offer of these products from the next refresh on.
pub fn watch_offers(tags: HashSet<String>) {
    let mut depth = DEPTH.write();
    depth.offers.retain(|tag, _| tags.contains(tag));
    depth.watched = tags;
}

/// The sell offers of a watched product, as old as the quotes ([`age`]). Hypixel
/// names the 30 cheapest prices.
pub fn sell_offers(tag: &str) -> Option<Vec<(u64, f64)>> {
    DEPTH.read().offers.get(tag).cloned()
}

/// The sell offers of the `watched` products in Hypixel's answer.
fn parse_offers(v: &serde_json::Value, watched: &HashSet<String>) -> Offers {
    let offer = |o: &serde_json::Value| {
        Some((o.get("amount")?.as_u64()?, o.get("pricePerUnit")?.as_f64()?))
    };
    let of = |tag: &String| {
        let rows = v.get("products")?.get(tag)?.get("buy_summary")?.as_array()?;
        Some((tag.clone(), rows.iter().filter_map(offer).collect()))
    };
    watched.iter().filter_map(of).collect()
}

/// Mid-price and spread samples, one per product every `HISTORY_STEP_SECS`,
/// for the last 24 h. Persisted next to the executable so a rest-break restart
/// keeps it.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct History {
    /// product id -> [(unix secs, mid)]
    mids: HashMap<String, Vec<(u64, f64)>>,
    /// product id -> [(unix secs, [`MarketQuote::spread_ratio`])]
    #[serde(default)]
    spreads: HashMap<String, Vec<(u64, f64)>>,
    /// product id -> [(start of a 10-min bucket, units instasold in it)], for
    /// the last [`TRADE_SPAN_SECS`].
    #[serde(default)]
    sold: HashMap<String, Vec<(u64, f64)>>,
    /// Start of a bucket -> how many of its seconds were watched.
    #[serde(default)]
    watched: Vec<(u64, u64)>,
    /// product id -> [(UTC day = unix secs / [`DAY_SECS`], median of the highest
    /// buy order on that day)], for [`week_level`].
    #[serde(default)]
    days: HashMap<String, Vec<(u64, f64)>>,
}
static HISTORY: Lazy<RwLock<History>> = Lazy::new(|| RwLock::new(History::default()));
const HISTORY_STEP_SECS: u64 = 600;
const HISTORY_SPAN_SECS: u64 = 24 * 3600;
/// How far back [`recent_trade`] looks.
const TRADE_SPAN_SECS: u64 = 2 * 3600;
/// Two refreshes further apart than this say nothing about the time between:
/// the counters also drop as their oldest half hour leaves.
const TRADE_MAX_GAP_SECS: u64 = 300;
const DAY_SECS: u64 = 86_400;
/// A day with fewer samples (2 h) says little about its usual price.
const DAY_MIN_SAMPLES: usize = 12;
/// Days before today that are kept. One more than [`week_level`] looks at.
const DAYS_KEPT: u64 = 8;

/// Quote for a product id (e.g. "ENCHANTED_TITANIUM"). None until the first
/// refresh or for unknown ids.
pub fn quote_by_tag(tag: &str) -> Option<MarketQuote> {
    MARKET.read().by_tag.get(tag).copied()
}

/// Product id for a bazaar display name ("§aEnchanted Titanium", " Fine Jasper
/// Gemstone" with its icon, ...). None when the name isn't a bazaar product.
pub fn tag_for_name(name: &str) -> Option<String> {
    let m = MARKET.read();
    resolve_tag(&norm(name), &m.name_to_tag, |t| m.by_tag.contains_key(t))
}

/// The name the bazaar shows for a product, to order it by. None when that
/// name would lead back to another product or to none.
pub fn display_name(tag: &str) -> Option<String> {
    let m = MARKET.read();
    let name = m.tag_to_name.get(tag)?;
    (resolve_tag(&norm(name), &m.name_to_tag, |t| m.by_tag.contains_key(t)).as_deref() == Some(tag))
        .then(|| name.clone())
}

/// Coflnet's list name as the bazaar shows it: "legion 5 enchant" is the book
/// "Legion V", colour codes go.
pub fn shown_name(list_name: &str) -> String {
    const ROMAN: [&str; 10] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];
    let plain = crate::utils::remove_minecraft_colors(list_name).trim().to_string();
    let book = plain.strip_suffix(" enchant").and_then(|b| b.rsplit_once(' ')).and_then(|(base, level)| {
        let i = level.parse::<usize>().ok()?.checked_sub(1)?;
        let base: Vec<String> = base
            .split_whitespace()
            .map(|w| {
                let mut c = w.chars();
                c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
            })
            .collect();
        Some(format!("{} {}", base.join(" "), ROMAN.get(i)?))
    });
    book.unwrap_or(plain)
}

/// Product id for a [`norm`]alised display name: Coflnet's item list, then the
/// name as an id, then Coflnet's name for an enchanted book.
pub fn resolve_tag(
    key: &str,
    names: &HashMap<String, String>,
    is_product: impl Fn(&str) -> bool,
) -> Option<String> {
    if let Some(t) = names.get(key) {
        return Some(t.clone());
    }
    // Plain upper-snake fallback ("Enchanted Titanium" -> ENCHANTED_TITANIUM).
    let guess = key.to_uppercase().replace([' ', '-'], "_").replace('\'', "");
    if is_product(&guess) {
        return Some(guess);
    }
    // Books only through Coflnet's list, never an id built from the name:
    // "Looting VII" is ENCHANTMENT_LOOTING_NEW_7 while ENCHANTMENT_LOOTING_7
    // exists too, and "Duplex I" is ENCHANTMENT_ULTIMATE_REITERATE_1.
    let (list_name, level) = book_list_name(key)?;
    let tag = names.get(&list_name)?;
    (tag.starts_with("ENCHANTMENT_") && tag.ends_with(&format!("_{level}")) && is_product(tag))
        .then(|| tag.clone())
}

/// Coflnet's list name and the level of an enchanted book the bazaar shows
/// with a roman numeral: "legion i" -> ("legion 1 enchant", 1).
pub fn book_list_name(key: &str) -> Option<(String, usize)> {
    const ROMAN: [&str; 10] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];
    let (base, roman) = key.rsplit_once(' ')?;
    let level = ROMAN.iter().position(|r| *r == roman)? + 1;
    Some((format!("{base} {level} enchant"), level))
}

/// Quote for a bazaar display name.
pub fn quote_by_name(name: &str) -> Option<MarketQuote> {
    tag_for_name(name).and_then(|t| quote_by_tag(&t))
}

/// Age of the market data, None before the first refresh.
pub fn age() -> Option<Duration> {
    MARKET.read().fetched_at.map(|t| t.elapsed())
}

/// Median mid price of the last 24 h (None with fewer than 6 samples, i.e.
/// under an hour of history).
pub fn median_mid_24h(tag: &str) -> Option<f64> {
    median_of_samples(HISTORY.read().mids.get(tag)?)
}

/// Median [`MarketQuote::spread_ratio`] of the last 24 h, None like
/// [`median_mid_24h`].
pub fn median_spread_24h(tag: &str) -> Option<f64> {
    median_of_samples(HISTORY.read().spreads.get(tag)?)
}

/// What is usual for a product, to judge its price now by. None = not known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usual {
    /// See [`median_mid_24h`].
    pub mid: Option<f64>,
    /// See [`median_spread_24h`].
    pub spread: Option<f64>,
    /// See [`week_level`].
    pub week: Option<f64>,
}

pub fn usual(tag: &str) -> Usual {
    Usual { mid: median_mid_24h(tag), spread: median_spread_24h(tag), week: week_level(tag) }
}

/// The usual highest buy order of the last week: the median over the 7 days
/// before today of each day's median. After a day at the top the 24 h median is
/// the top, this one is not. None with fewer than 3 of the days.
pub fn week_level(tag: &str) -> Option<f64> {
    week_level_of(HISTORY.read().days.get(tag)?, now_secs())
}

fn week_level_of(days: &[(u64, f64)], now: u64) -> Option<f64> {
    let today = now / DAY_SECS;
    let week = days.iter().filter(|(d, _)| *d < today && d + 7 >= today);
    let bids: Vec<f64> = week.map(|(_, bid)| *bid).collect();
    if bids.len() < 3 {
        return None;
    }
    middle(bids)
}

/// How many products have a [`week_level`].
pub fn week_levels_known() -> usize {
    let (h, now) = (HISTORY.read(), now_secs());
    h.days.values().filter(|days| week_level_of(days, now).is_some()).count()
}

/// The median, the mean of the two middle values for an even count.
fn middle(mut xs: Vec<f64>) -> Option<f64> {
    xs.sort_by(f64::total_cmp);
    let n = xs.len();
    (n > 0).then(|| (xs[(n - 1) / 2] + xs[n / 2]) / 2.0)
}

/// How much was instasold into a product's buy orders over the last 2 h,
/// against its 7-day mean: 1.0 = as usual. None with under 30 minutes watched.
pub fn recent_trade(tag: &str) -> Option<f64> {
    let usual = quote_by_tag(tag)?.instasells_per_hour();
    recent_trade_in(&HISTORY.read(), tag, usual, now_secs())
}

fn recent_trade_in(h: &History, tag: &str, usual_per_hour: f64, now: u64) -> Option<f64> {
    let live = |t: &u64| now.saturating_sub(*t) <= TRADE_SPAN_SECS;
    let secs: u64 = h.watched.iter().filter(|(t, _)| live(t)).map(|(_, s)| s).sum();
    if secs < 1800 || usual_per_hour <= 0.0 {
        return None;
    }
    let units: f64 = h
        .sold
        .get(tag)
        .map_or(0.0, |v| v.iter().filter(|(t, _)| live(t)).map(|(_, u)| u).sum());
    Some(units / (secs as f64 / 3600.0) / usual_per_hour)
}

/// Add what was instasold between two refreshes `secs` apart: Hypixel's 7-day
/// counter goes up with every trade. Every half hour its oldest half hour
/// leaves and it goes down; that minute counts as no trade.
fn add_trades(
    h: &mut History,
    before: &HashMap<String, MarketQuote>,
    after: &HashMap<String, MarketQuote>,
    secs: u64,
    now: u64,
) {
    if secs == 0 || secs > TRADE_MAX_GAP_SECS {
        return;
    }
    let bucket = now - now % HISTORY_STEP_SECS;
    let live = |t: u64| now.saturating_sub(t) <= TRADE_SPAN_SECS;
    h.watched.retain(|(t, _)| live(*t));
    match h.watched.last_mut().filter(|(t, _)| *t == bucket) {
        Some((_, s)) => *s += secs,
        None => h.watched.push((bucket, secs)),
    }
    for (tag, q) in after {
        let Some(old) = before.get(tag) else { continue };
        let units = q.sell_moving_week - old.sell_moving_week;
        if units <= 0.0 || q.turnover_per_hour() < 1_000_000.0 {
            continue;
        }
        let v = h.sold.entry(tag.clone()).or_default();
        match v.last_mut().filter(|(t, _)| *t == bucket) {
            Some((_, u)) => *u += units,
            None => v.push((bucket, units)),
        }
    }
    h.sold.retain(|_, v| {
        v.retain(|(t, _)| live(*t));
        !v.is_empty()
    });
}

fn median_of_samples(v: &[(u64, f64)]) -> Option<f64> {
    if v.len() < 6 {
        return None;
    }
    let mut xs: Vec<f64> = v.iter().map(|(_, m)| *m).filter(|m| *m > 0.0).collect();
    if xs.is_empty() {
        return None;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(xs[xs.len() / 2])
}

/// Medians of the last 24 h of one product.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayMedians {
    pub mid: f64,
    /// Of [`MarketQuote::spread_ratio`].
    pub spread: f64,
    /// Of the highest buy order.
    pub bid: f64,
    /// Not of this day: see [`week_level`].
    pub week: Option<f64>,
}

/// The medians of a product whose samples cover a whole day, else None: the
/// oldest is at least 23 h old and no more than half of them are missing.
pub fn day_medians(tag: &str) -> Option<DayMedians> {
    let (h, now) = (HISTORY.read(), now_secs());
    let day = day_medians_of(h.mids.get(tag)?, h.spreads.get(tag)?, now)?;
    let week = h.days.get(tag).and_then(|days| week_level_of(days, now));
    Some(DayMedians { week, ..day })
}

fn day_medians_of(mids: &[(u64, f64)], spreads: &[(u64, f64)], now: u64) -> Option<DayMedians> {
    let whole_day = |v: &[(u64, f64)]| {
        v.first().is_some_and(|(t, _)| now.saturating_sub(*t) >= HISTORY_SPAN_SECS - 3600)
            && v.len() as u64 >= HISTORY_SPAN_SECS / HISTORY_STEP_SECS / 2
    };
    if !whole_day(mids) || !whole_day(spreads) {
        return None;
    }
    let mid = median_of_samples(mids)?;
    Some(DayMedians {
        mid,
        spread: median_of_samples(spreads)?,
        // Bids are not stored, they follow from the two others. Where they
        // don't, the median mid price stands in: a little above the bid, so a
        // limit measured against it is a little looser.
        bid: median_of_samples(&bids_of(mids, spreads)).unwrap_or(mid),
        week: None,
    })
}

/// Median lowest sell offer of the last 24 h, None like [`day_medians`].
pub fn median_ask_24h(tag: &str) -> Option<f64> {
    let h = HISTORY.read();
    median_ask_of(h.mids.get(tag)?, h.spreads.get(tag)?, now_secs())
}

fn median_ask_of(mids: &[(u64, f64)], spreads: &[(u64, f64)], now: u64) -> Option<f64> {
    day_medians_of(mids, spreads, now)?;
    // mid = (ask + bid) / 2, and the bid follows from the two samples.
    let mid_at: HashMap<u64, f64> = mids.iter().copied().collect();
    let asks: Vec<(u64, f64)> =
        bids_of(mids, spreads).into_iter().map(|(t, bid)| (t, 2.0 * mid_at[&t] - bid)).collect();
    median_of_samples(&asks)
}

/// The best bid at every mid sample, worked out with the spread sample nearest
/// in time. The two are sampled a few minutes apart for most products; none
/// within a step means no bid.
fn bids_of(mids: &[(u64, f64)], spreads: &[(u64, f64)]) -> Vec<(u64, f64)> {
    mids.iter()
        .filter_map(|&(t, mid)| {
            let next = spreads.partition_point(|(s, _)| *s < t);
            let (_, ratio) = spreads[next.saturating_sub(1)..]
                .iter()
                .take(2)
                .min_by_key(|(s, _)| s.abs_diff(t))
                .filter(|(s, _)| s.abs_diff(t) <= HISTORY_STEP_SECS)?;
            // mid = (ask + bid) / 2, ratio = (ask - 0.1) / (bid + 0.1).
            Some((t, 2.0 * mid / (ratio + 1.0) - 0.1))
        })
        .collect()
}

/// Every product's quote and when they were fetched (for the own-pick
/// selector, once per refresh).
pub fn all_quotes() -> Option<(Instant, HashMap<String, MarketQuote>)> {
    let m = MARKET.read();
    m.fetched_at.map(|t| (t, m.by_tag.clone()))
}

/// When the quotes were last refreshed.
pub fn fetched_at() -> Option<Instant> {
    MARKET.read().fetched_at
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn history_path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("bazaar_price_history.json")))
        .unwrap_or_else(|| std::path::PathBuf::from("bazaar_price_history.json"))
}

/// Parse Hypixel's /v2/skyblock/bazaar response.
pub fn parse_bazaar(v: &serde_json::Value) -> HashMap<String, MarketQuote> {
    let mut out = HashMap::new();
    let Some(products) = v.get("products").and_then(|p| p.as_object()) else {
        return out;
    };
    for (tag, p) in products {
        let price = |key: &str| {
            p.get(key)
                .and_then(|s| s.as_array())
                .and_then(|a| a.first())
                .and_then(|o| o.get("pricePerUnit"))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0)
        };
        let qs = p.get("quick_status");
        let week = |key: &str| {
            qs.and_then(|q| q.get(key))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0)
        };
        out.insert(
            tag.clone(),
            MarketQuote {
                // sell_summary = buy orders (bids), buy_summary = sell offers (asks).
                best_bid: price("sell_summary"),
                best_ask: price("buy_summary"),
                sell_moving_week: week("sellMovingWeek"),
                buy_moving_week: week("buyMovingWeek"),
            },
        );
    }
    out
}

async fn fetch_market(client: &reqwest::Client) -> Option<HashMap<String, MarketQuote>> {
    let v: serde_json::Value = client
        .get("https://api.hypixel.net/v2/skyblock/bazaar")
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let m = parse_bazaar(&v);
    if m.is_empty() {
        return None;
    }
    let mut depth = DEPTH.write();
    depth.offers = parse_offers(&v, &depth.watched);
    drop(depth);
    Some(m)
}

/// [`norm`]alised name -> product id, and product id -> [`shown_name`].
type Names = (HashMap<String, String>, HashMap<String, String>);

async fn fetch_names(client: &reqwest::Client) -> Option<Names> {
    let v: serde_json::Value = client
        .get("https://sky.coflnet.com/api/items")
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let mut out: HashMap<String, String> = HashMap::new();
    let mut shown: HashMap<String, String> = HashMap::new();
    // A name two items share says nothing about which one is meant.
    let mut ambiguous: HashSet<String> = HashSet::new();
    for it in v.as_array()? {
        let bazaar = it
            .get("flags")
            .and_then(|f| f.as_str())
            .is_some_and(|f| f.contains("BAZAAR"));
        if !bazaar {
            continue;
        }
        if let (Some(name), Some(tag)) = (
            it.get("name").and_then(|x| x.as_str()),
            it.get("tag").and_then(|x| x.as_str()),
        ) {
            let key = norm(name);
            shown.insert(tag.to_string(), shown_name(name));
            if out
                .insert(key.clone(), tag.to_string())
                .is_some_and(|old| old != tag)
            {
                ambiguous.insert(key);
            }
        }
    }
    out.retain(|k, _| !ambiguous.contains(k));
    (!out.is_empty()).then_some((out, shown))
}

fn record_history(quotes: &HashMap<String, MarketQuote>) {
    let mut h = HISTORY.write();
    // The file is several MB: only written when a sample was added.
    if !add_samples(&mut h, quotes, now_secs()) {
        return;
    }
    let json = serde_json::to_string(&*h);
    // The buy gate reads the history: don't hold the lock while writing.
    drop(h);
    if let Ok(s) = json {
        let _ = crate::utils::write_atomic(&history_path(), s.as_bytes(), false);
    }
}

/// Once a day is over, note its median bid in [`History::days`]. Before new
/// samples come in: they push out the first ones of that day. A bot that was off
/// at midnight does it when it is back.
fn close_day(h: &mut History, tag: &str, now: u64) {
    let (Some(mids), Some(spreads)) = (h.mids.get(tag), h.spreads.get(tag)) else { return };
    let Some(day) = mids.last().map(|(t, _)| t / DAY_SECS).filter(|d| *d < now / DAY_SECS) else {
        return;
    };
    if h.days.get(tag).is_some_and(|days| days.iter().any(|(d, _)| *d == day)) {
        return;
    }
    let of_day = |(t, bid): (u64, f64)| (t / DAY_SECS == day).then_some(bid);
    let bids: Vec<f64> = bids_of(mids, spreads).into_iter().filter_map(of_day).collect();
    if bids.len() < DAY_MIN_SAMPLES {
        return;
    }
    if let Some(bid) = middle(bids) {
        h.days.entry(tag.to_string()).or_default().push((day, (bid * 10.0).round() / 10.0));
    }
}

/// Add the samples that are due and drop those over 24 h old. True when one
/// was added.
fn add_samples(h: &mut History, quotes: &HashMap<String, MarketQuote>, now: u64) -> bool {
    let mut added = false;
    let mut push = |v: &mut Vec<(u64, f64)>, x: f64| {
        if v.last().is_some_and(|(t, _)| now.saturating_sub(*t) < HISTORY_STEP_SECS) {
            return;
        }
        v.push((now, x));
        v.retain(|(t, _)| now.saturating_sub(*t) <= HISTORY_SPAN_SECS);
        added = true;
    };
    for (tag, q) in quotes {
        // Only products that trade: keeps the file small.
        if q.turnover_per_hour() < 1_000_000.0 {
            continue;
        }
        close_day(h, tag, now);
        push(h.mids.entry(tag.clone()).or_default(), q.mid());
        if let Some(r) = q.spread_ratio() {
            push(h.spreads.entry(tag.clone()).or_default(), (r * 1e5).round() / 1e5);
        }
    }
    let live = |v: &Vec<(u64, f64)>| {
        v.last().is_some_and(|(t, _)| now.saturating_sub(*t) <= HISTORY_SPAN_SECS)
    };
    h.mids.retain(|_, v| live(v));
    h.spreads.retain(|_, v| live(v));
    h.days.retain(|_, days| {
        days.retain(|(d, _)| d + DAYS_KEPT >= now / DAY_SECS);
        !days.is_empty()
    });
    added
}

/// Wakes the refresh loop before its time.
static ASKED: Notify = Notify::const_new();
/// Longest wait for prices that were asked for. In tests nobody fetches any.
const REFRESH_MAX: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 3_000 });

/// Sleep, or less when [`refresh`] asks for prices: true then.
async fn asked_within(max: Duration) -> bool {
    tokio::time::timeout(max, ASKED.notified()).await.is_ok()
}

/// Have the prices fetched now if they are from before `since`, and wait for
/// them, [`REFRESH_MAX`] at most. Only for the pass before a break: it does not
/// wait for the AH flip window, and no flips are bought then.
pub async fn refresh(since: Instant) {
    let old = || fetched_at().is_none_or(|t| t < since);
    if !old() {
        return;
    }
    ASKED.notify_one();
    let until = Instant::now() + REFRESH_MAX;
    while old() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

static STARTED: AtomicBool = AtomicBool::new(false);

/// Start the refresh loop (once per process). `in_ah_window` returns true
/// while AH flips are incoming; refreshes wait until it is false.
pub fn spawn_refresher(in_ah_window: impl Fn() -> bool + Send + Sync + 'static) {
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    if let Ok(s) = std::fs::read_to_string(history_path()) {
        if let Ok(h) = serde_json::from_str::<History>(&s) {
            *HISTORY.write() = h;
        }
    }
    tokio::spawn(async move {
        let client = reqwest::Client::builder()
            .user_agent("frikadellen-baf")
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();
        let mut names_at: Option<Instant> = None;
        let mut asked = false;
        loop {
            // Never parse during the AH burst, unless asked to.
            let mut waited = 0;
            while !asked && in_ah_window() && waited < 40 {
                asked = asked_within(Duration::from_secs(1)).await;
                waited += 1;
            }
            if !asked && names_at.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
                if let Some((names, shown)) = fetch_names(&client).await {
                    debug!("[BzMarket] {} bazaar item names", names.len());
                    let mut m = MARKET.write();
                    m.name_to_tag = names;
                    m.tag_to_name = shown;
                    names_at = Some(Instant::now());
                }
            }
            match fetch_market(&client).await {
                Some(q) => {
                    let first = {
                        let m = MARKET.read();
                        if let Some(at) = m.fetched_at {
                            add_trades(&mut HISTORY.write(), &m.by_tag, &q, at.elapsed().as_secs(), now_secs());
                        }
                        m.fetched_at.is_none()
                    };
                    record_history(&q);
                    let mut m = MARKET.write();
                    m.by_tag = q;
                    m.fetched_at = Some(Instant::now());
                    if first {
                        info!("[BzMarket] Bazaar market data loaded ({} products)", m.by_tag.len());
                    }
                }
                None => warn!("[BzMarket] Bazaar API refresh failed"),
            }
            asked = asked_within(Duration::from_secs(60)).await;
        }
    });
}

/// Test hook: install market data directly.
#[doc(hidden)]
pub fn set_for_test(by_tag: HashMap<String, MarketQuote>, names: HashMap<String, String>) {
    let mut m = MARKET.write();
    m.by_tag = by_tag;
    m.name_to_tag = names;
    m.fetched_at = Some(Instant::now());
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// For the tests of other modules: no prices any more, as before
    /// [`set_for_test`].
    pub(crate) fn clear() {
        *MARKET.write() = Market::default();
    }

    /// For the tests of other modules: the product looked like this all day.
    pub(crate) fn note_day(tag: &str, q: MarketQuote) {
        let now = now_secs();
        let samples = |x: f64| (0..143).map(|i| (now - (142 - i) * HISTORY_STEP_SECS, x)).collect();
        let mut h = HISTORY.write();
        h.mids.insert(tag.to_string(), samples(q.mid()));
        h.spreads.insert(tag.to_string(), samples(q.spread_ratio().unwrap()));
    }

    #[test]
    fn only_watched_products_keep_their_sell_offers() {
        let v = serde_json::json!({"products": {
            "BOOK": {"buy_summary": [
                {"amount": 1, "pricePerUnit": 1_300_000.0, "orders": 1},
                {"amount": 3, "pricePerUnit": 1_310_000.5, "orders": 2}]},
            "OTHER": {"buy_summary": [{"amount": 9, "pricePerUnit": 5.0, "orders": 1}]},
        }});
        let watched = ["BOOK", "GONE"].map(String::from).into();
        let offers = parse_offers(&v, &watched);
        assert_eq!(offers.len(), 1);
        assert_eq!(offers["BOOK"], [(1, 1_300_000.0), (3, 1_310_000.5)]);
    }

    #[test]
    fn the_median_offer_needs_a_whole_day() {
        let now = 1_800_000_000;
        let at = |i: u64| now - (143 - i) * HISTORY_STEP_SECS;
        // Bid 100, offer 120 in the first 100 samples, then 90.
        let ask = |i: u64| if i < 100 { 120.0 } else { 90.0 };
        let mids: Vec<_> = (0..144).map(|i| (at(i), (100.0 + ask(i)) / 2.0)).collect();
        let spreads: Vec<_> = (0..144).map(|i| (at(i), (ask(i) - 0.1) / 100.1)).collect();
        let median = median_ask_of(&mids, &spreads, now).unwrap();
        assert!((median - 120.0).abs() < 0.01, "{median}");
        assert_eq!(median_ask_of(&mids[80..], &spreads[80..], now), None, "ten hours only");
    }

    /// The same: its highest buy order was at `bid` all week.
    pub(crate) fn note_week(tag: &str, bid: f64) {
        let today = now_secs() / DAY_SECS;
        let days = (1..=7).map(|ago| (today - ago, bid)).collect();
        HISTORY.write().days.insert(tag.to_string(), days);
    }

    #[test]
    fn recent_trade_is_what_was_sold_against_the_usual() {
        let map = |week: f64| {
            HashMap::from([(
                "A".to_string(),
                MarketQuote { best_bid: 1_000.0, best_ask: 1_100.0, sell_moving_week: week, buy_moving_week: 1e6 },
            )])
        };
        let (mut h, mut week, t0) = (History::default(), 336_000.0, 1_800_000_000);
        for i in 0..40 {
            assert_eq!(recent_trade_in(&h, "A", 1_000.0, t0 + i * 60).is_some(), i >= 30);
            let before = map(week);
            // 10 units a minute; in one minute the oldest half hour leaves the counter.
            week += if i == 20 { -900.0 } else { 10.0 };
            add_trades(&mut h, &before, &map(week), 60, t0 + i * 60);
        }
        let now = t0 + 39 * 60;
        let r = recent_trade_in(&h, "A", 1_000.0, now).unwrap();
        assert!((r - 0.585).abs() < 1e-9, "390 units in 40 min, {r}");
        assert_eq!(recent_trade_in(&h, "B", 1_000.0, now), Some(0.0));
        // Nothing is known about the time between two distant refreshes.
        add_trades(&mut h, &map(week), &map(week + 5_000.0), 900, now + 60);
        assert_eq!(recent_trade_in(&h, "A", 1_000.0, now), Some(r));
        assert_eq!(recent_trade_in(&h, "A", 1_000.0, now + 3 * 3600), None);
    }

    #[test]
    fn shown_names_are_what_the_bazaar_shows_and_lead_back() {
        for (list, shown, tag) in [
            ("legion 5 enchant", "Legion V", "ENCHANTMENT_ULTIMATE_LEGION_5"),
            ("turbo mushrooms 1 enchant", "Turbo Mushrooms I", "ENCHANTMENT_TURBO_MUSHROOMS_1"),
            ("looting 7 enchant", "Looting VII", "ENCHANTMENT_LOOTING_NEW_7"),
            ("L.A.S.R.'s Eye", "L.A.S.R.'s Eye", "GIANT_FRAGMENT_LASER"),
            ("§aGolden Fragment", "Golden Fragment", "GOLDEN_FRAGMENT"),
        ] {
            assert_eq!(shown_name(list), shown);
            let names = HashMap::from([(norm(list), tag.to_string())]);
            assert_eq!(resolve_tag(&norm(shown), &names, |t| t == tag).as_deref(), Some(tag));
        }
        assert_eq!(shown_name("odd 0 enchant"), "odd 0 enchant");
        assert_eq!(shown_name("odd 11 enchant"), "odd 11 enchant");
    }

    #[test]
    fn parses_bids_asks_and_volumes() {
        let v = serde_json::json!({"products":{"ENCHANTED_TITANIUM":{
            "sell_summary":[{"pricePerUnit":17000.0,"amount":10}],
            "buy_summary":[{"pricePerUnit":17600.0,"amount":5}],
            "quick_status":{"sellMovingWeek":168000.0,"buyMovingWeek":336000.0}}}});
        let m = parse_bazaar(&v);
        let q = m["ENCHANTED_TITANIUM"];
        assert_eq!(q.best_bid, 17000.0);
        assert_eq!(q.best_ask, 17600.0);
        assert_eq!(q.instasells_per_hour(), 1000.0);
        assert_eq!(q.turnover_per_hour(), 1000.0 * 17000.0);
    }

    #[test]
    fn history_keeps_spreads_next_to_mids() {
        // A file written before the spreads existed still loads.
        let mut h: History = serde_json::from_str(r#"{"mids":{"A":[[1000,5.0]]}}"#).unwrap();
        assert!(h.spreads.is_empty());
        let q = MarketQuote { best_bid: 99_999.9, best_ask: 110_000.1, sell_moving_week: 1e6, buy_moving_week: 1e6 };
        let quotes: HashMap<String, MarketQuote> = [("A".to_string(), q)].into_iter().collect();
        assert!(add_samples(&mut h, &quotes, 1_100), "first spread sample");
        assert_eq!((h.mids["A"].len(), h.spreads["A"].len()), (1, 1));
        assert!(!add_samples(&mut h, &quotes, 1_160), "nothing due, nothing written");
        for i in 1..=5 {
            assert!(add_samples(&mut h, &quotes, 1_100 + i * HISTORY_STEP_SECS));
        }
        assert_eq!(median_of_samples(&h.spreads["A"]), Some(1.1));
        assert_eq!(median_of_samples(&h.spreads["A"][..5]), None, "under an hour");
        // A day later only the new sample is left.
        assert!(add_samples(&mut h, &quotes, 200_000));
        assert_eq!(h.spreads["A"].len(), 1);
        assert_eq!(MarketQuote { best_bid: 5.0, ..Default::default() }.spread_ratio(), None);
    }

    /// Samples of "A" every 10 min from `from` on, at the bids given and offers
    /// 10% higher.
    fn sample(h: &mut History, from: u64, bids: impl IntoIterator<Item = f64>) {
        for (i, best_bid) in (0..).zip(bids) {
            let best_ask = 0.1 + (best_bid + 0.1) * 1.1;
            let q = MarketQuote { best_bid, best_ask, sell_moving_week: 1e6, buy_moving_week: 1e6 };
            add_samples(h, &HashMap::from([("A".to_string(), q)]), from + i * HISTORY_STEP_SECS);
        }
    }

    #[test]
    fn a_day_is_closed_once_with_its_own_samples() {
        let (day, hour) = (|d: u64| d * DAY_SECS + 300, 3600);
        let mut h = History::default();
        // It rises from 100,000 by 100 every 10 min.
        sample(&mut h, day(20_000), (0..144).map(|i| 100_000.0 + 100.0 * i as f64));
        assert!(h.days.is_empty(), "the day is not over");
        // The first sample of the next day.
        sample(&mut h, day(20_001), [200_000.0]);
        assert_eq!(h.days["A"], [(20_000, 107_150.0)]);
        // The bot goes off at 10:05, with samples of both days, and is back on
        // the morning after.
        sample(&mut h, day(20_001) + 600, vec![200_000.0; 60]);
        assert_eq!(h.mids["A"].first().map(|(t, _)| t / DAY_SECS), Some(20_000));
        assert_eq!(h.days["A"].len(), 1);
        for minutes in 0..30 {
            sample(&mut h, day(20_002) + 9 * hour + 60 * minutes, [300_000.0]);
            assert_eq!(h.days["A"], [(20_000, 107_150.0), (20_001, 200_000.0)]);
        }
        // A day off, too few samples on the next two, and one that is there already.
        for (d, samples) in [(20_004, 11), (20_005, 11), (20_006, 12), (20_007, 144)] {
            sample(&mut h, day(d), vec![400_000.0; samples]);
        }
        h.days.get_mut("A").unwrap().push((20_007, 5.0));
        sample(&mut h, day(20_008), [500_000.0]);
        let days = |h: &History| h.days["A"].iter().map(|(d, _)| *d).collect::<Vec<_>>();
        assert_eq!(days(&h), [20_000, 20_001, 20_006, 20_007]);
        assert_eq!(h.days["A"][2..], [(20_006, 400_000.0), (20_007, 5.0)]);
        // Eight days back are kept.
        sample(&mut h, day(20_009), [500_000.0]);
        assert_eq!(days(&h), [20_001, 20_006, 20_007]);
        sample(&mut h, day(20_030), [500_000.0]);
        assert!(h.days.is_empty());
    }

    #[test]
    fn the_weekly_level_is_the_median_of_the_seven_days_before_today() {
        let now = 20_000 * DAY_SECS + 5_000;
        let level = |ago: &[(u64, f64)]| {
            let days: Vec<(u64, f64)> = ago.iter().map(|(ago, bid)| (20_000 - ago, *bid)).collect();
            week_level_of(&days, now)
        };
        assert_eq!(level(&[]), None);
        assert_eq!(level(&[(2, 100.0), (1, 200.0)]), None);
        assert_eq!(level(&[(5, 100.0), (2, 900.0), (1, 200.0)]), Some(200.0));
        assert_eq!(level(&[(7, 100.0), (5, 300.0), (2, 900.0), (1, 200.0)]), Some(250.0));
        let mut week: Vec<(u64, f64)> = (1..=7).map(|ago| (ago, 10.0 * ago as f64)).collect();
        assert_eq!(level(&week), Some(40.0));
        // Neither today nor the day before the week.
        week.extend([(0, 1e6), (8, 1e6)]);
        assert_eq!(level(&week), Some(40.0));
        assert_eq!(level(&[(8, 100.0), (2, 100.0), (1, 100.0), (0, 100.0)]), None);
    }

    #[test]
    fn the_file_can_be_read_by_the_version_before_and_the_other_way_round() {
        // As a version without the days wrote it, and with days put in from outside.
        let before = r#"{"mids":{"A":[[1000,5.0]]},"spreads":{},"sold":{},"watched":[[600,60]]}"#;
        assert!(serde_json::from_str::<History>(before).unwrap().days.is_empty());
        let days = r#","days":{"TAG":[[20805,266002.0],[20806,270000],[20807,250000.5]]}}"#;
        let seeded = before.strip_suffix('}').unwrap().to_string() + days;
        let h: History = serde_json::from_str(&seeded).unwrap();
        assert_eq!(h.days["TAG"], [(20_805, 266_002.0), (20_806, 270_000.0), (20_807, 250_000.5)]);
        assert_eq!(week_level_of(&h.days["TAG"], 20_808 * DAY_SECS), Some(266_002.0));
        // It had these fields, and serde skips one it doesn't know.
        #[derive(serde::Deserialize)]
        #[allow(dead_code)]
        struct Before {
            mids: HashMap<String, Vec<(u64, f64)>>,
            #[serde(default)]
            spreads: HashMap<String, Vec<(u64, f64)>>,
            #[serde(default)]
            sold: HashMap<String, Vec<(u64, f64)>>,
            #[serde(default)]
            watched: Vec<(u64, u64)>,
        }
        let read: Before = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!((read.mids["A"].len(), read.watched.len()), (1, 1));
    }

    #[test]
    fn day_medians_need_a_whole_day_and_find_the_bid() {
        let now = 200_000;
        // 143 samples, the oldest 23.8 h old; the spreads 3 min later. The
        // price rises over the day, the offers stay 10% over the bids.
        let bid = |i: u64| 100_000.0 + 100.0 * i as f64;
        let ask = |i: u64| 0.1 + (bid(i) + 0.1) * 1.1;
        let at = |i: u64| now - 100 - (142 - i) * HISTORY_STEP_SECS;
        let mids: Vec<(u64, f64)> = (0..143).map(|i| (at(i), (ask(i) + bid(i)) / 2.0)).collect();
        let spreads: Vec<(u64, f64)> = (0..143).map(|i| (at(i) + 180, 1.1)).collect();
        let day = day_medians_of(&mids, &spreads, now).unwrap();
        assert!((day.bid - bid(71)).abs() < 0.01, "{day:?}");
        assert!((day.mid - (ask(71) + bid(71)) / 2.0).abs() < 0.01);
        assert_eq!(day.spread, 1.1);
        // Too young, too many gaps, or no spreads: no day.
        assert_eq!(day_medians_of(&mids[10..], &spreads, now), None);
        assert_eq!(day_medians_of(&mids, &spreads[10..], now), None);
        let gaps: Vec<(u64, f64)> = mids.iter().step_by(3).copied().collect();
        assert_eq!(day_medians_of(&gaps, &spreads, now), None);
        assert_eq!(day_medians_of(&mids, &[], now), None);
        // A bid needs a spread from about the same time...
        assert_eq!(bids_of(&mids, &spreads).len(), 143);
        assert!(bids_of(&mids, &[]).is_empty());
        assert!(bids_of(&[(5_000, 10.0)], &[(4_399, 1.1), (5_601, 1.1)]).is_empty());
        assert_eq!(bids_of(&[(5_000, 10.0)], &[(4_400, 1.0)]), vec![(5_000, 9.9)]);
        // ...without one the mid price stands in.
        let apart: Vec<(u64, f64)> = (0..143).map(|i| (at(i) - 20_000, 1.1)).collect();
        let rare: Vec<(u64, f64)> = mids.iter().map(|(t, m)| (t + 100_000, *m)).collect();
        let day = day_medians_of(&rare, &apart, now + 100_000).unwrap();
        assert_eq!(day.bid, day.mid);
    }

    #[test]
    fn the_medians_of_a_day_come_with_the_weekly_level() {
        let q = MarketQuote { best_bid: 99_999.9, best_ask: 110_000.0, ..Default::default() };
        note_day("WEEK_TEST", q);
        assert_eq!(day_medians("WEEK_TEST").unwrap().week, None);
        note_week("WEEK_TEST", 80_000.0);
        // Night orders take it from here, tips and own picks from `usual`.
        assert_eq!(day_medians("WEEK_TEST").unwrap().week, Some(80_000.0));
        assert_eq!(usual("WEEK_TEST").week, Some(80_000.0));
    }

    #[test]
    fn books_resolve_only_through_coflnets_list() {
        // Names and ids from Coflnet's item list and Hypixel's product list.
        let names: HashMap<String, String> = [
            ("legion 1 enchant", "ENCHANTMENT_ULTIMATE_LEGION_1"),
            ("duplex 1 enchant", "ENCHANTMENT_ULTIMATE_REITERATE_1"),
            ("looting 7 enchant", "ENCHANTMENT_LOOTING_NEW_7"),
            ("vampiric vitality 5 enchant", "ENCHANTMENT_MANA_VAMPIRE_5"),
            ("wrong level 2 enchant", "ENCHANTMENT_WRONG_LEVEL_3"),
            ("not traded 1 enchant", "ENCHANTMENT_NOT_TRADED_1"),
            ("fine jasper gemstone", "FINE_JASPER_GEM"),
        ]
        .iter()
        .map(|(n, t)| (n.to_string(), t.to_string()))
        .collect();
        let product = |t: &str| {
            ["ENCHANTMENT_LOOTING_7", "ENCHANTMENT_GROWTH_1", "ENCHANTED_TITANIUM"].contains(&t)
                || (t != "ENCHANTMENT_NOT_TRADED_1" && names.values().any(|v| v == t))
        };
        let tag = |n: &str| resolve_tag(&norm(n), &names, product);
        assert_eq!(tag("Legion I").as_deref(), Some("ENCHANTMENT_ULTIMATE_LEGION_1"));
        assert_eq!(tag("§d§lDuplex I").as_deref(), Some("ENCHANTMENT_ULTIMATE_REITERATE_1"));
        assert_eq!(tag("Looting VII").as_deref(), Some("ENCHANTMENT_LOOTING_NEW_7"));
        assert_eq!(tag("Vampiric Vitality V").as_deref(), Some("ENCHANTMENT_MANA_VAMPIRE_5"));
        // Another level, a book not in the list, a level that does not match
        // and an id that is not traded: no tag rather than a wrong one.
        assert_eq!(tag("Legion II"), None);
        assert_eq!(tag("Growth I"), None);
        assert_eq!(tag("Wrong Level II"), None);
        assert_eq!(tag("Not Traded I"), None);
        // Ordinary items as before.
        assert_eq!(tag("Fine Jasper Gemstone").as_deref(), Some("FINE_JASPER_GEM"));
        assert_eq!(tag("Enchanted Titanium").as_deref(), Some("ENCHANTED_TITANIUM"));
        assert_eq!(tag("Unknown Thing"), None);
    }
}
