//! Bazaar cost basis and realised profit, from Hypixel's own chat lines.
//!
//! INTERFACE STUB (2026-12-21): the signatures below are what the trading
//! rules (bazaar buy gates, sell floor) code against. The FIFO implementation
//! fed by the "Claimed Nx ITEM worth W coins bought for P each!" /
//! "Claimed C coins from selling Nx ITEM at P each!" / "Sold Nx ITEM for C
//! coins!" lines replaces the bodies.

/// Record a claimed buy-order fill: `count` units bought at `price_each`.
pub fn record_buy_claim(item_name: &str, count: u64, price_each: f64) {
    let _ = (item_name, count, price_each);
}

/// Record a sale (sell-offer claim or instasell) of `count` units that paid
/// `coins` after tax. Returns the realised profit against the FIFO cost of
/// those units, or None when the cost of some of them is unknown.
pub fn record_sale(item_name: &str, count: u64, coins: f64) -> Option<f64> {
    let _ = (item_name, count, coins);
    None
}

/// Units of this item bought and not yet sold (in the inventory or on offer).
pub fn held_units(item_name: &str) -> u64 {
    let _ = item_name;
    0
}

/// Average cost per unit of the held units (FIFO lots), None if none held or
/// unknown.
pub fn avg_cost(item_name: &str) -> Option<f64> {
    let _ = item_name;
    None
}

/// Unix seconds when the oldest held lot of this item was bought.
pub fn oldest_lot_unix(item_name: &str) -> Option<u64> {
    let _ = item_name;
    None
}
