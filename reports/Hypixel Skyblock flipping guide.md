# Hypixel Skyblock flipping guide: how flips work, what pays now, and how to make BAFFING earn more

The short version: Coflnet's delay, not your ping, is what caps the bot.

Research date: 2026-12-18. Live prices are from one moment that morning and are stale by the time you read this; regenerate them with `tools/flip-scan/bazaar_scan.py`. Code references are to this repository at commit `537ffcb`. The bot was never run against Hypixel during this research, so every latency figure for the bot itself is read from code or estimated, not measured.

## 1. Summary

- **BAFFING has no flip selection of its own.** It buys every Auction House (AH) flip Coflnet sends and places every bazaar recommendation as given. What you earn is decided by your Coflnet settings, by how much of the time the bot is free to buy, and by how well it sells. None of that is network speed.
- **Coflnet's own delay is the biggest speed bottleneck.** Coflnet releases flips by tier: Free about 6 s after the Hypixel API update, Starter about 3 s, Premium about 0 s, Premium+ below 0 s ([Coflnet premium](https://sky.coflnet.com/wiki/premium)). BAFFING connects as `af-3.0`, which Coflnet's server flags as a macro client. Once the account carries a fairness delay, flips over 1M profit get an extra `min(profit / 20,000, 4,000)` ms ([DelayHandler.cs](https://github.com/Coflnet/SkyModCommands/blob/main/Commands/Fairness/DelayHandler.cs)). A 20M-profit flip is held 1 s. No VPS tuning recovers that.
- **For the network, only three things are worth milliseconds:** a VPS in Chicago with good peering into Cloudflare (2.2 to 5 ms measured round trip by one player in September 2026), no proxy in the path, and the `skip` option, which by the code removes one of the 2.5 round trips in a purchase (the saving has never been measured, and it adds ban risk). Kernel settings, compiler flags and allocators move microseconds.
- **The bot's real delays are in its own queue, not its hot path.** With an idle queue the path from flip to `/viewauction` is microseconds. A flip that arrives while the bot is listing an item waits about 4 to 5 s (estimated from fixed sleeps). On a 1-vCPU VPS a busy-spin (a loop that never pauses) in the queue code (`src/main.rs:4907-4951`) also stalls the Coflnet socket during flip bursts; that is read from the code, its size is not measured.
- **The profit accounting is theoretical.** AH profit is booked at purchase as target minus price minus listing fee. Lost races, unaffordable flips, time to sell and the up-to-1% claim tax are not recorded. The first job is a per-flip ledger; without it nothing else can be tuned.
- **Bazaar order flipping on a single snapshot looks twice as good as it is.** The top 30 products summed to 100.55M coins/hour at the 09:01 UTC prices but 49.74M at their 24-hour median margins, and both numbers assume you capture 10% of each market's flow.
- **The bot is a macro and macros break Hypixel's rules.** Accounts get banned and can be wiped. Details in part 7.

## 2. How flips work

Terms used throughout. **Bazaar**: the instant commodity market for stackable materials. **AH**: the Auction House for everything else. **BIN**: "Buy It Now", a fixed-price auction. **LBIN**: the lowest current BIN for an item. **Bid**: the highest standing buy order. **Ask**: the lowest standing sell offer. **Spread**: ask minus bid. **Coflnet (COFL, SkyCofl)**: the third-party service that scans the market and sends flips to the bot over a websocket. **Booster Cookie**: a consumable that unlocks `/ah` and `/bz` from anywhere for 4 days; the bot cannot view auctions without one.

### 2.1 Bazaar

**Mechanics.** Each product has four actions: Buy Instantly (takes the cheapest sell offers), Sell Instantly (fills the best buy orders), Create Buy Order, Create Sell Offer. The best price fills first. Prices move in 0.1-coin steps. Access needs SkyBlock Level 7, and a Booster Cookie for `/bz` away from the Hub ([wiki: Bazaar](https://hypixelskyblock.minecraft.wiki/w/Bazaar)). That the oldest order fills first at an equal price is player testimony only and is **unconfirmed**.

| Rule | Value | Source |
|---|---|---|
| Tax | 1.25% of sale proceeds, charged when you claim the coins | [wiki: Bazaar](https://hypixelskyblock.minecraft.wiki/w/Bazaar) |
| Tax with Bazaar Flipper I / II | 1.125% / 1.0% (tier I is free and takes 5 real days, tier II costs 100 Gems and takes 10) | [wiki: upgrades](https://hypixelskyblock.minecraft.wiki/w/Account_%26_Profile_Upgrades) |
| Order slots | 14, or 21 / 28 with Bazaar Flipper I / II | same |
| Units per order | 71,680 (256 for unstackable items) | [wiki: Bazaar](https://hypixelskyblock.minecraft.wiki/w/Bazaar) |
| Order expiry | 7 days | same |
| Max price per unit | 500,000,000 | same |
| Sell-offer price cap | 10x the 7-day average price | [patch 0.20.4](https://hypixel.net/threads/5713272) |
| Daily order-value limit | 15B per day by the wiki and the newest forum posts, reset midnight GMT. **Unconfirmed**: no official figure; other posts say 10B or 30 to 40B | [forum](https://hypixel.net/threads/what-is-the-daily-bazaar-limit-for-coins-in-sell-orders-and-buy-orders.6062530/) |
| Mayor Derpy | 4x tax (5% at base; the rate with a Bazaar Flipper upgrade is **unconfirmed**) | [wiki: Derpy](https://hypixelskyblock.minecraft.wiki/w/Derpy) |

Three points where sources disagree. Coflnet's guide says the 1.25% applies to both the buy and the sell; the wiki and Coflnet's own tax formula say sell only, and sell only is what the bot's maths and the scanner use. The wiki says at most 1B coins can sit on sell offer at once, but the live API showed a single 48.5B sell offer, so treat that line as outdated. The daily limit counts every order when it is created and counts it again on every re-list, so it is really a budget for repricing ([forum](https://hypixel.net/threads/the-daily-bazaar-limit-and-why-it-sucks.5956965/)).

**Order flipping, step by step.**

1. Pick a product with steady flow on both sides and a spread wider than the tax.
2. Create a buy order at the top bid plus 0.1.
3. Wait for other players' instant-sells to fill it, then collect the items.
4. Create a sell offer at the lowest ask minus 0.1.
5. Wait for instant-buys to fill it, then claim the coins. The tax is taken here.
6. If you get outbid, either wait (an outbid order still fills once the better one is gone) or cancel and re-create at a better price. Every re-create counts its full value against the daily limit again.

Profit per unit is `(ask - 0.1) x (1 - tax) - (bid + 0.1)`. Break-even spread is about 1.27% at base tax, 1.14% and 1.01% with the upgrades. **What it needs**: coins, order slots, a cookie. **What limits it**: queue position (popular items become 0.1-coin repricing wars), 14 to 28 slots, the daily order-value limit, and an order-creation cooldown that the wiki mentions without numbers. **Risk**: the price moves while you hold stock. Coflnet's own guide says crashes of 20 to 50% are the main source of loss, not tax ([Coflnet: taxes](https://sky.coflnet.com/guides/avoid-taxes-and-losses)).

Which side is slow depends on the product. Player-produced goods have few buy orders and thousands of sell offers (Golden Tooth: 42 buy orders against 2,644 sell offers), so buying is easy and selling is the queue. Consumer staples are the reverse (Booster Cookie: 1,649 buy orders against 472 sell offers). The most traded items are competed down to the tax: Recombobulator 3000 netted 0.02% at 1.25% tax and 0.27% at 1.0% in a 09:35 UTC re-fetch, so the Bazaar Flipper upgrade decides whether those markets are playable at all ([Hypixel API](https://api.hypixel.net/v2/skyblock/bazaar)).

**Other bazaar flips.**

| Flip | Steps | Limit | Risk |
|---|---|---|---|
| Reverse NPC (bazaar to NPC) | Buy order below the item's NPC sell price, sell to any NPC | 500M coins of NPC sales per day ([wiki: Shop](https://hypixelskyblock.minecraft.wiki/w/Shop)); bulky items | Lowest of all: the exit price is fixed and untaxed |
| NPC to bazaar | Buy the daily NPC stock, sell on the bazaar | 640 of an item per NPC per day; wiki estimates about 100,000 coins a day | Low, tiny |
| Craft / compact | Buy inputs by buy order, craft, sell offer the output | Recipe unlocks, output volume | Output price drops when many do the same craft |
| Book combining | Buy low-tier enchanted books, combine in an anvil, sell the high tier | Enchanting 36, book volume | Thin markets; see 2.3 |
| Shard fusion | Buy shards, fuse at the Fusion Machine, sell the output | Clicks, output volume | Single-digit margins |
| Mayor / event / update speculation | Buy before demand rises, sell after | Information edge | Weeks of exposure |

**Traps.** A wide spread on a dead product is not a flip. Coflnet's red flags: a spread over 20% with tiny volume, one seller holding most of the sell wall, a sudden price jump ([Coflnet: margins](https://sky.coflnet.com/guides/largest-bazaar-margins)). Enchanted books had a median of 68 units a week on the thin side with a 69% median spread on 2026-12-18.

### 2.2 Auction House

**Mechanics and fees.** A BIN sale costs the seller a listing fee paid up front and a claim tax taken when the coins are collected ([wiki: Auction House](https://hypixelskyblock.minecraft.wiki/w/Auction_House)).

| Sale price | Listing fee | Claim tax | All-in |
|---|---|---|---|
| Under 1M | 1% | none | 1% |
| 1M to 10M | 1% | up to 1% | about 2% |
| 10M to 100M | 2% | up to 1% | about 3% |
| Over 100M | 2.5% | up to 1% | about 3.5% |

The listing fee is paid again on every relist. Coflnet's flip engine subtracts exactly 2% / 3% / 3.5% of the target ([FlipInstance.cs](https://github.com/Coflnet/SkyBackendForFrontend/blob/main/Models/Flip/FlipInstance.cs)), so the `profitPerc` it sends is already net of both. Two Coflnet guide pages say the listing fee is "refunded on sale"; the wiki, Coflnet's tax guide and its code all say otherwise, so treat "refunded" as wrong. Under Mayor Derpy only the claim tax is quadrupled. Other limits: 14 active auctions per profile (+3 per extra co-op member, up to 35), ended-but-unclaimed auctions count against the 14, purchases are paid from the purse and not the bank, and the longest duration is 14 days for 55,200 coins.

**Grace period and bed flips.** Every new BIN is unbuyable for its first 20 seconds. In the buy window the button shows a bed during that time, hence "bed flip". The public API does not list a BIN until those 20 s are over (measured: no BIN younger than 20.33 s in a full snapshot), so a flip found from the API is already buyable when it arrives. A bed flip can only come from a faster "pre-API" source, and everyone who sees it waits for the same instant, so it is a timing contest rather than a reaction contest ([Coflnet filters](https://sky.coflnet.com/wiki/filters)).

**AH flip types.**

| Type | How it works | Needs | Limit | Risk |
|---|---|---|---|---|
| BIN snipe | Buy a fresh BIN priced under LBIN or under the median sale price, relist | Speed, a price reference per modifier combination | 14 slots; resale takes 12 to 48 h (Coflnet's figure) | Stale or manipulated reference price |
| Bed flip | Same, but the click is timed to the end of the 20 s | Pre-API source, stable ping | More competition than a normal snipe | Losing the race costs nothing but time |
| Bid-auction snipe | Bid near the end of a normal auction | Patience | A bid inside the last 2 minutes resets the timer to 2 minutes | Cycle of 1 to 10 days |
| Lowballing | Buy by direct trade from someone who wants coins now, 10 to 14% under market around 100M and 7 to 9% for several hundred million ([forum guide](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536)), relist | Price knowledge | Daily trade limit 100M, 1B at SkyBlock level 50, 10B at level 100 | Scams, item swaps |
| Craft to AH | Craft from bazaar materials, list | Collections, slayer levels | Output volume, slots | Fees eat thin spreads |
| Value-add | Add recombobulator, stars, enchants, then sell | Capital | Buyers pay about 50 to 80% of upgrade cost | Usually a loss if you pay for the upgrade yourself |
| Kat, forge, pets | See 2.3 | | | |

"Attribute flips" on Kuudra armour are gone: the 0.23 update of June 2025 moved attributes off gear into tradeable shards that live on the bazaar ([changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog/2025/June_23)).

**How Coflnet finds and ranks flips.** Hypixel's auction API updates about once a minute. Coflnet runs several "finders" on each update ([flip finders](https://sky.coflnet.com/wiki/flip-finders)):

| Finder | Target price comes from | Note |
|---|---|---|
| Sniper (`SNIPE`) | Fast lookup by modifier combination; item must be about 3% under LBIN and about 5% under the median | Minimum target 200,000 |
| Sniper Median (`MSNIPE`) | About 5% under median, need not be under LBIN | |
| Flipper (`FLIP`) | Price history of similar items | Slow, broad |
| User (`USER`) | Your whitelist | Can whitelist unprofitable items |
| Stonks, AI, CraftCost | Predictions without references; craft cost | Coflnet itself calls Stonks "low success rate" |

The auto-flipper message the bot receives carries `id`, `startingBid`, `target`, `finder`, `profitPerc`, `purchaseAt`, `itemName`, `tag`, `vol` (sales per day) and `seller` ([AfVersionAdapter.cs](https://github.com/Coflnet/SkyModCommands/blob/main/Commands/AfVersionAdapter.cs)). The list price for the resale also comes from Coflnet: target x 0.99, rounded, sent in a `createAuction` message.

**Delay tiers.** These decide who even sees a flip in time.

| Tier | Average receive time | Vendor's "typical profit vs free" |
|---|---|---|
| Free | about 6 s after the API update | 1x |
| Starter | about 3 s | 1.5x |
| Premium | about 0 s, 0.5 s after Premium+ | 2.6x |
| Premium+ | below 0 s, gets every flip first | 5.9x |
| Pre-API hours (bought separately) | Sees flips during the bed | |

Sources: [premium page](https://sky.coflnet.com/premium), [wiki](https://sky.coflnet.com/wiki/premium). On top of the tier there is a per-account **fairness delay**: "each user gets delayed when he is found to buy too fast... You can reduce this by buying slower. Very high profit flips are excepted" ([mod commands](https://sky.coflnet.com/wiki/mod-commands)). From Coflnet's source as cloned on 2026-12-17 ([DelayHandler.cs](https://github.com/Coflnet/SkyModCommands/blob/main/Commands/Fairness/DelayHandler.cs), [AnalyseController.cs](https://github.com/Coflnet/SkyFlipTracker/blob/main/Controllers/AnalyseController.cs)); these constants change often:

| Mechanism | Size | Applies when |
|---|---|---|
| New connection | 2 s | First seconds of a session |
| Unverified Minecraft account | +3 s | Until verified |
| Anti-AFK captcha unsolved | 12 s | Coflnet's text says after flipping in 4 or more hours of the last day; in the code the delay starts once the last captcha solve is more than 6 hours old |
| Blacklisted account on the login | 8 s | Permanent |
| Macro penalty | `min(0.13 s x count, 0.9 s)` | 3 or more "macro-speed" buys in 6 h; applied to flips over 2.5M profit (sniper: 1.5M) |
| Macro-client surcharge | `min(profit / 20,000, 4,000)` ms, then held to auction start + 18 s | Client version is an auto-flipper (`af-3.0` is on the list), flip profit over 1M, the account already has a positive fairness delay, and the session is not on Pre-API hours |
| Pre-API flips to non-Pre-API users | `min(2 s, 5 x current delay)`, 98% of the time | Always |
| "Likely botted" flips | No delay 20% of the time | Profit over 25M, or over 900%, or volume over 42, or a listed tag such as Hyperion |
| Sell-ratio penalty | up to 1.0 s | More than 5 buys with fewer than 0.35 listings per buy |

An account with no fairness delay skips the whole path. `/cofl delay` shows your current delay and `/cofl blocked` shows why flips were filtered. Reading the thresholds as reaction time (buying within about 0.36 s of receipt counts as "macroed", about 1 s is neutral) is an inference from the code and is **unconfirmed**.

What this means for a bot: flips under about 1M profit on fast-selling items are where your speed converts into wins. From 1M to 25M Coflnet deliberately slows macro clients in favour of human mod users. Above 25M the surcharge still applies, but one flip in five is sent to everyone with no delay, and those are a pure tier and latency race against Premium+ and Pre-API users.

### 2.3 Every other flip type

Prices in this section are dated examples. Three late-2026 patches changed many inputs: 0.27.3 on 2026-11-17 (crop NPC prices cut by more than half), the Scorpius verdict on 2026-12-07 (Darker Auctions removed) and 0.28 Mining Remastered on 2026-12-08.

**NPC flips.** *Reverse NPC*: (1) find a product whose top buy order is under its NPC sell price, (2) place a buy order, (3) sell the filled items to any NPC. Needs nothing but coins and inventory handling. Capped at 500M coins of NPC sales per day. On 2026-12-18 at 13:40 UTC Enchanted Snow Block had a top buy order of 565 against an NPC price of 600 (the 09:01 snapshot in 3.3 had it at 506.9) ([Hypixel API](https://api.hypixel.net/v2/skyblock/bazaar)). Risk: a competing buy order closer to the NPC price removes the margin. *NPC to market*: buy from an NPC shop (640 per item per day, 10x under Mayor Diaz) and sell on the bazaar or AH. Coflnet's live list is mostly event-currency items sold on the AH.

**Craft flips.** (1) Confirm you can craft the recipe, (2) price every input for both an instant and an order route, (3) buy, craft, (4) sell on the bazaar or AH, (5) test one before scaling. Needs collection or slayer unlocks. Limited by output volume (3 to 60 sales a day on Coflnet's top AH crafts) and AH slots. Risk: the output price falls when others pile in. Worked example of fee drag: Terminator craft cost 304.6M against a 326.3M sale leaves about 10.3M after 3.5% fees, 3.4% on the capital ([Coflnet crafts](https://sky.coflnet.com/crafts)).

**Forge flips.** The Forge in the Dwarven Mines turns materials into a product over real time. (1) Buy inputs, (2) start the forge, (3) collect and sell. Needs Heart of the Mountain (HotM) tier 2 or higher. Limits: 2 slots at HotM 2, one more per tier to 7; durations from 30 seconds to 7 days. Quick Forge cuts time by up to 30% and Mayor Cole's Molten Forge by 25%, additively ([wiki: The Forge](https://hypixelskyblock.minecraft.wiki/w/The_Forge)). Most rows on Coflnet's list showed 0.1 to 0.6M profit per slot-hour, and the same rows moved by up to 65% within hours. Risk: capital locked for the duration.

**Kat flips.** Kat upgrades a pet's rarity over real time, one pet at a time. (1) Buy a low-rarity pet, (2) pay Kat coins plus materials, (3) wait, (4) sell. Needs Taming 20 for Legendary. Typical Epic to Legendary: 5 to 7M gross on a 1 to 4M pet over 5 to 20 days, about 25 to 70k coins per slot-hour before AH fees ([Coflnet Kat](https://sky.coflnet.com/kat)). Coflnet's page does not subtract AH fees. Sources disagree on durations for the 11 pets reworked in 0.28: the patch notes say 7 days for the last step while Coflnet still shows 10 to 12, so check in game.

**Pet levelling.** Buy at level 1, level it while doing other content, sell at 100. Margin is set by how hard level-100 sellers undercut. The classic Golden Dragon egg flip was hit on 2026-09-17 when eggs became unlimited "to combat scalping" ([changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/September_17)); do not use older margins. No current price pairs were captured.

**Bits.** A Booster Cookie adds 4,800 Bits times a Fame Rank multiplier (1.0x to 2.4x), paid out at 250 x multiplier per 30 minutes of play ([wiki: Bits](https://hypixelskyblock.minecraft.wiki/w/Bits)). Community figures value a Bit at about 1,100 to 1,400 coins. A cookie cost about 14.2M, so buying cookies to convert Bits loses money at low Fame ranks (break-even is 2,965 coins per Bit at 1.0x) and is about break-even at the top rank (about 1,235 at 2.4x). The flip is spending Bits you earn anyway on the best coins-per-Bit shop item.

**Shards and fusion.** Each attribute has a Shard; shards trade on the bazaar (325 products). The Fusion Machine takes 2 or 5 shards per side and outputs 1 or 2 of another. (1) Buy order the inputs, (2) fuse, (3) sell offer the output. Per-fusion spreads on Coflnet's list ran from a few thousand to about 50,000 coins and the top of the list turned over completely within four hours ([Coflnet fusion](https://sky.coflnet.com/fusion)). After bazaar tax only fusions with a spread over about 3% of output value are real.

**Value-add.** Coflnet weights a recombobulator at 0.5 of its cost and most other modifiers about 20% under cost ([filters](https://sky.coflnet.com/wiki/filters)). The profitable direction is buying already-upgraded items priced as clean, which is sniping, not upgrading.

**Book combining.** 16 tier-I books make one tier-V. A June 2026 forum guide claims 15 to 30M an hour; on 2026-12-18 one of its two named routes lost about 412k per book bought and sold instantly, and the other earned about 178k per book but only about 12 books an hour trade market-wide. Treat the claim as not supported by current data.

**Events and mayors.** Elections run every 124 real hours. Mayor on 2026-12-18: Cole (mining, forge time down 25%); next mayor takes office about 2026-12-21 15:15 UTC with Paul leading. Community rules of thumb: buy event drops 1 to 2 hours into an event when supply peaks, expect a 20 to 30% rebound within a week of it ending; buy dungeon-chest books during Paul. Derpy's next term is projected for about 2027-01-11 to 01-16, which is **unconfirmed** (a projection from past spacing). Experienced flippers rank investing last for capital efficiency: bazaar, then AH, then investments ([Reddit](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/)).

**The rest.** *Dark Auction*: hourly, 400,000 coins to enter, 5 items, minimum bids since January 2026; one player reports about 4B from buying post-patch dips (self-report). *Cosmetics and dyes*: stores of value for billions and months; new fire-sale skins tend to fall after release. *Garden visitors*: about 6M an hour gross on Coflnet's tracker, a work conversion more than a flip. *Composter*: up to 63 Compost an hour maxed; fuel cost was not priced. *Museum, Rift*: no documented flip found. *Essence shops*: one candidate, Growth VII from the Safari Essence Shop, ranged from a 5.0M loss to a 6.3M gain depending on route.

## 3. What is profitable now

### 3.1 Read this before the tables

- **Data timestamp**: bazaar `lastUpdated` 2026-12-18 09:01:06 UTC (2,263 products); auctions 09:01:10 UTC (42,783 auctions); Coflnet lists fetched 09:01 to 09:24 UTC. Sources: [Hypixel bazaar API](https://api.hypixel.net/v2/skyblock/bazaar), [auctions API](https://api.hypixel.net/v2/skyblock/auctions), [items resource](https://api.hypixel.net/v2/resources/skyblock/items), Coflnet's public flip APIs.
- **Formulas**: buy_at = bid + 0.1; sell_at = ask - 0.1; profit/unit = sell_at x (1 - 0.0125) - buy_at; net margin % = profit/unit / buy_at; spread % = (ask - bid) / ask; units/h = capture share x min(weekly insta-sells, weekly insta-buys) / 168; coins/h = units/h x profit/unit; capital/h = units/h x buy_at.
- **Every coins/hour, units/hour and per-day figure is an estimate, not a measurement.** It assumes you capture 10% of the slower side's weekly flow, that both orders fill at the top-of-book prices of this one instant, and it ignores order slots, the 71,680-unit cap and the daily order-value limit. The result is linear in the 10% guess.
- **Filters**: at least 10,000 units of weekly volume and 5 orders on each side, spread at most 75%. Depth columns count units within 1% of the top price; a trailing `+` means the API's truncated view ended inside that band.
- **Regenerate**: `python3 -I /home/user/BAFFING/tools/flip-scan/bazaar_scan.py > scan.md`. No API key needed. Useful options: `--tax 1.0` (Bazaar Flipper II), `--budget 5m,50m,500m`, `--capture-share 0.10`, `--min-weekly-volume 10000`, `--top 30`. `--bazaar-file` and `--items-file` read saved copies instead of fetching. It prints the top-30, return-on-capital and budget tables of 3.2 and the first NPC table of 3.3. The 24-hour median comparison, the second NPC table and the craft, AH and Coflnet tables came from one-off scripts that were not kept in the repository.
- **Context that bends the numbers**: Cole was mayor, so mining and forge products were oversupplied and forge profits overstated against an average week. The Spooky Festival was due about 6.5 hours after the snapshot and its goods were already repricing. Update 0.28 was 10 days old.

### 3.2 Bazaar order flips

Of 1,817 two-sided products, 1,805 had a spread wider than the tax, 608 passed the filters and 70 were estimated at 1M coins/hour or more.

**Top 30 by estimated coins/hour**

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

**Do not take that table at face value.** The next one prices the same 30 products at their 24-hour median margin. The total falls from 100.55M to 49.74M coins/hour, and 24 of the 30 had a margin more than 1.5 times their median. Plasma, the number one row, had a bid 39.5% under its median: a collapsed bid side, where sellers simply stop selling, so the buy order would not fill at the weekly rate.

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

Products that looked good on the stable basis: high-value goods with a few percent of margin and deep two-way flow (Ultimate Chimera I, Booster Cookie, Griffin Feather, Glistening Scale, Soulflow, Summoning Eye, Kismet Feather), which need 25M to 460M of capital per hour of volume, and mid-priced crafting intermediates with 10 to 20% (Enchanted Tropical Fish, Enchanted Ink Sac, Whale Bait, Enchanted Copper Block, Enchanted Glowstone, Absolute Ender Pearl), which need 7M to 30M. With 14 slots (7 products) the median-margin estimate is 16M to 23M coins/hour and with 28 slots 25M to 36M, both still resting on the 10% capture share. Coflnet's own "profit per hour" assumes one trader takes the whole market flow; divide it by about ten before comparing.

**Top 30 by return on capital (net margin per round trip)**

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

**Budget 5M** (units/h capped at what the budget buys, one product at a time, capital assumed to turn once an hour)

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

**Budget 50M**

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

**Budget 500M**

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

Capital stops being the limit early. At 500M none of the top 15 is bankroll-limited, and above about 1B the limits are slots and the daily order-value cap.

### 3.3 NPC flips (bazaar to NPC)

296 products had a top bid plus one tick under their NPC sell price. Profit is bounded by the 500M daily NPC sell cap times the discount. The rows are alternatives, not a sum, because the cap is shared.

**By estimated profit per day at a 10% share of insta-sell flow**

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

**Practical items ranked by profit at the full 500M cap** (at most 20 inventories a day and enough daily flow)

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

The 12 to 17% rows cannot reach the cap: their cap quantity is 45% to 191% of the whole market's daily insta-sell flow (Mythos Fragment is estimated at 19.19M/day at a 10% share against 85.50M at the full cap). The 5 to 7% gemstone and Refined Mineral rows need only 4 to 11% of daily flow, so **24M to 34M coins a day is the reachable range**.

### 3.4 Craft and forge flips

Recipes are from the NotEnoughUpdates repository ([NEU-REPO](https://github.com/NotEnoughUpdates/NotEnoughUpdates-REPO)); only direct ingredients are priced. 212 of 332 bazaar-to-bazaar crafts were profitable with orders on both legs. Only 34 were profitable with both legs instant, worth 2.0M coins in total at the top of the book. Estimated crafts/hour = 10% x min(input flow, output demand) / 168.

**Bazaar crafts, buy orders in, sell offer out (top 25 by estimated coins/hour)**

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

**Forge recipes with a bazaar output (top 20 by profit per slot-hour, base durations; Cole cuts them 25%)**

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

**Crafts sold on the AH** (sale price = the lower of lowest BIN and Coflnet's 2-day median; AH fees as in 2.2)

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

The AH rows depend on a sale price that Coflnet itself values lower in several cases, and the "10% of volume" column is another guess.

### 3.5 Auction House snapshot

The AH held 42,783 auctions (94.9% BIN). About 74 auctions ended per minute, which extrapolates to roughly 107,000 sales a day. For item types with ten or more listings the median gap between the lowest and second-lowest BIN was zero, and only 26.6% had a gap that survives fees. So a snipe has to come from a new listing below the floor in the seconds after it appears; roughly one new BIN appears per second. 47.8% of sales were under 1M and the median sale was 1.05M, while 43.7% of the coin value came from sales of 100M or more.

**Most-sold item types in a 23-minute window**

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

**Coflnet low-supply list (at least 20 sales a day, median at least 1M, sorted by turnover)**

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

Items with thousands of sales a day and a flat floor (Gemstone Chamber, God Potion, Kat Flower) behave like bazaar products that live on the AH: the margin is in sourcing them, not in sniping them.

### 3.6 Kat, fusion and book lists from Coflnet

**Kat (best row per pet and rarity step, top 20; profit is before AH fees)**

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

**Shard fusion**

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

**Book combining**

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

### 3.7 All flip types compared

"Automatable" means technically, by BAFFING today or by a bot in principle. Every form of automation breaks Hypixel's rules (part 7). Returns are the dated claims and estimates cited in part 2 and above, not guarantees; where no measured figure exists the cell says so.

| Flip type | Capital needed | Effort | Automatable | Scaling limit | Risk | Realistic return |
|---|---|---|---|---|---|---|
| Bazaar order flip | 5M up; over 1B adds nothing | Low once placed, repricing is constant | Yes; BAFFING places Coflnet's recommendations | 14 to 28 slots, daily order-value limit, queue position | Price moves while holding stock | Estimated 16M to 23M/h on 14 slots at median margins and a 10% share; no measured figure exists |
| AH BIN snipe | 10M up; 100M+ to use all slots | None with a bot | Yes; BAFFING's main job | 14 AH slots, Coflnet tier and delay | Stale target, lost races, ban | Vendor claim: Premium+ users average 100M/day; no independent figure |
| Bed flip | Same | None with a bot | Yes; `bedtiming` | Needs Pre-API hours on Coflnet | Low per attempt | Unknown |
| Reverse NPC | 40M to 500M | Medium (inventory hauling) | In principle; not in BAFFING | 500M NPC sales a day | Lowest | 24M to 34M/day reachable; ceiling 85M/day |
| NPC to market | Under 5M | Low | No | 640 per item a day | Low | About 100,000 coins a day (wiki) |
| Bazaar craft | 1M to 50M | Medium | In principle | Unlocks, output volume | Output price falls | Top rows estimated 5M to 10M/h at a 10% share |
| Craft to AH | 12M to 500M | Medium | No | Slots, 3 to 60 sales a day | Fees, slow sale | 8M to 118M listed spread per craft before 2 to 3.5% fees, at 3 to 60 sales a day |
| Forge | 0.2M to 640M | Very low | No | 2 to 7 slots | Capital locked | 0.1M to 0.6M per slot-hour |
| Kat | 1M to 240M | Very low | No | 1 slot | Long wait, thin sales | 25k to 70k per slot-hour before fees |
| Pet levelling | 1M up | Passive alongside play | No | XP rate | Undercutting | Not measured |
| Bits | None | None | No | Playtime | None | 0.55M to 1.7M per hour of play |
| Shard fusion | 40k to 400k per fusion | High (clicks) | In principle | Output volume | Thin margins | A few thousand to 50,000 coins per fusion |
| Book combining | 5M to 10M | Medium | In principle | Book volume, Enchanting 36 | Thin markets | About 2M/h for the whole market on the one route that worked |
| Value-add | 10M up | High | No | Item knowledge | Upgrades resell at 50 to 80% of cost | Usually negative |
| Lowballing | 20M to billions | High (negotiation) | No | Daily trade limit, slots | Scams | About 11% net on sub-100M items, 3.5 to 5.5% on 300M items |
| Mayor / event speculation | 5 to 10% of capital | Low | No | Exit liquidity | High | Community rule: 20 to 30% rebound after events |
| Dark Auction, cosmetics | Hundreds of millions to billions | Low | No | One auction an hour; thin buyers | High | Self-reports only |

### 3.8 Recommendations by budget

**Under 10M.** The AH is marginal here. Coflnet's documented default minimum profit is 2.5M, which on a 5M purse only passes flips with a 50% margin, so set `minProfit` explicitly and low if you run the bot at all. Better uses: reverse NPC flips (fixed exit), cheap bazaar order flips from the 5M table above, low-HotM forges (Mithril equipment at about 166k input), and getting Bazaar Flipper I, which is free.

**10M to 100M.** Run the bot on the sub-1M-profit, high-volume band where the macro surcharge does not apply, with `maxCost` or `modmaxPercentOfPurse` set so one flip cannot take the purse (Coflnet already refuses flips over two thirds of purse for auto-flippers). Add bazaar orders on stable-margin products, bazaar crafts with real volume (Golden Tooth, Null Ovoid, Tarantula Silk are the recurring names), forge on every slot, and one Kat pet. Buy Bazaar Flipper II (100 Gems).

**100M to 1B.** The AH is the main engine. Slots are the limit, so the two things that pay are selling fast (short list durations, no items stuck unlisted) and Coflnet tier. Large crafts, drill-part forges (92M to 241M input, HotM 8 to 9) and lowballing 20M+ items fill slots between snipes.

**Over 1B.** 14 slots and thin high-end demand cap returns. Lowball 100M+ items, run many craft listings, add co-op members for +3 slots each, and only then consider long-term stores of value. Coflnet's own daily ROI target drops to 5 to 10% at this size, and that is a vendor target.

## 4. Optimising BAFFING for profit

### 4.1 What the bot does today

BAFFING (`frikadellen_baf` v3.0.0, Rust, tokio, a patched copy of the azalea Minecraft client in `deps/azalea-client`) receives flips from Coflnet over a websocket and acts on them. For AH flips it checks six gates (AH flips disabled, intake paused, Coflnet not authenticated, startup running, startup state, inventory full) and then queues a purchase (`src/main.rs:3266-3394`). There is no local minimum profit, maximum cost, volume check or purse check. A `FlipHandler` module with such logic exists but is dead code (`src/handlers/flip_handler.rs`). So profit selection happens on Coflnet's side, and the bot's job is to buy quickly, sell quickly and stay available.

### 4.2 Bot settings worth changing

All keys live in `config.toml` next to the program; defaults are in `src/config/types.rs:518-646`. The file is rewritten on every load (`src/config/loader.rs:38-89`), so edit it while the bot is stopped.

| Setting | Default | Suggestion | Why |
|---|---|---|---|
| `skip` | false | Test it and compare win rate | Sends the confirm click before the confirm window arrives and removes one round trip. It is not what a normal client does, so it may raise detection risk. The gain has not been measured |
| `bedtiming` | true | Leave on | With it off the bot does not click during the bed at all, per the code. The upstream README says that mode spam-clicks; the code notes disagree and the code is what runs |
| `bed_pre_click_ms` | 30 | Tune only after measuring | The right lead depends on your ping. Only matters if you buy Pre-API hours |
| `bazaar_tax_rate` | 1.25 | 1.125 or 1.0 if you own Bazaar Flipper I or II | The bot's profit maths uses this number |
| `auction_duration_hours` | 24 | Keep, or shorten for fast-selling items | Slots are the limit; an unsold listing pays the fee again on relist |
| `max_items_in_inventory` | 12 | Keep | Sent to Coflnet, which stops sending flips above it |
| `backend_enabled` | true | Decide deliberately | Connects to a third party (`wss://backend.auctionflipper.bz/ws`) that can send remote commands (`src/backend/mod.rs:374-605`). The adaptive bed timing only arrives through it (`src/backend/mod.rs:463-466`), so turning it off loses that until item 11 in 4.4 is done |
| `share_legendary_flips` | true | Turn off if you do not want flips with 100M or more of profit shared | Posts your big flips to a relay (`src/webhook.rs:37`, thresholds at `src/webhook.rs:1321-1324`) |
| `multisocket_urls` | empty | Add a second Coflnet connection only after measuring which one wins | A hedge against one slow connection |
| `proxy_enabled` | false | Leave off | A proxy adding 15 ms each way costs about 60 to 90 ms per purchase (arithmetic, not measured) |
| `BAF_CLICK_GAP_MS` (environment) | unset | Leave unset | A non-zero value silently disables the skip pre-click (`src/bot/client.rs:8178-8187`) |
| `BAF_MAX_GAIN_PER_HOUR` (environment) | unset | Do not rely on it | It is read but never enforced (`src/state/earnings.rs:55-59`) |

Two things in the code that you should know about even if you change nothing: the Coflnet websocket accepts invalid TLS certificates (`src/websocket/client.rs:92-98`), and a referral id is appended to the connection (`src/websocket/client.rs:33-38`).

### 4.3 Coflnet-side settings

These decide which flips you receive. Set them with `/cofl set <name> <value>` or on the Coflnet website, and read them back with `/cofl set`.

| Setting | What to do | Why |
|---|---|---|
| `minProfit`, `minProfitPercent`, `minVolume`, `maxCost` | Set all four explicitly | Coflnet's documentation says the defaults are 2.5M, 20%, 0.1 and 1B; its server code gives a fresh account 100k, 5%, 3 and no cap. The sources disagree, so do not trust a default |
| `minVolume` | Raise it (about 30 sales a day counts as high) | Slots are the limit; a slow seller blocks a slot |
| `modmaxPercentOfPurse` | Set below the built-in two-thirds rule | Stops one flip taking the whole purse |
| Finders | Choose by name (for example `FLIPPER_AND_SNIPERS`), not by number | Coflnet's settings page prints the number 119 for that preset, but in its code the preset is 7 and 119 would also switch on the risky Stonks finder |
| `modtempBlacklistSpam` | Turn on | Drops items that flood the feed |
| `modnoBedDelay` | Only with Pre-API hours | Otherwise no effect |
| List duration | Nothing to do | The bot already sends your `auction_duration_hours` to Coflnet at start |
| `blockHighCompetition` | Ignore | Has no effect on auto-flipper clients |
| Region | `/cofl switchregion` to US only with Premium+ | Coflnet's default backend is in Falkenstein, Germany. The US servers are in Chicago and need Premium+ |
| Diagnostics | `/cofl delay`, `/cofl blocked`, `/cofl ping` | Shows your fairness delay, why flips were filtered, and your latency to Coflnet |

**Keep your fairness delay at zero.** The macro surcharge in 2.2 applies only when the account already has a positive delay. Things that add delay: buying at macro speed three or more times in six hours on flips over 2.5M, selling fewer than 0.35 items per item bought, not solving the anti-AFK captcha after about four hours of flipping in a day, and an unverified account. The delay is shared across accounts on the same Coflnet login. Buying faster can therefore make your feed slower; this is the one place where "faster" has a cost, and the bot cannot see it without logging `/cofl delay` over time.

### 4.4 Code-level opportunities

Ordered by expected effect on realised profit. Line references are from the code notes at commit `537ffcb`. Benefits are reasoned from the code, not measured.

| # | Change | Where | Why it pays |
|---|---|---|---|
| 1 | Per-flip ledger keyed by auction UUID: received, queued, clicked, won or lost with reason, listed, sold, real proceeds | `src/main.rs:2215-2565`, `src/main.rs:2394-2396`, `src/main.rs:3387-3393`, `src/state/flip_diag.rs` | Profit is booked at purchase as a theoretical number, and the tracker is keyed by item name, so two flips of the same item corrupt each other. Nothing can be tuned without this |
| 2 | Record lost races and failed purchases | `src/bot/client/item_text.rs:896-904`, `src/bot/client.rs:2178-2215`, `src/bot/client.rs:4331-4370`, `src/main.rs:4880-4891` | Win rate is the number every speed change must move, and it is not recorded |
| 3 | Fix the fee model to include the claim tax | `src/app/util.rs:12-20` | Uses 1 / 2 / 2.5% only, so expected profit is overstated by up to about one point of sale price |
| 4 | Do not drop `SellToAuction` when the AH is full; keep the item pending and retry after a claim | `src/main.rs:4694-4706`, `src/main.rs:4859-4871` | A dropped item sits unlisted and holds capital |
| 5 | Parse `vol`, `tag` and `seller` from the flip and add optional local guard rails (minimum profit, maximum cost, share of purse, minimum volume), off by default | `src/types.rs:5-49`, `src/main.rs:3266-3394`, `src/bot/client.rs:1114-1132` | The purse reader exists but is not used before a buy. Whether local filters beat Coflnet's is unproven, so default to permissive |
| 6 | Order queued buys by expected value and drop stale ones (bed flips exempt) | `src/state/command_queue.rs:87-98`, `src/bot/client.rs:4165-4166` | Buys are first-in first-out and never expire, so a burst buys the oldest, not the best, and one bed wait can hold every other buy for up to 70 s |
| 7 | Replace the forced instant-sell | `src/main.rs:4617-4618`, `src/main.rs:4799-4817`, `src/bot/client.rs:6504-6548` | When the inventory is full the bot presses "Sell Inventory Now", at most once per 90 s, and the first press fires at once. That sells bazaar stock at the bid and gives away the spread the flip exists to earn |
| 8 | Detect undercut bazaar orders and re-price within a daily-limit budget | `src/bot/client.rs:7724-7759` | Orders are cancelled by age only (300 s floor) |
| 9 | Stop cancelling the unfilled remainder of a partly filled buy order, behind a flag | `src/bot/client.rs:6169-6235` | Throws away queue position |
| 10 | Collect several orders per Manage Orders visit | `src/bot/client.rs:5651-5654`, `src/bot/client.rs:6478-6491` | One order per cycle today, so coins and order slots come back late. The periodic and re-queued cycles also make AH buys wait |
| 11 | Local adaptive bed lead from measured ping | `src/bot/client.rs:4082-4089`, `src/hypixel_ping.rs:39-73`, `src/backend/mod.rs:454-466` | Today only the third-party backend can set it |
| 12 | Trim fixed sleeps in listing and claiming, each behind a config value | `src/bot/client.rs:5266-5618` (300 ms at `5272`, 500 ms at `5609`), `src/bot/client.rs:4908`, `4999`, `5016`, `5078` | A listing takes about 4 to 5 s (estimate) during which no flip can be bought. How far the sleeps can shrink is untested |
| 13 | FIFO cost basis and correct bazaar accounting | `src/bazaar_tracker.rs:345-352`, `src/main.rs:2856-3045`, `src/main.rs:3804`, `src/main.rs:1879-1880` | Bazaar profit figures are wrong in known cases |
| 14 | A policy for unsold and negative-profit items | `src/main.rs:4204-4244`, `src/config/types.rs:848-876`, `src/main.rs:2582` | They are skipped and then sit |
| 15 | Enforce or delete the gain cap; remove dead code | `src/state/earnings.rs:55-59`, `src/handlers/flip_handler.rs:336`, `src/main.rs:1219-1241` | A setting that does nothing is a trap |
| 16 | Pull the decision logic into pure functions with a replay test harness | `src/main.rs:3266-3589`, `src/main.rs:4599-4993` | Makes every item above testable without a server |

## 5. The VPS network path

### 5.1 Where the endpoints are

| Endpoint | Location | Evidence |
|---|---|---|
| Hypixel (`mc.hypixel.net`) | Chicago, behind Cloudflare's network; resolves to `172.65.197.160`, IPv4 only | 2018 staff post; a September 2026 player write-up measured a Minecraft status ping from a Chicago VPS of 2.21 ms minimum, 3.75 ms median, 5.04 ms maximum ([forum](https://hypixel.net/threads/how-i-found-the-fastest-route-across-the-internet-to-sweat-in-block-games.6156385)) |
| Coflnet default (`sky.coflnet.com`) | Falkenstein, Germany (Hetzner), fronted by Cloudflare | DNS and address lookups in the research notes |
| Coflnet US (`sky-us.coflnet.com`, `us-linode.coflnet.com`) | Chicago | Same; needs Premium+ ([premium wiki](https://sky.coflnet.com/wiki/premium)) |

`us-sky.coflnet.com` is not a US server; it resolves to Falkenstein.

**Rent in Chicago.** A purchase needs 2.5 round trips to Hypixel but the flip only travels once from Coflnet, so being close to Hypixel matters more than being close to Coflnet. Providers the notes found with a Chicago location: Vultr (`ord`), Akamai/Linode (`us-ord`), FDCServers, Psychz, BlackHost. Hetzner has no Chicago site (Ashburn is its nearest) and DigitalOcean has none. One 2024 Reddit report called a Chicago budget host "unstable 11 to 24 ms", so a Chicago address alone is not enough: test before committing. A normal `ping` only reaches Cloudflare's edge and tells you nothing about the path behind it; use a Minecraft status ping.

### 5.2 Round trips in one purchase

| Step | Standard | With `skip` |
|---|---|---|
| Send `/viewauction <uuid>`, server opens the auction window | 1 round trip | 1 round trip |
| Click the buy slot, server opens the confirm window | 1 round trip | confirm click is sent right behind the buy click |
| Click confirm, server processes it | half a round trip | half a round trip |
| **Total** | **2.5 round trips + 3 server tick waits** | **1.5 round trips + 2 tick waits** |

A Minecraft server runs 20 ticks a second, one every 50 ms. If Hypixel handles these packets only on tick boundaries, then a saving of x ms wins you an earlier tick with probability of roughly x / 50, and anything under a millisecond changes almost nothing. Whether Hypixel works this way is not documented (stock Paper servers read packets between ticks, [spark docs](https://spark.lucko.me/docs/guides/The-tick-loop)); the 50 ms model comes from comments in the bot's code (`src/bot/client.rs:3414-3418`). No public data links ping to snipe win rate.

### 5.3 Levers, ranked by expected saving

| Rank | Lever | Expected saving | Confidence |
|---|---|---|---|
| 1 | Coflnet tier and a fairness delay of zero | Seconds (Free to Premium is about 6 s; the macro surcharge is up to 4 s) | High; from Coflnet's pages and code |
| 2 | Not being stuck behind another command: remove the busy-spin, shorten listing, drop stale buys | Up to seconds for a flip that arrives mid-listing | Medium; from code reading |
| 3 | VPS in Chicago with a tested route | Tens of ms per round trip against a European or coastal host, times 2.5 | High for the location, route quality varies by host |
| 4 | No proxy | 60 to 90 ms per purchase for a proxy adding 15 ms each way | High |
| 5 | `skip` | One round trip plus one tick wait | Unmeasured; risk trade-off |
| 6 | Observer fast path for the confirm click when `skip` is off | Low ms | Medium |
| 7 | Skipping the 150 ms window-close delay before a buy | Up to 150 ms on buys that follow another window | **Unconfirmed** that the server accepts it; the code comments call it a ban-risk guard |
| 8 | Two vCPUs, no noisy neighbours | Removes stalls of ms on a contended host | Medium |
| 9 | Game loop at 1 ms or event-driven | About 1 ms (2.24 ms to 1.06 ms mean wait in a replica, not the live bot) | Medium |
| 10 | Websocket: reconnect at once, liveness ping | Nothing per flip; avoids 5 s to 60 s of missed flips after a drop | High |
| 11 | Kernel TCP settings | Nothing normally; can save a 200 ms retransmit wait when a packet is lost | Low frequency |
| 12 | Compiler flags, allocator, single JSON parse, log ordering | Microseconds | High that it is small |

**Where Coflnet is the bottleneck.** On the Free and Starter tiers the flip reaches you 3 to 6 s late, and every item below rank 1 is irrelevant until that changes. On Premium with a positive fairness delay the same holds for flips over 1M profit. Only at Premium or above with zero delay does the path to Hypixel decide races. And if your bot is in Chicago while Coflnet serves you from Germany, the flip crosses the Atlantic once (about 100 ms, **unconfirmed**), which the US region removes.

### 5.4 Kernel and TCP

The two code notes disagree in emphasis: one says these settings do "effectively nothing", the other offers them as cheap insurance. Both agree on the substance. The bot already disables Nagle's algorithm on the game socket and writes one packet per call, the connection is a thin stream of tiny packets, and congestion control (BBR), queue disciplines, TCP Fast Open and buffer sizes do nothing for it. The only real gain is after a lost packet, where Linux waits at least 200 ms before resending by default. Expect no visible change on a normal purchase from anything in this section; none of it has been measured on this bot.

```
# /etc/sysctl.d/90-baf-latency.conf   (apply with: sysctl --system)

# The one line with a real effect, and only after packet loss: on a
# sparse connection, repeated resends stop doubling their wait.
net.ipv4.tcp_thin_linear_timeouts = 1

# Harmless, and no measurable effect expected for this bot:
net.ipv4.tcp_slow_start_after_idle = 0   # matters for bulk transfers after a pause, not 10-byte clicks
net.ipv4.tcp_autocorking = 0             # the bot already sends each packet at once (TCP_NODELAY)
net.ipv4.tcp_mtu_probing = 1             # only helps on a path that silently drops large packets
```

Optional and experimental. Skip these unless your measurements show lost packets on the route to Hypixel:

```
# Run as root. Replace <gw> and eth0 with your gateway and interface.
# The route is lost at reboot unless you add it to your network config.

# Acknowledge Hypixel's packets at once. Benefit unknown.
ip route add 172.65.197.160/32 via <gw> dev eth0 quickack 1

# Resend a lost packet after 50 ms instead of 200 ms, for this one address only.
ip route change 172.65.197.160/32 via <gw> dev eth0 quickack 1 rto_min 50ms
```

A 50 ms resend floor can fire before the other side's delayed acknowledgement (40 to 200 ms) arrives and send a harmless duplicate, which is why it belongs on the one route and not on the whole machine. Kernel 6.11 and newer also have a machine-wide `net.ipv4.tcp_rto_min_us`; prefer the route. Settings you may see recommended elsewhere that do nothing here or do harm: BBR, `fq`/`cake` queue disciplines, TCP Fast Open, bigger socket buffers, `tcp_low_latency` (a no-op since kernel 4.14) and `tcp_tw_recycle` (removed from Linux in 4.12 because it broke connections).

Sources: [kernel ip-sysctl](https://docs.kernel.org/networking/ip-sysctl.html), [tcp(7)](https://man7.org/linux/man-pages/man7/tcp.7.html), [ip-route(8)](https://man7.org/linux/man-pages/man8/ip-route.8.html), [Cloudflare on Nagle](https://blog.cloudflare.com/reducing-double-spend-latency-from-40-ms-to-less-than-1-ms-on-privacy-proxy). The address can change, so check what `mc.hypixel.net` resolves to before adding the route.

### 5.5 Host tuning

1. Watch CPU steal (time the host gives your CPU to other customers) with `vmstat 1`, the `st` column. If it is regularly above 1 to 2%, change plan or provider; nothing inside the VPS fixes it.
2. Use 2 vCPUs. That fixes more than priorities do, because a release build or the web panel can then never starve the bot.
3. Keep the bot out of swap and turn transparent huge pages off (`echo never > /sys/kernel/mm/transparent_hugepage/enabled`). With 4 GB of RAM or more, `swapoff -a` is fine. On a 1 to 2 GB VPS keep the swap file and set `vm.swappiness=10` instead: the release build needs a lot of memory and can be killed without swap.
4. Optional: `tuned-adm profile network-latency` if the distribution ships tuned. Inside a virtual machine most of it does nothing; what it does do is turn huge pages off and lower swappiness.
5. Run nothing else on the box. The repository's own control script builds with `nice -n 19 ionice -c3` (`tools/server/baf-ctl:218`), which is right.
6. Run chrony (time sync). Clock accuracy only matters for bed flips that carry Coflnet's `purchaseAt` time, which the code comments say is rare; the usual fallback reads the bed's own countdown in whole seconds, and that one-second rounding is the bigger error.
7. In `tools/server/baf.service`, `RestartSec` of 5 to 10 instead of 30 shortens downtime after a crash. Keep the existing start limit (5 starts per 600 s) so a crash loop cannot hammer the Hypixel login. Do not use real-time scheduling (`chrt`, `CPUSchedulingPolicy=fifo`): with the busy-spin above it can freeze a 1-vCPU machine.
8. CPU governor, IRQ pinning and offload settings are pointless inside a virtual machine.
9. Security, not speed: `tools/server/baf-panel-firewall` only covers IPv4 for the panel port 8080. Add the IPv6 rule.

### 5.6 App and build changes

| Change | Where | Saving |
|---|---|---|
| Remove the busy-spin without an await in the command wait loop, and audit which commands may be interrupted by a buy | `src/main.rs:4907-4951`; 44 of 49 enqueue sites are non-interruptible; `src/state/command_queue.rs:204-209`; `src/main.rs:397-411` | ms to seconds on 1 vCPU during bursts. High risk if done carelessly, because interrupting a half-finished GUI flow can leave a window open |
| Confirm click from the packet observer in non-skip mode, keeping the exactly-one-confirm-click rule | `src/bot/client.rs:3472-3601`, `src/bot/client.rs:4374-4398`, invariant at `4383-4394` | Low ms |
| Skip the 150 ms close delay when the next command is a buy, behind a flag | `src/bot/client.rs:3372-3380`, `src/bot/client.rs:149`; warning at `src/main.rs:4898-4905` | Up to 150 ms; unconfirmed |
| Game loop tick at 1 ms or woken by events | `deps/azalea-client/src/client.rs:176-200` | About 1 ms |
| Defer JSON and panel rebuilds while purchasing | `src/bot/client.rs:2822`, `3055`, `3062` | Sub-ms, fewer stalls on 1 vCPU |
| Websocket liveness: ping, read timeout, first reconnect immediately | `src/websocket/client.rs:299-330` | Availability |
| Small clean-ups: parse the flip once, log after the click, one ECS lock per click instead of three, one buffer for buy plus skip click, `disable_nagle = true` on the Coflnet socket, no Debug print of the flip | `src/websocket/client.rs:102-108`, `205-206`, `517-522`; `src/bot/client.rs:3510`, `3576`, `8274-8352`, `3527` | Microseconds |
| Build: `target-cpu=x86-64-v3`, mimalloc, profile-guided optimisation | Cargo profile (already `opt-level=3`, LTO, one codegen unit) | Microseconds. Never set `panic=abort`: the bot relies on catching panics |

Do not re-add an always-on Hypixel ping; it was removed on purpose in commit `410fed8`.

### 5.7 What to measure

The bot's "reaction time" stops when the click is handed to a channel, not when it reaches the socket, so it understates the real figure.

| Measurement | How |
|---|---|
| Real round trip to Hypixel | Minecraft status ping or in-play ping, not ICMP |
| Flip receipt to socket write | Timestamp at the write in `deps/azalea-client/src/plugins/connection.rs:485`, against `received_at` at `src/websocket/client.rs:443` |
| Per-buy timeline | One log line per purchase: received, dequeued, `/viewauction` written, window seen, buy click written, confirm seen, confirm click written, result |
| Queue wait and its cause | Time between enqueue and start, plus the command that was running |
| Game loop frame gaps and lock waits | Histogram; lock waits at `src/bot/client.rs:8002` and `8323` |
| Coflnet round trip and which socket wins | `/cofl ping`; multisocket win counts at `src/main.rs:926-976` |
| Tick wait | Command-to-window time minus ping |
| Outcome | Win rate per finder and profit band, from the ledger |
| Fairness delay | `/cofl delay` logged over time |

## 6. The BAFFING optimisation prompt

Paste everything inside the block into an AI coding agent that has the repository checked out.

```text
You are working on BAFFING, a Rust bot in this repository (package frikadellen_baf v3.0.0, a fork of Frikadellen BAF). It connects to Hypixel Skyblock with a patched azalea client (deps/azalea-client), receives flip recommendations from Coflnet over a websocket, buys the auctions, relists them, and places bazaar orders. It runs unattended on a Linux VPS. Line numbers below are from commit 537ffcb; the code may have moved, so confirm each location before you edit it.

GOAL
Two outcomes, in this order of importance:
1. More realised profit per hour: coins actually received from sales minus coins spent, per hour of runtime. Today the bot only records a theoretical profit at purchase time, so the first step is to make the real number measurable.
2. A lower delay from a flip arriving to the purchase packets leaving the socket, and less time during which the bot cannot buy at all.

Background that explains the priorities. The bot has no flip selection of its own; it buys whatever Coflnet sends (src/main.rs:3266-3394). With an idle queue the hot path is already microseconds long. The milliseconds and seconds are lost in three places: waiting behind non-interruptible commands such as listing an item (about 4 to 5 s of fixed sleeps in src/bot/client.rs:5266-5618), a busy-spin without an await in the command wait loop (src/main.rs:4907-4951) that starves the websocket reader on a one-core VPS, and the round trips to the server. The server is assumed to act on 50 ms ticks (not confirmed for Hypixel), so a saving of x ms helps with probability about x/50; microsecond work is low value. Please do not spend the effort on compiler flags or allocators before the items below. None of these delays has been measured on the live bot; they come from reading the code, which is why group A comes first.

WHERE THINGS ARE
- src/main.rs: event loop (3234), AH flip intake (3266-3394), bazaar intake (3395-3589), command processing and wait loop (4599-4993), post-purchase handling (2215-2565), sold handling (2566-2715), relisting (4140-4329).
- src/bot/client.rs: purchase flow (3372-3601 fast path, 3945-4373 fallback, 4374-4430 confirm), bed timing (4035-4293), selling GUI (5266-5618), bazaar placement (4432-4753), order management (5651-5654, 6169-6235, 6478-6548, 7724-7759), raw click (8274-8352), raw chat command (7991-8012).
- src/websocket/client.rs: Coflnet connection, parsing (102-108, 441-694; the receive timestamp received_at is taken at 443), reconnect (299-330).
- src/state/command_queue.rs: queue, priorities (87-98), size limit of 5 (16; purchases are exempt from it and never expire), critical check (204-209).
- src/types.rs:5-49: the Flip struct. src/app/util.rs:12-20: fee model.
- src/config/types.rs: all settings (55-508) and defaults (518-646). src/config/loader.rs:38-89 loads the config and writes it back on every load.
- src/state/flip_diag.rs, src/state/reaction_timing.rs, src/state/earnings.rs, src/bazaar_tracker.rs: existing diagnostics and accounting.
- deps/azalea-client/src/client.rs:176-200: the game loop (300 Hz). deps/azalea-client/src/plugins/connection.rs:480-492: the socket write task; 116-227: the reader.
- tools/server/: systemd unit and control scripts. tools/flip-scan/bazaar_scan.py: market scanner.
- Research notes with the full reasoning: research_notes/Hypixel Skyblock flipping guide/ (baffing_flip_logic.md, baffing_latency_path.md, vps_network_latency.md) and the report reports/Hypixel Skyblock flipping guide.md. Read the two baffing_ notes before starting.

WORK ITEMS, IN PRIORITY ORDER
Do them in this order, because the later ones cannot be judged without the measurements from the first group. Stop and report if an item turns out to be larger or riskier than described.

A. Measurement first
A1. Per-flip ledger keyed by auction UUID, written to a local file: time received, finder, price, target, time queued, time dequeued, each packet write time, outcome (bought, lost race, could not afford, timeout, other, with the chat reason), time listed, list price, time sold, coins received. The current tracker is keyed by item name (src/main.rs:3387-3393) and collides when two flips share a name. Failure paths to cover: src/bot/client/item_text.rs:896-904, src/bot/client.rs:2178-2215, src/bot/client.rs:4331-4370 (the item shown in slot 31 when the auction is already gone or unaffordable), src/main.rs:4880-4891. The chat line for a sale carries only the item name, so match a sale to its purchase through the listing record, not the name alone.
A2. Timestamps at the real socket write (deps/azalea-client/src/plugins/connection.rs:485), measured from received_at, because the existing reaction metric ends when the click is pushed to a channel. Emit one timeline line per purchase.
A3. Queue wait per command and which command caused it; a frame-gap histogram for the game loop; lock wait at src/bot/client.rs:8002 and 8323.
A4. A summary the owner can read: win rate, realised profit per hour, median and 95th percentile of receive-to-write, by finder and by profit band.
A5. Extract the intake and scheduling decisions (src/main.rs:3266-3589, 4599-4993) into pure functions and add a replay test that feeds recorded messages through them. This is what makes the rest testable without a server.

B. Availability and delay
B1. Replace the busy-spin at src/main.rs:4907-4951 with an awaited wait so the websocket task can run. Keep the semantics of critical_queued() and rest_unless_critical (src/main.rs:397-411).
B2. Review the 44 non-interruptible enqueue sites and decide, one at a time, which can safely yield to a purchase. A GUI flow that is interrupted halfway can leave a window open, so only change the ones you can show are safe, and add a test for each.
B3. Make the fixed sleeps in listing and claiming configurable (src/bot/client.rs:5272, 5609, 4908, 4999, 5016, 5078) with the current values as defaults. Do not shorten the defaults; the owner will try shorter values once the ledger shows the effect.
B4. In non-skip mode, send the confirm click from the packet observer instead of the slower event pipeline (src/bot/client.rs:3472-3601, 4374-4398). The rule that exactly one confirm click is sent (4383-4394) must hold.
B5. Among queued purchases, take the one with the highest expected profit first instead of the oldest, and add an option (off by default) to drop a purchase older than a set age, with bed flips exempt (src/state/command_queue.rs:87-98). Pick the suggested age from the ledger's lost-race data and state it; do not guess one.
B6. Websocket liveness: ping, read timeout, and an immediate first reconnect before the existing 5 s to 60 s backoff (src/websocket/client.rs:299-330).
B7. Local adaptive bed lead from the bot's own measured ping (src/bot/client.rs:4082-4089, src/hypixel_ping.rs:39-73), so it no longer depends on the remote backend (src/backend/mod.rs:454-466). Do not add an always-on ping; that was removed on purpose in commit 410fed8.
B8. Game loop at 1 ms or event-driven (deps/azalea-client/src/client.rs:176-200), only if A3 shows the frame wait matters. Expected gain is about 1 ms.
B9. Do not rebuild JSON or web-panel state while a purchase is in flight (src/bot/client.rs:2822, 3055, 3062); defer it until the purchase ends.
B10. Small clean-ups if cheap (microseconds each, do them last): parse each flip once (src/websocket/client.rs:102-108, 517-522), log after the click rather than before (src/bot/client.rs:3510, 3576), take the ECS lock once per click (8274-8352), set disable_nagle on the Coflnet socket (src/websocket/client.rs:205-206).

C. Profit
C1. Fee model: src/app/util.rs:12-20 has the listing fee only. Add the claim tax: 1% on sales above 1M, reduced so that the proceeds never fall below 1M. Coflnet's own all-in figures are 2%, 3% and 3.5% for sales under 10M, 10M to 100M and above 100M; check the result against them.
C2. Do not drop SellToAuction when the AH is full (src/main.rs:4694-4706, 4859-4871); keep it pending and retry after a claim.
C3. Parse vol, tag and seller into the Flip struct (src/types.rs:5-49) and record them in the ledger.
C4. Optional local guard rails before a purchase: minimum profit, maximum cost, maximum share of purse (get_purse at src/bot/client.rs:1114-1132 exists and is unused), minimum volume. All off by default.
C5. Bazaar, each part behind its own option: when the inventory is full the bot presses Sell Inventory Now at most once per 90 s (src/main.rs:4617-4618, 4799-4817), which sells bazaar stock at the bid; offer a sell-offer alternative with a configurable fallback; detect undercut orders and re-price within a daily budget (src/bot/client.rs:7724-7759); stop cancelling partly filled buy orders behind a flag (6169-6235); collect several orders per Manage Orders visit (5651-5654, 6478-6491); FIFO cost basis (src/bazaar_tracker.rs:345-352).
C6. Unsold and loss-making items: read the current policy, which skips a relist that would lose money (src/main.rs:4204-4244), and add an option, off by default, for what to do with an item that has not sold after a set time (relist lower by a set percentage, or hold). Report from the ledger how often this happens before proposing defaults.
C7. Either enforce BAF_MAX_GAIN_PER_HOUR or remove it (src/state/earnings.rs:55-59), and delete the dead FlipHandler (src/handlers/flip_handler.rs) once nothing refers to it.

WHAT MAY CHANGE ON THE WIRE
The server sees packets, and unusual packets or timing are what get an account banned. So:
- The contents and the order of the packets in every GUI flow stay exactly as they are today.
- Sending the same packet sooner because the bot was less busy (B1, B4, B8 to B10) is fine.
- Two changes remove a deliberate wait and therefore need a config option that defaults to today's behaviour: the shorter sleeps from B3, and skipping the 150 ms window-close delay before a purchase (src/bot/client.rs:149, 3372-3380). The comment at src/main.rs:4898-4905 explains why that delay exists, and it is not confirmed that the server accepts the faster sequence.
- Do not change the defaults of skip, bedtiming or bed_pre_click_ms.

HOW TO MEASURE
Before changing behaviour, land group A and record a baseline. The bot cannot be run against the live server from a development machine, so use two kinds of evidence and label which is which:
- Offline: unit tests, the replay harness from A5, and a micro-benchmark of receive-to-socket-write with a mock connection.
- Live: the ledger and timeline lines from the owner's own runs. If you have no live data, say so plainly; do not estimate a win rate.
For every item report the same numbers before and after: receive-to-write median and 95th percentile, queue wait median and 95th percentile, seconds per listing, and where live data exists, win rate and realised profit per hour.

CONSTRAINTS
- Behaviour must stay correct. A wrong click can buy the wrong item or list at the wrong price with real coins, so prefer a smaller safe change to a larger clever one.
- All existing tests keep passing. Run cargo check and cargo test after every commit, and cargo build --release after each group (the release build uses full LTO and is slow). CI also runs cargo fmt --all -- --check and clippy. The toolchain is pinned in the repository, and azalea is a git dependency, so the first build needs network access; if it cannot be fetched, say so and stop.
- Small commits, one item each, with a message that says what changed and why, so each can be reviewed and reverted alone.
- Anything risky gets a config option with a default equal to current behaviour. Add new options to src/config/types.rs with a default function; remember the loader rewrites the file.
- Do not read, print, commit or change secrets, tokens, session files or the owner's config.toml. Do not change the Coflnet or backend URLs, the client version string, or the referral id.
- Do not set panic=abort; the bot relies on catching panics.
- Do not re-add an always-on ping to Hypixel; commit 410fed8 removed it on purpose.
- Do not add network calls to new third parties.

DONE MEANS
Group A is committed and produces the ledger file and the summary. Each B and C item is either committed with tests and before/after numbers, or listed as skipped with the reason. cargo test, cargo fmt --all -- --check, clippy and cargo build --release pass on the final commit. Work on a branch; do not push or deploy unless the owner asks.

FINAL REPORT
A table with one row per work item: status, commit, config option added and its default, the measured before and after numbers and whether they are offline or live. Then a short list of what you could not verify, and the settings you recommend the owner try first.
```

## 7. Risks and rules

**The rules.** Hypixel's SkyBlock rules prohibit macros and automation, and the allowed-modifications policy bars anything that plays for you ([SkyBlock Rules](https://support.hypixel.net/hc/en-us/articles/4508088842898-Hypixel-SkyBlock-Rules), [Allowed Modifications](https://support.hypixel.net/hc/en-us/articles/6472550754962-Hypixel-Allowed-Modifications), [Server Rules](https://support.hypixel.net/hc/en-us/articles/4427624493330-Hypixel-Server-Rules)). BAFFING is a macro. Punishment is a ban, and SkyBlock profiles can be wiped. The upstream projects say the same: the original auto-flipper README answers "Is this bannable" with "Yes" ([README](https://github.com/Hannesimo/auto-flipper/blob/main/README.md)), and the Frikadellen BAF README says "using it may result in a ban" ([README](https://github.com/TreXito/frikadellen-baf-121/blob/main/README.md)).

**What the notes found on enforcement.** No confirmed, dated ban wave for auction macros was found. Coflnet's guide says macro users are banned "every few months", typically "within 1 to 2 months", and gives 20 to 40% banned after 3 to 6 months ([automating flips](https://sky.coflnet.com/guides/automating-flips)). Those are a vendor's unsourced figures and Coflnet has an interest either way, so treat them as anecdote. Faster and less human behaviour (`skip`, shorter delays, 24-hour uptime) plausibly raises the risk; nobody has published numbers.

**Market risks.**

- Coflnet's target price can be stale or manipulated; a "flip" can be a planted listing.
- AH items can sit for days, and each relist pays the listing fee again.
- Bazaar prices can fall 20 to 50% while you hold stock; forged, Kat and event positions are exposed for days.
- Mayor Derpy quadruples bazaar and AH claim taxes; update patches change recipes and prices overnight (three did in late 2026).
- Every coins/hour figure in part 3 is an estimate from one snapshot.
- The bot talks to third parties by default (Coflnet, the auctionflipper.bz backend, a webhook relay) and the backend can send it commands.

## 8. Sources

**Project files**

- `/home/user/BAFFING/research_notes/Hypixel Skyblock flipping guide/` : `bazaar_flipping.md`, `auction_flipping.md`, `other_flip_types.md`, `live_market_snapshot.md` (all tables, 1,122 lines), `baffing_flip_logic.md`, `baffing_latency_path.md`, `vps_network_latency.md`
- `/home/user/BAFFING/tools/flip-scan/bazaar_scan.py`

**Hypixel**

- [Bazaar API](https://api.hypixel.net/v2/skyblock/bazaar), [Auctions API](https://api.hypixel.net/v2/skyblock/auctions), [Items resource](https://api.hypixel.net/v2/resources/skyblock/items)
- [SkyBlock Rules](https://support.hypixel.net/hc/en-us/articles/4508088842898-Hypixel-SkyBlock-Rules), [Allowed Modifications](https://support.hypixel.net/hc/en-us/articles/6472550754962-Hypixel-Allowed-Modifications), [Server Rules](https://support.hypixel.net/hc/en-us/articles/4427624493330-Hypixel-Server-Rules)
- Forum: [patch 0.20.4](https://hypixel.net/threads/5713272), [Derpy](https://hypixel.net/threads/5692280), [route write-up](https://hypixel.net/threads/how-i-found-the-fastest-route-across-the-internet-to-sweat-in-block-games.6156385), [flip guide](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536)

**Wiki** (the official wiki closed in July 2026; this is the community one)

- [Bazaar](https://hypixelskyblock.minecraft.wiki/w/Bazaar), [Auction House](https://hypixelskyblock.minecraft.wiki/w/Auction_House), [Account and Profile Upgrades](https://hypixelskyblock.minecraft.wiki/w/Account_%26_Profile_Upgrades), [Shop](https://hypixelskyblock.minecraft.wiki/w/Shop), [The Forge](https://hypixelskyblock.minecraft.wiki/w/The_Forge), [Kat](https://hypixelskyblock.minecraft.wiki/w/Kat), [Bits](https://hypixelskyblock.minecraft.wiki/w/Bits), [Fusion Machine](https://hypixelskyblock.minecraft.wiki/w/Fusion_Machine), [Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor), [Dark Auction](https://hypixelskyblock.minecraft.wiki/w/Dark_Auction), [Bazaar Flipping tutorial](https://hypixelskyblock.minecraft.wiki/w/Tutorials/Bazaar_Flipping), [changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17), [changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8)

**Coflnet**

- [Premium](https://sky.coflnet.com/wiki/premium), [flip finders](https://sky.coflnet.com/wiki/flip-finders), [settings](https://sky.coflnet.com/wiki/settings), [filters](https://sky.coflnet.com/wiki/filters), [mod commands](https://sky.coflnet.com/wiki/mod-commands), [flipper](https://sky.coflnet.com/wiki/flipper)
- Guides: [automating flips](https://sky.coflnet.com/guides/automating-flips), [taxes and losses](https://sky.coflnet.com/guides/avoid-taxes-and-losses), [bazaar flipping](https://sky.coflnet.com/guides/how-to-make-money-with-bazaar-flipping), [largest margins](https://sky.coflnet.com/guides/largest-bazaar-margins), [Kat flips](https://sky.coflnet.com/guides/kat-flips), [NPC flipping](https://sky.coflnet.com/guides/npc-flipping-guide)
- Live lists: [bazaar](https://sky.coflnet.com/bazaar), [crafts](https://sky.coflnet.com/crafts), [forge](https://sky.coflnet.com/forge), [Kat](https://sky.coflnet.com/kat), [fusion](https://sky.coflnet.com/fusion), [books](https://sky.coflnet.com/bookFlips), [NPC](https://sky.coflnet.com/npc)
- Source code: [SkyModCommands](https://github.com/Coflnet/SkyModCommands), [SkyFlipTracker](https://github.com/Coflnet/SkyFlipTracker), [SkySniper](https://github.com/Coflnet/SkySniper)

**Other**

- [Upstream BAF README](https://github.com/TreXito/frikadellen-baf-121/blob/main/README.md), [auto-flipper README](https://github.com/Hannesimo/auto-flipper/blob/main/README.md), [NEU-REPO](https://github.com/NotEnoughUpdates/NotEnoughUpdates-REPO)
- [FlipperX bazaar guide](https://flipperx.digital/bzguide), [NotEnoughCoins guide](https://notenoughcoins.pages.dev/guides/bazaar-flipping-guide-2026), Reddit [day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/) and [day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/)
- Networking: [kernel ip-sysctl](https://docs.kernel.org/networking/ip-sysctl.html), [tcp(7)](https://man7.org/linux/man-pages/man7/tcp.7.html), [ip-route(8)](https://man7.org/linux/man-pages/man8/ip-route.8.html), [Cloudflare on Nagle](https://blog.cloudflare.com/reducing-double-spend-latency-from-40-ms-to-less-than-1-ms-on-privacy-proxy), [spark tick loop](https://spark.lucko.me/docs/guides/The-tick-loop)
