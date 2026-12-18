# Live market snapshot: which Hypixel SkyBlock flips are profitable on 2026-12-18

Reading notes for the writer:
- Everything here is computed from public API responses fetched on 2026-12-18 between 09:01 and 09:24 UTC. Prices on the Bazaar change within minutes, so treat every table as an example of what the scanner prints, not as a list to act on. Re-run the script (section 7) for current numbers.
- Data timestamps: Bazaar `lastUpdated` = 2026-12-18 09:01:06 UTC (1797584466432), 2,263 products. Auctions `lastUpdated` = 09:01:10 UTC (1797584470508), all 43 pages, 42,783 auctions. Ended auctions: 21 one-minute snapshots, 09:00:10 to 09:22:10 UTC. Election `lastUpdated` = 08:57:19 UTC. Items resource `lastUpdated` = 2026-12-16 00:20:28 UTC. Coflnet flip lists fetched 09:01 to 09:03 UTC, Coflnet price histories 09:05 to 09:08 UTC, Coflnet item prices 09:10 to 09:24 UTC. NotEnoughUpdates recipe repository at commit 355c837c (2026-12-17 19:50 UTC).
- "bid" = highest standing buy order, "ask" = lowest standing sell offer. A flipper buys near the bid and sells near the ask.
- "researcher-computed" marks a number I calculated from the cited API response. The formula is stated next to it or in section 7.
- Mechanics used as inputs were re-checked against the community wiki on 2026-12-18 (see the verification log at the end): Bazaar tax 1.25% on all sales, 1.125% and 1.0% with the Bazaar Flipper perk; at most 71,680 units per order (256 for unstackable items); 14 orders and offers at once, 21 and 28 with the perk; a 15B-coin daily order-value limit and at most 1B coins on sell offer at once; 0.1-coin price steps — [Wiki: Bazaar](https://hypixelskyblock.minecraft.wiki/w/Bazaar). NPC sales are capped at 500M coins per day — [Wiki: Coins](https://hypixelskyblock.minecraft.wiki/w/Coins). BIN listing fee 1% below 10M, 2% from 10M to 100M, 2.5% above 100M, plus up to 1% tax when collecting more than 1M, and 14 active auctions per player — [Wiki: Auction House](https://hypixelskyblock.minecraft.wiki/w/Auction_House).
- The reusable script is `/home/user/BAFFING/tools/flip-scan/bazaar_scan.py`. The one-off analysis scripts for sections 3 to 5 were left outside the repository on purpose (the assignment allowed only one new file); they are in `/tmp/claude-0/s/324108501543/scratchpad/live/scripts/` and that folder is temporary.

## 1. Bazaar order flips: which products are profitable right now, and how far can the ranking be trusted?

### Takeaway
At 09:01:06 UTC, 1,805 of 1,817 two-sided products had a top-of-book spread wider than the 1.25% tax, 608 passed the liquidity filters, and 70 of those were estimated at 1M coins/hour or more at a 10% capture share. The ranking is dominated by spreads that were temporarily blown out: for the top 30, the same volumes priced at each product's 24-hour median margin give 49.74M coins/hour in total instead of 100.55M, and 24 of the 30 had a margin more than 1.5 times their 24-hour median.

### Cited Findings

Which side of the book each API field is
- The API documentation says `buy_summary` and `sell_summary` are "the current top 30 orders for each transaction type", `sellPrice` and `buyPrice` in `quick_status` are "the weighted average of the top 2% of orders by volume", `movingWeek` is "the historic transacted volume from last 7d + live state", and `sellOrders` / `buyOrders` are "the count of active orders" — [Hypixel API docs](https://api.hypixel.net/)
- `sell_summary` holds the standing BUY orders (what an instant-seller receives; first entry is the highest bid) and `buy_summary` holds the standing SELL offers (what an instant-buyer pays; first entry is the lowest ask). Check against the data, researcher-computed: in all 1,817 products with orders on both sides the lowest `buy_summary` price is at or above the highest `sell_summary` price (0 crossed books); `buy_summary` is sorted ascending in all 2,263 products and `sell_summary` descending in all 2,263; 446 products have at least one empty side — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar)
- It follows that `quick_status.sellMovingWeek` (units instant-sold in 7 days) is the flow that fills buy orders, `buyMovingWeek` (units instant-bought) is the flow that fills sell offers, `sellOrders` / `sellVolume` count the buy orders, and `buyOrders` / `buyVolume` count the sell offers. Example: Enchanted Diamond has `sellOrders` 21 and 6 price levels in `sell_summary`, `buyOrders` 1,792 and 30 levels in `buy_summary` — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar)
- The summaries are a truncated view of the top of each book. Researcher-computed: no side has more than 30 price levels (948 sides have exactly 30), and 3,176 of 3,725 non-empty sides show fewer orders than `quick_status` counts, including sides with far fewer than 30 levels (Corrupted Bait: 13 of 18 buy orders shown, 164,821 of 385,523 units). Depth figures below are therefore exact near the top and a lower bound further down — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar)
- `quick_status` prices are not the top of the book. Researcher-computed: `sellPrice` differs from the highest bid by more than 1% in 340 of 1,817 two-sided products and `buyPrice` differs from the lowest ask by more than 1% in 286. Extreme case: Heavy Pearl `sellPrice` 3,576.1 against a top bid of 206,670.5, because one buy order for 71,678 units at 0.1 coins dominates the volume-weighted average. The scanner uses the summaries, never `quick_status` prices — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar)

Scanner output (verbatim from `python3 -I /home/user/BAFFING/tools/flip-scan/bazaar_scan.py --bazaar-file ... --items-file ...` on the 09:01:06 UTC files; the only edit is that its heading levels are pushed down so they nest under this section) — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Hypixel API: items](https://api.hypixel.net/v2/resources/skyblock/items)

#### Bazaar flip scan

- Data timestamp (bazaar `lastUpdated`): 2026-12-18 09:01:06 UTC (1797584466432)
- Products: 2263; with orders on both sides: 1817; one side empty: 446
- Book-side check: lowest `buy_summary` price >= highest `sell_summary` price in 1817 of 1817 two-sided books (0 crossed), so `buy_summary` = sell offers (asks) and `sell_summary` = buy orders (bids)
- Parameters: tax 1.250% on the sale, tick 0.1, capture share 10%, min weekly volume 10,000 units on each side, min 5 orders on each side, max spread 75%
- Formulas: buy_at = bid + tick; sell_at = ask - tick; profit/unit = sell_at x (1 - tax) - buy_at; net margin % = profit/unit / buy_at; spread % = (ask - bid) / ask; units/h = capture_share x min(sellMovingWeek, buyMovingWeek) / 168; coins/h = units/h x profit/unit; capital/h = units/h x buy_at
- Every units/h, coins/h, capital/h and per-day figure below is an ESTIMATE, not a measurement. Assumptions: you capture 10% of the slower side's 7-day flow (the API has no fill data, so this share is a guess and the result is linear in it), spread evenly over 168 hours; both orders fill at the top-of-book prices of this one instant; order slots (14 to 28), the 71,680-unit order cap and the daily order value limit are ignored; your own orders do not move the price
- Depth columns: units resting within 1% of the top price; a trailing + means every price level the API returned is inside the band and more orders exist, so the real depth is larger. Orders B/S = count of buy orders / sell offers. Flag WIDE = spread over 50% (ask more than double the bid; often a thin or manipulated book)

##### 1. Bazaar order flips

1817 two-sided products; 1805 profitable after tax at top of book; 608 pass all filters; 743 have a spread over 50% (flagged WIDE).

###### 1a. Top 30 by estimated coins/hour

Est. coins/h is an estimate under the assumptions listed at the top (10% capture share, top-of-book prices, no slot or order limits). Rows flagged WIDE usually have a collapsed or manipulated side and rarely fill at the listed prices.

| # | Product | Bid | Ask | Spread % | Net margin % | Wk insta-sell | Wk insta-buy | Est. units/h | Est. coins/h | Est. capital/h | Bid depth 1% | Ask depth 1% | Orders B/S | Flag |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Plasma (`PLASMA`) | 176,835 | 311,357 | 43.21 | 73.87 | 95.06k | 120.68k | 56.6 | 7.39M | 10.01M | 152 | 156 | 40/109 |  |
| 2 | Enchanted Tropical Fish (`ENCHANTED_CLOWNFISH`) | 14,013 | 18,511 | 24.30 | 30.44 | 2.54M | 2.34M | 1,395 | 5.95M | 19.56M | 14.76k | 9.91k | 35/1308 |  |
| 3 | Enchantment Ultimate Chimera 1 (`ENCHANTMENT_ULTIMATE_CHIMERA_1`) | 20,394,626 | 21,499,998 | 5.14 | 4.10 | 13.76k | 11.26k | 6.7 | 5.61M | 136.67M | 153 | 139 | 59/626 |  |
| 4 | Kismet Feather (`KISMET_FEATHER`) | 1,412,754 | 1,530,486 | 7.69 | 6.98 | 94.05k | 113.57k | 56.0 | 5.52M | 79.09M | 2.29k+ | 2.43k | 144/32 |  |
| 5 | Heavy Pearl (`HEAVY_PEARL`) | 206,670 | 333,333 | 38.00 | 59.27 | 71.65k | 113.45k | 42.6 | 5.22M | 8.81M | 1.17k | 972 | 7/188 |  |
| 6 | Enchanted Ink Sac (`ENCHANTED_INK_SACK`) | 12,638 | 17,011 | 25.71 | 32.92 | 1.83M | 2.85M | 1,088 | 4.53M | 13.75M | 92.72k+ | 11.28k | 706/1584 |  |
| 7 | Booster Cookie (`BOOSTER_COOKIE`) | 13,904,659 | 14,194,000 | 2.04 | 0.80 | 56.00k | 83.40k | 33.3 | 3.73M | 463.51M | 59 | 347+ | 1649/472 |  |
| 8 | Pumpkin Guts (`PUMPKIN_GUTS`) | 510,013 | 909,065 | 43.90 | 76.02 | 15.22k | 21.58k | 9.1 | 3.51M | 4.62M | 4.36k | 1.59k | 36/46 |  |
| 9 | Umber Key (`UMBER_KEY`) | 3,318,376 | 3,799,991 | 12.67 | 13.08 | 13.44k | 55.37k | 8.0 | 3.47M | 26.55M | 449+ | 1.10k+ | 80/57 |  |
| 10 | Golden Tooth (`GOLDEN_TOOTH`) | 122,005 | 136,869 | 10.86 | 10.78 | 441.46k | 1.56M | 262.8 | 3.46M | 32.06M | 7.71k+ | 848 | 42/2644 |  |
| 11 | Whale Bait (`WHALE_BAIT`) | 6,104 | 9,061 | 32.64 | 46.60 | 1.94M | 4.95M | 1,152 | 3.28M | 7.03M | 29.84k | 32.66k | 31/1232 |  |
| 12 | Refined Tungsten (`REFINED_TUNGSTEN`) | 2,760,398 | 2,999,998 | 7.99 | 7.32 | 26.81k | 35.00k | 16.0 | 3.23M | 44.05M | 918+ | 86 | 910/50 |  |
| 13 | Gemstone Mixture (`GEMSTONE_MIXTURE`) | 2,146,860 | 2,252,448 | 4.69 | 3.61 | 66.75k | 123.39k | 39.7 | 3.08M | 85.29M | 500 | 283+ | 568/79 |  |
| 14 | Precursor Gear (`PRECURSOR_GEAR`) | 329,077 | 521,636 | 36.91 | 56.53 | 26.26k | 30.90k | 15.6 | 2.91M | 5.14M | 170 | 89 | 249/4260 |  |
| 15 | Enchanted Sponge (`ENCHANTED_SPONGE`) | 16,703 | 20,347 | 17.91 | 20.29 | 1.43M | 1.80M | 852.4 | 2.89M | 14.24M | 9.53k | 5.99k | 26/1387 |  |
| 16 | Summoning Eye (`SUMMONING_EYE`) | 1,218,003 | 1,291,799 | 5.71 | 4.73 | 81.68k | 102.40k | 48.6 | 2.80M | 59.22M | 1.04k | 124 | 293/849 |  |
| 17 | Glacite Amalgamation (`GLACITE_AMALGAMATION`) | 1,788,854 | 1,978,883 | 9.60 | 9.24 | 28.39k | 37.18k | 16.9 | 2.79M | 30.23M | 412 | 74 | 615/50 |  |
| 18 | Essence Safari (`ESSENCE_SAFARI`) | 2,003 | 2,530 | 20.85 | 24.76 | 9.26M | 19.33M | 5,513 | 2.73M | 11.04M | 251.43k | 103.07k | 83/528 |  |
| 19 | Glistening Scale (`GLISTENING_SCALE`) | 440,018 | 491,955 | 10.56 | 10.41 | 98.38k | 155.86k | 58.6 | 2.68M | 25.77M | 3.58k | 116 | 176/36 |  |
| 20 | Griffin Feather (`GRIFFIN_FEATHER`) | 110,778 | 115,803 | 4.34 | 3.23 | 2.37M | 1.24M | 737.4 | 2.64M | 81.69M | 42.30k | 3.50k | 22/1187 |  |
| 21 | Emperor's Skull (`DIVER_FRAGMENT`) | 2,010,006 | 2,455,764 | 18.15 | 20.65 | 10.63k | 11.45k | 6.3 | 2.63M | 12.72M | 266 | 450 | 12/33 |  |
| 22 | Enchanted Copper Block (`ENCHANTED_COPPER_BLOCK`) | 245,010 | 269,682 | 9.15 | 8.69 | 203.68k | 350.52k | 121.2 | 2.58M | 29.70M | 3.27k | 3.30k | 349/120 |  |
| 23 | Soulflow (`SOULFLOW`) | 31,889 | 37,405 | 14.75 | 15.83 | 798.39k | 1.50M | 475.2 | 2.40M | 15.15M | 45.16k | 2.71k | 49/615 |  |
| 24 | Absolute Ender Pearl (`ABSOLUTE_ENDER_PEARL`) | 37,257 | 44,767 | 16.77 | 18.65 | 562.05k | 614.30k | 334.6 | 2.33M | 12.46M | 16.54k | 6.29k | 47/168 |  |
| 25 | Tungsten Key (`TUNGSTEN_KEY`) | 3,105,767 | 3,424,699 | 9.31 | 8.89 | 14.01k | 60.27k | 8.3 | 2.30M | 25.90M | 355 | 833+ | 49/71 |  |
| 26 | Cane Knot (`CANE_KNOT`) | 227,122 | 353,449 | 35.74 | 53.68 | 31.21k | 49.79k | 18.6 | 2.26M | 4.22M | 1.37k | 700+ | 7/204 |  |
| 27 | Compacted Wild Rose (`COMPACTED_WILD_ROSE`) | 49,486 | 76,431 | 35.25 | 52.52 | 365.00k | 145.10k | 86.4 | 2.24M | 4.27M | 96.03k+ | 135 | 112/231 |  |
| 28 | Shard Hideonwall (`SHARD_HIDEONWALL`) | 45,699 | 153,889 | 70.30 | 232.54 | 35.33k | 72.70k | 21.0 | 2.23M | 961.01k | 593 | 2.13k | 114/91 | WIDE |
| 29 | Shard Special Zealot (`SHARD_SPECIAL_ZEALOT`) | 20,500 | 72,624 | 71.77 | 249.83 | 68.95k | 83.31k | 41.0 | 2.10M | 841.37k | 3.10k | 959 | 417/31 | WIDE |
| 30 | Enchanted Glowstone (`ENCHANTED_GLOWSTONE`) | 136,005 | 166,443 | 18.29 | 20.85 | 160.23k | 121.18k | 72.1 | 2.05M | 9.81M | 7.48k+ | 2.13k | 48/65 |  |

###### 1b. Top 30 by return on capital (net margin per round trip)

Capital/h = units/h x buy_at, so coins/h divided by capital/h is the net margin: this ranks by profit per coin deployed per cycle. Only unflagged products (spread <= 50%) estimated at 500.00k coins/h or more are listed, so tiny or broken books do not fill the table. The Est. columns are the same estimates as in 1a.

| # | Product | Bid | Ask | Spread % | Net margin % | Wk insta-sell | Wk insta-buy | Est. units/h | Est. coins/h | Est. capital/h | Bid depth 1% | Ask depth 1% | Orders B/S | Flag |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Shard Quartzfang (`SHARD_QUARTZFANG`) | 121,090 | 237,075 | 48.92 | 93.34 | 14.45k | 28.53k | 8.6 | 971.85k | 1.04M | 2.67k | 1.52k | 52/108 |  |
| 2 | Poison Sample (`POISON_SAMPLE`) | 143,004 | 268,336 | 46.71 | 85.30 | 15.73k | 13.84k | 8.2 | 1.00M | 1.18M | 2.05k | 371 | 516/42 |  |
| 3 | Shard Thunder (`SHARD_THUNDER`) | 6,001 | 11,149 | 46.18 | 83.46 | 187.32k | 213.98k | 111.5 | 558.46k | 669.10k | 42.28k | 60 | 545/59 |  |
| 4 | Wilted Rose (`ENDSTONE_ROSE`) | 8,029 | 14,536 | 44.77 | 78.78 | 236.88k | 158.86k | 94.6 | 598.11k | 759.23k | 15.90k | 2.24k | 15/210 |  |
| 5 | Pumpkin Guts (`PUMPKIN_GUTS`) | 510,013 | 909,065 | 43.90 | 76.02 | 15.22k | 21.58k | 9.1 | 3.51M | 4.62M | 4.36k | 1.59k | 36/46 |  |
| 6 | Plasma (`PLASMA`) | 176,835 | 311,357 | 43.21 | 73.87 | 95.06k | 120.68k | 56.6 | 7.39M | 10.01M | 152 | 156 | 40/109 |  |
| 7 | Shard Bal (`SHARD_BAL`) | 170,878 | 292,072 | 41.49 | 68.79 | 13.28k | 30.79k | 7.9 | 928.87k | 1.35M | 1.00k | 409 | 224/50 |  |
| 8 | Hotspot Bait (`HOTSPOT_BAIT`) | 3,032 | 5,163 | 41.28 | 68.16 | 505.40k | 1.02M | 300.8 | 621.75k | 912.13k | 5.72k | 49.79k+ | 17/1753 |  |
| 9 | Shard Barbarian Duke X (`SHARD_BARBARIAN_DUKE_X`) | 105,873 | 175,705 | 39.74 | 63.88 | 22.27k | 55.67k | 13.3 | 896.62k | 1.40M | 406 | 735 | 446/9 |  |
| 10 | Ectoplasm (`ECTOPLASM`) | 231,318 | 381,325 | 39.34 | 62.79 | 21.97k | 26.62k | 13.1 | 1.90M | 3.03M | 1.77k | 1.94k | 28/33 |  |
| 11 | Heavy Pearl (`HEAVY_PEARL`) | 206,670 | 333,333 | 38.00 | 59.27 | 71.65k | 113.45k | 42.6 | 5.22M | 8.81M | 1.17k | 972 | 7/188 |  |
| 12 | Gabagool Distillate (`CRUDE_GABAGOOL_DISTILLATE`) | 3,251 | 5,171 | 37.14 | 57.09 | 1.93M | 714.31k | 425.2 | 789.00k | 1.38M | 650.61k+ | 24.72k+ | 129/636 |  |
| 13 | Precursor Gear (`PRECURSOR_GEAR`) | 329,077 | 521,636 | 36.91 | 56.53 | 26.26k | 30.90k | 15.6 | 2.91M | 5.14M | 170 | 89 | 249/4260 |  |
| 14 | Enchanted Raw Rabbit (`ENCHANTED_RABBIT`) | 1,234 | 1,934 | 36.18 | 54.70 | 1.78M | 1.40M | 833.3 | 562.66k | 1.03M | 117.81k | 13.89k | 41/954 |  |
| 15 | Hot Potato Book (`HOT_POTATO_BOOK`) | 37,442 | 58,336 | 35.82 | 53.86 | 56.25k | 415.14k | 33.5 | 675.11k | 1.25M | 285 | 995+ | 21/1965 |  |
| 16 | Cane Knot (`CANE_KNOT`) | 227,122 | 353,449 | 35.74 | 53.68 | 31.21k | 49.79k | 18.6 | 2.26M | 4.22M | 1.37k | 700+ | 7/204 |  |
| 17 | Compacted Wild Rose (`COMPACTED_WILD_ROSE`) | 49,486 | 76,431 | 35.25 | 52.52 | 365.00k | 145.10k | 86.4 | 2.24M | 4.27M | 96.03k+ | 135 | 112/231 |  |
| 18 | Shard Sphinx (`SHARD_SPHINX`) | 6,501 | 9,790 | 33.60 | 48.71 | 479.85k | 537.79k | 285.6 | 904.41k | 1.86M | 23.63k | 20.48k | 15/267 |  |
| 19 | Shard Thorn (`SHARD_THORN`) | 203,867 | 303,744 | 32.88 | 47.13 | 11.28k | 16.37k | 6.7 | 644.82k | 1.37M | 7.41k | 897 | 49/95 |  |
| 20 | Whale Bait (`WHALE_BAIT`) | 6,104 | 9,061 | 32.64 | 46.60 | 1.94M | 4.95M | 1,152 | 3.28M | 7.03M | 29.84k | 32.66k | 31/1232 |  |
| 21 | Enchanted Red Sand Cube (`ENCHANTED_RED_SAND_CUBE`) | 188,254 | 278,352 | 32.37 | 46.01 | 15.52k | 22.26k | 9.2 | 799.98k | 1.74M | 68 | 1.35k | 26/5 |  |
| 22 | Amalgamated Crimsonite (`AMALGAMATED_CRIMSONITE_NEW`) | 130,098 | 188,668 | 31.04 | 43.21 | 17.53k | 77.52k | 10.4 | 586.43k | 1.36M | 7.29k | 3.63k | 476/20 |  |
| 23 | Enchanted Rotten Flesh (`ENCHANTED_ROTTEN_FLESH`) | 525.3 | 754.2 | 30.35 | 41.73 | 9.73M | 5.97M | 3,551 | 778.55k | 1.87M | 67.19k | 286.73k | 124/416 |  |
| 24 | Essence Diamond (`ESSENCE_DIAMOND`) | 276 | 393.3 | 29.82 | 40.63 | 13.56M | 13.41M | 7,984 | 895.65k | 2.20M | 287.95k | 295.45k | 58/229 |  |
| 25 | Enchanted Birch Log (`ENCHANTED_BIRCH_LOG`) | 1,424 | 1,989 | 28.41 | 37.93 | 2.52M | 1.69M | 1,003 | 541.94k | 1.43M | 221.29k | 74.87k+ | 147/684 |  |
| 26 | Silver Fang (`SILVER_FANG`) | 13,102 | 17,999 | 27.20 | 35.65 | 202.59k | 497.79k | 120.6 | 563.29k | 1.58M | 36.23k | 7.28k | 8/128 |  |
| 27 | Enchanted Cooked Salmon (`ENCHANTED_COOKED_SALMON`) | 251,301 | 343,947 | 26.94 | 35.16 | 39.15k | 20.54k | 12.2 | 1.08M | 3.07M | 19.70k+ | 51 | 18/86 |  |
| 28 | Shard Rabbit Mafioso (`SHARD_RABBIT_MAFIOSO`) | 86,781 | 118,696 | 26.89 | 35.07 | 33.70k | 38.62k | 20.1 | 610.52k | 1.74M | 1.91k | 225 | 35/272 |  |
| 29 | Grand Experience Bottle (`GRAND_EXP_BOTTLE`) | 3,596 | 4,898 | 26.59 | 34.50 | 1.75M | 3.89M | 1,042 | 1.29M | 3.75M | 10.82k | 69.49k+ | 82/895 |  |
| 30 | Enchanted Mycelium Cube (`ENCHANTED_MYCELIUM_CUBE`) | 146,009 | 197,322 | 26.00 | 33.45 | 22.41k | 24.61k | 13.3 | 651.61k | 1.95M | 54 | 343 | 37/18 |  |

###### 1c. Top 15 for a budget of 5.00M coins

One product at a time, capital turning over once per hour: units/h = min(estimated units/h, floor(budget / buy_at)). Estimates under the same assumptions as 1a, plus the assumption that the whole budget completes one buy-and-sell round trip every hour.

| # | Product | Bid | Ask | Spread % | Net margin % | Wk insta-sell | Wk insta-buy | Est. units/h | Est. coins/h | Est. capital/h | Bid depth 1% | Ask depth 1% | Orders B/S | Flag |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Plasma (`PLASMA`) | 176,835 | 311,357 | 43.21 | 73.87 | 95.06k | 120.68k | 28 | 3.66M | 4.95M | 152 | 156 | 40/109 |  |
| 2 | Pumpkin Guts (`PUMPKIN_GUTS`) | 510,013 | 909,065 | 43.90 | 76.02 | 15.22k | 21.58k | 9 | 3.49M | 4.59M | 4.36k | 1.59k | 36/46 |  |
| 3 | Heavy Pearl (`HEAVY_PEARL`) | 206,670 | 333,333 | 38.00 | 59.27 | 71.65k | 113.45k | 24 | 2.94M | 4.96M | 1.17k | 972 | 7/188 |  |
| 4 | Precursor Gear (`PRECURSOR_GEAR`) | 329,077 | 521,636 | 36.91 | 56.53 | 26.26k | 30.90k | 15 | 2.79M | 4.94M | 170 | 89 | 249/4260 |  |
| 5 | Whale Bait (`WHALE_BAIT`) | 6,104 | 9,061 | 32.64 | 46.60 | 1.94M | 4.95M | 819 | 2.33M | 5.00M | 29.84k | 32.66k | 31/1232 |  |
| 6 | Cane Knot (`CANE_KNOT`) | 227,122 | 353,449 | 35.74 | 53.68 | 31.21k | 49.79k | 18.6 | 2.26M | 4.22M | 1.37k | 700+ | 7/204 |  |
| 7 | Compacted Wild Rose (`COMPACTED_WILD_ROSE`) | 49,486 | 76,431 | 35.25 | 52.52 | 365.00k | 145.10k | 86.4 | 2.24M | 4.27M | 96.03k+ | 135 | 112/231 |  |
| 8 | Shard Hideonwall (`SHARD_HIDEONWALL`) | 45,699 | 153,889 | 70.30 | 232.54 | 35.33k | 72.70k | 21.0 | 2.23M | 961.01k | 593 | 2.13k | 114/91 | WIDE |
| 9 | Shard Special Zealot (`SHARD_SPECIAL_ZEALOT`) | 20,500 | 72,624 | 71.77 | 249.83 | 68.95k | 83.31k | 41.0 | 2.10M | 841.37k | 3.10k | 959 | 417/31 | WIDE |
| 10 | Shard Hideonfloor (`SHARD_HIDEONFLOOR`) | 45,022 | 143,999 | 68.73 | 215.84 | 33.55k | 55.34k | 20.0 | 1.94M | 899.02k | 2.65k | 98 | 94/93 | WIDE |
| 11 | Ectoplasm (`ECTOPLASM`) | 231,318 | 381,325 | 39.34 | 62.79 | 21.97k | 26.62k | 13.1 | 1.90M | 3.03M | 1.77k | 1.94k | 28/33 |  |
| 12 | Shard Grove (`SHARD_GROVE`) | 25,136 | 77,656 | 67.63 | 205.08 | 55.60k | 95.01k | 33.1 | 1.71M | 831.88k | 7.04k | 680 | 367/80 | WIDE |
| 13 | Enchanted Ink Sac (`ENCHANTED_INK_SACK`) | 12,638 | 17,011 | 25.71 | 32.92 | 1.83M | 2.85M | 395 | 1.64M | 4.99M | 92.72k+ | 11.28k | 706/1584 |  |
| 14 | Enchanted Tropical Fish (`ENCHANTED_CLOWNFISH`) | 14,013 | 18,511 | 24.30 | 30.44 | 2.54M | 2.34M | 356 | 1.52M | 4.99M | 14.76k | 9.91k | 35/1308 |  |
| 15 | Enchanted Glass (`ENCHANTED_GLASS`) | 238,087 | 307,227 | 22.50 | 27.43 | 46.57k | 83.20k | 21 | 1.37M | 5.00M | 1.90k | 1.82k | 293/46 |  |

###### 1c. Top 15 for a budget of 50.00M coins

One product at a time, capital turning over once per hour: units/h = min(estimated units/h, floor(budget / buy_at)). Estimates under the same assumptions as 1a, plus the assumption that the whole budget completes one buy-and-sell round trip every hour.

| # | Product | Bid | Ask | Spread % | Net margin % | Wk insta-sell | Wk insta-buy | Est. units/h | Est. coins/h | Est. capital/h | Bid depth 1% | Ask depth 1% | Orders B/S | Flag |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Plasma (`PLASMA`) | 176,835 | 311,357 | 43.21 | 73.87 | 95.06k | 120.68k | 56.6 | 7.39M | 10.01M | 152 | 156 | 40/109 |  |
| 2 | Enchanted Tropical Fish (`ENCHANTED_CLOWNFISH`) | 14,013 | 18,511 | 24.30 | 30.44 | 2.54M | 2.34M | 1,395 | 5.95M | 19.56M | 14.76k | 9.91k | 35/1308 |  |
| 3 | Heavy Pearl (`HEAVY_PEARL`) | 206,670 | 333,333 | 38.00 | 59.27 | 71.65k | 113.45k | 42.6 | 5.22M | 8.81M | 1.17k | 972 | 7/188 |  |
| 4 | Enchanted Ink Sac (`ENCHANTED_INK_SACK`) | 12,638 | 17,011 | 25.71 | 32.92 | 1.83M | 2.85M | 1,088 | 4.53M | 13.75M | 92.72k+ | 11.28k | 706/1584 |  |
| 5 | Pumpkin Guts (`PUMPKIN_GUTS`) | 510,013 | 909,065 | 43.90 | 76.02 | 15.22k | 21.58k | 9.1 | 3.51M | 4.62M | 4.36k | 1.59k | 36/46 |  |
| 6 | Umber Key (`UMBER_KEY`) | 3,318,376 | 3,799,991 | 12.67 | 13.08 | 13.44k | 55.37k | 8.0 | 3.47M | 26.55M | 449+ | 1.10k+ | 80/57 |  |
| 7 | Golden Tooth (`GOLDEN_TOOTH`) | 122,005 | 136,869 | 10.86 | 10.78 | 441.46k | 1.56M | 262.8 | 3.46M | 32.06M | 7.71k+ | 848 | 42/2644 |  |
| 8 | Kismet Feather (`KISMET_FEATHER`) | 1,412,754 | 1,530,486 | 7.69 | 6.98 | 94.05k | 113.57k | 35 | 3.45M | 49.45M | 2.29k+ | 2.43k | 144/32 |  |
| 9 | Whale Bait (`WHALE_BAIT`) | 6,104 | 9,061 | 32.64 | 46.60 | 1.94M | 4.95M | 1,152 | 3.28M | 7.03M | 29.84k | 32.66k | 31/1232 |  |
| 10 | Refined Tungsten (`REFINED_TUNGSTEN`) | 2,760,398 | 2,999,998 | 7.99 | 7.32 | 26.81k | 35.00k | 16.0 | 3.23M | 44.05M | 918+ | 86 | 910/50 |  |
| 11 | Precursor Gear (`PRECURSOR_GEAR`) | 329,077 | 521,636 | 36.91 | 56.53 | 26.26k | 30.90k | 15.6 | 2.91M | 5.14M | 170 | 89 | 249/4260 |  |
| 12 | Enchanted Sponge (`ENCHANTED_SPONGE`) | 16,703 | 20,347 | 17.91 | 20.29 | 1.43M | 1.80M | 852.4 | 2.89M | 14.24M | 9.53k | 5.99k | 26/1387 |  |
| 13 | Glacite Amalgamation (`GLACITE_AMALGAMATION`) | 1,788,854 | 1,978,883 | 9.60 | 9.24 | 28.39k | 37.18k | 16.9 | 2.79M | 30.23M | 412 | 74 | 615/50 |  |
| 14 | Essence Safari (`ESSENCE_SAFARI`) | 2,003 | 2,530 | 20.85 | 24.76 | 9.26M | 19.33M | 5,513 | 2.73M | 11.04M | 251.43k | 103.07k | 83/528 |  |
| 15 | Glistening Scale (`GLISTENING_SCALE`) | 440,018 | 491,955 | 10.56 | 10.41 | 98.38k | 155.86k | 58.6 | 2.68M | 25.77M | 3.58k | 116 | 176/36 |  |

###### 1c. Top 15 for a budget of 500.00M coins

One product at a time, capital turning over once per hour: units/h = min(estimated units/h, floor(budget / buy_at)). Estimates under the same assumptions as 1a, plus the assumption that the whole budget completes one buy-and-sell round trip every hour.

| # | Product | Bid | Ask | Spread % | Net margin % | Wk insta-sell | Wk insta-buy | Est. units/h | Est. coins/h | Est. capital/h | Bid depth 1% | Ask depth 1% | Orders B/S | Flag |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Plasma (`PLASMA`) | 176,835 | 311,357 | 43.21 | 73.87 | 95.06k | 120.68k | 56.6 | 7.39M | 10.01M | 152 | 156 | 40/109 |  |
| 2 | Enchanted Tropical Fish (`ENCHANTED_CLOWNFISH`) | 14,013 | 18,511 | 24.30 | 30.44 | 2.54M | 2.34M | 1,395 | 5.95M | 19.56M | 14.76k | 9.91k | 35/1308 |  |
| 3 | Enchantment Ultimate Chimera 1 (`ENCHANTMENT_ULTIMATE_CHIMERA_1`) | 20,394,626 | 21,499,998 | 5.14 | 4.10 | 13.76k | 11.26k | 6.7 | 5.61M | 136.67M | 153 | 139 | 59/626 |  |
| 4 | Kismet Feather (`KISMET_FEATHER`) | 1,412,754 | 1,530,486 | 7.69 | 6.98 | 94.05k | 113.57k | 56.0 | 5.52M | 79.09M | 2.29k+ | 2.43k | 144/32 |  |
| 5 | Heavy Pearl (`HEAVY_PEARL`) | 206,670 | 333,333 | 38.00 | 59.27 | 71.65k | 113.45k | 42.6 | 5.22M | 8.81M | 1.17k | 972 | 7/188 |  |
| 6 | Enchanted Ink Sac (`ENCHANTED_INK_SACK`) | 12,638 | 17,011 | 25.71 | 32.92 | 1.83M | 2.85M | 1,088 | 4.53M | 13.75M | 92.72k+ | 11.28k | 706/1584 |  |
| 7 | Booster Cookie (`BOOSTER_COOKIE`) | 13,904,659 | 14,194,000 | 2.04 | 0.80 | 56.00k | 83.40k | 33.3 | 3.73M | 463.51M | 59 | 347+ | 1649/472 |  |
| 8 | Pumpkin Guts (`PUMPKIN_GUTS`) | 510,013 | 909,065 | 43.90 | 76.02 | 15.22k | 21.58k | 9.1 | 3.51M | 4.62M | 4.36k | 1.59k | 36/46 |  |
| 9 | Umber Key (`UMBER_KEY`) | 3,318,376 | 3,799,991 | 12.67 | 13.08 | 13.44k | 55.37k | 8.0 | 3.47M | 26.55M | 449+ | 1.10k+ | 80/57 |  |
| 10 | Golden Tooth (`GOLDEN_TOOTH`) | 122,005 | 136,869 | 10.86 | 10.78 | 441.46k | 1.56M | 262.8 | 3.46M | 32.06M | 7.71k+ | 848 | 42/2644 |  |
| 11 | Whale Bait (`WHALE_BAIT`) | 6,104 | 9,061 | 32.64 | 46.60 | 1.94M | 4.95M | 1,152 | 3.28M | 7.03M | 29.84k | 32.66k | 31/1232 |  |
| 12 | Refined Tungsten (`REFINED_TUNGSTEN`) | 2,760,398 | 2,999,998 | 7.99 | 7.32 | 26.81k | 35.00k | 16.0 | 3.23M | 44.05M | 918+ | 86 | 910/50 |  |
| 13 | Gemstone Mixture (`GEMSTONE_MIXTURE`) | 2,146,860 | 2,252,448 | 4.69 | 3.61 | 66.75k | 123.39k | 39.7 | 3.08M | 85.29M | 500 | 283+ | 568/79 |  |
| 14 | Precursor Gear (`PRECURSOR_GEAR`) | 329,077 | 521,636 | 36.91 | 56.53 | 26.26k | 30.90k | 15.6 | 2.91M | 5.14M | 170 | 89 | 249/4260 |  |
| 15 | Enchanted Sponge (`ENCHANTED_SPONGE`) | 16,703 | 20,347 | 17.91 | 20.29 | 1.43M | 1.80M | 852.4 | 2.89M | 14.24M | 9.53k | 5.99k | 26/1387 |  |

###### 1d. Excluded by the filters and flagged WIDE (top 15 by raw estimated coins/hour, for manual review only)

These estimates are the least reliable in the report: the books are thin or one side is far from its usual price.

| # | Product | Bid | Ask | Spread % | Net margin % | Wk insta-sell | Wk insta-buy | Est. units/h | Est. coins/h | Est. capital/h | Bid depth 1% | Ask depth 1% | Orders B/S | Flag |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Enchanted Lily Pad (`ENCHANTED_WATER_LILY`) | 880.8 | 4,707 | 81.29 | 427.69 | 2.81M | 2.70M | 1,609 | 6.06M | 1.42M | 11.02k | 8.70k | 49/2164 | WIDE |
| 2 | Perfect Aquamarine Gemstone (`PERFECT_AQUAMARINE_GEM`) | 1,406,205 | 14,422,584 | 90.25 | 912.82 | 689 | 1.57k | 0.4 | 5.26M | 576.71k | 19 | 54 | 25/178 | WIDE |
| 3 | Shard Komodo Dragon (`SHARD_KOMODO_DRAGON`) | 70,007 | 699,000 | 89.98 | 885.99 | 9.82k | 15.02k | 5.8 | 3.62M | 409.08k | 651+ | 1.23k | 23/2 | WIDE |
| 4 | Enchanted Firework Rocket (`ENCHANTED_FIREWORK_ROCKET`) | 198,971 | 2,600,000 | 92.35 | 1190.39 | 2.26k | 6.36k | 1.3 | 3.18M | 267.19k | 4.68k+ | 14 | 31/3 | WIDE |
| 5 | Exp Share Core (`PET_ITEM_EXP_SHARE_DROP`) | 1,558,286 | 19,999,999 | 92.21 | 1167.42 | 328 | 282 | 0.2 | 3.05M | 261.57k | 47 | 13 | 146/8 | WIDE |
| 6 | Inferno Fragment (`INFERNO_FRAGMENT`) | 467,819 | 940,095 | 50.24 | 98.44 | 8.96k | 17.58k | 5.3 | 2.46M | 2.49M | 376 | 146 | 134/112 | WIDE |
| 7 | Enchantment Big Brain 5 (`ENCHANTMENT_BIG_BRAIN_5`) | 6,000,000 | 36,476,972 | 83.55 | 500.35 | 122 | 154 | 0.1 | 2.18M | 435.71k | 32 | 32 | 15/46 | WIDE |
| 8 | Enchantment Big Brain 3 (`ENCHANTMENT_BIG_BRAIN_3`) | 1,454,963 | 3,745,492 | 61.15 | 154.21 | 1.57k | 1.79k | 0.9 | 2.10M | 1.36M | 19 | 6 | 236/158 | WIDE |
| 9 | Enchantment Strong Mana 8 (`ENCHANTMENT_STRONG_MANA_8`) | 10,000,003 | 36,099,979 | 72.30 | 256.49 | 79 | 106 | 0.0 | 1.21M | 470.24k | 25+ | 5 | 92/10 | WIDE |
| 10 | Enchantment Syphon 5 (`ENCHANTMENT_SYPHON_5`) | 25,000,001 | 62,586,858 | 60.06 | 147.22 | 54 | 423 | 0.0 | 1.18M | 803.57k | 16 | 29 | 15/20 | WIDE |
| 11 | Shard Phanflare (`SHARD_PHANFLARE`) | 3,513 | 41,935 | 91.62 | 1078.72 | 51.82k | 71.89k | 30.8 | 1.17M | 108.37k | 3.62k | 859 | 143/26 | WIDE |
| 12 | Shard Endstone Protector (`SHARD_ENDSTONE_PROTECTOR`) | 8,376 | 124,172 | 93.25 | 1363.94 | 16.78k | 20.62k | 10.0 | 1.14M | 83.64k | 2.96k | 428 | 33/95 | WIDE |
| 13 | Startlevine (`STARTLEVINE`) | 50,002 | 705,998 | 92.92 | 1294.30 | 2.91k | 4.84k | 1.7 | 1.12M | 86.58k | 567+ | 343 | 11/27 | WIDE |
| 14 | Enchantment Lethality 6 (`ENCHANTMENT_LETHALITY_6`) | 303.9 | 318,799 | 99.90 | 103457.24 | 5.56k | 6.51k | 3.3 | 1.04M | 1.01k | 1.63k | 777+ | 80/983 | WIDE |
| 15 | Shard Magma Slug (`SHARD_MAGMA_SLUG`) | 1,931 | 49,998 | 96.14 | 2456.88 | 33.83k | 51.32k | 20.1 | 955.46k | 38.89k | 4.11k | 2.27k | 188/14 | WIDE |

Summary statistics of that run (researcher-computed) — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar)
- 12 of 1,817 two-sided products have a spread too small to cover the 1.25% tax after a 0.1 tick on each side.
- Of the 608 products passing the filters, 70 are estimated at 1M coins/hour or more, 150 at 500k or more, 449 at 100k or more. Median net margin of the 608 is 26.64% and median spread 22.03%; 15.8% of them carry the WIDE flag.
- Summed estimates at snapshot prices: top 7 products 37.95M coins/hour using 731.4M of capital per hour of volume; top 14 products 60.88M using 936.2M; top 30 products 100.55M using 1,274.4M. Seven products is what 14 order slots support when each product needs one buy order and one sell offer; 14 products is what 28 slots support.
- Tax tier sensitivity on the same file: at 1.125% tax Booster Cookie's net margin is 0.93% (4.32M coins/hour estimated) and at 1.0% it is 1.06% (4.91M), against 0.80% (3.73M) at 1.25%; Griffin Feather goes 3.23% / 3.36% / 3.49%. The number of products passing the filters changes from 608 to 610.
- Budget effect: with 5M coins the bankroll is the limit for most of the top rows (Plasma drops from 56.6 to 28 units/hour, Enchanted Ink Sac from 1,088 to 395). With 50M, Kismet Feather is capped at 35 units/hour (3.45M instead of 5.52M) and Ultimate Chimera I, Booster Cookie and Gemstone Mixture drop out of the top 15 because only 2, 3 and 23 units fit the budget; the other rows are unconstrained. With 500M the ranking equals the unconstrained one; the single most capital-hungry row is Booster Cookie at 463.51M for one hour of volume.

How the snapshot compares with the last 24 hours (researcher-computed; "24h median" is the median of Coflnet's 5-minute history points for the previous 24 hours, roughly 450 to 485 points per product, the newest of them 10 to 50 minutes older than the Hypixel snapshot; coins/hour at the median margin uses the same units/hour as the scanner) — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Coflnet API: bazaar history, e.g. PLASMA](https://sky.coflnet.com/api/bazaar/PLASMA/history/day)

| # | Product | Bid now | 24h median bid | Bid vs median | Ask now | 24h median ask | Ask vs median | Net margin now % | 24h median net margin % | Est. coins/h now (10% capture share) | Est. coins/h at 24h median margin (10% capture share) |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Plasma (`PLASMA`) | 176,835 | 292,456 | -39.5% | 311,357 | 319,572 | -2.6% | 73.87 | 6.67 | 7.39M | 1.14M |
| 2 | Enchanted Tropical Fish (`ENCHANTED_CLOWNFISH`) | 14,013 | 16,842 | -16.8% | 18,511 | 19,399 | -4.6% | 30.44 | 15.65 | 5.95M | 3.81M |
| 3 | ENCHANTMENT_ULTIMATE_CHIMERA_1 (`ENCHANTMENT_ULTIMATE_CHIMERA_1`) | 20,394,626 | 21,045,391 | -3.1% | 21,499,998 | 21,821,461 | -1.5% | 4.10 | 3.10 | 5.61M | 4.51M |
| 4 | Kismet Feather (`KISMET_FEATHER`) | 1,412,754 | 1,367,572 | +3.3% | 1,530,486 | 1,403,314 | +9.1% | 6.98 | 1.62 | 5.52M | 1.24M |
| 5 | Heavy Pearl (`HEAVY_PEARL`) | 206,670 | 326,109 | -36.6% | 333,333 | 337,376 | -1.2% | 59.27 | 2.16 | 5.22M | 300.60k |
| 6 | Enchanted Ink Sac (`ENCHANTED_INK_SACK`) | 12,638 | 14,000 | -9.7% | 17,011 | 16,702 | +1.8% | 32.92 | 18.13 | 4.53M | 2.48M |
| 7 | Booster Cookie (`BOOSTER_COOKIE`) | 13,904,659 | 14,183,640 | -2.0% | 14,194,000 | 14,435,888 | -1.7% | 0.80 | 0.47 | 3.73M | 2.21M |
| 8 | Pumpkin Guts (`PUMPKIN_GUTS`) | 510,013 | 510,006 | +0.0% | 909,065 | 649,381 | +40.0% | 76.02 | 25.74 | 3.51M | 1.19M |
| 9 | Umber Key (`UMBER_KEY`) | 3,318,376 | 3,792,647 | -12.5% | 3,799,991 | 3,829,998 | -0.8% | 13.08 | 2.23 | 3.47M | 658.83k |
| 10 | Golden Tooth (`GOLDEN_TOOTH`) | 122,005 | 152,461 | -20.0% | 136,869 | 160,165 | -14.5% | 10.78 | 4.30 | 3.46M | 1.72M |
| 11 | Whale Bait (`WHALE_BAIT`) | 6,104 | 7,903 | -22.8% | 9,061 | 9,691 | -6.5% | 46.60 | 21.14 | 3.28M | 1.93M |
| 12 | Refined Tungsten (`REFINED_TUNGSTEN`) | 2,760,398 | 2,896,563 | -4.7% | 2,999,998 | 2,961,235 | +1.3% | 7.32 | 2.98 | 3.23M | 1.38M |
| 13 | Gemstone Mixture (`GEMSTONE_MIXTURE`) | 2,146,860 | 2,198,240 | -2.3% | 2,252,448 | 2,242,157 | +0.5% | 3.61 | 1.10 | 3.08M | 952.31k |
| 14 | Precursor Gear (`PRECURSOR_GEAR`) | 329,077 | 443,488 | -25.8% | 521,636 | 521,638 | -0.0% | 56.53 | 18.86 | 2.91M | 1.29M |
| 15 | Enchanted Sponge (`ENCHANTED_SPONGE`) | 16,703 | 18,616 | -10.3% | 20,347 | 20,491 | -0.7% | 20.29 | 9.04 | 2.89M | 1.43M |
| 16 | Summoning Eye (`SUMMONING_EYE`) | 1,218,003 | 1,242,914 | -2.0% | 1,291,799 | 1,283,564 | +0.6% | 4.73 | 2.17 | 2.80M | 1.31M |
| 17 | Glacite Amalgamation (`GLACITE_AMALGAMATION`) | 1,788,854 | 1,690,578 | +5.8% | 1,978,883 | 1,829,811 | +8.1% | 9.24 | 5.84 | 2.79M | 1.70M |
| 18 | ESSENCE_SAFARI (`ESSENCE_SAFARI`) | 2,003 | 2,200 | -9.0% | 2,530 | 2,349 | +7.7% | 24.76 | 5.44 | 2.73M | 659.53k |
| 19 | Glistening Scale (`GLISTENING_SCALE`) | 440,018 | 440,007 | +0.0% | 491,955 | 496,887 | -1.0% | 10.41 | 12.20 | 2.68M | 2.97M |
| 20 | Griffin Feather (`GRIFFIN_FEATHER`) | 110,778 | 110,784 | -0.0% | 115,803 | 126,956 | -8.8% | 3.23 | 4.28 | 2.64M | 3.49M |
| 21 | Emperor's Skull (`DIVER_FRAGMENT`) | 2,010,006 | 2,346,430 | -14.3% | 2,455,764 | 2,455,767 | -0.0% | 20.65 | 3.35 | 2.63M | 497.71k |
| 22 | Enchanted Copper Block (`ENCHANTED_COPPER_BLOCK`) | 245,010 | 230,002 | +6.5% | 269,682 | 272,115 | -0.9% | 8.69 | 14.34 | 2.58M | 3.59M |
| 23 | Soulflow (`SOULFLOW`) | 31,889 | 31,568 | +1.0% | 37,405 | 37,405 | +0.0% | 15.83 | 17.03 | 2.40M | 2.55M |
| 24 | Absolute Ender Pearl (`ABSOLUTE_ENDER_PEARL`) | 37,257 | 36,564 | +1.9% | 44,767 | 42,153 | +6.2% | 18.65 | 12.18 | 2.33M | 1.48M |
| 25 | Tungsten Key (`TUNGSTEN_KEY`) | 3,105,767 | 3,382,752 | -8.2% | 3,424,699 | 3,519,994 | -2.7% | 8.89 | 4.13 | 2.30M | 1.14M |
| 26 | Cane Knot (`CANE_KNOT`) | 227,122 | 312,614 | -27.3% | 353,449 | 353,458 | -0.0% | 53.68 | 11.65 | 2.26M | 676.68k |
| 27 | Compacted Wild Rose (`COMPACTED_WILD_ROSE`) | 49,486 | 49,477 | +0.0% | 76,431 | 51,130 | +49.5% | 52.52 | 2.21 | 2.24M | 94.26k |
| 28 | SHARD_HIDEONWALL (`SHARD_HIDEONWALL`) | 45,699 | 127,914 | -64.3% | 153,889 | 146,854 | +4.8% | 232.54 | 23.52 | 2.23M | 632.68k |
| 29 | SHARD_SPECIAL_ZEALOT (`SHARD_SPECIAL_ZEALOT`) | 20,500 | 18,554 | +10.5% | 72,624 | 32,864 | +121.0% | 249.83 | 74.91 | 2.10M | 570.45k |
| 30 | Enchanted Glowstone (`ENCHANTED_GLOWSTONE`) | 136,005 | 134,681 | +1.0% | 166,443 | 166,445 | -0.0% | 20.85 | 22.04 | 2.05M | 2.14M |

- Totals for those 30 rows: 100.55M coins/hour at snapshot prices against 49.74M at 24-hour median margins (ratio 0.49). 24 of 30 have a snapshot margin more than 1.5 times their 24-hour median. In 14 of 30 the bid is more than 5% below its 24-hour median and in 7 of 30 the ask is more than 5% above it — same sources.
- Top 7 by snapshot: 37.95M now, 15.69M at median margins. Top 14 by snapshot: 60.88M now, 24.81M at median margins. If the 30 are re-ranked by the median-margin figure, the best 7 sum to 23.40M and the best 14 to 36.01M coins/hour: Ultimate Chimera I 4.51M, Enchanted Tropical Fish 3.81M, Enchanted Copper Block 3.59M, Griffin Feather 3.49M, Glistening Scale 2.97M, Soulflow 2.55M, Enchanted Ink Sac 2.48M, Booster Cookie 2.21M, Enchanted Glowstone 2.14M, Whale Bait 1.93M, Golden Tooth 1.72M, Glacite Amalgamation 1.70M, Absolute Ender Pearl 1.48M, Enchanted Sponge 1.43M — same sources.
- Rows whose snapshot margin is at or below the 24-hour median (so not inflated by a momentary gap): Glistening Scale (10.41% now, 12.20% median), Griffin Feather (3.23%, 4.28%), Enchanted Copper Block (8.69%, 14.34%), Soulflow (15.83%, 17.03%), Enchanted Glowstone (20.85%, 22.04%) — same sources.

Raw order book of the top 10 at 09:01:06 UTC (price x units; researcher-read) — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), history from [Coflnet API: bazaar history](https://sky.coflnet.com/api/bazaar/PLASMA/history/day)
- Plasma: bids 176,834.7 x20, 176,834.6 x64, 176,834.4 x20, 176,834.2 x32, 176,834.0 x16, then the next cluster starts at 169,753.7; asks 311,357.3 x1, 311,357.4 x80, 311,357.5 x75, then 320,000.0 x260 and 321,544.4 x362. The 24-hour median bid is 292,456 and the bid last stood within 8% of it at 07:25 UTC, so the bid side had been 40% below normal for about 1.5 hours. Only 152 units sit within 1% of the top bid and 156 within 1% of the top ask. Thirteen minutes later (09:14:26) the bid was 176,836, one coin higher. Reads as a collapsed bid side, not a normal spread.
- Enchanted Tropical Fish (`ENCHANTED_CLOWNFISH`): bids 14,013.3 x64, 14,013.2 x6, 14,013.0 x7,215 (2 orders); asks 18,510.8 x53, 18,510.9 x263, 18,511.0 x90. 35 buy orders against 1,308 sell offers holding 636,002 units, about 1.9 days of instant-buy flow. Bid is 16.8% below its 24-hour median (16,842); the 7-day bid range is 5,314 to 20,000.
- Ultimate Chimera I: bids 20,394,626.1 x8, .0 x4, 20,394,625.8 x8; asks 21,499,998.0 x19. Spread 5.14% now against a 24-hour median of 4.22% and a 7-day median of 2.12%. The 7-day median bid is 22,670,028, so the price fell about 10% in the week: inventory risk is larger than the spread.
- Kismet Feather: bid 1,412,754 (3.3% above its 24-hour median), ask 1,530,486 (9.1% above its median; the ask has been more than 8% above median since 06:40 UTC). Spread 7.69% against a 24-hour median of 2.82%. Only 32 sell offers against 144 buy orders.
- Heavy Pearl: only 7 buy orders. Bids 206,670.5 x64, 206,670.2 x86, 206,669.9 x1,024, 200,002.9 x27, 200,000.2 x1, then 0.1 x71,678 (a lowball order). Asks 333,333.0 x19, then 336,246.1 and up. Coflnet's last recorded bid before the snapshot was 320,391 (08:25 UTC) and the 24-hour median spread is 3.34%; at 09:14:26 the bid was still 206,673. The 59% margin is a collapsed bid side.
- Enchanted Ink Sac: 706 buy orders and 1,584 sell offers; bids 12,637.7 x1,024, 12,637.5 x1,298, 12,637.4 x11, 12,636.7 x26,171. Extremely volatile: 7-day bid range 2,000 to 54,885 and ask range 15,017 to 62,905; 24-hour spread range 2.05% to 69.45%.
- Booster Cookie: 1,649 buy orders, 472 sell offers; the five best bid levels hold 23 cookies in total (1, 12, 1, 2, 7), all within 0.7 coins of each other. Spread 2.04% against a 24-hour median of 1.71%; net margin 0.80% at 1.25% tax. The most contested book in the list and the only top-10 row whose capital need (463.51M for an hour of volume) is close to a 500M bankroll.
- Pumpkin Guts: bid 510,013 has been flat all day (24-hour median 510,006); the ask is 909,065 against a 24-hour median of 649,381 and has been more than 8% above median since 23:35 UTC on Dec 17. The Spooky Festival starts about 6.5 hours after the snapshot (section 6), which fits an event-driven ask.
- Umber Key: bid 3,318,376 against a 24-hour median of 3,792,647 (below 92% of median since 02:10 UTC); ask 3,799,991, in line with its median. Spread 12.67% against a median of 3.41%. It is a 30-second forge product (section 3), so supply can respond quickly.
- Golden Tooth: 42 buy orders against 2,644 sell offers holding 1,091,075 units, about 4.9 days of instant-buy flow. Bid 122,005 against a 7-day median of 167,298: the price is falling and the sell side is crowded.
- Patterns that look automated or manipulated: clusters of four to seven orders exactly 0.1 or 0.2 coins apart at the top of nearly every book above (penny-jumping); the 71,678-unit Heavy Pearl buy order at 0.1; and in table 1d Enchantment Lethality 6 with a bid of 303.9 against an ask of 318,799, Enchanted Firework Rocket with an ask of 2,600,000 against a Coflnet median ask of 261,344, and Exp Share Core with an ask of 19,999,999 against a median ask of 2,119,388.

Re-run 13 minutes later (live fetch, `lastUpdated` 2026-12-18 09:14:26 UTC, 1797585266488; researcher-computed) — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar)
- 27 of the 30 products in table 1a were still in the top 30 and 8 of the top 10 were still in the top 10. Out: Enchanted Sponge, Cane Knot, Shard Special Zealot. In: Enchanted Lily Pad, Enchanted Pufferfish, Shard Hideonfloor. Table 1b kept 28 of 30 and the same top 10.
- Examples of movement: Umber Key bid 3,318,376 to 3,500,000 (margin 13.08% to 7.21%, rank 9 to 28); Kismet Feather bid 1,412,754 to 1,424,235 (6.98% to 6.12%); Enchanted Lily Pad bid 880.8 to 1,429 (spread 81.29% to 69.65%, which moved it from the excluded list into table 1a); Plasma and Heavy Pearl bids moved by 1 and 3 coins.

Coflnet's own spread list for comparison (fetched 09:01 UTC; 1,899 rows, 1,891 with a non-null `profitPerHour`, 1,855 of them positive) — [Coflnet API: flip/bazaar/spread](https://sky.coflnet.com/api/flip/bazaar/spread)

| # | Item | Coflnet buyPrice (ask) | sellPrice (bid) | medianBuyPrice | Coflnet profitPerHour | volume | est. buy fill h | est. sell fill h | isManipulated |
|---|---|---|---|---|---|---|---|---|---|
| 1 | Plasma (`PLASMA`) | 311,357 | 176,835 | 323,948 | 74.13M | 95.06k | 27.5 | 30.5 | False |
| 2 | Enchanted Lily Pad (`ENCHANTED_WATER_LILY`) | 4,707 | 881 | 5,869 | 60.71M | 2.70M | 93.2 | 42.0 | False |
| 3 | Enchanted Tropical Fish (`ENCHANTED_CLOWNFISH`) | 18,511 | 14,013 | 17,743 | 59.86M | 2.34M | 42.0 | 2.4 | False |
| 4 | chimera 1 enchant (`ENCHANTMENT_ULTIMATE_CHIMERA_1`) | 21,499,998 | 20,394,626 | 22,943,222 | 57.86M | 11.26k | 55.3 | 16.8 | False |
| 5 | Kismet Feather (`KISMET_FEATHER`) | 1,530,486 | 1,412,754 | 1,403,000 | 56.27M | 94.05k | 5.5 | 64.3 | False |
| 6 | Perfect Aquamarine Gemstone (`PERFECT_AQUAMARINE_GEM`) | 14,422,584 | 1,406,206 | 14,985,170 | 52.72M | 689 | 182.6 | 71.6 | False |
| 7 | Heavy Pearl (`HEAVY_PEARL`) | 333,333 | 206,671 | 361,955 | 52.42M | 71.65k | 34.7 | 108.0 | False |
| 8 | Enchanted Ink Sac (`ENCHANTED_INK_SACK`) | 17,011 | 12,638 | 24,828 | 45.51M | 1.83M | 62.9 | 89.7 | False |
| 9 | Booster Cookie (`BOOSTER_COOKIE`) | 14,194,000 | 13,904,659 | 13,758,901 | 43.22M | 56.00k | 17.4 | 67.3 | False |
| 10 | sharpness 7 enchant (`ENCHANTMENT_SHARPNESS_7`) | 68,218,100 | 48,000,004 | 85,552,134 | 39.94M | 345 | 114.4 | 18.4 | False |
| 11 | looting 7 enchant (`ENCHANTMENT_LOOTING_NEW_7`) | 27,000,000 | 23,911,436 | 29,485,091 | 39.24M | 2.37k | 50.5 | 19.7 | False |
| 12 | Komodo Dragon Shard (`SHARD_KOMODO_DRAGON`) | 699,000 | 70,007 | 700,000 | 36.30M | 9.82k | 21.0 | 22.5 | False |
| 13 | Pumpkin Guts (`PUMPKIN_GUTS`) | 909,065 | 510,013 | 900,296 | 35.23M | 15.22k | 43.9 | 70.6 | False |
| 14 | Umber Key (`UMBER_KEY`) | 3,799,992 | 3,318,376 | 3,791,408 | 35.12M | 13.44k | 18.5 | 3.3 | False |
| 15 | Golden Tooth (`GOLDEN_TOOTH`) | 136,869 | 122,005 | 177,931 | 35.01M | 441.46k | 415.3 | 1.4 | False |
| 16 | Whale Bait (`WHALE_BAIT`) | 9,061 | 6,104 | 9,697 | 32.91M | 1.94M | 144.8 | 3.9 | False |
| 17 | Refined Tungsten (`REFINED_TUNGSTEN`) | 2,999,998 | 2,760,398 | 2,829,799 | 32.85M | 26.81k | 1.8 | 490.3 | False |
| 18 | Gemstone Mixture (`GEMSTONE_MIXTURE`) | 2,252,448 | 2,146,860 | 2,222,032 | 31.88M | 66.75k | 2.5 | 28.8 | False |
| 19 | Enchanted Firework Rocket (`ENCHANTED_FIREWORK_ROCKET`) | 2,600,000 | 198,971 | 261,344 | 31.85M | 2.26k | 1.0 | 138.9 | True |
| 20 | strong vitality 5 enchant (`ENCHANTMENT_STRONG_MANA_5`) | 2,762,484 | 1,750,011 | 3,071,887 | 31.70M | 5.43k | 227.2 | 339.5 | False |

- Coflnet's `profitPerHour` for Plasma equals (311,357.3 - 176,834.7) x 95,059 / 168 = 76.12M minus its `estimatedFees` of 1.98M = 74.13M. That is the whole market's hourly flow at the full spread, i.e. a 100% capture share; the scanner's default 10% gives 7.39M for the same row (researcher-computed) — [Coflnet API: flip/bazaar/spread](https://sky.coflnet.com/api/flip/bazaar/spread)
- The same response carries `estimatedBuyFillSeconds` and `estimatedSellFillSeconds`; for the rows above they range from 1.0 to 490 hours (Plasma 27.5 h to fill the buy side and 30.5 h to fill the sell side). The API description does not say what order size these refer to — [Coflnet API: flip/bazaar/spread](https://sky.coflnet.com/api/flip/bazaar/spread), [Coflnet swagger](https://sky.coflnet.com/api/swagger/v1/swagger.json)
- Coflnet marks 75 of the 1,899 rows `isManipulated: true`; 72 of those have orders on both sides in the Hypixel snapshot. Of the scanner's rows, Shard Special Zealot (table 1a) and Shard Bal (table 1b) carry that mark, as do Enchanted Firework Rocket, Exp Share Core, Enchantment Syphon 5 and Shard Magma Slug in table 1d. 67 of those 72 also have a spread over 50% in the scanner; 9 pass the scanner's filters. In the marked rows the current ask is far above Coflnet's `medianBuyPrice` (Shard Special Zealot 72,624 against 20,360; Shard Bal 292,072 against 138,403) — [Coflnet API: flip/bazaar/spread](https://sky.coflnet.com/api/flip/bazaar/spread)
- Coflnet also publishes an "Underserved bazaar capacity feed: estimated market capacity the tracked trader fleet is NOT consuming this cycle, so (untracked) website users can place orders where they are not competing with the fleet" (223 rows). Top rows by remaining capacity x spread — [Coflnet API: flip/bazaar/residual](https://sky.coflnet.com/api/flip/bazaar/residual), [Coflnet swagger](https://sky.coflnet.com/api/swagger/v1/swagger.json)

| # | Item | remainingCapacityUnits | spreadPerUnit | pricePerUnit | capacity x spread |
|---|---|---|---|---|---|
| 1 | Sludge Juice (`SLUDGE_JUICE`) | 13,153 | 92 | 2,581 | 1.22M |
| 2 | Enchanted Mithril (`ENCHANTED_MITHRIL`) | 2,068 | 130 | 1,846 | 268.01k |
| 3 | Enchanted Ink Sac (`ENCHANTED_INK_SACK`) | 41 | 4,181 | 12,638 | 170.76k |
| 4 | Enchanted Wheat (`ENCHANTED_WHEAT`) | 2,661 | 64 | 375 | 170.55k |
| 5 | Ink Sac (`INK_SACK`) | 3,094 | 55 | 230 | 170.36k |
| 6 | Enchanted Titanium (`ENCHANTED_TITANIUM`) | 129 | 1,195 | 18,124 | 154.40k |
| 7 | Tungsten Key (`TUNGSTEN_KEY`) | 1 | 280,404 | 3,105,767 | 147.87k |
| 8 | Grand Experience Bottle (`GRAND_EXP_BOTTLE`) | 116 | 1,247 | 3,596 | 144.23k |
| 9 | Refined Mineral (`REFINED_MINERAL`) | 28 | 4,897 | 94,112 | 136.01k |
| 10 | Enchanted Mangrove Log (`ENCHANTED_MANGROVE_LOG`) | 258 | 504 | 3,444 | 130.28k |
| 11 | Enchanted Blaze Powder (`ENCHANTED_BLAZE_POWDER`) | 106 | 1,117 | 5,206 | 118.46k |
| 12 | ENCHANTMENT_LOOTING_NEW_7 (`ENCHANTMENT_LOOTING_NEW_7`) | 0 | 2,784,814 | 23,911,436 | 115.38k |
| 13 | Glacite Jewel (`GLACITE_JEWEL`) | 15 | 7,648 | 75,898 | 114.85k |
| 14 | Stretching Sticks (`STRETCHING_STICKS`) | 229 | 363 | 122 | 82.94k |
| 15 | Tasty Cheese (`CHEESE_FUEL`) | 105 | 740 | 1,038 | 77.47k |
| 16 | Treasurite (`TREASURITE`) | 11 | 7,182 | 66,398 | 76.54k |
| 17 | Gemstone Mixture (`GEMSTONE_MIXTURE`) | 1 | 80,247 | 2,146,860 | 75.23k |
| 18 | Heavy Pearl (`HEAVY_PEARL`) | 1 | 122,912 | 206,671 | 68.75k |
| 19 | Enchanted Gold Ingot (`ENCHANTED_GOLD`) | 599 | 89 | 518 | 53.48k |
| 20 | Fine Amethyst Gemstone (`FINE_AMETHYST_GEM`) | 15 | 3,541 | 28,218 | 51.64k |

### Inferences
- A single snapshot ranks "who has a broken book right now", not "what earns steadily". Sorting by coins/hour at the top of the book selects products whose bid has just been eaten or whose ask has just been pulled. A scanner used for trading decisions should rank on a median or time-weighted spread (the Coflnet history endpoints give this for free) and treat the snapshot spread only as the entry signal.
- A blown-out bid does not mean buy orders at that bid fill at the weekly average rate. Plasma's top bid moved one coin in 13 minutes although the 7-day instant-sell flow averages 566 units/hour and only 152 units sat near the top, which suggests instant-sellers stop selling when the bid is 40% below normal. The units/hour column is therefore most optimistic exactly where the margin looks best.
- Realistic steady-state for the snapshot's best products is roughly half the printed figure (49.74M against 100.55M for the top 30), before competition. With 14 slots (7 products) the median-margin estimate is 16M to 23M coins/hour, with 28 slots (14 products) 25M to 36M, and both still rest on the 10% capture share.
- The products that look best on a stable basis are high-value goods with a few percent of margin and deep two-way flow (Ultimate Chimera I, Booster Cookie, Griffin Feather, Glistening Scale, Soulflow, Summoning Eye, Kismet Feather) and mid-priced crafting intermediates with 10% to 20% (Enchanted Tropical Fish, Enchanted Ink Sac, Whale Bait, Enchanted Copper Block, Enchanted Glowstone, Absolute Ender Pearl). The first group needs 25M to 460M of capital per hour of volume; the second 7M to 30M.
- Capital stops being the constraint early. At 50M four of the unconstrained top 15 are limited by the bankroll and at 500M none is, and the top 30 together need about 1.27B for an hour of volume, so above roughly 1B the limits are order slots and the daily order-value cap described in `bazaar_flipping.md`.
- Coflnet's headline `profitPerHour` should be divided by about ten before comparing it with a single player's result; it assumes one trader takes the entire market flow.
- The ask side is often much more crowded than the bid side (Golden Tooth 42 buy orders against 2,644 sell offers; Enchanted Tropical Fish 35 against 1,308). In those books the buy order fills easily and the sell offer waits behind days of inventory, so the true cycle time is set by the sell side.

### Gaps
- No fill data. The API exposes no trade prints, no order timestamps and no cancellations, so the capture share (10%) and the "capital turns over once per hour" assumption cannot be measured from it. They are parameters, not findings.
- The 24-hour comparison was done only for the 30 products in table 1a. Products that ranked lower on the snapshot but have a steady spread are not identified; that needs a history pull for all ~600 filtered products (about 600 Coflnet requests).
- Weekly volumes are 7-day averages. Time-of-day and day-of-week patterns, and the effect of the mayor change expected on 2026-12-21, are not captured.
- Coflnet's fill-time estimates and its `isManipulated` rule are undocumented; the interpretation above is read off the numbers.
- Depth beyond the top levels is invisible in the API, so the "competition" proxy cannot see large orders parked just outside the returned levels.

## 2. NPC flips: which Bazaar products cost less than their NPC sell price?

### Takeaway
296 products had a top bid (plus one tick) below their NPC sell price and 56 could be bought instantly below it, but the 500M-coin daily NPC sell cap bounds the profit: it equals the cap times the discount to the NPC price, which is 5% to 17% for the practical high-value items. That is about 25M to 85M coins/day only if buy orders fill the whole cap. The 12% to 17% rows cannot do that: their cap quantity is 45% to 191% of the whole market's daily instant-sell flow (Mythos Fragment is estimated at 19.19M/day at the scanner's 10% share, against 85.50M at the full cap). The 5% to 7% gemstone and Refined Mineral rows need only 4% to 11% of the daily flow, so 24M to 34M/day is the reachable range. The best instant-buy sweep gives only 12.39M/day.

### Cited Findings

Scanner output, section 2 (verbatim, same run as section 1, headings pushed down) — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Hypixel API: items](https://api.hypixel.net/v2/resources/skyblock/items)

##### 2. NPC flips (buy on the Bazaar, sell to an NPC)

No Bazaar tax applies because the sale is to an NPC. A daily NPC sell limit applies (assumed 500.00M coins per day, --npc-daily-cap), so max units/day = cap / NPC price. NPC prices are the `npc_sell_price` field of the items resource; the script cannot check that an item is really sellable to an NPC in game.

###### 2a. Via buy order (cost = highest bid + tick): 296 products

Estimates, assuming your buy orders at the top bid fill with the capture share of the 7-day insta-sell flow: est. units/day = min(cap / NPC price, capture share x weekly insta-sell volume / 7); est. profit/day = units/day x profit/unit. The cap is shared by everything you sell to NPCs in a day, so the rows are alternatives, not a sum. Inventories/day = units/day / 2240 (a full inventory of a 64-stacking item): cheap items need many trips.

| # | Product | NPC price | Buy-order cost | Profit/unit | Profit % | Wk insta-sell (supply) | Buy orders | Est. units/day | Inventories/day | Est. profit/day |
|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Enchanted Snow Block (`ENCHANTED_SNOW_BLOCK`) | 600 | 506.9 | 93.10 | 18.37 | 71.91M | 78 | 833,333 | 372.0 | 77.58M |
| 2 | Enchanted Glacite (`ENCHANTED_GLACITE`) | 1,920 | 1,652 | 267.50 | 16.19 | 17.08M | 27 | 244,003 | 108.9 | 65.27M |
| 3 | Ancient Claw (`ANCIENT_CLAW`) | 200 | 171.8 | 28.20 | 16.41 | 132.34M | 155 | 1,890,523 | 844.0 | 53.31M |
| 4 | Enchanted Wild Rose (`ENCHANTED_WILD_ROSE`) | 320 | 189.3 | 130.70 | 69.04 | 21.87M | 87 | 312,447 | 139.5 | 40.84M |
| 5 | Flawless Aquamarine Gemstone (`FLAWLESS_AQUAMARINE_GEM`) | 3,072,000 | 2,861,894 | 210,106 | 7.34 | 10.62k | 335 | 151.7 | 0.1 | 31.87M |
| 6 | Refined Mineral (`REFINED_MINERAL`) | 100,000 | 94,112 | 5,888 | 6.26 | 441.14k | 79 | 5,000 | 2.2 | 29.44M |
| 7 | Flawless Citrine Gemstone (`FLAWLESS_CITRINE_GEM`) | 3,072,000 | 2,866,814 | 205,186 | 7.16 | 10.01k | 1581 | 143 | 0.1 | 29.34M |
| 8 | Enchanted Lily Pad (`ENCHANTED_WATER_LILY`) | 1,600 | 880.9 | 719.10 | 81.63 | 2.81M | 49 | 40,161 | 17.9 | 28.88M |
| 9 | Fine Topaz Gemstone (`FINE_TOPAZ_GEM`) | 32,000 | 30,232 | 1,768 | 5.85 | 1.83M | 222 | 15,625 | 7.0 | 27.62M |
| 10 | Flawless Peridot Gemstone (`FLAWLESS_PERIDOT_GEM`) | 3,072,000 | 2,902,594 | 169,406 | 5.84 | 14.66k | 813 | 162.8 | 0.1 | 27.57M |
| 11 | Flawless Onyx Gemstone (`FLAWLESS_ONYX_GEM`) | 3,072,000 | 2,903,090 | 168,910 | 5.82 | 11.07k | 253 | 158.2 | 0.1 | 26.72M |
| 12 | Fine Peridot Gemstone (`FINE_PERIDOT_GEM`) | 38,400 | 36,417 | 1,983 | 5.44 | 2.15M | 186 | 13,021 | 5.8 | 25.82M |
| 13 | Fine Citrine Gemstone (`FINE_CITRINE_GEM`) | 38,400 | 36,536 | 1,864 | 5.10 | 1.53M | 14 | 13,021 | 5.8 | 24.27M |
| 14 | Fine Aquamarine Gemstone (`FINE_AQUAMARINE_GEM`) | 38,400 | 36,600 | 1,800 | 4.92 | 1.67M | 67 | 13,021 | 5.8 | 23.44M |
| 15 | Fine Onyx Gemstone (`FINE_ONYX_GEM`) | 38,400 | 36,610 | 1,790 | 4.89 | 1.59M | 3 | 13,021 | 5.8 | 23.31M |
| 16 | Flawed Peridot Gemstone (`FLAWED_PERIDOT_GEM`) | 480 | 444.2 | 35.80 | 8.06 | 43.77M | 361 | 625,296 | 279.1 | 22.39M |
| 17 | Flawed Topaz Gemstone (`FLAWED_TOPAZ_GEM`) | 400 | 356.1 | 43.90 | 12.33 | 32.94M | 353 | 470,547 | 210.1 | 20.66M |
| 18 | Helix Log (`HELIX_LOG`) | 20 | 7.3 | 12.70 | 173.97 | 113.48M | 30 | 1,621,128 | 723.7 | 20.59M |
| 19 | Mythos Fragment (`MYTHOS_FRAGMENT`) | 25,000 | 20,725 | 4,275 | 20.63 | 314.25k | 45 | 4,489 | 2.0 | 19.19M |
| 20 | Enchanted Carrot (`ENCHANTED_CARROT`) | 240 | 200.1 | 39.90 | 19.94 | 32.92M | 166 | 470,307 | 210.0 | 18.77M |
| 21 | Enchanted Ancient Claw (`ENCHANTED_ANCIENT_CLAW`) | 32,000 | 30,876 | 1,124 | 3.64 | 3.12M | 8 | 15,625 | 7.0 | 17.56M |
| 22 | Flawed Aquamarine Gemstone (`FLAWED_AQUAMARINE_GEM`) | 480 | 444.2 | 35.80 | 8.06 | 34.13M | 697 | 487,547 | 217.7 | 17.45M |
| 23 | Glacite (`GLACITE`) | 12 | 5.2 | 6.80 | 130.77 | 176.58M | 160 | 2,522,512 | 1,126 | 17.15M |
| 24 | Rough Aquamarine Gemstone (`ROUGH_AQUAMARINE_GEM`) | 6 | 2.3 | 3.70 | 160.87 | 315.16M | 126 | 4,502,228 | 2,010 | 16.66M |
| 25 | Rough Peridot Gemstone (`ROUGH_PERIDOT_GEM`) | 6 | 2.9 | 3.10 | 106.90 | 368.28M | 78 | 5,261,108 | 2,349 | 16.31M |
| 26 | Flawed Onyx Gemstone (`FLAWED_ONYX_GEM`) | 480 | 444.3 | 35.70 | 8.04 | 30.89M | 294 | 441,235 | 197.0 | 15.75M |
| 27 | Enchanted Hard Stone (`ENCHANTED_HARD_STONE`) | 576 | 556.4 | 19.60 | 3.52 | 54.75M | 481 | 782,115 | 349.2 | 15.33M |
| 28 | Flawed Citrine Gemstone (`FLAWED_CITRINE_GEM`) | 480 | 444.1 | 35.90 | 8.08 | 28.74M | 83 | 410,507 | 183.3 | 14.74M |
| 29 | Flawless Topaz Gemstone (`FLAWLESS_TOPAZ_GEM`) | 2,560,000 | 2,460,001 | 99,999 | 4.06 | 10.23k | 748 | 146.1 | 0.1 | 14.61M |
| 30 | Flawless Jasper Gemstone (`FLAWLESS_JASPER_GEM`) | 3,072,000 | 2,940,006 | 131,994 | 4.49 | 7.62k | 35 | 108.8 | 0.0 | 14.36M |

###### 2b. Via instant buy (cost = lowest ask): 56 products

Sweepable units = units offered below the NPC price right now; sweep profit = sum of (NPC price - offer price) x units. A trailing + means every returned level is below the NPC price and more offers exist than the API shows.

| # | Product | NPC price | Lowest ask | Profit/unit | Profit % | Sweepable units | Sweep cost | Sweep profit | Wk insta-buy |
|---|---|---|---|---|---|---|---|---|---|
| 1 | Enchanted Wet Sponge (`ENCHANTED_WET_SPONGE`) | 512,000 | 510,604 | 1,396 | 0.27 | 12.96k | 6.62B | 16.59M | 84.84k |
| 2 | Flawless Onyx Gemstone (`FLAWLESS_ONYX_GEM`) | 3,072,000 | 3,035,304 | 36,696 | 1.21 | 284 | 865.68M | 6.77M | 9.66k |
| 3 | Fine Peridot Gemstone (`FINE_PERIDOT_GEM`) | 38,400 | 37,688 | 712.40 | 1.89 | 12.45k+ | 473.19M | 4.89M | 349.83k |
| 4 | Enchanted Clay (`ENCHANTED_CLAY_BLOCK`) | 76,800 | 76,093 | 706.80 | 0.93 | 7.91k+ | 603.69M | 4.10M | 309.65k |
| 5 | Fine Citrine Gemstone (`FINE_CITRINE_GEM`) | 38,400 | 37,816 | 584 | 1.54 | 11.35k+ | 432.19M | 3.46M | 436.96k |
| 6 | Flawless Citrine Gemstone (`FLAWLESS_CITRINE_GEM`) | 3,072,000 | 3,050,000 | 22,000 | 0.72 | 226 | 691.07M | 3.20M | 7.77k |
| 7 | Fine Onyx Gemstone (`FINE_ONYX_GEM`) | 38,400 | 37,839 | 561.30 | 1.48 | 8.62k+ | 328.05M | 3.08M | 198.94k |
| 8 | Fine Aquamarine Gemstone (`FINE_AQUAMARINE_GEM`) | 38,400 | 37,859 | 541.40 | 1.43 | 12.82k+ | 489.34M | 2.98M | 240.44k |
| 9 | Enchanted Bread (`ENCHANTED_BREAD`) | 60 | 49.9 | 10.10 | 20.24 | 420.84k | 22.56M | 2.69M | 1.40M |
| 10 | Flawless Peridot Gemstone (`FLAWLESS_PERIDOT_GEM`) | 3,072,000 | 3,050,000 | 22,000 | 0.72 | 174 | 531.85M | 2.68M | 12.89k |
| 11 | Enchanted Rabbit Foot (`ENCHANTED_RABBIT_FOOT`) | 800 | 769.9 | 30.10 | 3.91 | 85.76k+ | 66.11M | 2.51M | 393.84k |
| 12 | Flawless Aquamarine Gemstone (`FLAWLESS_AQUAMARINE_GEM`) | 3,072,000 | 3,050,000 | 22,000 | 0.72 | 105 | 320.31M | 2.25M | 8.65k |
| 13 | Enchanted Cooked Cod (`ENCHANTED_COOKED_FISH`) | 150,000 | 149,048 | 952.30 | 0.64 | 2.02k+ | 300.93M | 1.77M | 114.03k |
| 14 | Enchanted Slime Block (`ENCHANTED_SLIME_BLOCK`) | 128,000 | 127,668 | 332.30 | 0.26 | 5.35k | 683.16M | 1.77M | 383.39k |
| 15 | Enchanted Sulphur Cube (`ENCHANTED_SULPHUR_CUBE`) | 256,000 | 254,574 | 1,426 | 0.56 | 3.32k | 848.30M | 1.62M | 87.67k |
| 16 | Enchanted Snow Block (`ENCHANTED_SNOW_BLOCK`) | 600 | 577.6 | 22.40 | 3.88 | 38.81k+ | 22.49M | 795.90k | 5.73M |
| 17 | Enchanted Ancient Claw (`ENCHANTED_ANCIENT_CLAW`) | 32,000 | 31,912 | 87.50 | 0.27 | 7.73k | 246.75M | 673.54k | 994.59k |
| 18 | Enchanted Red Mushroom Block (`ENCHANTED_HUGE_MUSHROOM_2`) | 89,600 | 89,122 | 478.30 | 0.54 | 3.05k | 272.54M | 562.14k | 63.50k |
| 19 | Enchanted Feather (`ENCHANTED_FEATHER`) | 480 | 446.9 | 33.10 | 7.41 | 19.62k | 8.94M | 481.92k | 681.31k |
| 20 | Enchanted Melon (`ENCHANTED_MELON_BLOCK`) | 12,800 | 12,766 | 33.50 | 0.26 | 26.83k | 342.97M | 481.18k | 426.98k |
| 21 | Enchanted Wool (`ENCHANTED_WOOL`) | 320 | 305.9 | 14.10 | 4.61 | 37.10k+ | 11.46M | 408.86k | 725.37k |
| 22 | Enchanted Rabbit Hide (`ENCHANTED_RABBIT_HIDE`) | 800 | 779.9 | 20.10 | 2.58 | 25.95k+ | 20.50M | 255.72k | 341.38k |
| 23 | Rough Peridot Gemstone (`ROUGH_PERIDOT_GEM`) | 6 | 4.3 | 1.70 | 39.53 | 207.26k | 994.20k | 249.36k | 932.17k |
| 24 | Fine Topaz Gemstone (`FINE_TOPAZ_GEM`) | 32,000 | 31,892 | 108 | 0.34 | 1.60k | 51.16M | 172.59k | 389.88k |
| 25 | Rough Amethyst Gemstone (`ROUGH_AMETHYST_GEM`) | 4 | 2.6 | 1.40 | 53.85 | 98.57k | 259.77k | 134.51k | 650.53k |
| 26 | Overclocker 3000 (`OVERCLOCKER_3000`) | 250,000 | 247,608 | 2,392 | 0.97 | 60+ | 14.88M | 120.70k | 6.29k |
| 27 | Enchanted Cooked Mutton (`ENCHANTED_COOKED_MUTTON`) | 128,000 | 127,686 | 314.10 | 0.25 | 376 | 48.01M | 118.09k | 52.83k |
| 28 | Basic Bait (`MINNOW_BAIT`) | 12 | 10.2 | 1.80 | 17.65 | 118.21k+ | 1.31M | 112.82k | 851.61k |
| 29 | Ice Bait (`ICE_BAIT`) | 3 | 1.6 | 1.40 | 87.50 | 270.16k | 699.69k | 110.80k | 1.52M |
| 30 | Lump of Magma (`LUMP_OF_MAGMA`) | 50 | 46.8 | 3.20 | 6.84 | 28.64k | 1.35M | 79.97k | 131.71k |

What the cap does to those tables (researcher-computed) — same sources
- With a cap of C coins of NPC sales per day, the most a single item can earn is C x (NPC price - cost) / NPC price. For Flawless Aquamarine Gemstone that is 500M x 210,106 / 3,072,000 = 34.20M per day from 163 gems; the scanner prints 31.87M because 10% of its weekly instant-sell flow is 151.7 gems per day.
- Cheap items cannot reach the cap in practice. A full inventory of a 64-stacking item is 2,240 units, so Ancient Claw (NPC 200) needs 2.5M units, 1,116 inventories, to sell 500M coins' worth; the scanner's 10%-share estimate for it is 844 inventories per day for 53.31M. Enchanted Snow Block needs 372 inventories per day for the printed 77.58M.
- Items that are practical on both counts (at most 20 inventories per day at the full cap, and a 7-day average instant-sell flow of at least half the cap quantity), ranked by profit at the full cap. 66 products meet both conditions:

| # | Product | NPC price | Buy-order cost | Profit as % of NPC price | Profit/day at the full 500M cap | Units/day at cap | Inventories/day at cap | Daily insta-sell flow (7-day average) | Cap units as % of daily flow |
|---|---|---|---|---|---|---|---|---|---|
| 1 | Mythos Fragment (`MYTHOS_FRAGMENT`) | 25,000 | 20,725.0 | 17.10 | 85.50M | 20,000 | 8.9 | 44,892 | 45% |
| 2 | Enchanted Tender Wood (`ENCHANTED_TENDER_WOOD`) | 32,000 | 28,124.6 | 12.11 | 60.55M | 15,625 | 7.0 | 8,188 | 191% |
| 3 | Jungle Heart (`JUNGLE_HEART`) | 100,000 | 88,023.8 | 11.98 | 59.88M | 5,000 | 2.2 | 3,565 | 140% |
| 4 | Old Leather Boot (`OLD_LEATHER_BOOT`) | 100,000 | 91,676.2 | 8.32 | 41.62M | 5,000 | 2.2 | 3,086 | 162% |
| 5 | Ethereal Vine (`ETHEREAL_VINE`) | 20,000 | 18,593.4 | 7.03 | 35.17M | 25,000 | 11.2 | 39,987 | 63% |
| 6 | Thunder Fragment (`THUNDER_SHARDS`) | 50,000 | 46,550.4 | 6.90 | 34.50M | 10,000 | 4.5 | 10,947 | 91% |
| 7 | Flawless Aquamarine Gemstone (`FLAWLESS_AQUAMARINE_GEM`) | 3,072,000 | 2,861,894.5 | 6.84 | 34.20M | 163 | 0.1 | 1,517 | 11% |
| 8 | Flawless Citrine Gemstone (`FLAWLESS_CITRINE_GEM`) | 3,072,000 | 2,866,813.8 | 6.68 | 33.40M | 163 | 0.1 | 1,430 | 11% |
| 9 | Red Goblin Egg (`GOBLIN_EGG_RED`) | 25,000 | 23,504.2 | 5.98 | 29.92M | 20,000 | 8.9 | 45,283 | 44% |
| 10 | Refined Mineral (`REFINED_MINERAL`) | 100,000 | 94,111.5 | 5.89 | 29.44M | 5,000 | 2.2 | 63,020 | 8% |
| 11 | Common Foraging Wisdom Booster (`FORAGING_WISDOM_BOOSTER`) | 25,000 | 23,571.3 | 5.71 | 28.57M | 20,000 | 8.9 | 11,026 | 181% |
| 12 | Fine Topaz Gemstone (`FINE_TOPAZ_GEM`) | 32,000 | 30,232.1 | 5.52 | 27.62M | 15,625 | 7.0 | 261,694 | 6% |
| 13 | Flawless Peridot Gemstone (`FLAWLESS_PERIDOT_GEM`) | 3,072,000 | 2,902,594.0 | 5.51 | 27.57M | 163 | 0.1 | 2,094 | 8% |
| 14 | Flawless Onyx Gemstone (`FLAWLESS_ONYX_GEM`) | 3,072,000 | 2,903,090.4 | 5.50 | 27.49M | 163 | 0.1 | 1,582 | 10% |
| 15 | Common Sweep Booster (`SWEEP_BOOSTER`) | 25,000 | 23,649.9 | 5.40 | 27.00M | 20,000 | 8.9 | 19,784 | 101% |
| 16 | Fine Peridot Gemstone (`FINE_PERIDOT_GEM`) | 38,400 | 36,417.2 | 5.16 | 25.82M | 13,021 | 5.8 | 307,650 | 4% |
| 17 | Enchanted Cactus (`ENCHANTED_CACTUS`) | 38,400 | 36,445.2 | 5.09 | 25.45M | 13,021 | 5.8 | 35,974 | 36% |
| 18 | Tiger Shark Tooth (`TIGER_SHARK_TOOTH`) | 50,000 | 47,482.5 | 5.04 | 25.18M | 10,000 | 4.5 | 8,178 | 122% |
| 19 | Frozen Scute (`FROZEN_SCUTE`) | 5,000,000 | 4,752,657.1 | 4.95 | 24.73M | 100 | 0.0 | 55 | 181% |
| 20 | Fine Citrine Gemstone (`FINE_CITRINE_GEM`) | 38,400 | 36,536.4 | 4.85 | 24.27M | 13,021 | 5.8 | 218,416 | 6% |

- Instant-buy route under the cap: buying every visible offer below NPC price would cost 14.49B and return 65.64M (0.45%). Choosing the offers with the largest discount first until 500M of NPC value is used gives 12.39M profit on 487.6M spent, spread over 34 products and 2,042,127 units (about 912 inventories), led by Enchanted Bread (2.69M), Enchanted Rabbit Foot (2.51M), Fine Citrine Gemstone (1.70M) and Flawless Onyx Gemstone (1.36M).
- The NPC price acts as a visible ceiling on the ask side. Ancient Claw (NPC 200): asks 199.4 x61,138, 199.6 x7,000, two small levels, then 200.0 x69,272 across 73 separate orders; bids 171.7 x25,281 followed by a ladder of 70,000-unit orders at 171.6, 171.5, 171.4, 171.3 (two), 171.2, 171.1 (three). Enchanted Glacite (NPC 1,920): asks 1,919.4 x18,264, 1,919.5 x5,360, two small levels, then 1,920.0 x71,615; bids 1,652.4 x3,319, 1,652.3 x65,927, 1,652.1 x65,061. Enchanted Snow Block (NPC 600): bids 506.8 x42,234, 506.7 x70,862, 506.6 x71,680; asks start at 577.6.
- Weekly supply is large where the discount exists: Ancient Claw 132.34M units instant-sold per week, Enchanted Snow Block 71.91M, Enchanted Hard Stone 54.75M, Flawed Peridot Gemstone 43.77M, Rough Peridot Gemstone 368.28M (table 2a).
- The cap: "Players can only generate 500mil from NPCs every day, resetting at midnight GMT. Selling and buying back an item resets the coins that item generated" — [Wiki: Coins](https://hypixelskyblock.minecraft.wiki/w/Coins). The 2025-10-15 changelog reads "Increased the daily NPC Sell Price cap to 500m Coins for all profiles" and the same update changed a list of NPC sell prices — [Wiki: Changelog 2025-10-15](https://hypixelskyblock.minecraft.wiki/w/Changelog/2025/October_15)
- [UNVERIFIED] The cap before that change was 200M (stated in the sibling notes `bazaar_flipping.md`; the changelog line gives no earlier figure).
- Coflnet's own list of this flip type (`/api/flip/npc/reverse`, "buy items and instasell to npc for guranteed profit" (Coflnet's spelling)) answered HTTP 401 without an account, so there is no second source for the table — [Coflnet swagger](https://sky.coflnet.com/api/swagger/v1/swagger.json)

### Inferences
- The buy-order NPC flip is a real, contested strategy rather than a data artefact: the bid ladders of near-maximum-size orders just under the NPC price on Ancient Claw, Enchanted Glacite and Enchanted Snow Block are what NPC flippers' orders look like, and the walls of asks parked exactly at the NPC price show sellers using it as a floor.
- Because every player has the same 500M cap, this is a fixed daily income rather than a scalable one. The best practical picks are the items with the largest discount to NPC price and a high unit price: at the snapshot Mythos Fragment (17.10% below NPC, 85.50M/day at the cap, 9 inventories, but the cap quantity of 20,000 is 45% of the market's daily instant-sell flow, so about 19M/day at a 10% share), Thunder Fragment, Red Goblin Egg, Refined Mineral and the Flawless and Fine gemstones (5% to 7%, 24M to 34M/day, under 10 inventories).
- The gemstone and Refined Mineral rows are plausibly inflated by the current mayor: Cole's Mining Fiesta adds Refined Mineral drops and mining fortune (section 6), which pushes those bids below NPC price. They should narrow when the mayor changes.
- Rows with a very large discount and enormous supply (Helix Log 7.3 against NPC 20, Glacite 5.2 against 12, Rough gemstones 2.3 to 2.9 against 6) are logistics problems, not free money: a full inventory of Helix Log earns 2,240 x 12.7 = 28,448 coins.
- The instant-buy route is a rounding error (12.39M per day at best, for about 900 inventory trips) and its offers are only fractions of a percent under NPC price for the valuable items.

### Gaps
- `npc_sell_price` comes from the items resource. I could not verify in game that every listed product can actually be sold to an NPC at that price, or whether newer items (Helix Log, Enchanted Wild Rose, Enchanted Tender Wood) behave differently. The unusually large discounts on those rows may indicate a restriction I cannot see.
- The 500M daily NPC sell cap was confirmed on the wiki on 2026-12-18 but not tested in game; it is a script parameter (`--npc-daily-cap`).
- Whether buy orders at the top bid actually fill at 10% of the weekly flow is the same unmeasured assumption as in section 1.

## 3. Craft and forge flips: buy ingredients on the Bazaar, sell the product

### Takeaway
Recipe data was reachable (NotEnoughUpdates repository), and with it 212 of 332 Bazaar-to-Bazaar crafts are profitable when both legs use orders, but only 34 are profitable when both legs are instant and those are worth 2.0M coins in total at the top of the book. The larger numbers are in crafts and forges whose output sells on the Auction House (for example Divan armour, Final Destination armour, Catacombs Gobbler), where the estimate depends on an AH price that Coflnet itself values lower in several cases.

### Cited Findings

Recipe source and coverage
- `codeload.github.com` was blocked by this session's proxy, but a shallow `git clone` of the NotEnoughUpdates repository worked (commit 355c837c122dde98e1a2e32d9fbc11495345d644, 2026-12-17 19:50 UTC). 9,360 item files; 2,885 usable recipes (2,761 crafting, 124 forge) — [NotEnoughUpdates-REPO](https://github.com/NotEnoughUpdates/NotEnoughUpdates-REPO)
- Recipes priced (researcher-computed): 332 crafts and 30 forges where the output and every direct ingredient are Bazaar products with orders on both sides; 304 crafts and 26 forges where every ingredient is on the Bazaar and the output has at least one BIN listing. 1,950 recipes were skipped because an ingredient is not a Bazaar product — [NotEnoughUpdates-REPO](https://github.com/NotEnoughUpdates/NotEnoughUpdates-REPO), [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- Formulas: buy-order cost = sum of count x (bid + 0.1); insta-buy cost = cost of taking the needed count from the visible sell offers; sell-offer revenue = outputs x (ask - 0.1) x (1 - 0.0125); insta-sell revenue = outputs x bid x (1 - 0.0125). Only direct ingredients are used (no nested crafting). Estimated crafts/hour = 10% x min(ingredient instant-sell flow / count, output instant-buy flow) / 168.

Pure arbitrage: instant-buy the ingredients, craft, instant-sell the product (34 recipes with a positive result; top 20 by profit available at the top of the book) — [NotEnoughUpdates-REPO](https://github.com/NotEnoughUpdates/NotEnoughUpdates-REPO), [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar)

| Output | Inputs per craft | Insta-buy cost | Insta-sell revenue after tax | Profit/craft | Margin % | Crafts available at top of book | Profit if all taken |
|---|---|---|---|---|---|---|---|
| Blessed Bait (`BLESSED_BAIT`) x1 | Gold Ingot x9, Raw Cod x1, Prismarine Crystals x1 | 142 | 402 | 260 | 183.43 | 2000 | 519.83k |
| Entropy Suppressor (`ENTROPY_SUPPRESSOR`) x1 | Chili Pepper x32, Heavy Gabagool x16, Kelvin Inverter x4 | 14,326,870 | 14,812,500 | 485,631 | 3.39 | 1 | 485.63k |
| Flawed Amethyst Gemstone (`FLAWED_AMETHYST_GEM`) x1 | Rough Amethyst Gemstone x80 | 208 | 329 | 121 | 58.00 | 1159 | 139.82k |
| Enchanted Cobblestone (`ENCHANTED_COBBLESTONE`) x1 | Cobblestone x160 | 112 | 201 | 89 | 79.07 | 1423 | 126.02k |
| Exalted Lushlilac Bonbon (`EXALTED_LUSHLILAC_BONBON`) x1 | Lushlilac x64, Enchanted Sea Lumies x4 | 120,514 | 144,112 | 23,598 | 19.58 | 5 | 117.99k |
| Enchanted Ender Pearl (`ENCHANTED_ENDER_PEARL`) x1 | Ender Pearl x20 | 366 | 402 | 36 | 9.87 | 3054 | 110.28k |
| Spooky Bait (`SPOOKY_BAIT`) x1 | Pumpkin x1, Raw Cod x1 | 27 | 40 | 12 | 45.22 | 7589 | 93.34k |
| Enchanted Bone (`ENCHANTED_BONE`) x1 | Bone x160 | 1,584 | 2,064 | 480 | 30.33 | 171 | 82.14k |
| Water Orb (`WATER_ORB`) x1 | Enchanted Cooked Cod x1, Enchanted Sponge x8, Enchanted Raw Salmon x16, Enchanted Prismarine Shard x16, Enchanted Lily Pad x16, Enchanted Prismarine Crystals x16, Enchanted Clay Ball x16, Enchanted Pufferfish x16, Enchanted Tropical Fish x16 | 843,480 | 902,530 | 59,050 | 7.00 | 0 | 0 |
| Sunstone (`SUNSTONE`) x1 | Compacted Sunflower x8, Fine Topaz Gemstone x8 | 675,397 | 692,992 | 17,595 | 2.61 | 3 | 52.79k |
| Blaze Wax (`BLAZE_WAX`) x1 | Enchanted Blaze Powder x80, Bezos x10 | 530,558 | 543,125 | 12,567 | 2.37 | 4 | 50.27k |
| Null Ovoid (`NULL_OVOID`) x1 | Null Sphere x128, Enchanted Obsidian x32 | 145,005 | 149,157 | 4,152 | 2.86 | 12 | 49.83k |
| Moondew (`MOONDEW`) x1 | Crystalized Moonlight x2, Enchanted End Stone x16 | 482,518 | 485,134 | 2,616 | 0.54 | 16 | 41.86k |
| Gold Lotus (`LOTUS_GOLD`) x1 | Silver Lotus x80 | 699,696 | 705,678 | 5,982 | 0.85 | 6 | 35.89k |
| Compost Bundle (`ENCHANTED_COMPOST`) x1 | Compost x160 | 932,064 | 938,125 | 6,061 | 0.65 | 4 | 24.24k |
| Hotspot Bait (`HOTSPOT_BAIT`) x32 | Enchanted Pufferfish x1, Scorched Crab Stick x1 | 91,073 | 95,808 | 4,735 | 5.20 | 4 | 18.94k |
| Enchanted Obsidian (`ENCHANTED_OBSIDIAN`) x1 | Obsidian x160 | 2,496 | 2,901 | 405 | 16.21 | 29 | 11.73k |
| Revenant Viscera (`REVENANT_VISCERA`) x1 | Revenant Flesh x128, Enchanted String x32 | 29,997 | 35,551 | 5,555 | 18.52 | 2 | 11.11k |
| Precursor Apparatus (`PRECURSOR_APPARATUS`) x1 | Control Switch x1, Electron Transmitter x1, FTX 3070 x1, Robotron Reflector x1, Superlite Motor x1, Synthetic Heart x1 | 260,496 | 262,676 | 2,180 | 0.84 | 3 | 6.54k |
| Enchanted Wheat (`ENCHANTED_WHEAT`) x1 | Wheat x160 | 320 | 371 | 51 | 15.78 | 111 | 5.61k |

- Taking every craft available at the best price level in all 34 recipes yields 2,002,156 coins in total; 31 of the 34 have at least one full craft available at the top level — same sources.

Order to offer: buy orders for the ingredients, sell offer for the product (212 of 332 profitable with at least 5,000 units of weekly instant-buy demand for the output; top 25 by estimated coins/hour) — same sources

| # | Output | Inputs per craft | Buy-order cost | Insta-buy cost | Sell-offer revenue after tax | Insta-sell revenue after tax | Profit order->offer | Margin % | Profit insta->offer | Profit order->insta | Est crafts/h | Est coins/h |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Braided Griffin Feather (`BRAIDED_GRIFFIN_FEATHER`) x1 | Griffin Feather x160, Soul String x256 | 18,300,915 | 19,176,509 | 21,724,999 | 18,762,521 | 3,424,084 | 18.7 | 2,548,491 | 461,606 | 3.0 | 10.31M |
| 2 | Golden Tooth (`GOLDEN_TOOTH`) x1 | Wolf Tooth x128, Enchanted Gold Ingot x32 | 122,115 | 143,738 | 135,158 | 120,480 | 13,043 | 10.7 | -8,580 | -1,635 | 718.6 | 9.37M |
| 3 | Null Ovoid (`NULL_OVOID`) x1 | Null Sphere x128, Enchanted Obsidian x32 | 133,357 | 145,005 | 165,006 | 149,157 | 31,649 | 23.7 | 20,001 | 15,800 | 281.6 | 8.91M |
| 4 | Tarantula Silk (`TARANTULA_SILK`) x1 | Tarantula Web x128, Enchanted Flint x32 | 180,582 | 197,018 | 202,903 | 192,521 | 22,321 | 12.4 | 5,886 | 11,939 | 330.8 | 7.38M |
| 5 | Precursor Apparatus (`PRECURSOR_APPARATUS`) x1 | Control Switch x1, Electron Transmitter x1, FTX 3070 x1, Robotron Reflector x1, Superlite Motor x1, Synthetic Heart x1 | 189,768 | 260,496 | 280,174 | 262,676 | 90,405 | 47.6 | 19,678 | 72,908 | 55.1 | 4.99M |
| 6 | Enchanted Copper Block (`ENCHANTED_COPPER_BLOCK`) x1 | Enchanted Copper Ingot x160 | 199,136 | 245,760 | 266,311 | 241,947 | 67,175 | 33.7 | 20,551 | 42,811 | 59.1 | 3.97M |
| 7 | Enchanted Cooked Tropical Fish (`ENCHANTED_COOKED_TROPICAL_FISH`) x1 | Enchanted Tropical Fish x160 | 2,242,144 | 2,961,739 | 3,357,499 | 2,597,384 | 1,115,355 | 49.7 | 395,761 | 355,240 | 3.5 | 3.90M |
| 8 | Compacted Wild Rose (`COMPACTED_WILD_ROSE`) x1 | Enchanted Wild Rose x160 | 30,288 | 59,952 | 75,476 | 48,868 | 45,188 | 149.2 | 15,524 | 18,580 | 81.4 | 3.68M |
| 9 | Silex (`SIL_EX`) x1 | Concentrated Stone x9 | 2,914,480 | 3,025,126 | 3,844,192 | 2,891,961 | 929,712 | 31.9 | 819,066 | -22,519 | 3.5 | 3.27M |
| 10 | Enchanted Cooked Pufferfish (`ENCHANTED_COOKED_PUFFERFISH`) x1 | Enchanted Pufferfish x160 | 869,216 | 1,035,574 | 1,086,239 | 592,510 | 217,023 | 25.0 | 50,665 | -276,706 | 14.5 | 3.15M |
| 11 | Box of Whale Bait (`BOX_OF_FISHING_BAIT_WHALE`) x1 | Glistening Scale x1, Enchanted Raw Cod x1, Hydra Heart x1 | 1,140,932 | 1,242,953 | 1,554,222 | 1,172,721 | 413,290 | 36.2 | 311,269 | 31,790 | 7.3 | 3.02M |
| 12 | Revenant Viscera (`REVENANT_VISCERA`) x1 | Revenant Flesh x128, Enchanted String x32 | 27,286 | 29,997 | 39,010 | 35,551 | 11,723 | 43.0 | 9,013 | 8,265 | 240.1 | 2.81M |
| 13 | Amalgamated Crimsonite (`AMALGAMATED_CRIMSONITE_NEW`) x40 | Enchanted Glowstone x4, Enchanted Mycelium Cube x1, Whipped Magma Cream x4, Enchanted Blaze Rod x4, Enchanted Red Sand Cube x1, Mutant Nether Wart x4 | 5,179,573 | 5,672,223 | 7,452,366 | 5,138,887 | 2,272,793 | 43.9 | 1,780,143 | -40,686 | 1.2 | 2.62M |
| 14 | Hotspot Bait (`HOTSPOT_BAIT`) x32 | Enchanted Pufferfish x1, Scorched Crab Stick x1 | 28,530 | 91,073 | 163,160 | 95,808 | 134,630 | 471.9 | 72,087 | 67,278 | 19.0 | 2.56M |
| 15 | Gold Magmafish (`MAGMA_FISH_GOLD`) x1 | Silver Magmafish x80 | 284,800 | 383,872 | 398,216 | 367,823 | 113,416 | 39.8 | 14,344 | 83,023 | 20.6 | 2.34M |
| 16 | Flawless Amber Gemstone (`FLAWLESS_AMBER_GEM`) x1 | Fine Amber Gemstone x80 | 2,426,912 | 2,548,568 | 2,606,992 | 2,482,231 | 180,080 | 7.4 | 58,424 | 55,319 | 12.6 | 2.26M |
| 17 | Mangcore (`MANGCORE`) x1 | Enchanted Mangrove Log x160 | 551,104 | 639,008 | 631,102 | 587,330 | 79,998 | 14.5 | -7,906 | 36,226 | 27.5 | 2.20M |
| 18 | Enchanted Ancient Claw (`ENCHANTED_ANCIENT_CLAW`) x1 | Ancient Claw x160 | 27,488 | 31,904 | 31,513 | 30,490 | 4,025 | 14.6 | -391 | 3,002 | 492.3 | 1.98M |
| 19 | Exalted Lushlilac Bonbon (`EXALTED_LUSHLILAC_BONBON`) x1 | Lushlilac x64, Enchanted Sea Lumies x4 | 102,495 | 120,514 | 533,246 | 144,112 | 430,751 | 420.3 | 412,732 | 41,617 | 4.5 | 1.94M |
| 20 | Re-heated Gummy Polar Bear (`REHEATED_GUMMY_POLAR_BEAR`) x1 | Chili Pepper x4, Enchanted Slimeball x4, Enchanted Snow Block x4 | 726,967 | 763,360 | 789,998 | 726,741 | 63,030 | 8.7 | 26,638 | -226 | 30.6 | 1.93M |
| 21 | Hemobomb (`HEMOBOMB`) x1 | Hemoglass x15 | 375,144 | 420,576 | 592,493 | 313,440 | 217,349 | 57.9 | 171,917 | -61,704 | 8.1 | 1.76M |
| 22 | Absolute Ender Pearl (`ABSOLUTE_ENDER_PEARL`) x1 | Enchanted Ender Pearl x80 | 32,584 | 38,216 | 44,207 | 36,791 | 11,623 | 35.7 | 5,991 | 4,207 | 144.9 | 1.68M |
| 23 | Enchanted Glass (`ENCHANTED_GLASS`) x1 | Enchanted Sand x160 | 249,424 | 292,760 | 303,387 | 235,111 | 53,963 | 21.6 | 10,627 | -14,313 | 30.7 | 1.65M |
| 24 | Flawless Ruby Gemstone (`FLAWLESS_RUBY_GEM`) x1 | Fine Ruby Gemstone x80 | 1,837,144 | 2,170,848 | 2,084,608 | 1,876,252 | 247,464 | 13.5 | -86,240 | 39,108 | 6.7 | 1.65M |
| 25 | Flawless Sapphire Gemstone (`FLAWLESS_SAPPHIRE_GEM`) x1 | Fine Sapphire Gemstone x80 | 2,316,064 | 2,463,168 | 2,490,821 | 2,266,977 | 174,757 | 7.5 | 27,653 | -49,087 | 9.1 | 1.59M |

Instant-buy the ingredients, sell offer for the product (89 profitable; top 15) — same sources

| # | Output | Inputs per craft | Insta-buy cost | Sell-offer revenue after tax | Profit/craft | Margin % | Output wk insta-buy | Est crafts/h (10% of output demand) | Est coins/h |
|---|---|---|---|---|---|---|---|---|---|
| 1 | Braided Griffin Feather (`BRAIDED_GRIFFIN_FEATHER`) x1 | Griffin Feather x160, Soul String x256 | 19,176,509 | 21,724,999 | 2,548,491 | 13.3 | 5.06k | 3.0 | 7.67M |
| 2 | Null Ovoid (`NULL_OVOID`) x1 | Null Sphere x128, Enchanted Obsidian x32 | 145,005 | 165,006 | 20,001 | 13.8 | 490.36k | 291.9 | 5.84M |
| 3 | Enchanted Copper Block (`ENCHANTED_COPPER_BLOCK`) x1 | Enchanted Copper Ingot x160 | 245,760 | 266,311 | 20,551 | 8.4 | 350.52k | 208.6 | 4.29M |
| 4 | Silex (`SIL_EX`) x1 | Concentrated Stone x9 | 3,025,126 | 3,844,192 | 819,066 | 27.1 | 6.07k | 3.6 | 2.96M |
| 5 | Revenant Viscera (`REVENANT_VISCERA`) x1 | Revenant Flesh x128, Enchanted String x32 | 29,997 | 39,010 | 9,013 | 30.0 | 433.63k | 258.1 | 2.33M |
| 6 | Box of Whale Bait (`BOX_OF_FISHING_BAIT_WHALE`) x1 | Glistening Scale x1, Enchanted Raw Cod x1, Hydra Heart x1 | 1,242,953 | 1,554,222 | 311,269 | 25.0 | 12.26k | 7.3 | 2.27M |
| 7 | Precursor Apparatus (`PRECURSOR_APPARATUS`) x1 | Control Switch x1, Electron Transmitter x1, FTX 3070 x1, Robotron Reflector x1, Superlite Motor x1, Synthetic Heart x1 | 260,496 | 280,174 | 19,678 | 7.6 | 187.78k | 111.8 | 2.20M |
| 8 | Absolute Ender Pearl (`ABSOLUTE_ENDER_PEARL`) x1 | Enchanted Ender Pearl x80 | 38,216 | 44,207 | 5,991 | 15.7 | 614.30k | 365.7 | 2.19M |
| 9 | Amalgamated Crimsonite (`AMALGAMATED_CRIMSONITE_NEW`) x40 | Enchanted Glowstone x4, Enchanted Mycelium Cube x1, Whipped Magma Cream x4, Enchanted Blaze Rod x4, Enchanted Red Sand Cube x1, Mutant Nether Wart x4 | 5,672,223 | 7,452,366 | 1,780,143 | 31.4 | 77.52k | 1.2 | 2.05M |
| 10 | Tarantula Silk (`TARANTULA_SILK`) x1 | Tarantula Web x128, Enchanted Flint x32 | 197,018 | 202,903 | 5,886 | 3.0 | 555.71k | 330.8 | 1.95M |
| 11 | Exalted Lushlilac Bonbon (`EXALTED_LUSHLILAC_BONBON`) x1 | Lushlilac x64, Enchanted Sea Lumies x4 | 120,514 | 533,246 | 412,732 | 342.5 | 7.56k | 4.5 | 1.86M |
| 12 | Hemobomb (`HEMOBOMB`) x1 | Hemoglass x15 | 420,576 | 592,493 | 171,917 | 40.9 | 13.60k | 8.1 | 1.39M |
| 13 | Enchanted Cooked Tropical Fish (`ENCHANTED_COOKED_TROPICAL_FISH`) x1 | Enchanted Tropical Fish x160 | 2,961,739 | 3,357,499 | 395,761 | 13.4 | 5.87k | 3.5 | 1.38M |
| 14 | Hotspot Bait (`HOTSPOT_BAIT`) x32 | Enchanted Pufferfish x1, Scorched Crab Stick x1 | 91,073 | 163,160 | 72,087 | 79.2 | 1.02M | 19.0 | 1.37M |
| 15 | Compacted Wild Rose (`COMPACTED_WILD_ROSE`) x1 | Enchanted Wild Rose x160 | 59,952 | 75,476 | 15,524 | 25.9 | 145.10k | 86.4 | 1.34M |

Forge recipes with Bazaar output (30 of 30 profitable order to offer; top 20 by profit per forge-slot hour). Durations are the base durations in the recipe data; Cole's Molten Forge perk (active at the snapshot) cuts them by 25% — [NotEnoughUpdates-REPO](https://github.com/NotEnoughUpdates/NotEnoughUpdates-REPO), [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Hypixel API: election](https://api.hypixel.net/v2/resources/skyblock/election)

| # | Output | Inputs | Base duration h | Buy-order cost | Insta-buy cost | Sell-offer revenue after tax | Profit order->offer | Profit insta->insta | Profit per slot-hour at base duration | Profit per slot-hour with -25% forge time | Output wk insta-buy | 10% of output demand x profit per hour (demand ceiling; ignores forge slot limits) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Umber Key (`UMBER_KEY`) x1 | Bejeweled Handle x1, Enchanted Umber x192 | 0.008 | 3,303,869 | 3,589,558 | 3,752,491 | 448,622 | -312,661 | 53.83M | 71.78M | 55.37k | 14.71M |
| 2 | Tungsten Key (`TUNGSTEN_KEY`) x1 | Enchanted Tungsten x192, Bejeweled Handle x1 | 0.008 | 3,083,453 | 3,260,566 | 3,381,890 | 298,437 | -193,621 | 35.81M | 47.75M | 60.27k | 9.79M |
| 3 | Bejeweled Handle (`BEJEWELED_HANDLE`) x1 | Glacite Jewel x3 | 0.008 | 227,696 | 253,492 | 281,027 | 53,331 | 12,299 | 6.40M | 8.53M | 61.16k | 1.94M |
| 4 | Perfect Plate (`PERFECT_PLATE`) x1 | Umber Plate x1, Tungsten Plate x1, Mithril Plate x1 | 0.500 | 39,535,012 | 41,138,015 | 42,689,883 | 3,154,872 | -1,488,347 | 6.31M | 8.41M | 1.35k | 2.54M |
| 5 | Skeleton Key (`SKELETON_KEY`) x1 | Bejeweled Handle x1, Perfect Plate x1 | 0.500 | 40,420,718 | 43,514,847 | 43,412,581 | 2,991,863 | -959,811 | 5.98M | 7.98M | 16.43k | 527.14k |
| 6 | Gleaming Crystal (`GLEAMING_CRYSTAL`) x1 | Glossy Gemstone x32, Refined Mithril x1, Refined Diamond x2 | 6.000 | 41,510,466 | 42,216,508 | 47,597,487 | 6,087,022 | -1,729,008 | 1.01M | 1.35M | 435 | 1.58M |
| 7 | Tungsten Plate (`TUNGSTEN_PLATE`) x1 | Glacite Amalgamation x1, Refined Tungsten x4 | 3.000 | 12,830,444 | 13,978,876 | 15,553,124 | 2,722,680 | 1,130,181 | 907.56k | 1.21M | 11.23k | 10.86M |
| 8 | Refined Tungsten (`REFINED_TUNGSTEN`) x1 | Enchanted Tungsten x160 | 1.000 | 2,345,248 | 2,479,984 | 2,962,498 | 617,250 | 245,909 | 617.25k | 823.00k | 35.00k | 12.86M |
| 9 | Frigid Husk (`FRIGID_HUSK`) x1 | Flawless Onyx Gemstone x1, Glacite Amalgamation x4 | 6.000 | 10,058,507 | 10,950,836 | 13,676,873 | 3,618,366 | -979,889 | 603.06k | 804.08k | 403 | 867.98k |
| 10 | Refined Umber (`REFINED_UMBER`) x1 | Enchanted Umber x160 | 1.000 | 2,528,928 | 2,754,144 | 3,058,769 | 529,841 | 244,787 | 529.84k | 706.45k | 35.07k | 11.06M |
| 11 | Umber Plate (`UMBER_PLATE`) x1 | Refined Umber x4, Glacite Amalgamation x1 | 3.000 | 13,936,421 | 14,368,835 | 15,410,361 | 1,473,940 | 201,041 | 491.31k | 655.08k | 10.59k | 6.09M |
| 12 | Petrified Starfall (`PETRIFIED_STARFALL`) x1 | Starfall x512 | 6.000 | 451,226 | 578,406 | 2,659,529 | 2,208,303 | 70,822 | 368.05k | 490.73k | 425 | 558.65k |
| 13 | Scorched Topaz (`HOT_STUFF`) x1 | Flawless Topaz Gemstone x1, Enchanted Hard Stone x128 | 6.000 | 2,531,221 | 2,656,984 | 4,428,143 | 1,896,922 | -371,701 | 316.15k | 421.54k | 324 | 365.83k |
| 14 | Divan's Powder Coating (`DIVAN_POWDER_COATING`) x1 | Refined Mineral x32, Glossy Gemstone x32, Enchanted Gold Block x16, Divan Fragment x5 | 36.000 | 45,411,375 | 46,358,265 | 56,517,553 | 11,106,178 | 4,004,235 | 308.50k | 411.34k | 2.72k | 17.99M |
| 15 | Dwarven Geode (`ROCK_GEMSTONE`) x1 | Treasurite x64, Enchanted Cobblestone x128 | 6.000 | 4,275,437 | 4,793,403 | 5,843,591 | 1,568,154 | -213,166 | 261.36k | 348.48k | 1.47k | 1.37M |
| 16 | Glacite Amalgamation (`GLACITE_AMALGAMATION`) x1 | Enchanted Glacite x256, Fine Peridot Gemstone x4, Fine Aquamarine Gemstone x4, Fine Citrine Gemstone x4, Fine Onyx Gemstone x4 | 4.000 | 1,007,695 | 1,096,170 | 1,954,147 | 946,452 | 670,323 | 236.61k | 315.48k | 37.18k | 20.95M |
| 17 | Gemstone Mixture (`GEMSTONE_MIXTURE`) x1 | Fine Jade Gemstone x4, Sludge Juice x320, Fine Amber Gemstone x4, Fine Sapphire Gemstone x4, Fine Amethyst Gemstone x4 | 4.000 | 1,287,222 | 1,364,502 | 2,224,292 | 937,070 | 755,522 | 234.27k | 312.36k | 123.39k | 68.82M |
| 18 | Pocket Iceberg (`POCKET_ICEBERG`) x1 | Glacite Jewel x5 | 6.000 | 379,494 | 422,487 | 1,510,875 | 1,131,381 | -326,698 | 188.56k | 251.42k | 446 | 300.35k |
| 19 | Diamonite (`DIAMONITE`) x1 | Refined Diamond x3 | 6.000 | 2,844,160 | 2,925,804 | 3,963,179 | 1,119,018 | 48,956 | 186.50k | 248.67k | 1.54k | 1.03M |
| 20 | Amber Material (`AMBER_MATERIAL`) x1 | Golden Plate x1, Fine Amber Gemstone x12 | 6.000 | 2,835,402 | 2,958,751 | 3,949,998 | 1,114,596 | 43,249 | 185.77k | 247.69k | 160 | 106.15k |

Crafts whose output sells on the Auction House. Sale price used = the lower of the lowest BIN at 09:01:10 UTC and Coflnet's 2-day median sale price; AH cost = BIN listing fee (1% under 10M, 2% to 100M, 2.5% above) plus up to 1% claim tax above 1M, as in `auction_flipping.md`. 245 of the 304 crafts show a profit at the lowest BIN with at least 3 BIN listings; 75 of those (the ones with the largest per-craft profit) were checked against Coflnet, and 74 are profitable with at least 2 sales/day. Top 25 by profit x 10% of Coflnet's daily volume — [NotEnoughUpdates-REPO](https://github.com/NotEnoughUpdates/NotEnoughUpdates-REPO), [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions), [Coflnet API: item price, e.g. CATACOMBS_GOBBLER](https://sky.coflnet.com/api/item/price/CATACOMBS_GOBBLER)

| # | Output | Inputs per craft | Requirement | Insta-buy cost | Buy-order cost | Lowest BIN | 2nd BIN | BIN listings | Coflnet 2-day median | Coflnet volume/day | Profit (insta-buy inputs) | Margin % | Profit (buy-order inputs) | Est profit/day at 10% of volume |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Catacombs Gobbler (`CATACOMBS_GOBBLER`) | Wither Catalyst x14, Devourer x1 | - | 33,111,585 | 31,216,596 | 38,700,000 | 38,700,000 | 8 | 35,999,766 | 261.5 | 1,808,188 | 5.5 | 3,703,177 | 47.28M |
| 2 | Final Destination Boots (`FINAL_DESTINATION_BOOTS`) | Enchanted Redstone Dust x128, Null Ovoid x2 | Requires: Enderman Slayer 3 | 370,311 | 331,300 | 2,200,000 | 2,299,999 | 51 | 2,269,183 | 177 | 1,785,689 | 482.2 | 1,824,700 | 31.61M |
| 3 | Everburning Flame (`EVERBURNING_FLAME`) | Flames x16, Enchanted Red Sand Cube x2, Enchanted Sulphur Cube x2, Plasma Bucket x1 | Requires: Red Sand VIII | 14,492,278 | 13,453,762 | 19,400,000 | 19,499,999 | 44 | 17,199,000 | 137 | 2,190,752 | 15.1 | 3,229,268 | 30.01M |
| 4 | Final Destination Helmet (`FINAL_DESTINATION_HELMET`) | Null Ovoid x3, Enchanted Redstone Dust x128 | Requires: Enderman Slayer 3 | 537,405 | 482,346 | 2,090,000 | 2,090,000 | 31 | 3,412,347 | 167 | 1,510,795 | 281.1 | 1,565,854 | 25.23M |
| 5 | Sorrow Boots (`SORROW_BOOTS`) | Sorrow x12 | - | 1,408,344 | 1,362,732 | 2,200,000 | 2,477,000 | 56 | 2,299,999 | 219.5 | 747,656 | 53.1 | 793,268 | 16.41M |
| 6 | Sorrow Leggings (`SORROW_LEGGINGS`) | Sorrow x21 | - | 2,464,602 | 2,384,781 | 3,300,000 | 3,500,000 | 31 | 3,400,000 | 208 | 769,398 | 31.2 | 849,219 | 16.00M |
| 7 | Final Destination Leggings (`FINAL_DESTINATION_LEGGINGS`) | Null Ovoid x3, Enchanted Redstone Dust x256 | Requires: Enderman Slayer 3 | 573,527 | 511,555 | 1,492,498 | 1,499,999 | 41 | 3,486,812 | 170.5 | 889,121 | 155.0 | 951,093 | 15.16M |
| 8 | Pulse Ring (`PULSE_RING`) | Orb of Energy x256 | - | 865,075 | 609,766 | 1,900,000 | 1,999,999 | 80 | 1,600,000 | 207.5 | 702,925 | 81.3 | 958,234 | 14.59M |
| 9 | Juju Shortbow (`JUJU_SHORTBOW`) | Enchanted Eye of Ender x32, Enchanted String x192, Null Ovoid x32, Enchanted Quartz Block x32 | Requires: Enderman Slayer 5 | 9,837,943 | 8,820,291 | 11,000,000 | 11,950,000 | 112 | 25,000,000 | 158 | 832,057 | 8.5 | 1,849,709 | 13.15M |
| 10 | Gemstone Gauntlet (`GEMSTONE_GAUNTLET`) | Flawless Ruby Gemstone x8, Enchanted Gold Block x16 | Requires: Gemstone XI | 18,149,270 | 16,429,818 | 19,500,000 | 19,999,998 | 76 | 23,799,999 | 166.5 | 765,730 | 4.2 | 2,485,182 | 12.75M |
| 11 | Implosion Belt (`IMPLOSION_BELT`) | Match-Sticks x128, Enchanted Sulphur Cube x4 | Requires: Sulphur IX | 1,174,569 | 1,017,913 | 1,950,000 | 1,950,000 | 56 | 2,000,000 | 145.5 | 736,431 | 62.7 | 893,087 | 10.72M |
| 12 | Magma Lord Chestplate (`MAGMA_LORD_CHESTPLATE`) | Magma Lord Fragment x8 | - | 31,999,978 | 29,688,790 | 36,700,000 | 36,772,968 | 30 | 40,000,000 | 28.5 | 3,599,022 | 11.2 | 5,910,210 | 10.26M |
| 13 | Magma Lord Leggings (`MAGMA_LORD_LEGGINGS`) | Magma Lord Fragment x7 | - | 27,999,981 | 25,977,691 | 31,772,968 | 32,900,000 | 24 | 35,000,000 | 34.5 | 2,819,798 | 10.1 | 4,842,088 | 9.73M |
| 14 | Aspect of the End (`ASPECT_OF_THE_END`) | Enchanted Eye of Ender x32, Enchanted Diamond x1 | Requires: Ender Pearl VIII | 319,500 | 287,303 | 498,000 | 498,999 | 66 | 500,000 | 534 | 173,520 | 54.3 | 205,717 | 9.27M |
| 15 | Magma Lord Boots (`MAGMA_LORD_BOOTS`) | Magma Lord Fragment x4 | - | 15,999,989 | 14,844,395 | 19,000,000 | 19,499,900 | 28 | 20,000,000 | 38 | 2,430,011 | 15.2 | 3,585,605 | 9.23M |
| 16 | Bone Necklace (`BONE_NECKLACE`) | Soul String x96, Spirit Bone x2, Spirit Wing x1 | - | 7,790,821 | 6,577,113 | 10,300,000 | 10,350,000 | 9 | 10,200,000 | 43.5 | 2,103,179 | 27.0 | 3,316,887 | 9.15M |
| 17 | Jasper Power Scroll (`JASPER_POWER_SCROLL`) | Enchanted Paper x48, Fine Jasper Gemstone x16 | Requires: Gemstone VII | 756,352 | 692,174 | 1,794,999 | 1,794,999 | 31 | 1,899,997 | 85.5 | 1,002,747 | 132.6 | 1,066,925 | 8.57M |
| 18 | Mangrove Grippers (`MANGROVE_GRIPPERS`) | Enchanted Sea Lumies x6, Mangcore x6 | Requires: Mangrove Log VIII | 4,014,422 | 3,722,300 | 5,799,999 | 5,800,000 | 10 | 5,000,000 | 88 | 885,578 | 22.1 | 1,177,700 | 7.79M |
| 19 | Thunder Leggings (`THUNDER_LEGGINGS`) | Thunder Fragment x7 | - | 350,985 | 325,853 | 3,800,000 | 3,900,000 | 41 | 1,999,999 | 42 | 1,609,014 | 458.4 | 1,634,146 | 6.76M |
| 20 | Empty Carrot-Colored Vinyl Set (`CARROT_COLORED_VINYL_SET`) | Carrot Zest x9, Enchanted Oak Log x15 | - | 2,448,992 | 2,218,580 | 4,000,000 | 4,400,000 | 29 | 4,600,000 | 45.5 | 1,471,008 | 60.1 | 1,701,420 | 6.69M |
| 21 | Spirit Sceptre (`BAT_WAND`) | Spirit Wing x3, Enchanted Lapis Lazuli Block x6 | - | 10,208,356 | 9,814,213 | 12,198,000 | 12,199,000 | 7 | 12,000,000 | 46.5 | 1,431,644 | 14.0 | 1,825,787 | 6.66M |
| 22 | Kuudra's Kidney (`KUUDRAS_KIDNEY`) | Kuudra Tentacle x9 | - | 26,112,310 | 21,780,079 | 31,500,000 | 31,600,000 | 6 | 31,600,000 | 14.5 | 4,442,690 | 17.0 | 8,774,921 | 6.44M |
| 23 | Hotspot Hook (`HOTSPOT_HOOK`) | Condensed Lily Pad x1, Broken Radar x8, Ink Splat x16 | - | 9,003,501 | 8,457,561 | 11,000,000 | 11,939,998 | 15 | 10,669,497 | 46 | 1,345,911 | 14.9 | 1,891,851 | 6.19M |
| 24 | Epic Hook (`EPIC_HOOK`) | Condensed Lily Pad x2, Alligator Skin x16 | Requires: Lily Pad IX | 6,247,368 | 5,476,766 | 7,449,999 | 7,450,000 | 13 | 7,390,000 | 60.5 | 994,832 | 15.9 | 1,765,434 | 6.02M |
| 25 | Sundial (`SUNDIAL`) | Compacted Sunflower x16, Chloronite x5 | Requires: Sunflower VII | 1,581,528 | 1,458,909 | 2,598,990 | 2,598,990 | 33 | 2,700,000 | 57.5 | 965,482 | 61.0 | 1,088,101 | 5.55M |

Forges whose output sells on the Auction House (same method; 25 checked, all profitable on these inputs). The last column is the base forge time; a forge slot makes 24 / hours of them per day, so the "10% of volume" column is not reachable from one account for the 24-hour items — same sources

| # | Output | Inputs per craft | Requirement | Insta-buy cost | Buy-order cost | Lowest BIN | 2nd BIN | BIN listings | Coflnet 2-day median | Coflnet volume/day | Profit (insta-buy inputs) | Margin % | Profit (buy-order inputs) | Est profit/day at 10% of volume | Base forge h |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Chestplate of Divan (`DIVAN_CHESTPLATE`) | Gemstone Mixture x10, Flawless Ruby Gemstone x1, Divan Fragment x8 | Requires: HotM 6 | 28,707,749 | 27,288,612 | 33,899,998 | 34,000,000 | 59 | 33,489,999 | 193.5 | 3,777,550 | 13.2 | 5,196,687 | 73.10M | 24.00 |
| 2 | Helmet of Divan (`DIVAN_HELMET`) | Flawless Ruby Gemstone x1, Gemstone Mixture x10, Divan Fragment x5 | Requires: HotM 6 | 27,180,646 | 25,818,610 | 31,500,000 | 31,500,000 | 69 | 31,400,000 | 202.5 | 3,277,354 | 12.1 | 4,639,390 | 66.37M | 24.00 |
| 3 | Leggings of Divan (`DIVAN_LEGGINGS`) | Divan Fragment x7, Flawless Ruby Gemstone x1, Gemstone Mixture x10 | Requires: HotM 6 | 28,198,715 | 26,798,612 | 32,999,998 | 32,999,999 | 60 | 32,000,000 | 196 | 2,841,285 | 10.1 | 4,241,388 | 55.69M | 24.00 |
| 4 | Jade Belt (`JADE_BELT`) | Glossy Gemstone x32, Flawless Jade Gemstone x2 | Requires: HotM 5 | 44,040,596 | 43,226,587 | 64,575,498 | 64,899,999 | 27 | 53,900,000 | 58 | 8,242,404 | 18.7 | 9,056,413 | 47.81M | 24.00 |
| 5 | Sapphire Cloak (`SAPPHIRE_CLOAK`) | Flawless Sapphire Gemstone x2, Glossy Gemstone x32 | Requires: HotM 5 | 44,392,154 | 43,311,352 | 57,212,499 | 57,212,499 | 30 | 53,000,000 | 57 | 7,017,846 | 15.8 | 8,098,648 | 40.00M | 24.00 |
| 6 | Mithril-Plated Drill Engine (`MITHRIL_DRILL_ENGINE`) | Mithril Plate x1, Drill Motor x2 | Requires: HotM 3 | 21,387,377 | 20,265,474 | 25,000,000 | 25,000,000 | 44 | 25,500,000 | 120 | 2,862,623 | 13.4 | 3,984,526 | 34.35M | 24.00 |
| 7 | Amber Necklace (`AMBER_NECKLACE`) | Glossy Gemstone x32, Flawless Amber Gemstone x2 | Requires: HotM 5 | 44,627,437 | 43,747,311 | 66,999,886 | 66,999,887 | 15 | 63,500,000 | 19.5 | 16,967,563 | 38.0 | 17,847,689 | 33.09M | 24.00 |
| 8 | Goblin Omelette (`GOBLIN_OMELETTE`) | Goblin Egg x96 | Requires: HotM 3 | 138,086 | 95,606 | 1,000,000 | 1,000,000 | 54 | 1,150,000 | 380 | 851,914 | 616.9 | 894,394 | 32.37M | 18.00 |
| 9 | Dwarven Handwarmers (`DWARVEN_HANDWARMERS`) | Flawless Jade Gemstone x1, Umber Plate x1, Flawless Amber Gemstone x1, Tungsten Plate x1 | Requires: HotM 8 | 36,341,992 | 34,821,558 | 40,000,000 | 40,000,000 | 33 | 40,800,000 | 125.5 | 2,458,008 | 6.8 | 3,978,442 | 30.85M | 4.00 |
| 10 | Boots of Divan (`DIVAN_BOOTS`) | Gemstone Mixture x10, Flawless Ruby Gemstone x1, Divan Fragment x4 | Requires: HotM 6 | 26,671,611 | 25,328,609 | 28,999,999 | 28,999,999 | 85 | 31,300,000 | 199 | 1,458,388 | 5.5 | 2,801,390 | 29.02M | 24.00 |
| 11 | Titanium Drill DR-X355 (`TITANIUM_DRILL_1`) | Fuel Canister x1, Drill Motor x1, Refined Mithril x8, Refined Titanium x8, Golden Plate x6 | Requires: HotM 5 | 36,587,035 | 34,956,942 | 40,999,998 | 41,000,000 | 40 | 42,386,998 | 80.5 | 3,182,963 | 8.7 | 4,813,056 | 25.62M | 4.00 |
| 12 | Mithril-Infused Fuel Tank (`MITHRIL_FUEL_TANK`) | Refined Diamond x5, Refined Mithril x10, Fuel Canister x5 | Requires: HotM 3 | 16,962,840 | 15,696,928 | 19,300,000 | 19,397,000 | 37 | 18,800,000 | 199.5 | 1,273,160 | 7.5 | 2,539,072 | 25.40M | 24.00 |
| 13 | Topaz Rod (`POLISHED_TOPAZ_ROD`) | Bejeweled Handle x3, Flawless Topaz Gemstone x2 | Requires: HotM 5 | 6,014,786 | 5,727,470 | 8,954,999 | 8,954,999 | 29 | 8,950,000 | 60 | 2,756,214 | 45.8 | 3,043,530 | 16.54M | 12.00 |
| 14 | Ruby Drill TX-15 (`GEMSTONE_DRILL_1`) | Drill Motor x1, Fuel Canister x1, Fine Ruby Gemstone x6 | Requires: HotM 4 | 6,545,471 | 5,932,952 | 8,400,000 | 8,499,999 | 29 | 8,499,999 | 94 | 1,686,529 | 25.8 | 2,299,048 | 15.85M | 4.00 |
| 15 | Mithril Belt (`MITHRIL_BELT`) | Enchanted Mithril x3 | Requires: HotM 1 | 5,994 | 5,538 | 639,998 | 639,999 | 11 | 599,000 | 150 | 587,016 | 9792.9 | 587,472 | 8.81M | 1.00 |
| 16 | Mithril Cloak (`MITHRIL_CLOAK`) | Enchanted Mithril x3 | Requires: HotM 1 | 5,994 | 5,538 | 697,999 | 698,000 | 19 | 597,397 | 148 | 585,429 | 9766.4 | 585,885 | 8.66M | 1.00 |
| 17 | Mithril Drill SX-R226 (`MITHRIL_DRILL_1`) | Refined Mithril x3, Drill Motor x1, Fuel Canister x1 | Requires: HotM 2 | 9,138,214 | 8,478,223 | 10,000,000 | 10,700,000 | 25 | 10,700,000 | 148 | 561,786 | 6.1 | 1,221,777 | 8.31M | 4.00 |
| 18 | Mithril Necklace (`MITHRIL_NECKLACE`) | Enchanted Mithril x3 | Requires: HotM 1 | 5,994 | 5,538 | 749,999 | 750,000 | 13 | 555,555 | 147.5 | 544,005 | 9075.4 | 544,462 | 8.02M | 1.00 |
| 19 | Mithril Gauntlet (`MITHRIL_GAUNTLET`) | Enchanted Mithril x3 | Requires: HotM 1 | 5,994 | 5,538 | 499,998 | 499,999 | 27 | 597,000 | 155 | 489,004 | 8157.8 | 489,460 | 7.58M | 1.00 |
| 20 | Dwarven Metal Talisman (`DWARVEN_METAL`) | Refined Tungsten x4, Refined Umber x4, Glacite Amalgamation x4 | Requires: HotM 8 | 32,305,477 | 30,344,574 | 38,000,000 | 38,400,000 | 12 | 34,900,000 | 35.5 | 1,547,523 | 4.8 | 3,508,426 | 5.49M | 24.00 |
| 21 | Amethyst Gauntlet (`AMETHYST_GAUNTLET`) | Glossy Gemstone x32, Flawless Amethyst Gemstone x2 | Requires: HotM 5 | 44,244,465 | 43,020,007 | 55,000,000 | 60,000,000 | 7 | 55,000,000 | 5.5 | 9,105,535 | 20.6 | 10,329,993 | 5.01M | 24.00 |
| 22 | Starfall Seasoning (`STARFALL_SEASONING`) | Treasurite x16, Starfall x64 | Requires: HotM 2 | 1,262,978 | 1,118,760 | 2,979,998 | 2,979,999 | 3 | 2,490,000 | 39.5 | 1,177,222 | 93.2 | 1,321,440 | 4.65M | 18.00 |
| 23 | Powder of One (`POWDER_OF_ONE`) | Refined Mithril x1, Refined Titanium x1 | Requires: HotM 2 | 1,843,198 | 1,791,698 | 2,199,999 | 2,200,000 | 43 | 2,449,999 | 125.5 | 312,801 | 17.0 | 364,301 | 3.93M | 1.00 |
| 24 | Portable Campfire (`PORTABLE_CAMPFIRE`) | Refined Umber x1, Match-Sticks x16 | Requires: HotM 8 | 3,117,022 | 3,039,127 | 3,928,571 | 4,700,000 | 32 | 4,000,000 | 43.5 | 732,978 | 23.5 | 810,873 | 3.19M | 0.50 |
| 25 | Bejeweled Collar (`BEJEWELED_COLLAR`) | Bejeweled Handle x1, Refined Mithril x4 | Requires: HotM 2 | 3,958,660 | 3,846,565 | 4,070,000 | 4,400,000 | 44 | 4,499,000 | 218.5 | 29,940 | 0.8 | 142,035 | 654.20k | 2.00 |

Coflnet's own craft and forge lists
- `/api/craft/profit` returned 966 crafts, all with `sellPrice` above `craftCost`; 328 have a Bazaar output and 638 an AH output. It nests crafting (ingredients marked `type: craft` are costed at their own craft cost) and reports collection, slayer and skill requirements — [Coflnet API: craft/profit](https://sky.coflnet.com/api/craft/profit)
- `/api/flip/forge` returned 115 forge flips. Top 20 by its `profitPerHour` — [Coflnet API: flip/forge](https://sky.coflnet.com/api/flip/forge)

| # | Item | Coflnet sellPrice | craftCost | duration (s) | HotM | profitPerHour | volume | median |
|---|---|---|---|---|---|---|---|---|
| 1 | Umber Key (`UMBER_KEY`) | 3,799,992 | 4,021,771 | 30 | 7 | 2.14M | 299.0 | 3,867,516 |
| 2 | Tungsten Key (`TUNGSTEN_KEY`) | 3,392,806 | 3,662,385 | 30 | 7 | 1.57M | 52487.0 | 3,480,266 |
| 3 | Mithril Cloak (`MITHRIL_CLOAK`) | 585,549 | 165,991 | 3600 | 2 | 563.89k | 147.5 | 597,397 |
| 4 | Mithril Belt (`MITHRIL_BELT`) | 569,593 | 165,991 | 3600 | 2 | 548.37k | 149.5 | 599,000 |
| 5 | Refined Tungsten (`REFINED_TUNGSTEN`) | 3,000,000 | 2,890,000 | 3600 | 7 | 505.95k | 13877.0 | 2,934,265 |
| 6 | Tungsten Plate (`TUNGSTEN_PLATE`) | 15,998,999 | 13,404,712 | 10800 | 7 | 492.94k | 71.0 | 15,090,108 |
| 7 | Will-o'-wisp (`WILL_O_WISP`) | 161,690,200 | 124,374,722 | 86400 | 10 | 481.70k | 62.0 | 165,777,780 |
| 8 | Mithril Gauntlet (`MITHRIL_GAUNTLET`) | 490,000 | 165,991 | 3600 | 2 | 470.93k | 154.5 | 598,000 |
| 9 | Mithril Necklace (`MITHRIL_NECKLACE`) | 489,510 | 165,991 | 3600 | 2 | 470.45k | 149.0 | 550,000 |
| 10 | Blue Cheese Goblin Omelette (`GOBLIN_OMELETTE_BLUE_CHEESE`) | 233,240,000 | 217,577,890 | 64800 | 5 | 458.59k | 67.0 | 234,990,000 |
| 11 | Umber Plate (`UMBER_PLATE`) | 15,910,734 | 13,824,670 | 10800 | 7 | 420.63k | 37.0 | 15,705,155 |
| 12 | Bejeweled Handle (`BEJEWELED_HANDLE`) | 286,301 | 405,671 | 30 | 2 | 368.56k | 8821.0 | 292,189 |
| 13 | Dwarven Handwarmers (`DWARVEN_HANDWARMERS`) | 37,439,691 | 34,840,387 | 14400 | 8 | 359.03k | 117.0 | 40,600,000 |
| 14 | Glacite Amalgamation (`GLACITE_AMALGAMATION`) | 1,978,885 | 999,123 | 14400 | 7 | 352.49k | 1971.0 | 1,749,606 |
| 15 | Petrified Starfall (`PETRIFIED_STARFALL`) | 2,415,751 | 801,294 | 21600 | 3 | 310.97k | 174.0 | 2,105,228 |
| 16 | Refined Umber (`REFINED_UMBER`) | 3,091,427 | 3,189,488 | 3600 | 7 | 303.51k | 2286.0 | 3,097,151 |
| 17 | Divan's Powder Coating (`DIVAN_POWDER_COATING`) | 57,232,966 | 47,033,898 | 129600 | 4 | 300.02k | 250.0 | 58,096,660 |
| 18 | Gleaming Crystal (`GLEAMING_CRYSTAL`) | 48,199,988 | 41,548,063 | 21600 | 4 | 272.30k | 159.0 | 49,400,000 |
| 19 | Gemstone Mixture (`GEMSTONE_MIXTURE`) | 2,252,452 | 1,462,145 | 14400 | 4 | 268.21k | 3017.0 | 2,221,753 |
| 20 | Mithril Lantern (`MITHRIL_LANTERN`) | 2,057,997 | 706,405 | 1800 | 2 | 262.97k | 23.5 | 2,990,000 |

- Coflnet values several AH outputs well below the price used in my tables: Chestplate of Divan `sellPrice` 24,628,059 and `craftCost` 22,757,445 (profit/hour 83,723) against a lowest BIN of 33,899,998 and a 2-day median of 33,489,999; Goblin Omelette `sellPrice` 628,632 against a lowest BIN of 1,000,000 and a median of 1,150,000. Its `craftCost` is not the cost of the listed ingredients: in all 115 forge rows it is higher than the sum of the ingredient costs in the same row. For Mithril Belt, Cloak, Necklace and Gauntlet the difference is exactly 160,000 (`craftCost` 165,991 against 3 Enchanted Mithril at 5,991); for the 30-second Bejeweled Handle it is 150,083. Coflnet does not document this surcharge, and the wiki lists no coin fee for these forges — [Coflnet API: flip/forge](https://sky.coflnet.com/api/flip/forge), [Coflnet API: item price](https://sky.coflnet.com/api/item/price/DIVAN_CHESTPLATE)
- Coflnet's Umber Key row shows `craftCost` 4,021,771 above `sellPrice` 3,799,992 and still a positive `profitPerHour` of 2.14M. The listed ingredients sum to 3,621,687, so the `craftCost` contains a 400,083 surcharge of the kind described above, and `profitPerHour` is evidently computed without it — [Coflnet API: flip/forge](https://sky.coflnet.com/api/flip/forge)

### Inferences
- Instant-in, instant-out craft arbitrage is essentially closed: 2.0M coins in total across the whole Bazaar at one moment, in pieces of at most 520k. Anything that reads as a craft flip is really an order flip with a crafting step in the middle, and it inherits all the caveats of section 1 (several top rows, such as Golden Tooth and Compacted Wild Rose, are products whose own spread was blown out at the snapshot).
- The crafts that hold up are those where the instant-in, offer-out leg is also clearly positive, because only the selling leg then depends on waiting: Null Ovoid (+20,001 per craft, 13.8%), Enchanted Copper Block (+20,551, 8.4%), Revenant Viscera (+9,013, 30.0%), Absolute Ender Pearl (+5,991, 15.7%), Silex (+819,066, 27.1%), Box of Whale Bait (+311,269, 25.0%), Braided Griffin Feather (+2,548,491, 13.3%).
- Forge flips are slot-limited, not demand-limited, except the 30-second recipes (Umber Key, Tungsten Key, Bejeweled Handle), where the nominal per-slot figure (6M to 54M per slot-hour) is meaningless and the cap is the output's demand (55k to 61k units of weekly instant-buy, about 330 to 360 per hour for the whole market). For hour-scale forges the realistic figure is the per-slot-hour column times the number of forge slots: Refined Tungsten 617k and Refined Umber 530k per slot-hour at base speed (823k and 706k with Cole).
- For AH outputs the estimate is an upper bound. The sale price is the lowest BIN or a median over all variants, the 10%-of-volume figure ignores the 14-slot auction limit, and Coflnet's own valuation is 25% to 45% lower for the two items I could compare.
- Cole's 25% forge-time cut raises every per-slot-hour figure by a third while he is mayor (until about 2026-12-21 15:15 UTC), and his Mining Fiesta increases supply of the mining inputs, so the forge tables are biased upward relative to an average week.

### Gaps
- Crafting labour is not modelled. Each craft is a manual action and many recipes need a collection, slayer or HotM unlock (shown where the recipe data has it); the tables assume the player has every unlock.
- Only direct ingredients are costed. Recipes that become profitable when an ingredient is itself crafted (which Coflnet's list covers) are missing from my tables, and recipes with an ingredient outside the Bazaar are skipped.
- For AH outputs I have no sale-price series for clean (unmodified) items; the gap to Coflnet's valuations is unexplained.
- Forge slot counts and the Quick Forge perk were not looked up, so no per-account coins/hour is given for forge flips.
- The four Mithril equipment forges (cost 5,994, sale about 500k to 750k, 1 hour): the wiki confirms the recipe (3 Enchanted Mithril, 1 hour) but gives the requirement as Heart of the Mountain 2, as Coflnet does, not HotM 1 as the recipe data in my table says — [Wiki: Mithril Belt](https://hypixelskyblock.minecraft.wiki/w/Mithril_Belt). The roughly 590k profit per forge is close to what an hour of a forge slot earns on Refined Tungsten (617k), so it reads as the market price of forge-slot time, not as a mispricing. It was not tested in game.

## 4. Auction House snapshot: market size, most listed items, and lowest-BIN gaps

### Takeaway
The AH held 42,783 active auctions (94.9% BIN) asking 2,311B coins in total, and about 74 auctions ended per minute in 21 one-minute snapshots (taken over a 23-minute window), which extrapolates to roughly 107,000 sales and 1,045B coins per day. For item types with ten or more listings the median gap between the lowest and second-lowest BIN is zero and only 26.6% have a gap that survives fees, so visible "snipe margins" on unmodified lowest-BIN comparisons are rare and small; liquidity sits in cheap consumables and upgrade items that sell hundreds to thousands of times a day.

### Cited Findings

Size and shape of the active market (researcher-computed from all 43 pages, every page carrying the same `lastUpdated` 1797584470508 = 09:01:10 UTC) — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- 43 pages, 42,783 auctions with 42,783 distinct ids, every page from the same update. 40,607 are BIN (94.9%) and 2,176 are bid auctions; 13,828 distinct sellers — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- BIN asking prices sum to 2,310.76B coins. Median ask 7,000,000; mean 56,905,580; 90th percentile 104,000,000 — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- Of the bid auctions, 1,091 have at least one bid (highest bids sum to 8.58B); 2 end within 5 minutes of the snapshot and 133 within 60 minutes — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- Age of BIN listings: median 15.4 hours, quartiles 4.8 and 42.9 hours, 90th percentile 136.4 hours. 718 were listed in the 10 minutes before the snapshot and 3,095 in the hour before — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- BIN listings by price and by the API's category field:

| BIN price bucket | Listings | Share | Sum of asks |
|---|---|---|---|
| under 100k | 1,177 | 2.9% | 0.06B |
| 100k to 1M | 8,686 | 21.4% | 4.30B |
| 1M to 10M | 12,997 | 32.0% | 54.90B |
| 10M to 100M | 13,507 | 33.3% | 518.56B |
| 100M to 1B | 3,902 | 9.6% | 1170.96B |
| 1B and above | 338 | 0.8% | 561.98B |

| API category | BIN listings | Share of BIN listings | Sum of asks | Share of asked value | Median ask | 90th percentile ask | Bid auctions |
|---|---|---|---|---|---|---|---|
| misc | 17,527 | 43.2% | 662.32B | 28.7% | 5,000,000 | 64,999,999 | 727 |
| armor | 8,766 | 21.6% | 569.16B | 24.6% | 8,000,000 | 113,999,000 | 764 |
| weapon | 3,324 | 8.2% | 358.05B | 15.5% | 12,000,000 | 248,900,000 | 153 |
| cosmetic | 3,063 | 7.5% | 201.03B | 8.7% | 24,242,424 | 150,000,000 | 124 |
| helmet_skins | 841 | 2.1% | 183.87B | 8.0% | 89,989,000 | 441,999,987 | 16 |
| accessories | 5,107 | 12.6% | 180.60B | 7.8% | 4,900,000 | 68,000,000 | 295 |
| dyes | 754 | 1.9% | 80.67B | 3.5% | 49,999,000 | 260,000,000 | 11 |
| runes | 225 | 0.6% | 46.43B | 2.0% | 77,000,000 | 340,000,000 | 0 |
| consumables | 688 | 1.7% | 15.66B | 0.7% | 1,600,000 | 21,999,999 | 54 |
| other_skins | 293 | 0.7% | 10.48B | 0.5% | 3,900,000 | 88,888,888 | 30 |
| barn_skins | 19 | 0.0% | 2.49B | 0.1% | 77,777,777 | 600,000,000 | 2 |

Item identification
- `item_bytes` is base64 of gzipped NBT; a short standard-library NBT parser decoded all 40,607 BIN auctions without a failure and gave the real `ExtraAttributes.id`. Keys follow Coflnet's convention: pets become `PET_<type>` (I add the rarity in brackets), single-enchant books `ENCHANTMENT_<name>_<level>`, potions `POTION_<type>`, runes and Abicases carry their subtype — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions), [Coflnet swagger](https://sky.coflnet.com/api/swagger/v1/swagger.json)
- BIN listings by tier: LEGENDARY 11,360, EPIC 9,188, RARE 7,072, MYTHIC 5,117, UNCOMMON 3,833, COMMON 2,062, SPECIAL 1,685, ULTIMATE 280, SUPREME 6, VERY_SPECIAL 4 — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- 2,739 distinct item keys among the BIN listings: 231 with one listing, 1,224 with 2 to 9, 1,163 with 10 to 49 and 121 with 50 or more. The 100 most listed keys hold 19.9% of BIN listings — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)

Most listed item types (BIN only; prices per unit; "net" = buy the lowest, relist one coin under the second lowest, pay the BIN listing fee and claim tax). Coflnet columns are its 2-day sale median and average sales per day for the plain tag — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions), [Coflnet API: item price, e.g. GOD_POTION_2](https://sky.coflnet.com/api/item/price/GOD_POTION_2)

| # | Item key | BIN listings | Lowest BIN | 2nd lowest | 3rd lowest | 5th lowest | Median listing | Gap lowest to 2nd % | Net if bought at lowest and resold 1 coin under 2nd | Coflnet 2-day median sale | Coflnet volume/day |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | `POWER_WITHER_CHESTPLATE` | 245 | 21,500,000 | 21,988,000 | 22,000,000 | 22,999,999 | 79,000,000 | 2.2 | -171,641 | 27,400,000 | 169 |
| 2 | `NEW_YEAR_CAKE` | 217 | 2,250,000 | 2,299,777 | 2,381,736 | 2,500,000 | 9,200,000 | 2.2 | 3,780 | 3,400,000 | 167.5 |
| 3 | `ARCHFIEND_DICE` | 174 | 2,300,000 | 2,300,000 | 2,399,000 | 2,399,000 | 2,890,000 | 0.0 | -46,001 | 2,000,000 | 1738.5 |
| 4 | `HIGH_CLASS_ARCHFIEND_DICE` | 169 | 27,900,000 | 27,999,999 | 28,700,000 | 28,900,000 | 33,900,000 | 0.4 | -740,002 | 30,000,000 | 652.5 |
| 5 | `SKELETON_MASTER_CHESTPLATE` | 142 | 40,000 | 40,000 | 40,000 | 180,000 | 7,500,000 | 0.0 | -401 | 149,248 | 258.5 |
| 6 | `KAT_FLOWER` | 142 | 649,000 | 649,000 | 649,000 | 650,000 | 744,000 | 0.0 | -6,491 | 649,999 | 2720 |
| 7 | `HELIX_CHOPPER` | 137 | 6,849,000 | 6,849,000 | 6,849,000 | 6,849,000 | 29,000,000 | 0.0 | -136,981 | 6,900,000 | 215 |
| 8 | `CROWN_OF_AVARICE` | 126 | 529,000,000 | 529,000,000 | 529,000,000 | 529,292,929 | 720,000,000 | 0.0 | -18,515,001 | 570,000,000 | 56.5 |
| 9 | `GEMSTONE_CHAMBER` | 124 | 6,950,000 | 6,950,000 | 6,950,000 | 6,988,000 | 7,172,024 | 0.0 | -139,001 | 6,964,004 | 2424.5 |
| 10 | `GIANTS_SWORD` | 121 | 49,499,000 | 49,500,000 | 49,888,888 | 49,999,000 | 99,000,000 | 0.0 | -1,484,001 | 65,360,000 | 202.5 |
| 11 | `POSTCARD` | 117 | 590,000 | 590,000 | 599,000 | 599,000 | 700,000 | 0.0 | -5,901 | 748,999 | 70.5 |
| 12 | `JUJU_SHORTBOW` | 112 | 11,000,000 | 11,950,000 | 11,990,000 | 12,000,000 | 39,249,500 | 7.9 | 591,499 | 25,000,000 | 158 |
| 13 | `HYPERION` | 109 | 505,000,000 | 509,999,999 | 510,000,000 | 517,000,000 | 1,143,000,000 | 1.0 | -12,850,002 | 1,100,000,000 | 87 |
| 14 | `SPEED_WITHER_BOOTS` | 105 | 1,499,999 | 1,499,999 | 2,099,999 | 2,800,000 | 75,000,000 | 0.0 | -30,001 | 9,000,000 | 192 |
| 15 | `GOD_POTION_2` | 101 | 1,850,000 | 1,850,000 | 1,850,000 | 1,890,000 | 1,998,765 | 0.0 | -37,001 | 1,800,000 | 4103.5 |
| 16 | `LIVID_DAGGER` | 98 | 5,889,999 | 5,890,000 | 5,999,000 | 6,200,000 | 18,000,000 | 0.0 | -117,800 | 6,989,000 | 126.5 |
| 17 | `TOKEN_OF_THE_CENTURY` | 98 | 714,286 | 750,000 | 760,000 | 850,000 | 1,531,250 | 4.8 | 28,213 | 950,000 | 203 |
| 18 | `THUNDER_IN_A_BOTTLE` | 97 | 749,000 | 749,000 | 750,000 | 750,000 | 800,000 | 0.0 | -7,491 | 778,798 | 546.5 |
| 19 | `POTION_STINKY_CHEESE` | 92 | 848,000 | 848,000 | 848,000 | 848,000 | 1,434,499 | 0.0 | -8,481 | 848,000 | 124 |
| 20 | `ASPECT_OF_THE_VOID` | 91 | 6,390,000 | 6,390,000 | 6,390,000 | 6,399,999 | 23,999,999 | 0.0 | -127,801 | 15,000,000 | 299.5 |
| 21 | `ACCESSORY_ENRICHMENT` | 90 | 5,998,999 | 5,999,000 | 6,100,000 | 6,100,000 | 6,555,000 | 0.0 | -119,980 | 6,200,000 | 586.5 |
| 22 | `STARRED_SHADOW_FURY` | 89 | 21,900,000 | 22,000,000 | 22,000,000 | 22,400,000 | 52,000,000 | 0.5 | -560,001 | 27,000,000 | 74 |
| 23 | `PET_TYRANNOSAURUS [LEGENDARY]` | 89 | 7,700,000 | 7,800,000 | 7,800,000 | 7,899,999 | 10,899,999 | 1.3 | -56,001 | 11,899,999 | 54.5 |
| 24 | `PICKONIMBUS` | 87 | 80,000 | 80,000 | 84,999 | 89,999 | 100,000 | 0.0 | -801 | 50,000 | 1198.5 |
| 25 | `POWER_WITHER_BOOTS` | 87 | 8,849,999 | 8,880,000 | 8,888,888 | 8,990,000 | 38,000,000 | 0.3 | -147,600 | 12,830,000 | 112 |
| 26 | `DIVAN_BOOTS` | 85 | 28,999,999 | 28,999,999 | 29,000,000 | 30,000,000 | 31,999,999 | 0.0 | -870,001 | 31,300,000 | 199 |
| 27 | `ASPECT_OF_THE_DRAGON` | 85 | 1,200,000 | 1,200,000 | 1,250,000 | 1,299,999 | 1,989,999 | 0.0 | -24,001 | 1,300,000 | 507 |
| 28 | `BASE_CAMP_TRAVEL_SCROLL` | 85 | 5,899,999 | 5,899,999 | 5,899,999 | 5,899,999 | 7,490,000 | 0.0 | -118,001 | 6,789,997 | 129.5 |
| 29 | `HASTE_ARTIFACT` | 84 | 250,000 | 250,000 | 250,000 | 256,000 | 700,000 | 0.0 | -2,501 | 228,938 | 219 |
| 30 | `PET_GOLDEN_DRAGON [LEGENDARY]` | 82 | 612,000,000 | 612,000,000 | 613,000,000 | 614,600,000 | 659,499,500 | 0.0 | -21,420,001 | 770,000,000 | 134 |

Gap between the lowest and second-lowest BIN (item types with at least 10 BIN listings and a lowest BIN of at least 100k) — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- 1,160 item types qualify. Gap as a percentage of the second-lowest price: 10th and 25th percentile 0.00%, median 0.00%, 75th percentile 2.56%, 90th 10.00%, 95th 18.37% — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- In 444 of them (38.3%) the two lowest listings have exactly the same price, and in 564 they differ by at most one coin — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)
- Buying the lowest and relisting one coin under the second lowest leaves a positive result after fees in 308 item types (26.6%); at least 100k in 150, at least 1M in 41, at least 5M in 9. All positive results together sum to 216.1M coins — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)

Largest lowest-to-second gaps after fees (same population). These are illustrations of where a mispriced listing would show up, not verified flips: the grouping ignores enchantments, stars, reforges, gemstones, pet level and skins — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)

| # | Item key | Example listing name | BIN listings | Lowest BIN | 2nd lowest | 3rd lowest | Gap % | Net after fees |
|---|---|---|---|---|---|---|---|---|
| 1 | `PET_SUBZERO_WISP [LEGENDARY]` | [Lvl 100] Subzero Wisp | 11 | 123,000,000 | 144,899,000 | 144,899,000 | 15.1 | 16,827,534 |
| 2 | `PET_BEE [MYTHIC]` | [Lvl 100] Bee | 10 | 27,000,000 | 44,899,000 | 46,300,000 | 39.9 | 16,552,029 |
| 3 | `FIERY_CRIMSON_LEGGINGS` | Ancient Fiery Crimson Leggings | 13 | 82,000,000 | 101,000,000 | 117,540,000 | 18.8 | 15,464,999 |
| 4 | `FIERY_CRIMSON_BOOTS` | Ancient Fiery Crimson Boots | 10 | 82,000,000 | 101,000,000 | 124,900,000 | 18.8 | 15,464,999 |
| 5 | `DYE_WILD_STRAWBERRY` | Wild Strawberry Dye | 18 | 110,000,000 | 129,000,000 | 129,499,999 | 14.7 | 14,484,999 |
| 6 | `FIERY_CRIMSON_CHESTPLATE` | Ancient Fiery Crimson Chestplate | 16 | 82,000,000 | 97,000,000 | 100,000,000 | 15.5 | 12,089,999 |
| 7 | `PET_ENDER_DRAGON [LEGENDARY]` | [Lvl 1] Ender Dragon | 18 | 378,749,999 | 400,000,000 | 409,000,000 | 5.3 | 7,250,000 |
| 8 | `PET_SKIN_CHICKEN_CHICK_BLACK` | Black Chick Chicken Skin | 11 | 28,000,000 | 35,000,000 | 35,000,000 | 20.0 | 5,949,999 |
| 9 | `EPOCH_CAKE_GREEN` | Pet Rock Century Cake | 10 | 2,000,000 | 8,000,000 | 14,950,000 | 75.0 | 5,839,999 |
| 10 | `ABICASE_BLUE_GREEN` | Blue™ but Green Abicase | 17 | 17,500,000 | 22,800,000 | 22,800,000 | 23.2 | 4,615,999 |
| 11 | `FROGGLES_DIAMOND` | Geometric Diamond Froggles | 16 | 42,000,000 | 47,800,000 | 48,500,000 | 12.1 | 4,365,999 |
| 12 | `PET_SKIN_SCATHA_ZODIAC_SNAKE` | Zodiac Snake Scatha Skin | 14 | 70,000,000 | 75,990,000 | 77,000,000 | 7.9 | 3,710,299 |
| 13 | `SHARK_SCALE_BOOTS` | Submerged Shark Scale Boots | 16 | 7,799,999 | 11,600,000 | 13,000,000 | 32.8 | 3,452,000 |
| 14 | `STARRED_DAEDALUS_AXE` |  Fabled Daedalus Blade | 54 | 160,000,000 | 169,000,000 | 170,000,000 | 5.3 | 3,084,999 |
| 15 | `PET_LION [EPIC]` | [Lvl 1] Lion | 12 | 5,000,000 | 7,900,000 | 8,000,000 | 36.7 | 2,741,999 |

Where the listed value sits — [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions)

| # | Item key | BIN listings | Sum of asks | Lowest BIN |
|---|---|---|---|---|
| 1 | `HYPERION` | 109 | 121.87B | 505,000,000 |
| 2 | `CROWN_OF_AVARICE` | 126 | 108.43B | 529,000,000 |
| 3 | `PET_GOLDEN_DRAGON [LEGENDARY]` | 82 | 58.22B | 612,000,000 |
| 4 | `HIGH_CLASS_ARCHFIEND_HELMET` | 8 | 51.92B | 6,199,999,999 |
| 5 | `DIVAN_PENDANT` | 46 | 35.23B | 734,000,000 |
| 6 | `STARRED_DAEDALUS_AXE` | 54 | 27.02B | 160,000,000 |
| 7 | `TITANIUM_DRILL_4` | 42 | 26.58B | 487,000,000 |
| 8 | `POWER_WITHER_CHESTPLATE` | 245 | 26.46B | 21,500,000 |
| 9 | `PET_JADE_DRAGON [LEGENDARY]` | 36 | 25.23B | 640,000,000 |
| 10 | `TERMINATOR` | 45 | 23.98B | 333,000,000 |
| 11 | `STARRED_MIDAS_SWORD` | 20 | 20.28B | 175,000,000 |
| 12 | `WITHER_GOGGLES` | 44 | 18.38B | 6,949,999 |

What actually sold (21 distinct one-minute snapshots of the ended-auctions endpoint) — [Hypixel API: auctions_ended](https://api.hypixel.net/v2/skyblock/auctions_ended)
- The endpoint returns the auctions that ended in the last 60 seconds. 21 distinct snapshots with `lastUpdated` from 09:00:10 to 09:22:10 UTC: sales per snapshot mean 74.2, median 75, minimum 52, maximum 109; coins per snapshot mean 725.7M, median 640.1M, maximum 1,543.5M — [Hypixel API: auctions_ended](https://api.hypixel.net/v2/skyblock/auctions_ended)
- 1,559 distinct sales, 1,533 of them BIN (98.3%), 15.24B coins in total. At the mean rate that is 106,903 sales and 1,045B coins per day (researcher-computed extrapolation) — [Hypixel API: auctions_ended](https://api.hypixel.net/v2/skyblock/auctions_ended)
- Sale price: median 1,054,699, mean 9,775,823, 75th percentile 5,800,000, 90th 17,000,000, 99th 139,990,000, maximum 1,130,900,000. 47.8% of sales were under 1M; 43.7% of the coin value came from sales of 100M or more. 691 distinct item keys were sold — [Hypixel API: auctions_ended](https://api.hypixel.net/v2/skyblock/auctions_ended)

Most-sold item types in that window, joined with the active book and Coflnet's 2-day figures — [Hypixel API: auctions_ended](https://api.hypixel.net/v2/skyblock/auctions_ended), [Hypixel API: auctions](https://api.hypixel.net/v2/skyblock/auctions), [Coflnet API: item price](https://sky.coflnet.com/api/item/price/GEMSTONE_CHAMBER)

| # | Item key | Sales in 21 snapshots | Sales/day at that rate | Median sale price | Active BIN listings at 09:01 | Lowest active BIN | Coflnet 2-day median | Coflnet volume/day |
|---|---|---|---|---|---|---|---|---|
| 1 | `GEMSTONE_CHAMBER` | 63 | 4,320 | 6,999,999 | 124 | 6,950,000 | 6,964,004 | 2424.5 |
| 2 | `GOD_POTION_2` | 51 | 3,497 | 1,800,000 | 101 | 1,850,000 | 1,800,000 | 4103.5 |
| 3 | `WATER_HYDRA_HEAD` | 33 | 2,263 | 1,099,999 | 80 | 1,000,000 | 950,000 | 918.5 |
| 4 | `ETHERWARP_MERGER` | 20 | 1,371 | 340,000 | 18 | 222,000 | 222,000 | 231 |
| 5 | `KAT_FLOWER` | 18 | 1,234 | 625,000 | 142 | 649,000 | 649,999 | 2720 |
| 6 | `PICKONIMBUS` | 15 | 1,029 | 87,499 | 87 | 80,000 | 50,000 | 1198.5 |
| 7 | `GREATER_BACKPACK` | 14 | 960 | 500,000 | 66 | 738,000 | 687,999 | 767 |
| 8 | `GOBLIN_OMELETTE` | 13 | 891 | 1,100,000 | 54 | 1,000,000 | 1,150,000 | 380 |
| 9 | `MOBY_DUCK` | 13 | 891 | 2,400,000 | 35 | 2,350,000 | 2,400,000 | 197 |
| 10 | `THUNDER_IN_A_BOTTLE` | 13 | 891 | 750,000 | 97 | 749,000 | 778,798 | 546.5 |
| 11 | `BAIT_ARTIFACT` | 12 | 823 | 948,999 | 69 | 948,999 | 940,000 | 797 |
| 12 | `SCYTHE_BLADE` | 12 | 823 | 6,500,000 | 22 | 6,170,000 | 6,400,000 | 438 |
| 13 | `RED_CLAW_EGG` | 10 | 686 | 399,000 | 33 | 199,997 | 350,000 | 670.5 |
| 14 | `CROCHET_TIGER_PLUSHIE` | 10 | 686 | 390,000 | 32 | 325,000 | 377,000 | 590 |
| 15 | `VINYL_IMAGINE_DRAGONFLIES` | 10 | 686 | 90,000 | 19 | 80,000 | 84,999 | 53.5 |
| 16 | `ASPECT_OF_THE_DRAGON` | 9 | 617 | 1,200,000 | 85 | 1,200,000 | 1,300,000 | 507 |
| 17 | `PET_MITHRIL_GOLEM [LEGENDARY]` | 9 | 617 | 3,100,000 | 36 | 3,000,000 | 4,900,000 | 458.5 |
| 18 | `ANTIQUE_REMEDIES` | 9 | 617 | 360,000 | 29 | 369,998 | 370,000 | 378.5 |
| 19 | `PET_ITEM_MINING_SKILL_BOOST_RARE` | 8 | 549 | 60,000 | 23 | 104,000 | 99,000 | 691 |
| 20 | `DWARF_TURTLE_SHELMET` | 8 | 549 | 314,500 | 20 | 320,000 | 300,000 | 290.5 |
| 21 | `POTION_HARVEST_HARBINGER` | 8 | 549 | 1,000,000 | 21 | 999,000 | 1,090,000 | 193 |
| 22 | `SHRIVELED_WASP` | 7 | 480 | 15,500,000 | 43 | 13,386,600 | 15,000,000 | 699 |
| 23 | `BURNING_KUUDRA_CORE` | 7 | 480 | 30,000,000 | 39 | 29,000,000 | 32,000,000 | 92 |
| 24 | `GLACITE_LEGGINGS` | 7 | 480 | 20,000 | 26 | 24,800 | 10,000 | 555 |
| 25 | `MINOS_RELIC` | 7 | 480 | 11,000,000 | 33 | 10,600,000 | 9,999,999 | 502 |
| 26 | `SMELTING_TALISMAN` | 7 | 480 | 79,999 | 40 | 49,999 | 883 | 539.5 |
| 27 | `GLACITE_CHESTPLATE` | 7 | 480 | 15,000 | 64 | 14,000 | 10,000 | 562 |
| 28 | `AUTOSTEP_TALISMAN` | 6 | 411 | 400,000 | 36 | 400,000 | 49,653 | 746.5 |
| 29 | `NEX_TITANUM` | 6 | 411 | 4,450,000 | 30 | 4,500,000 | 3,690,000 | 178.5 |
| 30 | `PIGGY_BANK` | 6 | 411 | 250,000 | 38 | 249,999 | 54,347 | 246.5 |

Coflnet cross-checks
- Coflnet's explorer counted 42,813 active auctions at about the same time, against 42,783 in the Hypixel snapshot — [Coflnet API: auctions/active/count](https://sky.coflnet.com/api/auctions/active/count)
- Coflnet documents `volume` as "The average amount of sells in 24 hours" (low-supply list) and "24 hour sell volume" (Kat list); the item-price endpoint is described as an "Aggregated sumary of item prices for the 2 last days" (Coflnet's spelling) and returns half-integer volumes, consistent with a 2-day average per day. My 21-minute sample agrees in order of magnitude: God Potion 51 sales, a rate of 3,497/day, against Coflnet's 4,103.5 — [Coflnet swagger](https://sky.coflnet.com/api/swagger/v1/swagger.json), [Coflnet API: item price GOD_POTION_2](https://sky.coflnet.com/api/item/price/GOD_POTION_2)
- Coflnet's low-supply list (928 items). Rows with at least 20 sales/day and a median of at least 1M, sorted by daily volume divided by active supply (how fast the book turns over) — [Coflnet API: auctions/supply/low](https://sky.coflnet.com/api/auctions/supply/low)

| # | Tag | Active supply | 24h volume | Median | Lowest BIN | Second lowest | LBIN vs median % |
|---|---|---|---|---|---|---|---|
| 1 | `GAUNTLET_OF_CONTAGION` | 3 | 152.5 | 2,249,995 | 25,000,000 | 31,000,000 | +1011.1 |
| 2 | `CATACOMBS_GOBBLER` | 8 | 262.0 | 35,999,766 | 38,700,000 | 38,700,000 | +7.5 |
| 3 | `DYE_CHOCOLATE` | 6 | 178.5 | 1,000,000 | 847,999 | 847,999 | -15.2 |
| 4 | `TITANIUM_NECKLACE` | 6 | 170.0 | 4,777,777 | 7,959,998 | 7,959,998 | +66.6 |
| 5 | `BUILDERS_WAND` | 3 | 60.0 | 13,500,000 | 14,000,000 | 15,000,000 | +3.7 |
| 6 | `LEGGINGS_OF_THE_PACK` | 3 | 59.0 | 1,450,000 | 3,000,000 | 3,399,000 | +106.9 |
| 7 | `EXPOSED_POCKET_LIGHTNING_ROD` | 8 | 150.0 | 2,000,000 | 3,000,000 | 3,100,000 | +50.0 |
| 8 | `PET_MAMMOTH` | 9 | 150.5 | 10,199,999 | 14,500,000 | 15,000,000 | +42.2 |
| 9 | `WILSON_ENGINEERING_PLANS` | 8 | 128.5 | 1,000,000 | 1,000,000 | 1,600,000 | +0.0 |
| 10 | `PET_ITEM_QUICK_CLAW` | 10 | 155.0 | 81,000,000 | 83,999,999 | 83,999,999 | +3.7 |
| 11 | `ENTANGLER_LASSO` | 3 | 44.5 | 1,888,000 | 1,800,000 | 1,888,000 | -4.7 |
| 12 | `FIG_HELMET` | 7 | 101.5 | 3,700,000 | 5,000,000 | 10,800,000 | +35.1 |
| 13 | `ETHERWARP_CONDUIT` | 3 | 42.5 | 20,500,000 | 24,599,999 | 25,000,000 | +20.0 |
| 14 | `FIG_CHESTPLATE` | 7 | 98.0 | 5,489,996 | 7,000,000 | 7,930,000 | +27.5 |
| 15 | `MASTIFF_BOOTS` | 8 | 107.0 | 2,600,000 | 2,250,000 | 2,250,000 | -13.5 |
| 16 | `SOUL_OF_THE_OMEGA` | 12 | 156.0 | 115,000,000 | 116,800,000 | 116,900,000 | +1.6 |
| 17 | `SOUL_WHIP` | 4 | 50.5 | 11,500,000 | 12,000,000 | 13,818,559 | +4.3 |
| 18 | `HOTSPOT_RADAR` | 4 | 50.0 | 1,500,000 | 2,500,000 | 4,000,000 | +66.7 |
| 19 | `EVERSTRETCH_LASSO` | 6 | 75.0 | 8,680,000 | 8,894,388 | 8,999,999 | +2.5 |
| 20 | `SUNSHINE_CRYSTAL` | 18 | 209.5 | 2,686,730 | 3,222,764 | 3,323,456 | +20.0 |

### Inferences
- The BIN book is efficiently undercut at the bottom. In 38.3% of the well-listed item types the two cheapest listings have the identical price and in about half (564 of 1,160) they differ by at most one coin, so a profitable snipe has to come from a new listing that appears below the existing floor, in the seconds after it is created, which is the latency problem covered in `vps_network_latency.md`.
- The gaps that do survive fees are concentrated in thin, expensive, attribute-dependent items (level-100 pets, Crimson armour with attributes, dyes, skins), exactly where a plain lowest-BIN comparison is least valid. A flipper needs a reference price per modifier combination, which is what Coflnet's median engine sells.
- Liquidity by count is in items under 10M: 47.8% of sales in the window were under 1M and the median sale was 1.05M, while 43.7% of the coin value came from sales of 100M or more. Fast turnover with small tickets and slow turnover with large tickets are two different businesses.
- Items with thousands of sales a day and a tight, flat floor (Gemstone Chamber about 2,400 to 4,300/day, God Potion about 3,500 to 4,100/day, Kat Flower about 1,200 to 2,700/day, Archfiend Dice 1,738/day) behave like Bazaar products that happen to live on the AH: the floor is a wall of identical prices and the margin is in sourcing (crafting, forging, NPC purchase), not in sniping.
- Median listing price is far above the lowest BIN for gear (Necron's Chestplate lowest 21.5M, median listing 79M): most listings are upgraded copies, so "number of listings" overstates competition at the clean-item floor.
- With about 74 sales a minute across 2,700-plus item types and 718 new BIN listings in the last 10 minutes of the snapshot, roughly one new listing appears per second; a sniper competes on evaluating each new listing against a reference price faster than the others.

### Gaps
- No modifier-aware pricing was attempted. Grouping is by item id (plus pet rarity), so the gap tables cannot separate a cheap clean item from an underpriced upgraded one.
- The ended-auctions sample is 21 minutes on a Friday morning UTC, before a Spooky Festival; daily extrapolations assume that rate holds for 24 hours.
- Time-to-sell after relisting was not measured, and Coflnet's median-based sniper results (`/api/flip/stats/...`) need a player or an account.
- Bid auctions (5.1% of listings) were only counted, not analysed for end-of-auction sniping.

## 5. Kat, forge, NPC-purchase, fusion and other flip lists that Coflnet exposes without an account

### Takeaway
Coflnet serves Kat, forge, craft, NPC-purchase, shard-fusion, book-combining, copper and "residual capacity" lists without login, while the reverse-NPC, demand-sorted spread, mayor-differential and attribute lists return 401. The public lists show Kat upgrades with a median listed profit of 1.7M per pet (up to 12.0M) but waits of up to 20 days, NPC-purchase flips that are mostly event-currency conversions, and shard fusions with single-digit margins.

### Cited Findings

What answered and what did not (all fetched 2026-12-18 09:01 to 09:03 UTC) — [Coflnet swagger](https://sky.coflnet.com/api/swagger/v1/swagger.json)
- HTTP 200 with data: `/api/craft/profit` (966 rows), `/api/kat/profit` (358), `/api/kat/data` (216), `/api/flip/bazaar/spread` (1,899), `/api/flip/bazaar/residual` (223), `/api/flip/bazaar/books` (31), `/api/flip/forge` (115), `/api/flip/npc` (196), `/api/flip/copper` (39), `/api/flip/fusion` (14), `/api/auctions/supply/low` (928), `/api/prices/neu` (5,330 prices), `/api/items` (8,637), `/api/tasks` (209), `/api/bazaar/{tag}/history/day|week`, `/api/item/price/{tag}`.
- HTTP 401 without an account: `/api/flip/npc/reverse`, `/api/flip/bazaar/spread/deemand`, `/api/flip/mayor`, `/api/flip/attribute`. `/api/flip/pet/leveling` returned an empty list.
- The API description states that most endpoints serve Coflnet's own flipping service, "may need you to have a premium account token", and that public projects using it must follow its attribution rules.
- [UNVERIFIED] About 250 requests were made in total at no more than about two per second; no 429 response was seen.

Kat flips (buy a pet, pay Kat to raise its rarity, sell). 358 rows, all with positive `profit`, covering 58 distinct pet and rarity steps; the best row per step, top 20 by Coflnet's profit. Volume is the target pet's "24 hour sell volume"; `referenceAuction` is "lowest bin of higher rarity" — [Coflnet API: kat/profit](https://sky.coflnet.com/api/kat/profit), [Coflnet swagger](https://sky.coflnet.com/api/swagger/v1/swagger.json)

| # | Pet | Upgrade | Origin auction | Purchase cost | Upgrade coins | Material cost | Materials | Kat time h | Target median | Target 24h volume | Coflnet profit | Profit per Kat-hour |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Scatha | EPIC -> LEGENDARY | [Lvl 100] Scatha | 240,000,000 | 350,000 | 72,078,410 | Gemstone Mixture x32 | 168.0 | 317,900,000 | 105.0 | 11,991,590 | 71.38k |
| 2 | Magma_Cube | EPIC -> LEGENDARY | [Lvl 1] Magma Cube | 1,400,000 | 498,500 | 206,054 | Enchanted Magma Cream x64 | 240.0 | 9,900,000 | 11.0 | 7,395,446 | 30.81k |
| 3 | Enderman | EPIC -> LEGENDARY | [Lvl 59] Enderman | 2,280,000 | 411,500 | 2,865,120 | Absolute Ender Pearl x64 | 288.0 | 13,555,555 | 78.0 | 7,363,380 | 25.57k |
| 4 | Squid | EPIC -> LEGENDARY | [Lvl 1] Squid | 3,200,000 | 2,991,000 | 1,087,236 | Enchanted Ink Sac x64 | 120.0 | 25,711,795 | 128.5 | 6,721,764 | 56.01k |
| 5 | Parrot | EPIC -> LEGENDARY | [Lvl 78] Parrot | 16,980,000 | 11,490,000 | 7,150 | Enchanted Feather x16 | 336.0 | 50,000,000 | 29.0 | 6,581,598 | 19.59k |
| 6 | Hound | EPIC -> LEGENDARY | [Lvl 1] Hound | 1,000,000 | 498,500 | 1,497,730 | Weak Wolf Catalyst x8 | 240.0 | 18,999,000 | 67.0 | 6,303,770 | 26.27k |
| 7 | Black_Cat | LEGENDARY -> MYTHIC | [Lvl 100] Black Cat | 50,000,000 | 700,000 | 4,496,381 | Black Woolen Yarn x1 | 1.0 | 60,000,000 | 31.5 | 6,102,035 | 6.10M |
| 8 | Megalodon | EPIC -> LEGENDARY | [Lvl 1] Megalodon | 1,000,000 | 9,970,000 | 0 | - | 480.0 | 21,000,000 | 108.5 | 4,972,500 | 10.36k |
| 9 | Flying_Fish | EPIC -> LEGENDARY | [Lvl 1] Flying Fish | 2,497,000 | 498,500 | 63,974 | Enchanted Raw Cod x64 | 240.0 | 11,393,939 | 75.5 | 4,840,526 | 20.17k |
| 10 | Baby_Yeti | LEGENDARY -> MYTHIC | [Lvl 84] Baby Yeti | 10,000,000 | 748,000 | 7,824,541 | Pocket-sized Igloo x1 | 1.0 | 34,000,000 | 33.0 | 4,128,733 | 4.13M |
| 11 | Hermit Crab | LEGENDARY -> MYTHIC | [Lvl 43] Hermit Crab | 9,000,000 | 871,000 | 10,071,502 | Scuttler Shell x1 | 1.0 | 36,993,750 | 22.5 | 4,011,250 | 4.01M |
| 12 | Flying_Fish | LEGENDARY -> MYTHIC | [Lvl 1] Flying Fish | 9,490,000 | 997,000 | 17,664,815 | Radioactive Vial x1 | 1.0 | 44,000,000 | 35.5 | 3,798,183 | 3.80M |
| 13 | Wither_Skeleton | EPIC -> LEGENDARY | [Lvl 33] Wither Skeleton | 3,000,000 | 225,250 | 155,443 | Enchanted Coal x128 | 12.0 | 9,450,000 | 94.0 | 3,589,307 | 299.11k |
| 14 | Lion | EPIC -> LEGENDARY | [Lvl 18] Lion | 5,000,000 | 13,244,000 | 775,928 | Enchanted Raw Beef x1024 | 336.0 | 29,999,999 | 181.0 | 3,480,072 | 10.36k |
| 15 | Turtle | EPIC -> LEGENDARY | [Lvl 1] Turtle | 1,900,000 | 14,955,000 | 15,994 | Enchanted Raw Cod x16 | 240.0 | 23,000,000 | 12.5 | 3,129,005 | 13.04k |
| 16 | Bal | EPIC -> LEGENDARY | [Lvl 74] Bal | 3,000,000 | 389,000 | 58,129 | Yoggie x256 | 240.0 | 13,980,000 | 135.0 | 2,752,871 | 11.47k |
| 17 | Armadillo | LEGENDARY -> MYTHIC | [Lvl 1] Armadillo | 1,100,000 | 697,900 | 5,231,095 | Frozen Scute x1 | 1.0 | 25,000,000 | 15.5 | 2,538,505 | 2.54M |
| 18 | Tiger | RARE -> EPIC | [Lvl 1] Tiger | 570,000 | 897,300 | 0 | - | 168.0 | 7,999,999 | 31.5 | 2,532,700 | 15.08k |
| 19 | Snail | EPIC -> LEGENDARY | [Lvl 1] Snail | 4,499,999 | 249,250 | 313,830 | Enchanted Red Sand x128, Burning Eye x64 | 12.0 | 7,950,049 | 128.5 | 2,498,918 | 208.24k |
| 20 | Enderman | LEGENDARY -> MYTHIC | [Lvl 1] Enderman | 12,999,999 | 997,000 | 599,996 | Enderman Cortex Rewriter x1 | 1.0 | 17,000,000 | 327.0 | 2,289,671 | 2.29M |

- Across the 58 steps the median best profit is 1,712,802, the 90th percentile 6,303,770 and the maximum 11,991,590; 39 steps have a profit of at least 1M and at least 5 sales/day of the target — [Coflnet API: kat/profit](https://sky.coflnet.com/api/kat/profit)

NPC-purchase flips (buy from an NPC shop, sell on the Bazaar or AH). 196 rows, 124 of them bought with coins only; top 25 by profit x min(volume, 640), 640 being the usual per-item daily NPC stock cited in `bazaar_flipping.md` — [Coflnet API: flip/npc](https://sky.coflnet.com/api/flip/npc)

| # | Item | NPC | NPC buy price | Costs | Sell price | Profit/unit | Volume | In bazaar | Profit x min(volume, 640) |
|---|---|---|---|---|---|---|---|---|---|
| 1 | Black Cat (`PET_BLACK_CAT`) | Ophelia | 24,533,600 | Purple Candy x2000 | 29,987,999 | 5,454,399 | 124 | no | 676.35M |
| 2 | Sleepy Hollow (`SLEEPY_HOLLOW`) | Vargul | 2,400,030 | Dark Candy x150 | 8,000,000 | 5,599,970 | 77 | yes | 431.20M |
| 3 | Treasure Hook (`TREASURE_HOOK`) | Junker Joel | 12,431,979 | Bayou Water Orb x1, Busted Belt Buckle x32, Old Leather Boot x4, Rusty Coin x256 | 20,090,000 | 7,658,021 | 44 | no | 333.12M |
| 4 | Wood Singularity (`WOOD_SINGULARITY`) | Master Tactician Funk | 4,952,352 | Coins x1434720, Enchanted Acacia Log x320, Enchanted Birch Log x320, Enchanted Dark Oak Log x320, Enchanted Jungle Log x320, Enchanted Oak Log x320, Enchanted Spruce Log x320 | 5,606,314 | 653,962 | 459 | yes | 300.17M |
| 5 | Candy Relic (`CANDY_RELIC`) | Ophelia | 14,373,556 | Candy Artifact x1, Purple Candy x1024 | 18,335,799 | 3,962,243 | 56 | no | 223.87M |
| 6 | Reassembled Golemheart (`GOLEMHEART`) | Golemforge | 100 | Golemheart Chamber x9 | 343,000 | 342,900 | 942 | no | 219.46M |
| 7 | Bat Artifact (`BAT_ARTIFACT`) | Ophelia | 1,422,075 | Bat Ring x1, Purple Candy x64 | 2,177,778 | 755,702 | 190 | no | 143.58M |
| 8 | Jungle Amulet (`JUNGLE_AMULET`) | Odawa | 1,637,694 | Jungle Heart x4, Sludge Juice x500 | 2,822,398 | 1,184,704 | 120 | no | 142.16M |
| 9 | Jungle Pickaxe (`JUNGLE_PICKAXE`) | Odawa | 514,260 | Sludge Juice x200 | 931,000 | 416,740 | 286 | no | 119.40M |
| 10 | Medium Pocket Black Hole (`MEDIUM_POCKET_BLACK_HOLE`) | Albert | 1,688,613 | Coins x1000000, Enchanted Mangrove Log x64, Enchanted Obsidian x64, Small Pocket Black Hole x1 | 2,939,999 | 1,251,386 | 88 | no | 109.50M |
| 11 | Glowing Mush Mixin (`MUSHED_MUSHROOM_MIXIN`) | Moby | 1,495,029 | Full Chum Bucket x64, Glowing Mushroom x80 | 2,646,000 | 1,150,971 | 92 | no | 106.46M |
| 12 | Candy Artifact (`CANDY_ARTIFACT`) | Ophelia | 735,538 | Candy Ring x1, Purple Candy x32 | 1,812,353 | 1,076,816 | 90 | no | 97.45M |
| 13 | Black Woolen Yarn (`BLACK_WOOLEN_YARN`) | Fear Mongerer | 1,600,020 | Dark Candy x100 | 2,600,687 | 1,000,667 | 97 | yes | 97.06M |
| 14 | Scare Fragment (`SCARE_FRAGMENT`) | Fear Mongerer | 80,001 | Dark Candy x5 | 979,999 | 899,998 | 106 | no | 95.85M |
| 15 | Speedy Line (`SPEEDY_LINE`) | Junker Joel | 32,105 | Busted Belt Buckle x8 | 440,020 | 407,915 | 220 | no | 89.74M |
| 16 | Wolverine Shard (`SHARD_WOLVERINE`) | Sanger's Shop | 735,000 | Coins x735000 | 871,530 | 136,530 | 1,792 | yes | 87.38M |
| 17 | Dungeonbreaker (`DUNGEONBREAKER`) | Ophelia | 957,550 | Wither Essence x500 | 1,371,999 | 414,449 | 204 | no | 84.75M |
| 18 | Charminizer (`CHARMINIZER`) | Mage Emissary | 85,015 | Coins x85000, Mushroom Spore x1000 | 1,274,000 | 1,188,985 | 52 | no | 61.83M |
| 19 | Golemheart Lantern (`LANTERN`) | Golemforge | 1,029,448 | Copper Ingot x64, Gold Ingot x64, Iron Ingot x64, Reassembled Golemheart x3 | 1,338,811 | 309,363 | 198 | no | 61.41M |
| 20 | Sven Minion XII Upgrade Stone (`GENERATOR_UPGRADE_STONE_SVEN_12`) | Bartender | 9,629,491 | Coins x1821600, Golden Tooth x64 | 10,500,000 | 870,509 | 68 | yes | 59.19M |
| 21 | Travel Scroll to the Glowing Mushroom Cave (`GLOWING_MUSHROOM_CAVE_TRAVEL_SCROLL`) | Moby | 1,422,736 | Full Chum Bucket x64, Glowing Mushroom x32 | 3,763,200 | 2,340,464 | 24 | no | 57.34M |
| 22 | Stingy Sinker (`STINGY_SINKER`) | Junker Joel | 1,984,211 | Rusty Coin x64 | 2,930,200 | 945,989 | 60 | no | 56.76M |
| 23 | Chumming Talisman (`CHUMMING_TALISMAN`) | Moby | 687,270 | Full Chum Bucket x32 | 955,498 | 268,228 | 182 | no | 48.68M |
| 24 | Intimidation Artifact (`INTIMIDATION_ARTIFACT`) | Ophelia | 1,667,680 | Intimidation Ring x1, Purple Candy x100 | 2,253,999 | 586,319 | 77 | no | 45.15M |
| 25 | Spore Harvester (`SPORE_HARVESTER`) | Mage Emissary | 85,000 | Coins x85000 | 698,000 | 613,000 | 71 | no | 43.52M |

Shard fusion (14 rows) — [Coflnet API: flip/fusion](https://sky.coflnet.com/api/flip/fusion)

| # | Inputs | Output | Input cost | Output value | Profit | Margin % | Output volume | Input volume |
|---|---|---|---|---|---|---|---|---|
| 1 | `SHARD_TROGLOBYTE` x5, `SHARD_GHOST` x5 | `SHARD_QUARTZFANG` x2 | 185,955 | 239,455 | 53,500 | 28.8 | 14,446 | 90,703 |
| 2 | `SHARD_DOOMSPIRAL` x2, `SHARD_CINDER_BAT` x5 | `SHARD_TENEBRIS` x2 | 404,308 | 415,276 | 10,968 | 2.7 | 990 | 13,640 |
| 3 | `SHARD_HONEYBUZZ` x5, `SHARD_SALMON` x5 | `SHARD_GROVE` x2 | 42,394 | 49,706 | 7,312 | 17.2 | 55,600 | 98,886 |
| 4 | `SHARD_TREEFROG` x2, `SHARD_HIDEYHO` x5 | `SHARD_BULLFROG` x2 | 107,696 | 114,560 | 6,865 | 6.4 | 2,099 | 37,811 |
| 5 | `SHARD_SOLSNATCHER` x5, `SHARD_SPHINX` x5 | `SHARD_MURDERWING` x2 | 76,447 | 82,459 | 6,012 | 7.9 | 3,135 | 112,972 |
| 6 | `SHARD_VERDANT` x5, `SHARD_EMBER` x5 | `SHARD_SPRAWL` x1 | 63,004 | 68,418 | 5,414 | 8.6 | 25,128 | 138,849 |
| 7 | `SHARD_VERDANT` x5, `SHARD_TROODON` x5 | `SHARD_GIANT_WATER_BUG` x1 | 133,256 | 138,471 | 5,216 | 3.9 | 7,487 | 120,415 |
| 8 | `SHARD_SOLSNATCHER` x5, `SHARD_GLACITE_WALKER` x5 | `SHARD_BRAMBLE` x2 | 70,482 | 74,847 | 4,365 | 6.2 | 11,893 | 78,197 |
| 9 | `SHARD_GHOST` x10 | `SHARD_CAVERNSHADE` x2 | 102,265 | 105,388 | 3,123 | 3.1 | 3,878 | 162,398 |
| 10 | `SHARD_VERDANT` x5, `SHARD_SEPIALOT` x2 | `SHARD_NEWT` x2 | 88,590 | 91,373 | 2,782 | 3.1 | 5,152 | 128,044 |
| 11 | `SHARD_POLARIS` x5, `SHARD_GLACITE_WALKER` x5 | `SHARD_QUAKE` x2 | 69,894 | 72,344 | 2,450 | 3.5 | 8,443 | 73,521 |
| 12 | `SHARD_GIMMIEGOLD` x5, `SHARD_SPIKE` x5 | `SHARD_NILBOG` x2 | 221,612 | 223,987 | 2,375 | 1.1 | 2,991 | 20,263 |
| 13 | `SHARD_VERDANT` x5, `SHARD_ROCKMITE` x5 | `SHARD_STONEWORM` x1 | 114,368 | 115,044 | 675 | 0.6 | 8,699 | 122,732 |
| 14 | `SHARD_HIDEYHO` x5, `SHARD_SPHINX` x5 | `SHARD_SYLVAN` x2 | 126,448 | 126,775 | 327 | 0.3 | 3,927 | 103,315 |

Enchanted-book combining on the Bazaar (31 rows; 8 with a positive result) — [Coflnet API: flip/bazaar/books](https://sky.coflnet.com/api/flip/bazaar/books)

| # | Start book | End book | profitPerHour | hourlyVolume | estimatedFees |
|---|---|---|---|---|---|
| 1 | `ENCHANTMENT_GREEN_THUMB_2` | `ENCHANTMENT_GREEN_THUMB_4` | 46,815 | 4 | 1,205 |
| 2 | `ENCHANTMENT_PRISTINE_4` | `ENCHANTMENT_PRISTINE_5` | 30,438 | 3 | 3,415 |
| 3 | `ENCHANTMENT_GREEN_THUMB_4` | `ENCHANTMENT_GREEN_THUMB_5` | 19,821 | 3 | 4,600 |
| 4 | `ENCHANTMENT_PROSPERITY_4` | `ENCHANTMENT_PROSPERITY_5` | 13,506 | 13 | 3,646 |
| 5 | `ENCHANTMENT_PRISTINE_2` | `ENCHANTMENT_PRISTINE_3` | 13,095 | 9 | 2,049 |
| 6 | `ENCHANTMENT_DEDICATION_2` | `ENCHANTMENT_DEDICATION_3` | 5,709 | 4 | - |
| 7 | `ENCHANTMENT_PRISTINE_1` | `ENCHANTMENT_PRISTINE_2` | 4,706 | 480 | 54,643 |
| 8 | `ENCHANTMENT_QUANTUM_4` | `ENCHANTMENT_QUANTUM_5` | 1,562 | 8 | 1,898 |
| 9 | `ENCHANTMENT_INFINITE_QUIVER_6` | `ENCHANTMENT_INFINITE_QUIVER_8` | -0 | 7206 | 10 |
| 10 | `ENCHANTMENT_FEATHER_FALLING_6` | `ENCHANTMENT_FEATHER_FALLING_7` | -0 | 8953 | 19 |
| 11 | `ENCHANTMENT_PESTERMINATOR_1` | `ENCHANTMENT_PESTERMINATOR_2` | -77 | 9970 | 16,780 |
| 12 | `ENCHANTMENT_CHARM_1` | `ENCHANTMENT_CHARM_2` | -205 | 6751 | 15,567 |
| 13 | `ENCHANTMENT_FEATHER_FALLING_7` | `ENCHANTMENT_FEATHER_FALLING_8` | -299 | 300 | 1,009 |
| 14 | `ENCHANTMENT_PESTERMINATOR_4` | `ENCHANTMENT_PESTERMINATOR_5` | -516 | 27 | 777 |
| 15 | `ENCHANTMENT_PROSPERITY_1` | `ENCHANTMENT_PROSPERITY_2` | -698 | 11022 | 308,011 |

Other lists
- Copper ("buy greenhouse crops from bazaar, analyze for copper"): 39 rows; the best ratios are all about 0.0005 copper per coin (All-in Aloe 2,300 copper for 4,600,395 coins; Timestalk 9,500 for 19,009,998), i.e. about 2,000 coins per copper, with no coin profit figure in the response — [Coflnet API: flip/copper](https://sky.coflnet.com/api/flip/copper)
- Task estimates ("Task estimates sorted by coins per hour"): 209 rows in the categories Hunting 48, Mining 44, Mob Farming 31, Fishing 19, Farming 17, Dungeon 14, Foraging 10, Slayer 8, Combat 6, Kuudra 5, Garden 4, Daily 3. Only one is a flip ("Viper Shard NPC Flip", 1.69M coins/hour, 0 tracked hours). The top of the list, for scale against flipping — [Coflnet API: tasks](https://sky.coflnet.com/api/tasks)

| # | Task | Category | Type | Coflnet coins/hour | Tracked hours | Contributors |
|---|---|---|---|---|---|---|
| 1 | Kuudra T5 | Kuudra | active | 107.25M | 13.7 | 27 |
| 2 | Topaz Mining | Mining | active | 64.08M | 124.2 | 94 |
| 3 | Glacite Mineshafts | Mining | active | 63.02M | 403.6 | 371 |
| 4 | Amber Mining | Mining | active | 59.69M | 68.9 | 69 |
| 5 | Sapphire Mining | Mining | active | 45.55M | 21.0 | 53 |
| 6 | Peridot Mining | Mining | active | 45.30M | 64.9 | 204 |
| 7 | Ant (Hunting) | Hunting | active | 38.92M | 3.0 | 18 |
| 8 | Blaze Slayer | Slayer | active | 38.46M | 149.5 | 123 |
| 9 | Ruby Mining | Mining | active | 37.29M | 30.3 | 50 |
| 10 | Jade Mining | Mining | active | 36.87M | 39.6 | 76 |
| 11 | Tiki (Hunting) | Hunting | active | 35.65M | 8.6 | 24 |
| 12 | Water Fishing (Hunting) | Fishing | active | 35.21M | 48.8 | 115 |
| 13 | Onyx Mining | Mining | active | 35.02M | 43.2 | 184 |
| 14 | Dive Ghast (Hunting) | Hunting | active | 34.00M | 1.4 | 14 |
| 15 | Kuudra T3 | Kuudra | active | 32.75M | 4.6 | 28 |

### Inferences
- Kat flips trade capital lock-up for margin. Most of the top rows need 5 to 20 days at Kat (120 to 480 hours), which is 10k to 71k coins per Kat-hour; only the one-hour legendary-to-mythic steps that consume an upgrade item (Black Cat, Baby Yeti, Hermit Crab, Flying Fish, Armadillo, Enderman) turn over quickly, at 2.3M to 6.1M per step, and their profit depends on the Bazaar or AH price of that single item.
- Coflnet's Kat profit compares a specific cheap origin auction with the lowest BIN of the higher rarity, so each row is one purchasable pet, not a repeatable rate; the 24-hour volume column (11 to 327 per day) is the cap on how many can be resold.
- The NPC-purchase list is mostly conversion of event or activity currencies (Purple and Dark Candy from the Spooky Festival, fishing junk, Sludge Juice, Golemheart parts) into AH items. With the Spooky Festival hours away at the snapshot, the candy rows (Black Cat, Sleepy Hollow, Candy Relic, Bat Artifact, Scare Fragment, Black Woolen Yarn) are about to see their input supply jump, which normally compresses these margins.
- Shard fusion and book combining are thin: fusion margins are 0.3% to 29% on a few thousand coins per fuse and book-combining tops out at 46,815 coins/hour, so neither is competitive with order flipping at the snapshot.
- Coflnet's task list puts active money-making (Kuudra T5 107M/hour, gemstone mining 35M to 64M/hour under Cole) well above the scanner's median-margin estimate for 7 to 14 Bazaar products (16M to 36M/hour). Flipping's advantage is that it is passive and scales with slots and accounts, not that its hourly rate is higher.

### Gaps
- Mayor-differential flips, attribute flips, the demand-sorted spread list and the reverse-NPC list need a Coflnet account; nothing can be said about them from public data.
- Coflnet does not document how `profit`, `profitPerHour` or `sellPrice` are calculated for the Kat, forge and NPC lists; the numbers are reported as returned.
- Kat's price and time discounts from pet level and the Kat Flower / Bouquet mechanics were not checked against the `kat/data` table.

## 6. Mayor, perks and calendar at the snapshot, and how they bias it

### Takeaway
Cole was mayor (mining minions 25% faster, Mining Fiesta, forge time down 25%) with Aatrox as minister, the Spooky Festival was due about 6.5 hours after the snapshot, and the next mayor takes office around 2026-12-21 15:15 UTC with Paul leading the vote at 61.2%. Mining and forge products are therefore oversupplied and forge profits overstated relative to an average week, and Spooky Festival goods were already repricing.

### Cited Findings
- Current mayor: Cole (`key: mining`). Perks (colour codes removed): Prospection "Mining minions work 25% faster."; Mining Fiesta "Gain +25 Mining Wisdom, +25% Mining Fortune, and collect Refined Minerals and Glossy Gemstones from mining!"; Molten Forge "Decrease the time it takes to forge items by 25%." Minister: Aatrox with Pathfinder, "Gain +20 Magic Find, doubled on Slayer Bosses." — [Hypixel API: election](https://api.hypixel.net/v2/resources/skyblock/election)
- Last election (year 531): Cole 956,773 votes (61.6%), Aatrox 331,769 (21.4%), Paul 165,827 (10.7%), Finnegan 83,027 (5.3%), Diaz 14,573 (0.9%) — [Hypixel API: election](https://api.hypixel.net/v2/resources/skyblock/election)
- Election in progress (year 532), 635,509 votes at 08:57:19 UTC: Paul 388,758 (61.2%; Marauder "Dungeon reward chests are 20% cheaper", EZPZ, Benediction), Diana 161,775 (25.5%; Mythological Ritual), Diaz 33,983 (5.3%; Shopping Spree "Increase daily NPC buy limits by 10x", Stock Exchange), Marina 33,803 (5.3%; Double Trouble), Foxy 17,190 (2.7%; A Time for Giving) — [Hypixel API: election](https://api.hypixel.net/v2/resources/skyblock/election)
- "An election is held every SkyBlock Year (124 real-life hours)"; candidates are revealed "on 27th of Late Summer" and the election ends "on 27th of Late Spring 00:00 the following Year, at which point the candidate with the most votes will become the mayor"; the Mining Fiesta "lasts the entirety of Cole's mayoral term, provided his Mining Fiesta perk is active" — [Wiki: Mayor Election](https://hypixelskyblock.minecraft.wiki/w/Mayor_Election), [Wiki: Mining Fiesta](https://hypixelskyblock.minecraft.wiki/w/Mining_Fiesta)
- Event dates in the SkyBlock calendar: Spooky Festival Autumn 29-31; Traveling Zoo Early Summer 1-3 and Early Winter 1-3; Season of Jerry Late Winter 24-26; New Year Celebration Late Winter 29-31; "A SkyBlock Year is exactly 5 days and 4 hours", each month "lasting 31 days exactly" — [Wiki: Events](https://hypixelskyblock.minecraft.wiki/w/Events)
- Researcher-computed calendar position, using a SkyBlock epoch of 2019-06-11 17:55:00 UTC (Unix 1560275700) and 124 hours per year: the snapshot falls on Autumn 9 of year 532, which matches the year the election endpoint gives for the open election. The SkyHanni mod's source uses 1559829300 for "Day 1, Year 1", exactly one SkyBlock year (446,400 seconds) earlier, so the position inside the year and every clock time below are identical under both constants; only the year number differs (533 with SkyHanni's constant) — [SkyHanni: SkyBlockTime.kt](https://github.com/hannibal002/SkyHanni/blob/beta/src/main/java/at/hannibal2/skyhanni/utils/SkyBlockTime.kt). On that basis Cole took office on 2026-12-16 11:15 UTC, voting opened 2026-12-17 18:15 UTC, the Spooky Festival runs 2026-12-18 15:35 to 16:35 UTC, the Traveling Zoo starts 2026-12-19 02:55 UTC, Season of Jerry 2026-12-20 07:15 UTC, New Year Celebration 2026-12-20 08:55 UTC, and the next mayor takes office 2026-12-21 15:15 UTC — [Hypixel API: election](https://api.hypixel.net/v2/resources/skyblock/election), [Wiki: Events](https://hypixelskyblock.minecraft.wiki/w/Events)
- Mining and forge products at the snapshot: Refined Mineral bid 94,111 against an NPC price of 100,000; the Flawless Aquamarine, Citrine, Peridot and Onyx bids are 5.5% to 6.8% below their NPC price of 3,072,000; Coflnet's task list ranks seven gemstone-mining tasks in its top 13 (35M to 64M coins/hour) — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Hypixel API: items](https://api.hypixel.net/v2/resources/skyblock/items), [Coflnet API: tasks](https://sky.coflnet.com/api/tasks)
- Spooky goods at the snapshot: Pumpkin Guts ask 909,065 against a 24-hour median of 649,381 with an unchanged bid; Ectoplasm bid 231,318 against an ask of 381,325, a spread of 39.34% — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Coflnet API: bazaar history PUMPKIN_GUTS](https://sky.coflnet.com/api/bazaar/PUMPKIN_GUTS/history/day)

### Inferences
- The snapshot is a Cole snapshot. Mining Fiesta raises the supply of gemstones, Refined Mineral and Glossy Gemstone and Prospection raises mining-minion output, which is why so many mining goods sit below NPC price (section 2) and why forge inputs are cheap; Molten Forge makes every forge flip in section 3 a third more productive per slot than it will be under another mayor.
- If Paul wins, as the vote suggests, dungeon chests get 20% cheaper from about 2026-12-21 15:15 UTC. That typically raises dungeon running and the supply of dungeon drops, and demand for dungeon consumables such as Kismet Feathers, so positions in mining goods taken now face a regime change within about 78 hours of the snapshot.
- The Spooky Festival explains several of the widest "legitimate" spreads in section 1 (Pumpkin Guts, Ectoplasm) and makes the candy-based NPC conversions in section 5 time-sensitive. A scanner should label event goods instead of ranking them with everything else.
- Derpy (who quadruples the Bazaar tax and the AH collection tax) is not a candidate in this election, and special candidates only run in SkyBlock years divisible by 8 (532 is not; the next is 536), so the 1.25% Bazaar tax and the AH claim tax assumptions hold for at least the next SkyBlock year — [Wiki: Mayor Election](https://hypixelskyblock.minecraft.wiki/w/Mayor_Election), [Wiki: Derpy](https://hypixelskyblock.minecraft.wiki/w/Derpy).

### Gaps
- The calendar phase was checked against the SkyHanni source constant and re-derived (see the verification log); the event clock times follow from it and the wiki's event dates. Whether the current year is numbered 532 or 533 depends on the convention and does not change any time. No in-game clock was read.
- The size of the Cole effect was not measured; that needs the same scan under a different mayor.
- The election endpoint does not list special mayors or one-off events, and no other live event feed was checked.

## 7. The scanner script: formulas, assumptions, how to re-run it

### Takeaway
`/home/user/BAFFING/tools/flip-scan/bazaar_scan.py` is a single standard-library Python file that fetches the Bazaar and items endpoints (or reads saved copies) and prints the tables of sections 1 and 2; it ran cleanly under `python3 -I` both on saved files and with a live fetch. Every coins/hour figure it prints is an estimate driven by the capture-share parameter.

### Cited Findings
- Location and size: `/home/user/BAFFING/tools/flip-scan/bazaar_scan.py`, 614 lines after the fact-check edits, no third-party imports (argparse, datetime, gzip, http.client, json, re, sys, time, urllib). It is the only file added to the repository besides these notes — [Hypixel API docs](https://api.hypixel.net/)
- Run: `python3 -I /home/user/BAFFING/tools/flip-scan/bazaar_scan.py > scan.md` fetches both endpoints (no API key; gzip; four attempts with doubling back-off). `--bazaar-file PATH` and `--items-file PATH` read saved JSON instead — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar), [Hypixel API: items](https://api.hypixel.net/v2/resources/skyblock/items)
- Options and defaults: `--tax 1.25` (percent, charged on the sale), `--budget 5m,50m,500m` (comma-separated, accepts k/m/b), `--capture-share 0.10`, `--min-weekly-volume 10000` (units, each side), `--min-orders 5` (each side), `--max-spread-pct 75`, `--roc-min-coins-hour 500k`, `--tick 0.1`, `--npc-daily-cap 500m`, `--top 30`, `--budget-top 15`.
- Formulas (also printed at the top of every run): buy_at = bid + tick; sell_at = ask - tick; profit/unit = sell_at x (1 - tax) - buy_at; net margin % = profit/unit / buy_at; spread % = (ask - bid) / ask; units/hour = capture_share x min(sellMovingWeek, buyMovingWeek) / 168; coins/hour = units/hour x profit/unit; capital/hour = units/hour x buy_at; depth = units within 1% of the top price on each side, with a trailing + when the API's truncated view ends inside that band.
- Filters for the ranked tables: profit/unit > 0, weekly volume on both sides at or above the minimum, order count on both sides at or above the minimum, spread at or below `--max-spread-pct`. Products with a spread over 50% (ask more than double the bid) get the flag WIDE. Table 1b additionally drops WIDE rows and rows under the coins/hour floor, because return on capital per round trip equals the net margin and would otherwise list only broken books. Table 1d lists the WIDE rows the filters removed.
- Budget tables: units/hour = min(estimated units/hour, floor(budget / buy_at)), one product at a time, capital assumed to turn over once per hour.
- NPC tables: buy-order cost = bid + tick, instant cost = lowest ask; estimated units/day = min(cap / NPC price, capture_share x sellMovingWeek / 7); inventories/day = units/day / 2,240; sweep profit = sum over visible offers below the NPC price.
- Changes made in the fact-check (no table row changed; the regenerated output is pasted in sections 1 and 2): the units/hour, coins/hour and capital/hour columns are now headed "Est." and each table states its assumptions; network errors other than `URLError` (connection resets, truncated or bad gzip bodies) are retried instead of ending in a traceback; a failed or empty items response stops the run instead of silently printing no names and no NPC rows; malformed or zero-price order levels in a file are skipped; the book-side line prints CHECK FAILED when fewer than 99% of two-sided books are ordered as assumed; `--tick` below 0, `--top` or `--budget-top` below 1 and a non-positive `--npc-daily-cap` are rejected.
- Fact-check runs on 2026-12-18: `--help`; the saved 09:01:06 UTC files (all 248 output lines of the original run reproduced before the edits, and every table row is identical after them); live fetches with `lastUpdated` 13:48:06 and 13:53:06 UTC before the last script edit and one more after it (1,822 two-sided products, 614 passing the filters at 13:48); `--tax 1.125` and `--tax 1.0`; a deliberately malformed Bazaar file; a failed items response. All ran under `python3 -I`.
- Verified runs by the original author: saved files at 09:01:06 UTC (output pasted in sections 1 and 2); live fetch at 09:14:26 UTC; `--tax 1.125` and `--tax 1.0`; a combined run with `--tax 1.0 --budget 5m,2b --capture-share 0.05 --min-weekly-volume 50000 --top 3 --budget-top 2`; `--capture-share 3` is rejected with a usage error. All exited 0 except the deliberate error.

### Inferences
- Assumptions the reader must keep in mind, in order of how much they move the result: (1) capture share, linear in every coins/hour figure and not measurable from the API; (2) top-of-book prices at one instant, which overstate steady-state margins by about a factor of two for the top rows (section 1); (3) weekly flow as a proxy for fill rate at any price, which fails when a side has collapsed; (4) tax 1.25% (1.125% or 1.0% with the Bazaar Flipper upgrade); (5) one-hour capital turnover in the budget tables; (6) no order-slot limit, no 71,680-unit order cap and no daily order-value limit.
- The most valuable next addition to the script would be an optional history check (24-hour median bid and ask per product) so the ranking uses a stable margin; it was left out to keep the script dependent only on the two Hypixel endpoints.
- Running it on a schedule and storing each output would also produce the missing fill-rate evidence indirectly: how long a given top bid or ask survives is observable from consecutive snapshots.

### Gaps
- The script has no automated tests; it was checked by running it and by reproducing its summary counts with an independent calculation.
- It does not model crafting, forging, the AH or Kat; sections 3 to 5 used one-off scripts that are not in the repository.
- It prints point estimates only, with no confidence range, and it does not warn about products whose spread differs sharply from their recent history.

## Verification log

Fact-check of 2026-12-18, about 13:47 to 13:57 UTC. Every figure was recomputed from the saved API responses of the snapshot with scripts written for the check (not the author's), or read from a source opened during the check. Verdicts: confirmed, corrected, unverified, removed. Nothing was removed.

| # | Claim checked | Verdict | Source used |
|---|---|---|---|
| 1 | `sell_summary` = standing buy orders (highest first), `buy_summary` = sell offers (lowest first); 1,817 two-sided books, 0 crossed, 446 with an empty side; both summaries sorted in all 2,263 products | confirmed | Saved Bazaar response (`lastUpdated` 1797584466432), recomputed; [Hypixel API docs](https://api.hypixel.net/) for the field descriptions, quotes matched word for word |
| 2 | At most 30 levels per side, 948 sides with exactly 30, 3,176 of 3,725 sides show fewer orders than `quick_status`; `sellPrice` / `buyPrice` differ from the top of book by more than 1% in 340 / 286 products; Heavy Pearl `sellPrice` 3,576.1 against a 206,670.5 top bid | confirmed | Saved Bazaar response, recomputed |
| 3 | Pasted scanner output equals what the script prints on the saved files | confirmed | Re-ran `python3 -I bazaar_scan.py --bazaar-file ... --items-file ...`; all 248 lines matched before the script edits; rows identical after them |
| 4 | Ten rows of table 1a by hand (Plasma, Enchanted Tropical Fish, Ultimate Chimera I, Kismet Feather, Heavy Pearl, Enchanted Ink Sac, Booster Cookie, Pumpkin Guts, Umber Key, Golden Tooth): bid, ask, spread %, net margin %, units/h, coins/h, capital/h; Plasma depth 152 / 156 | confirmed | Raw Bazaar JSON and the formulas, independent script |
| 5 | Thirteen NPC rows by hand (Enchanted Snow Block, Ancient Claw, Flawless Aquamarine, Fine Topaz, Fine Peridot, Mythos Fragment, Enchanted Wet Sponge, Enchanted Lily Pad, Frozen Scute, Helix Log, Enchanted Wild Rose, Refined Mineral, Enchanted Glacite); 296 and 56 product counts | confirmed | Raw Bazaar JSON and items resource (saved copy and a copy fetched at 13:48 UTC; NPC prices unchanged) |
| 6 | Summary statistics: 12 unprofitable, 608 passing, 70 / 150 / 449 above 1M / 500k / 100k, medians 26.64% and 22.03%, 15.8% WIDE, 743 WIDE overall, sums 37.95M / 60.88M / 100.55M and capital 731.4M / 936.2M / 1,274.4M | confirmed | Saved Bazaar response, recomputed |
| 7 | Tax sensitivity: Booster Cookie 0.93% and 4.32M at 1.125%, 1.06% and 4.91M at 1.0%; Griffin Feather 3.36% / 3.49%; 610 passing | confirmed | Re-ran the script with `--tax 1.125` and `--tax 1.0` |
| 8 | Re-run at 09:14:26 UTC: 27 of 30 and 8 of 10 persisted, the three products out and three in, table 1b 28 of 30 with the same top 10 | confirmed | Author's saved output of that run compared with the re-run of the 09:01 files (the 09:14 raw response was not saved, so the run itself could not be repeated) |
| 9 | 24-hour comparison: 49.74M against 100.55M, top 7 15.69M, top 14 24.81M, 24 of 30 above 1.5 times the median margin, 14 low bids, 7 high asks; Plasma, Kismet Feather and Pumpkin Guts medians | confirmed within 1.3% | Saved Coflnet history files; my recomputation gives 50.36M, 15.67M, 24.83M and the same three counts (the small difference comes from which history points are dropped) |
| 10 | Coflnet spread list: 1,809 rows with a profit figure, 72 of them marked `isManipulated` | corrected | Saved response: 1,899 rows, 1,891 with a non-null `profitPerHour` (1,855 positive), 75 marked; 72 of the marked have a two-sided book in the Hypixel snapshot, 67 of those are over 50% spread and 9 pass the filters |
| 11 | Coflnet Plasma `profitPerHour` 74.13M = full market flow at the full spread minus fees; fill estimates 27.5 h and 30.5 h | confirmed | Saved response; (311,357.3 - 176,834.7) x 95,059 / 168 = 76.12M, minus 1.98M |
| 12 | Coflnet swagger quotes and the 401 endpoints | corrected (wording) | Saved swagger and live requests at about 13:52 UTC: `/api/flip/npc/reverse`, `/api/flip/mayor`, `/api/flip/attribute`, `/api/flip/bazaar/spread/deemand` returned 401; two quotes now carry Coflnet's own spelling |
| 13 | Bazaar tax 1.25% on sales, 1.125% / 1.0% with Bazaar Flipper; tax applied on the sale in the script | confirmed | [Wiki: Bazaar](https://hypixelskyblock.minecraft.wiki/w/Bazaar): "There is a 1.25% tax on all Bazaar sales"; script line `profit_unit = sell_at * (1 - tax) - buy_at` |
| 14 | 71,680-unit order cap, 14 / 21 / 28 order slots, 0.1 price step, daily order-value limit | confirmed | [Wiki: Bazaar](https://hypixelskyblock.minecraft.wiki/w/Bazaar): 71,680 per order, 14 orders rising by 7 per perk level to 28, presets of 0.1 above or below the best order, 15B per day and 1B on sell offer at once |
| 15 | 500M daily NPC sell cap | confirmed | [Wiki: Coins](https://hypixelskyblock.minecraft.wiki/w/Coins); [Wiki: Changelog 2025-10-15](https://hypixelskyblock.minecraft.wiki/w/Changelog/2025/October_15) |
| 16 | The cap was 200M before 2025-10-15 | unverified | Neither wiki page gives the earlier figure |
| 17 | AH fees (1% / 2% / 2.5% BIN listing fee, up to 1% above 1M) and the 14-auction limit | confirmed | [Wiki: Auction House](https://hypixelskyblock.minecraft.wiki/w/Auction_House) |
| 18 | AH snapshot: 43 pages, 42,783 auctions, 40,607 BIN (94.9%), 13,828 sellers, asks 2,310.76B, median 7.0M, mean 56,905,580, bid-auction counts, listing ages, tier counts | confirmed | Saved auction pages, recomputed (two extra saved page files are error responses beyond the last page) |
| 19 | Ended auctions: 21 snapshots 09:00:10 to 09:22:10, mean 74.2 per snapshot, 1,559 distinct sales, 1,533 BIN, 15.24B, median 1,054,699, 47.8% under 1M, 43.7% of value at 100M or more, 106,903 sales and 1,045B per day extrapolated | confirmed; wording corrected | Saved ended-auction responses, recomputed; the 21 snapshots span 23 minutes, which the takeaway now says; "ended in the last 60 seconds" is the API docs' wording |
| 20 | Mayor Cole and perks, minister Aatrox, vote counts of years 531 and 532 | confirmed | Saved election response and a copy fetched at 13:47 UTC (Paul 443,263 of 724,454 = 61.2% by then) |
| 21 | Calendar: epoch constant and the event and mayor clock times | confirmed, with a correction to the sourcing | Re-derived from the wiki dates (Late Spring 27, Late Summer 27, Autumn 29, Early Winter 1, Late Winter 24 and 29) at 20 minutes per SkyBlock day; [SkyHanni: SkyBlockTime.kt](https://github.com/hannibal002/SkyHanni/blob/beta/src/main/java/at/hannibal2/skyhanni/utils/SkyBlockTime.kt) has the same phase with an epoch one year earlier |
| 22 | Wiki quotes on elections and events | corrected | [Wiki: Mayor Election](https://hypixelskyblock.minecraft.wiki/w/Mayor_Election) and [Wiki: Events](https://hypixelskyblock.minecraft.wiki/w/Events) carry the election and calendar quotes; the Mining Fiesta quote was not on either page and is replaced by the wording of [Wiki: Mining Fiesta](https://hypixelskyblock.minecraft.wiki/w/Mining_Fiesta) |
| 23 | Derpy quadruples taxes and cannot be elected next | confirmed | [Wiki: Derpy](https://hypixelskyblock.minecraft.wiki/w/Derpy); [Wiki: Mayor Election](https://hypixelskyblock.minecraft.wiki/w/Mayor_Election) (special candidates in years divisible by 8) |
| 24 | Recipe repository commit 355c837c, 9,360 item files, 2,761 crafting and 124 forge recipes | confirmed | Saved clone, `git log` and a recount |
| 25 | Craft table rows | confirmed for one row; the rest not recomputed | Null Ovoid recomputed from the recipe and the Bazaar response (133,357 / 145,005 / 165,006 / 149,157, +31,649 and +20,001); the other craft, forge and AH-output rows come from the author's one-off scripts and were not re-derived |
| 26 | Mithril equipment forges cost 5,994 and Coflnet's 165,991 is unexplained | corrected | [Wiki: Mithril Belt](https://hypixelskyblock.minecraft.wiki/w/Mithril_Belt) confirms 3 Enchanted Mithril, 1 hour, HotM 2; the saved Coflnet forge list shows a surcharge on top of ingredient costs in all 115 rows (160,000 for these four) |
| 27 | Kat list: 358 rows, 58 steps, median 1,712,802, 90th percentile 6,303,770, maximum 11,991,590; Coflnet counts for crafts, forge, NPC, fusion, tasks, items; active-auction count 42,813 | confirmed | Saved Coflnet responses, recounted |
| 28 | NPC takeaway "25M to 85M coins/day" | corrected | Table 2 of this file: the 12% to 17% rows need 45% to 191% of the market's daily flow to fill the cap; text now gives the reachable range |
| 29 | Script is standard-library-only, runs under `python3 -I`, 531 lines | confirmed; line count corrected | Read the source and ran it; 614 lines after the fact-check edits |
| 30 | Every coins/hour figure is labelled as an estimate with its assumptions | corrected | Scanner column headers and table notes changed, pasted output regenerated, the 24-hour comparison header relabelled |
| 31 | About 250 Coflnet requests, none answered 429 | unverified | No request log was saved |

Script review (`bazaar_scan.py`): book sides, tax placement (on the sale only), the weekly-to-hourly conversion (divide by 168), the capture share, the budget cap and the NPC cap arithmetic were read line by line and reproduced independently; no arithmetic error was found. The default `--max-spread-pct 75` still admits products flagged WIDE (spread 50% to 75%) into tables 1a and 1c; they are flagged, not hidden, and `--max-spread-pct 50` removes them.
