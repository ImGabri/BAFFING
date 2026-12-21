# Research: making bazaar flipping more profitable

2026-12-21. Based on three reports in `/root/backtest/bazaar/`:

- `pnl-forensics.md`: every bazaar trade of Dec 17–21, rebuilt from Hypixel's own chat lines.
- `code-audit.md`: where the code loses money.
- `strategy-research.md`: public guides and tools, an hour of live order-book polls, and a 10-day backtest over 232 items. Its fill model was checked against 1,007 real orders.

All margins use this account's 1.125% tax (one Bazaar Flipper level).

## What the bazaar actually earned

**+83.9M from Dec 17 16:13 to Dec 21 10:30 UTC.** That is about 2.3M per online hour, a 4.8% return on 1.76B bought. Of 652 sales, 639 made money and 13 lost.

| Day | Realised |
|---|---|
| 12-17 (from 16:13) | +14.2M |
| 12-18 | +27.9M |
| 12-19 | +15.1M |
| 12-20 | +33.6M |
| 12-21 (to 10:30) | −6.95M (+3.7M without the Packmaster dump) |

- **78% of all losses was one event.** "Sell Inventory Now" in the 2-stack rule dumped 15 Packmaster Shards bought for 45.1M at 34.5M. The rule is now off by default (`bazaar_instasell_leftovers`). Leftovers get sell offers instead.
- **Every losing trade was held across a night or a break.** The 485 trades bought and sold within one online session had no loss at all.
- **The bot's own profit lines were wrong.** They added up to +91.2M against +83.9M actual:
  - the wrong order's price was taken as the cost;
  - the whole cost was dropped at the first partial sale;
  - Coflnet's cumulative per-item profit was reported as one sale's profit;
  - instasells were never counted.

  The web panel's BZ figure was only Coflnet's last 10 flips.

## What limits profit

Not purse and not order slots, but **GUI actions**. Orders averaged 2.75M coins, about 1.5% of the item's hourly volume, so a whole buy → claim → sell → claim cycle earned only 0.1–0.15M. In the model, today's behaviour gives 2.5M per online hour against 2.3M real, so the absolute level matches.

| Policy (model, 10 days, 232 items) | M per online hour |
|---|---|
| Today's behaviour | 2.5 |
| Sizes 5% of hourly volume, cap 15M (validated range) | **6.4** |
| Sizes 10% of hourly volume, cap 30M | 11.9 (10.4–13.6 with competition ×2 / ×0) |
| Real Coflnet recommendations replayed with the same rules | ≈ 1.9 → ≈ 12 |

The planning number is 6–10M per online hour. Sizes above about 5% of volume are extrapolated, and Coflnet's own feed says only 5–8M/h of spread is unclaimed across the whole bazaar.

## What was built (this update)

| Change | Where |
|---|---|
| **Order size**: 5% of hourly instasell volume, at least Coflnet's amount, max 15M and 2 stacks | `src/bazaar_gates.rs` |
| **Buy checks** against live prices: net margin 2–40% after tax, turnover ≥ 20M/h, ≤ 10% above the 24 h median; an outbid recommendation joins the top bid | `src/bazaar_gates.rs`, `src/bazaar_market.rs` |
| **One lot per item**: no buy while a buy order for it is open or unsold units are held, unless the new price is within 2% of their cost | `src/bazaar_gates.rs` |
| **Skip list**: Refined Tungsten/Umber/Diamond/Mithril, Tungsten/Umber Key, Summoning Eye, Booster Cookie, Recombobulator, Wet Sponge, Ultimate Wise V; attribute shards and essences always | `bazaar_buy_skip_items` |
| **No-exit block**: a lot without a Coflnet sell recommendation for 10 min gets a sell offer from the bot, and the item isn't bought again for 24 h | `inventory_lister` |
| **Sell floor**: never below break-even after tax for 2 h, then at most 5% under cost; never above the lowest offer unless the floor requires it | `src/bazaar_pricing.rs` |
| **Calmer repricing**: sell offers relist only after 30 min and only on a real market move, max 3 relists; buy orders cancel after 30 min unfilled instead of 5; partly filled buys stay open | `src/bazaar_pricing.rs`, `bot/client.rs` |
| **Offer records survive restarts**, so offers holding the top aren't age-cancelled after every break | `bazaar_sell_offers.json` |
| **Before breaks of 15+ min**, unfilled buy orders are cancelled; sell offers stay up | `pre_break_refresh` |
| **Login cleanup no longer holds AH flips** (it cost 7–18M/week; its clicks give way to buys anyway) | `startup_cleanup_huge_flip_profit = 0` |
| **Exact profit ledger** from Hypixel's claim lines (FIFO, instasells included); panel and digest use it | `src/bazaar_ledger.rs` |
| Market data refreshes once a minute, never inside the AH flip window, so it doesn't take CPU from buys | `src/bazaar_market.rs` |

## Item notes (backtest, Dec 11–21)

- **Consistent winners:** Stock of Stonks, Plasma, Hypergolic Gabagool, Power Dragon Shard, Precursor Gear, Glacite Jewel, Fine/Flawless Sapphire and Ruby, Flawless Jasper, Enchanted Titanium, Wither Blood, Enchanted Glowstone, Rusty Coin, Soulflow.
- **Fuming Potato Book** is fine but the most contested item. Never chase its undercuts.
- **Risky:** Enchanted Tropical Fish (+170% in 10 days). The 24 h spike check covers it.
- **Mayor:** Paul takes office Dec 22 22:15 UTC, so recheck the list then. Glossy Gemstone is weak while Cole is mayor.

## Next steps once this has run for a day

1. Compare the ledger's realised profit per online hour with the 2.3M baseline.
2. If fills stay under about 20 minutes, raise `bazaar_buy_volume_share_percent` to 10 and `bazaar_buy_max_order_value` to 30M (the 12M/h setting in the model).
3. Measure AH flips that arrive while the bot is in a bazaar menu. If they cost more than about 1M per bazaar-hour, trim bazaar activity during the busiest AH hours.
