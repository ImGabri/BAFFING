<div align="center">

# Frikadellen BAF

### Bazaar & Auction Flipper for Hypixel Skyblock

A high-performance, Rust-powered macro that automates auction house sniping, bazaar trading, and inventory management on Hypixel Skyblock.

[![Discord](https://img.shields.io/badge/Discord-Join%20Server-5865F2?logo=discord&logoColor=white)](https://discord.gg/42DvX6T9jh)
[![Website](https://img.shields.io/badge/Website-auctionflipper.bz-blue)](https://auctionflipper.bz)
[![Releases](https://img.shields.io/github/v/release/TreXito/frikadellen-baf-121?label=Latest%20Release)](../../releases/latest)
[![License](https://img.shields.io/badge/License-AGPLv3-green)](#license)

</div>

---

> **⚠️ Use at your own risk.** This is a macro — using it may result in a ban. If you do get banned, please share your logs in the [Discord server](https://discord.gg/42DvX6T9jh) so we can improve detection evasion.

> **Compatibility:** Minecraft Java Edition **26.3** (protocol **777**), using Azalea **0.16.0+mc26.3**. The exact corrected Azalea revision is pinned in `Cargo.toml` because this Minecraft version has not been published to crates.io.

---

## Table of Contents

- [Features](#features)
- [Installation](#installation)
- [Quick Start — Your First Run](#quick-start--your-first-run)
- [Web Control Panel](#web-control-panel)
- [Discord Webhooks](#discord-webhooks)
- [Discord Integration (central backend)](#discord-integration-central-backend)
- [Multi-Account Support](#multi-account-support)
- [Humanization / Rest Breaks](#humanization--rest-breaks)
- [Stealth Session Pacing](#stealth-session-pacing)
- [Proxy Support](#proxy-support)
- [Configuration Reference](#configuration-reference)
- [Troubleshooting](#troubleshooting)
- [Building from Source](#building-from-source)
- [License](#license)

---

## Features

### ⚡ Fast Auction House Buying
Snipes BIN (Buy It Now) auctions in sub-second time. The bot runs on a patched engine at 300 FPS for ~1.65 ms packet detection latency, making purchases before most other players can react. It reacts to confirmed window state (never clicking a slot or window that isn't there) so each action stays within a server tick. Optional **skip** mode (`skip = true`, alias `fastbuy`) pre-clicks the Confirm Purchase button in the same packet burst as the buy click for even faster execution.

AH buys always come first. When Coflnet announces the next flip burst (about 10 seconds ahead), no new bazaar work starts; a bazaar order in progress is finished (8 seconds at most) and Manage Orders stops at a safe point, so the bot is free when the flips arrive. Only an AH buy interrupts a bazaar order, and it does so at once. Bazaar resumes once the burst is over.

**Free for the next flip sooner.**
- A window a flow left open is closed while the bot idles, about half a second after the flow ends. The next buy then doesn't have to close it first, which used to cost it 150 ms on about 1 in 20 buys.
- Every command still goes out at least one server tick (50 ms) after the bot's last window close.
- `/tip` and plain chat count as done 75 ms after they were sent, instead of 250 ms, while a buy is waiting.
- A claim whose auction window doesn't open within 5 seconds gives way and is retried later, instead of blocking buys for up to a minute. So does a claim Hypixel answers with "This auction has expired!", "wasn't found" or "can't use this when the server is about to restart".
- Listings and claims (several seconds of GUI a buy can't interrupt) also wait out the 5 seconds after any AH flip, since flips come in clusters, and the 30 seconds after Coflnet's countdown even with bazaar flipping off. A listing (7.5-9 s, never cut off) also doesn't start in the last 9 seconds before the next countdown.
- Every kind of Manage Orders visit (the collect pass, the login cleanup's targeted cancels) gives way to a buy, but never between an order click (or its `/bz`) and the window that click opens: the buy waits for that window, at most 0.5 s.
- Queued buys run most profitable first.
- A buy may take 10 seconds plus the time left until its bed lifts (up to 25 seconds more), so a bed flip far ahead is no longer given up before it can be bought.
- An auction cancel is done when Hypixel confirms it in chat, not 2 seconds later.
- In Limbo, and in the lobby Hypixel puts the bot in when a warp times out, only the way back (`/lobby`, `/play sb`, `/is`) goes out; other commands are dropped until the SkyBlock sidebar is back. After a server reboot the bot waits about 10 seconds before its first `/is` (sent earlier it times out) and goes through the lobby 20 seconds after one that failed.
- After a login the startup work begins once the sidebar shows SkyBlock (about 7 seconds after spawn), not after a 45-second timeout; the timeout stays as a fallback.
- A Coflnet connection that drops after being up for a minute or more retries after about 1 second instead of 5; later retries wait 3, 6, 12 ... 60 seconds. One that goes silent is pinged after 65 seconds and replaced 25 seconds later if nothing comes back.
- Coflnet's redirect to a regional host is also followed when it arrived during a rest break. A regional host that can't be reached or turns the bot away is dropped for the configured one and left alone for 30 minutes. The redirect is never written to the config.
- Coflnet sometimes sends the bot's own auctions as flips. They are recognised by the seller's UUID and skipped.
- An internal error (panic) in one command drops that command only. Three within 10 minutes, or one in the command queue itself, end the process so the service starts it again, never sooner than 10 minutes after the last start.

**Coflnet challenge flips.** Now and then Coflnet sends a flip that is overvalued on purpose and corrects it about 10 seconds later. The bot doesn't buy a flip that was corrected. If one was already bought, its listing is capped at the corrected price, and a warning shows in chat. Listings of freshly bought items wait until 12 seconds after the flip arrived, usually about 5 seconds more than before, so a correction can still come in. Buys are not held up by this.

### 💰 Automatic Selling & Relisting
When your inventory is full the bot enters selling mode — it lists items to the auction house, claims sold auctions, and relist items automatically. An idle failsafe triggers every 30 minutes if no auctions have been listed, forcing a sell cycle so nothing sits idle.

**Originally unprofitable flips are listed too.** When Coflnet's target for a bought flip no longer covers the buy price and fees, the item used to stay unlisted in the inventory. It is now listed at Coflnet's price, but never more than 5% under the buy price after the listing fee and claim tax, unless it crashed (e.g. after an update); then it goes up at Coflnet's price so it can still sell. Crashed means the lowest comparable BIN (same rarity, stars, pet level and skin) is more than 20% under the buy price. The price is still Coflnet's, which counts this item's enchants and upgrades, so a cheap bare copy doesn't drag it down. The same 5% cap covers flips whose price fell after the buy, when the bot has one single copy of the item (with several, the recorded buy price may be another copy's).

**Only the intended item is listed.** Before the click, the bot looks the item up by its uuid (items without one: by exact name) and lists it from wherever it lies in the inventory. If it isn't there, the log says `[Auction] NOT LISTING` and nothing is clicked. Before, the bot listed whatever was in the slot Coflnet had named, and once a 29M helmet went up at another item's 47M.

**Panel listings go before Coflnet's.** After a cancel or a listing in the web panel (or by a script using its API), Coflnet's own listing of the same item waits 90 seconds, then goes up if the item is still in the inventory.

**A claimed flip is listed soon.** If Coflnet hasn't asked to list a claimed item after 15 seconds, the bot uploads the inventory and asks for `/cofl sellinventory` once. Otherwise the next inventory read could be 3-7 minutes away.

**New items** (first recorded sale at most `new_item_max_age_days` ago, 30 by default) are listed `new_item_lbin_undercut_percent` (5%) under the current lowest BIN from other sellers, instead of at Coflnet's median-based price. Prices of fresh items fall for weeks as players unlock them, so the median runs ahead of what anyone pays. The price never goes below what the bot paid plus the listing fee and claim tax. Levelled pets and starred items keep Coflnet's price, because their lowest BIN is usually a cheaper variant. The data comes from Coflnet's public API; if a lookup fails, Coflnet's price is used.

**Not under the market** (`comparable_lbin_pricing`). Coflnet prices from median sales, which lag a rising market: 12% of listings were bought within 5 minutes (2026-12-15 to 21). Before every other listing the bot looks up the cheapest BIN of the same item from other sellers (same tag, rarity, stars, pet level and pet skin). If that is above Coflnet's price, the item goes up 1% under it, but never more than 10% above Coflnet's price. Coflnet's price is never lowered. Stacks, master-starred items, enchanted books, potions, runes and Midas weapons keep Coflnet's price.

**Checked against recent sales** (`sold_median_pricing`). The lowest BIN is often one odd listing, so the bot also reads the last 72 hours of sales of the same item (same tag, rarity, stars, pet level and pet skin). It takes the lower of the medians of the last 15 and the last 5 sales, needs at least 4, and lists at 2% under that when it is at least 7% above Coflnet's price and above the price from the previous rule, at most 20% above Coflnet's price and always under 100M. A sale whose costly upgrades (ultimate enchant, recombobulator, flawless gems, scrolls, skins and so on) clearly beat this item's can lower the median but never raise it. Dyes are all the same, so one that Coflnet prices more than 10% above the median goes up 2% under the median at once (or 1% under the lowest BIN when that is higher, up to 1.1x the median), but never below the 5% loss floor unless the item crashed; without a known buy price it stays at Coflnet's price. Items from 100M up, stacks, master-starred items and the mixed kinds above are left alone, as are new items, panel listings and flips that were unprofitable from the start. One request per listing at most (3-second limit, reused for 5 minutes); if it fails, the price stays as it was.

**No impossible prices** (`src/listing_guard.rs`, no setting). Nothing is listed above 1.5B. From 20M on, a price over 3 times what the good cost or was expected to bring (the AH ledger knows both) is refused as well; a stack counts as a whole, crafted goods and goods the ledger doesn't know are exempt. The good stays in the inventory, with one warning in the log and the chat per 15 minutes; when it was Coflnet's price, Coflnet doesn't get to see the good for 30 minutes, because it would ask for it again and again before the others. Nor is another auction cancelled for such a good (`ah_slot_swap_flip_profit`). Reason: 15 Golemhearts worth 4M went up for 69M, 937M and 12.7B, because the price of the stack was taken for the price of one piece; that cost 341M in listing fees.

**Slot swaps when the AH is full** (`ah_slot_swap_flip_profit`, 5M). The AH was full 59–89% of online time, and fresh flips waited for a slot while old relists held them. When a fresh flip (never listed since its buy, estimated profit at least 5M and at least twice the extra listing fee) can't be listed because all slots are taken, the bot cancels the worst listing and lists the flip in its place. The worst listing is one that went up 3+ times since its buy, sits at the 5% loss floor, or is a rune, accessory or armor piece unsold for 12 hours; listings under 2 hours old are kept. The cancelled item goes back to the inventory and is listed again by the normal flow. At most one swap every 5 minutes, only when the bot is idle with nothing queued, and never in the AH flip window.

**Claims follow sales.** The bot opens the AH to claim when Hypixel announces a sale ("[Auction] X bought …"), when Coflnet says something is collectable, when one of its listings has passed its end time, and again if an announced sale wasn't collected within 3 minutes (up to 3 times). The blind sweep runs about every 45 minutes instead of every 5, and the login sweep is unchanged. Before, 973 of 1,015 claim visits found nothing.

**Stacks.** Coflnet doesn't say whether its price for a stack is for all of it or for each piece. The bot takes the reading that is closer to what the stack cost or was expected to bring, and without a known purchase the price for all of it, as all three it named so far were (15 Golemhearts twice, 24 Berberis Bunches). A stack goes up at 5% loss at most, like a single item. For a new item the lowest BIN counts per piece, unless that makes an impossible price for the stack. In the panel and for the finder the price is for the count sent with it.

**Listing duration.** Listings run 48 hours by default (`auction_duration_hours`, also sent to Coflnet as `/cofl set listhours`). The 2-day duration fee is about 850 coins more than 24 hours, while every expiry means a new 1–2.5% listing fee when the item goes up again. Goods priced from 40M up, and goods from 2M that are already at the 5% loss floor, go up for 7 days: that costs about 20,000 coins, while listing them again costs 1–2.5% of the price.

### 📊 Bazaar Trading
Automated bazaar flip macro: places buy/sell orders, monitors fill status, collects filled orders, and cancels stale orders based on their age and value. Partially-filled buy orders are auto-cancelled and items relisted. The bot tracks order history and profit persistently across restarts.

Bazaar runs in the gaps between AH flip bursts and is built not to get stuck:

- **No buying past unclaimed orders.** A new buy order is only placed when the orders window was read in the last 5 minutes, no filled order has been waiting to be claimed for more than 2.5 minutes, at least 10 inventory slots are free and the order is worth at least 250k after sizing (see *Order size* below; a small Coflnet amount on a busy item is sized up first, not skipped).
- **AH flips first, bazaar right after.** (`bazaar_pause_for_ah_flips = false` turns this window off: without Premium+ only a third of the flips come in it.) Bazaar recommendations that arrive during the AH flip window (about 20 seconds after each Coflnet countdown) are held, not dropped: the latest one per item and side. When the window is over and no AH buy is waiting, the ones under 60 seconds old are placed, after every buy check has run again on the prices of that moment. Nothing is placed from the hold while the window is on or a buy is queued. Before, 641 buy and 329 sell recommendations were thrown away in 38.9 online hours. A buy order that an AH purchase cuts off before its confirm screen is held the same way and tried again.
- **Order slots for selling.** Buy orders leave an order slot free for every lot that will need one soon: bought goods without a sell offer, also while their offer is down to go back up at a lower price, and goods collected for later once they are to be sold from their orders. At least 2 slots stay free (`bazaar_sell_reserved_slots`, 0 to 4). Not counted are goods that get no offer now (`bazaar_never_sell_items`, parts of a craft, goods with your own units among them), a small part that waits for the rest of its buy order (it gets the slot of that order), and a lot that has had no offer after 10 minutes with a slot free: it may be gone. A buy order that waited in the queue is dropped when lots that came in meanwhile need the last slots (with 2 or more reserved: only when more than 2 lots wait). The order limit is read from Hypixel's "You reached your maximum of N Bazaar orders!" message, so a Bazaar Flipper upgrade is picked up automatically.
- **Sell offers are cancelled only when that helps.** Every sell offer has its own clock, also when an item has several. After `bazaar_sell_relist_minutes` (30) it goes back up 0.1 under the best offer if somebody is lower, at most 12 times per lot and never under the price floor; one that holds the best price stays. Our own cheaper offer does not count as an undercut. While 4 or fewer order slots are free, the offers of one item go back up together as one lot. Coflnet's "undercut" messages are only logged. Cancelling and relisting at the same price only loses the place in the queue.
- **No pointless clicks.** A sell is skipped when the item is already listed and none is left in the inventory. Manage Orders is only opened when an order filled or the orders were last checked 2.5 minutes ago or more.
- **Humanized clicks.** Every bazaar click waits a short, randomized pause, and a click is abandoned if the window changed in the meantime.
- **An AH buy interrupts cleanly.** It takes over a bazaar order only at a settled point: once an open price or amount sign has been sent and a click has got its window (the wait is at most 4 seconds). Before, a third of the cut-off orders left their sign open and unsent, which a normal client never does.

**Login cleanup.** After every login (end of a rest break or the night), the bot tidies the bazaar before it starts AH flips:

1. Collects every filled order.
2. Cancels sell offers someone has undercut and buy orders someone has outbid. Prices come from Hypixel's public bazaar API at that moment. Orders that still hold the best price stay, and so does a sell offer whose goods would no longer fit into the inventory.
3. Puts the inventory's bazaar items back up as sell offers, one tick under the lowest offer (level with it if that offer is the bot's own). Free order slots go first to the items that would lose most by instaselling.
4. Keeps the rest in the inventory for later sell offers. With `bazaar_instasell_leftovers = true` it instasells them with "Sell Inventory Now" instead.

AH flips are not held back during the cleanup: its clicks give way to every buy, and the cleanup carries on afterwards. Setting `startup_cleanup_huge_flip_profit` above 0 holds back AH flips below that expected profit instead. Coflnet's bazaar recommendations wait until it is done. It ends after 3 minutes at the latest; a typical run takes about a minute. On the logs of Dec 14-21 (64 logins), holding normal flips for the first 2 minutes after login would have cost about 7M a week, against bazaar orders that sat undercut for hours.

**Before each break** the bot reads the orders window once more (at most 25 seconds), collecting fills, so the web panel shows the current orders while it is offline. Bazaar lots still waiting for a sell offer are then offered as far as order slots allow (at most 30 seconds), so they sell during the break.

**At most 6 bazaar stacks in the inventory** (`bazaar_max_inventory_stacks`). While 6 or more inventory slots hold bazaar items the bot bought, it places no new buy orders and puts those stacks up for sale after 2 minutes instead of 10, one every 20 seconds. Sell offers already placed and buy orders already open carry on as normal. Only the bot's own purchases count, from the bazaar ledger (the claim lines in chat): your own items and AH flips that happen to be bazaar products don't, and next to a bought lot only as many slots count as the ledger holds units.

With `bazaar_instasell_leftovers = true`, stacks above the cap are instasold with "Sell Inventory Now" instead. That button sells every bazaar-sellable item in the inventory, not only the counted stacks: on 2026-12-21 it also sold 15 Packmaster Shards bought for 45.1M for 34.5M. That is why it is off by default.

**Leftovers get sell offers, not instasells.** A bazaar stack the bot bought that sits in the inventory for 4 minutes without a sell offer (Coflnet normally recommends the sell within a minute) is offered at the lowest offer − 0.1, one item per minute, while the bot is idle and outside the AH flip window. Items the bot didn't buy are never listed. Neither is an item of which the inventory holds more units than the bot bought: a sell offer takes every unit in the inventory, yours too. Never below the item's floor: break-even after tax while the lot is under 2 hours old, then at most 5% under cost. If the market is below the floor, the offer goes up at the floor and waits there, instead of the stack waiting in the inventory.

**A full inventory costs neither goods nor profit.** Goods that don't fit land in the game's stash; once there is room, the bot fetches them with `/pickupstash` and puts them up for sale (`src/stash.rs`, log lines `[Stash]`). With fewer than 10 free slots a lot gets its sell offer after 45 seconds. "Sell Inventory Now" as a way out of a full inventory comes only after 5 minutes without room, and not at all if a good would go for less than three quarters of its offer price, an enchanted book can't be read or there are no current prices. An undercut sell offer is not taken down while its goods would not fit back. Buy orders for goods that don't stack (potato books, precursor gear, flawless gemstones, enchanted books) are capped to the free slots and to 24 units; the bot learns more such goods from its own inventory and keeps them in `bazaar_unstackable.json`. AH flips go on with a full inventory: what they buy waits in the AH collect bin.

**Sell offers wait for a slot instead of being refused** (`src/bazaar_sell_hold.rs`). While all 21 order slots are taken, sell offers are held back; when a slot frees, the most valuable waiting lot goes first. A lot worth under 5M whose buy order is still filling waits up to 20 minutes for the rest, so it takes one slot and one offer. That wait is skipped when inventory room is short (6 bazaar stacks, or fewer than 10 free slots), in the login cleanup and before a break, where held lots go up as far as slots allow. Log lines start with `[BzHold]`.

**Own picks** (`src/bazaar_picker.rs`, `bazaar_own_picks`). With `"on"` the bot also buys what it finds itself, so it depends less on Coflnet's recommendations. While order slots are free it takes, about once a minute, the product that ranks best and sends it through the same path as a recommendation: every buy rule below and the AH flip window apply, but the amount it picked is never raised. The rank is the expected profit times the chance to fill within 20 minutes (from the units really sold per hour, corrected with 1,037 of the bot's own orders), higher for goods that traded well in the last 2 hours, lower for wide margins (outbid sooner, sold slower) and for what the order takes of the daily bazaar limit. Coflnet's recommendations need no such rank: they come at good moments and make more per slot. No own picks while the last hour of play had more than `bazaar_max_clicks_per_hour` clicks (560, about 460 are normal). Own picks leave the same slots for sell offers as other buys and stop while bazaar goods fill the inventory. With `"log"` it places nothing, but follows each pick against the minute-by-minute market data and logs whether it would have filled and sold. Log lines start with `[BzPicker]`. It starts once an hour of price history is there.

**Daily limit** (`src/bazaar_limit.rs`). Hypixel lets a player trade 15 billion coins a day in the bazaar, counted anew from 0:00 UTC; every order put up counts, also a relist. The bot adds them up (`bazaar_limit.json`, a `[BzLimit]` log line per billion) and buys nothing more from 14 billion on, so it can still sell what it holds. In the last 1.7 hours of play before midnight UTC it keeps less and less back for that, because what is left then expires. How much a coin of that limit counts against an order in the ranking follows the day: nothing while the pace fits into the limit, up to 0.7% of the trade while it would run out before midnight UTC.

**Crashed items are sold anyway.** When the lowest offer on the market (a price under 3 minutes old) has been more than 20% under what the bot paid for 15 minutes, for example after an update made the item worthless, the floor is lifted: the offer goes at the lowest offer − 0.1 like any other, and the log says `[BzPricing] <item> crashed N% under cost — 5% loss limit lifted`. This is the user's override of the 5% rule (2026-12-21). An item that needed this had no exit through Coflnet, so the bot doesn't buy it again for 24 hours (Packmaster Shard was bought 17 times over 4 days and never got a sell recommendation).

**Buy rules** (`src/bazaar_gates.rs`). Each Coflnet buy recommendation is checked against live bazaar prices, refreshed once a minute outside the AH flip window:

- **Margin:** net margin after tax, (lowest offer − 0.1) × (1 − tax) ÷ buy price, must be 2–40%. Wider spreads look manipulated.
- **Liquidity and spikes:** the item must turn over at least 20M an hour, and its price must not be more than 10% above its 24-hour median.
- **Weekly level:** the bot must not pay more than 15% above the item's weekly level (`bazaar_buy_max_over_week_percent`). That is the median of the 7 days before today, each day taken as the median of its highest buy order. The 24-hour median misses an item that has been dear for a whole day. Of 1,197 real buy orders (Dec 22-26) those above the limit made 150k per slot and hour, the others 523k. The bot notes the days itself (`bazaar_price_history.json`); with fewer than 3 of them it skips the check. Parts for a craft and goods collected for later are not checked.
- **Outbid recommendations:** if someone already bids above Coflnet's price, the order joins the top bid (+0.1) instead of queueing behind it.
- **One lot per item:** no new buy while a buy order for the same item is open, or while unsold units are still held, unless the new price is within 2% of what they cost.
- **Skipped items:** weak or volatile items (`bazaar_buy_skip_items`: Refined Tungsten/Umber/Diamond/Mithril, Tungsten and Umber Keys, Summoning Eye, Booster Cookie, Recombobulator, Wet Sponge, Ultimate Wise V), plus attribute shards (product ids `SHARD_*`) and essences. Dragon shards (Power, Apex and Komodo Dragon) are bought like other items, and so are plain items such as Glacite or Prismarine Shard.
- **Expected profit:** order value × the lower of the net margin now and its 24-hour median, at least 250k (`bazaar_min_order_profit`). Smaller orders take one of the 21 order slots for little. While fewer than 6 slots are free it is 500k (`bazaar_min_order_profit_busy`). Without live market data the check is skipped.
- **Order size:** 5% of the item's hourly volume, at least Coflnet's amount, at most 15M and 2 stacks.

  This is the biggest lever in the backtest (2026-12-21, 10 days, 232 items, calibrated against 1,007 real orders). Orders had been about 1.5% of hourly volume, so a whole buy/claim/sell/claim cycle earned 0.1–0.15M. The model went from 2.5M to 6.4M per online hour at 5% / 15M, and to 12M at 10% / 30M, which the bot hasn't validated yet.

**Before a break of 15 minutes or more** the bot also cancels its unfilled buy orders. A buy that fills while the bot is away means the price fell to it, and every losing trade of Dec 17–21 was held across an offline gap. Sell offers stay up and keep filling.

**Night orders** (`src/bazaar_night.rs`, `bazaar_night_orders`, off by default). Before a break of 3 hours or more the bot then places up to this many buy orders of its own and leaves them open. They fill from hours of instasells while it is away, and the login cleanup collects the goods and offers them.

- **Which goods:** the buy rules above apply. The best bid must also be at most 3% above its 24-hour median, there must be a full day of price history, and the expected profit must be at least 500k. Left out are goods the bot already holds or has an order for, goods on `bazaar_never_sell_items`, and all shards.
- **Order size:** half of what the slower side of the book trades in an hour, at most `bazaar_buy_max_order_value` and 2 stacks (2 units of goods that don't stack).
- **Limits:** at least 2 order slots stay free, all night orders together use at most a third of the purse, and the whole step takes at most 90 seconds. Bazaar goods the bot still has in its inventory go on offer first. An order is tried once more only when it surely didn't go up.
- **Next login:** one log line per order with the units that filled. A filled order is claimed only while its goods fit into the inventory; the rest waits in the order until the first goods are on offer. Unfilled ones are ordinary orders from then on. The list is in `bazaar_night_orders.json`, so a restart during the break forgets nothing.

In a replay of 13 December nights 4 orders made about 8M a night and 8 orders about 14M; about half of the orders filled at all. About one night in 25 lost coins, 10M at worst. No real night has confirmed that yet, so start with 4. Log lines start with `[BzNight]`.

**Break orders** (`bazaar_break_orders`, off by default). The same for shorter breaks, from 5 minutes on. A buy order earns most in its first minutes, while nobody has outbid it. So the bot cancels the old ones, before breaks of 5 to 15 minutes too, and places up to this many new ones right before it goes offline.

- **Which goods:** the best own picks of that moment by rank, whatever `bazaar_own_picks` says, sized as in the daytime. Left out are the goods night orders leave out, except that dragon shards may be bought. A good whose old order was just cancelled may go up again. Each order is picked right before it goes out, normally at prices at most 20 seconds old. Of goods that don't stack only as many are ordered as fit into the inventory.
- **Limits, next login and log lines** are those of night orders. The lines say `for the break` and give the time in minutes.

In a replay of 76 moments of one day (2026-12-26) 10 such orders made 3.4M in a break of 19 minutes, and old orders left open 1.6M. No real break has confirmed that yet.

**Auction items kept until a set time** (`src/ah_hold.rs`, `ah_hold.json` next to the program, no file = off). For items that get dearer at a known time, such as level 100 Bat pets before a Spooky Festival: `[{"tag": "PET_BAT", "until": "2026-12-28T21:30:00Z"}]`. Until then the bot ignores Coflnet's requests to list them. Listing by hand in the web panel still works. With `ah_hide_held_goods = true` such items are also left out of the inventory sent to Coflnet, which otherwise asks for them again and again while the goods behind them wait. The file is read again when it changes.

**Goods bought now and sold later** (`src/bazaar_stock.rs`, `bazaar_stock.json` next to the program, no file = off). For goods that get dearer at a known time, such as dungeon loot after the start of the mayor Aatrox. The file is read again whenever it changes, no restart needed:

```json
{"keep_purse": 1200000000, "goods": [
  {"tag": "FUMING_POTATO_BOOK", "name": "Fuming Potato Book", "units": 512, "order_units": 256, "orders": 3,
   "max_price": 1390000, "buy_from": "2026-12-26T10:30:00Z", "buy_until": "2026-12-26T19:30:00Z",
   "sell_from": "2026-12-26T21:00:00Z", "offers": 3}
]}
```

- **Buying:** big orders at the best bid + 0.1, never above `max_price`, never with less than `keep_purse` left afterwards, and only while the whole order fits into what the daily limit leaves for buying. The next one goes up when the last one is full or has been outbid for 10 minutes, up to `orders` at a time. An outbid order with fewer than `keep_from` units in it (20 if left out) is replaced instead: its units are claimed, wait in the inventory for `sell_from` and count towards `units` (goods that don't stack are sold like any others and bought again). Set `keep_from` to 1 for dear goods, because every new order counts in full against the daily limit. `units` is the goal; if every order fills, it can be up to `orders` x `order_units`. `name` is what the bazaar shows ("Swarm I", without "Ultimate").
- **Holding:** what has filled stays in the order until `sell_from`. That takes no inventory room, and the orders go on filling in rest breaks. Nothing claims or cancels them, only the order's own cancel button in the web panel does ("cancel all" leaves them alone; set `buy_until` to now first, or the bot puts the order back up). Recommendations, own picks, night and break orders leave the good out. A sell offer of the good that was up before stays where it is.
- **Selling:** from `sell_from` on the bot claims what fits into the inventory, puts it on offer like any other goods and claims the next part once fewer than `offers` offers of the good are open. A claim needs a free order slot for the offer, so other buys leave one. The emptiest order goes first, so that the rest of it can be cancelled.
- Log lines start with `[BzStock]`.
**Crafting** (`src/craft_engine.rs`, `craft_mode`, off by default). The bot can buy the parts of a recipe with bazaar orders, craft with one click on "Supercraft" and sell the result as an auction or by sell offer, one job at a time. Of the recipes in `craft_recipes.json` next to the program it takes the one with the most profit per hour, and only if a careful price still covers the parts and the craft beats simply selling them. Parts that cost next to nothing but are rarely sold are bought ahead for several crafts. Before it spends a coin it opens the page of the recipe with `/viewrecipe`: a recipe you haven't unlocked has none, the page wins over the file, and it has to show that none of the parts lie in your sacks, ender chest or backpacks, because the craft would take those too. Right before the click the page has to prove itself again; a line on the button that nobody has read yet stops the click until it is added to `button_ok` in the recipe file. What the click did is counted in the inventory, after a restart too. Parts of a running job are not sold. Whatever goes wrong ends the same way: the parts go back to the normal sellers and the recipe rests. Three surprises within a week, or 5M lost within a day, stop the engine until `craft_mode` is changed. With `"log"` it opens and buys nothing and logs what it would do and how that would have gone. It remembers its job, answers and results in `craft_state.json` and keeps pages it couldn't read in `craft_pages/`. Log lines start with `[Craft]`.
**Combining books** (`src/book_combine.rs`, `book_combine`, off by default). Two equal enchanted books make one of the next level on the anvil, for free. The bot buys the books of a set instantly, combines them with `/av` and hands the high book to the normal sell offers with what the set cost. A set has to bring 10% after tax, even with the bazaar's 4% on top and at the lower of today's best offer and the usual one of the last 24 h, and at least two an hour of the high book have to be bought instantly (mean of the last 7 days, so a sudden fall shows late; the limits on unsold sets bound what that can cost). Books are known by the enchantment in their item data, never by their name. Every click needs its page exactly as expected and is followed by a look at what it did; a line on "Combine Items" that nobody has read yet stops the click until it is added to `book_anvil_lines`. The books in the inventory are counted after every step and after a restart, so a set goes on where it stopped (`book_state.json`). A purchase that was cut off by a disconnect is judged only by an inventory that the server has sent since, and a book that comes later still is taken in. While the server says nothing at all no further click goes out. While a set runs, its books are neither sold nor listed as auctions. Whatever goes wrong ends the same way: the books go to the sell offers and the line rests for 2 h. Three surprises in a row, a wrong item, a lost book, an unread line on "Combine Items" or a memory that can't be written stop it until a `book_*` setting is changed. Start with `"log"`, then `"probe"`, which looks at each of the two pages at most three times, saves them in `book_pages/` and buys nothing, then `"one"`. `"log"` and `"probe"` never buy: back on one of them a set that has all its books is still finished, any other is given up. Log lines start with `[Books]`.

**Selling to the NPC** (`src/npc_sell.rs`, `npc_sell`, off by default). Many goods have a highest buy order a few percent under the fixed price an NPC pays. The bot orders such goods when that brings more per slot-hour than its own picks, and sells what fills in the window of `/trades` (needs an active Booster Cookie): one click per stack in its own slots, each answered by Hypixel's "You sold ..." line with exactly the listed coins before the next one. The first order of a good is small, a good that pays other coins is out for the day, and anything unexpected ends it until 0:00 UTC. What the NPC doesn't get within 10 minutes goes to the normal sell offers. The prices come from Hypixel's public item list, read once a day (`npc_prices.json`); orders and an unanswered click are remembered in `npc_sell_state.json`. Log lines start with `[NpcSell]`.

### 🔄 Multi-Account Rotation
Provide a comma-separated list of Minecraft usernames and set a rotation interval. The bot automatically switches between accounts on schedule, authenticating each one independently.

### 🌐 Web Control Panel
A full-featured browser dashboard for monitoring and controlling the bot from any device. Includes real-time stats, profit charts, game chat, inventory view, and a configuration editor — all accessible through a single port. *(See [Web Control Panel](#web-control-panel) below for details.)*

### 📢 Discord Webhooks
Get notified about flips, profits, and events directly in your Discord server. Separate webhook URLs for AH and Bazaar events, with optional user pings on legendary or divine flips.

### 🛡️ Humanization
Optional periodic rest breaks that simulate human behavior — the bot disconnects, waits a random duration, and reconnects. Fully configurable intervals and break lengths.

### 🥷 Stealth Session Pacing
Randomised online spans, offline gaps and a per-day online budget, so the join/leave history an admin can pull looks like a person's day instead of a 24/7 macro. Off by default. *(See [Stealth Session Pacing](#stealth-session-pacing) below.)*

### 🔒 Proxy Support
Route the bot through a SOCKS5/HTTP proxy for VPS or network-restricted environments.

### 📝 Logging
All activity is logged to `logs/latest.log`. Old logs are archived with timestamps and automatically deleted after 7 days.

### 🖥️ Cross-Platform
Pre-built binaries for **Linux x86_64**, **macOS Intel**, **macOS Apple Silicon**, and **Windows x86_64**. A self-updating **loader** binary is also available that auto-downloads the latest version on each launch.

---

## Installation

### Download Pre-Built Binaries

Go to the [Releases page](../../releases/latest) and download the binary for your platform.

| Platform | Binary | Loader (auto-updater) |
|---|---|---|
| Linux x86_64 | `frikadellen_baf-linux-x86_64` | `FrikadellenBAF-loader-linux-x86_64` |
| macOS Intel | `frikadellen_baf-macos-x86_64` | `FrikadellenBAF-loader-macos-x86_64` |
| macOS Apple Silicon | `frikadellen_baf-macos-aarch64` | `FrikadellenBAF-loader-macos-aarch64` |
| Windows | `frikadellen_baf-windows-x86_64.exe` | `FrikadellenBAF-loader-windows-x86_64.exe` |

> **Tip:** The **Loader** binary is recommended — it automatically checks for and downloads the latest version every time you run it.

### Renting a VPS (recommended for 24/7 running)

Running on a VPS keeps the bot online when your PC is off **and** — if you pick a
well-located host — gives you lower latency to Hypixel, which is the single
biggest factor in buy speed and bed-flip timing.

**1. Pick a provider and location.** Any cheap Ubuntu VPS works (1 vCPU / 1–2 GB
RAM is plenty). Hypixel's servers are in the **US**, so choose a US datacenter
(US-East/Central are usually best) for the lowest in-game ping. Popular options:
Hetzner (has US locations), DigitalOcean, Vultr, Linode/Akamai, OVH.

> After the bot is running you can check your real latency with the in-terminal
> command **`/hypixel ping`** — it reports the actual Minecraft-protocol round
> trip to `mc.hypixel.net` (an ICMP `ping` only reaches Cloudflare's edge and
> understates it). Aim for well under ~50 ms.

**2. Create an Ubuntu 22.04/24.04 server** in the provider's dashboard. You'll get
an **IP address**, a **username** (usually `root`), and a **password** (or you
add an SSH key).

**3. Connect to it over SSH** from your own machine:

```bash
ssh root@YOUR_SERVER_IP
```

(On Windows, use the built-in `ssh` in PowerShell/Terminal, or [PuTTY](https://www.putty.org/).)

**4. Download and run the bot** (the **loader** auto-updates itself each start):

```bash
wget https://github.com/TreXito/frikadellen-baf-121/releases/latest/download/FrikadellenBAF-loader-linux-x86_64
chmod +x FrikadellenBAF-loader-linux-x86_64
./FrikadellenBAF-loader-linux-x86_64
```

**5. Keep it running after you log out.** An SSH session ends when you close it,
which would stop the bot. Run it inside a **`screen`** (or `tmux`) session so it
keeps going:

```bash
sudo apt update && sudo apt install -y screen   # one-time
screen -S baf                                    # open a persistent session
./FrikadellenBAF-loader-linux-x86_64             # start the bot inside it
# Detach (leave it running):  press Ctrl+A then D
# Reattach later:             screen -r baf
```

That's it — the bot stays online 24/7. Reconnect any time with `ssh` +
`screen -r baf` to see the console.

### Linux (one-liner, local or already on a server)

Using the loader (recommended — auto-updates):

```bash
wget https://github.com/TreXito/frikadellen-baf-121/releases/latest/download/FrikadellenBAF-loader-linux-x86_64 && chmod +x FrikadellenBAF-loader-linux-x86_64
./FrikadellenBAF-loader-linux-x86_64
```

Or the standalone binary (no auto-update):

```bash
wget https://github.com/TreXito/frikadellen-baf-121/releases/latest/download/frikadellen_baf-linux-x86_64 && chmod +x frikadellen_baf-linux-x86_64
./frikadellen_baf-linux-x86_64
```

### Windows

1. Download the `.exe` from [Releases](../../releases/latest)
2. Double-click to run (you may need to allow it through Windows Defender)

### macOS

1. Download the binary for your chip (Intel or Apple Silicon) from [Releases](../../releases/latest)
2. Open Terminal, navigate to the download folder, and run:
   ```bash
   chmod +x frikadellen_baf-macos-*
   ./frikadellen_baf-macos-*
   ```
   If macOS blocks it, go to **System Settings → Privacy & Security** and click **Allow Anyway**.

---

## Quick Start — Your First Run

1. **Run the binary** (or loader) — a terminal window will open.
2. **Enter your Minecraft username** when prompted.
3. **Authenticate with Microsoft** — a browser window will open. Sign in with the Microsoft account linked to your Minecraft: Java Edition license.
4. **Wait for connection** — the bot will connect to Hypixel and automatically travel to Skyblock.
5. **Flipping starts automatically** — the bot connects to [Coflnet](https://sky.coflnet.com) via WebSocket and begins receiving and executing flip recommendations.
6. **Open the Web Panel** — go to `https://localhost:8080` in your browser (or `https://<your-vps-ip>:8080` if on a remote server) to monitor the bot, view profits, and change settings. The password is printed in the console on first run.

A `config.toml` file is created in the same directory as the binary after the first run. You can edit it manually or use the Config tab in the web panel.

---

## Web Control Panel

The bot runs a built-in web server (default port **8080**). Open it in your browser:

```
https://localhost:8080
```

If running on a VPS, replace `localhost` with your server's IP address. Change the port with the `web_gui_port` config option.

### Panel security

The panel can pause the bot, edit every setting and read your game chat, so it protects itself with no setup required:

- **A random password is generated on first run.** It is printed in the console in a box you cannot miss, **that one time only** (later starts never print it, so a streamed console does not leak the panel), and stored as `web_gui_password` in `config.toml`. Change it there or in the Config tab — but it cannot be left empty. Blanking it just generates a new one.
- **HTTPS is always on.** The bot issues and renews its own certificate (kept next to the logs), so your password is never sent over the network in the clear. It is self-signed, so your browser shows a one-time "not private" warning the first time — click through it once and it will not ask again.
- **If you terminate TLS yourself** (nginx, Caddy, a Cloudflare tunnel), set the environment variable `BAF_WEB_PLAIN_HTTP=1` to serve plain HTTP behind your proxy. Do not use this to expose the panel directly.

Even so, do not open the panel port to the whole internet if you can avoid it. Restricting it to your own IP with a firewall rule (or reaching it over an SSH tunnel) is the strongest option:

```bash
ufw allow from <your-ip> to any port 8080
```

### Panel Tabs

| Tab | What It Shows |
|---|---|
| **Controls** | Connection status, uptime, session profit, active account, inventory grid, active auction listings, and a game chat box where you can type commands |
| **AH Profit** | Realised auction house profit (collected coins minus buy price, all listing fees and the claim tax), its rate and chart. The profit expected from unsold items is shown separately and is not part of any total |
| **BZ Profit** | Bazaar profit chart and order history |
| **Total Profit** | Combined AH + Bazaar profit overview |
| **Game View** | Your character's full inventory and guild vault contents |
| **Config** | GUI editor for all `config.toml` settings, organized by category. Most changes take effect after the next break or restart |

### Panel Features

- **5 Themes**: Midnight (default), Obsidian, Emerald, Sakura, Ocean — switch from the dropdown in the header
- **Anonymize Mode**: One-click toggle to hide your in-game name in the panel (useful for streaming/screenshots). This is a session-only toggle that always defaults to OFF on page load.
- **Manual Auction Listing**: Click any item in the Inventory grid to open a dialog and list it on the Auction House at a price and duration you choose.
- **Real-Time Updates**: All data updates live via WebSocket — no need to refresh
- **Mobile Friendly**: Works on phones and tablets

---

## Discord Webhooks

Send flip notifications and profit summaries to a Discord channel.

1. In your Discord server, go to **Channel Settings → Integrations → Webhooks** and create a new webhook. Copy the URL.
2. Set `webhook_url` in `config.toml` (or in the web panel Config tab) to the copied URL.
3. *(Optional)* Set `bazaar_webhook_url` to a different webhook URL if you want Bazaar events in a separate channel.
4. *(Optional)* Set `discord_id` to your Discord user ID (right-click your name → Copy User ID) to get **@pinged** when legendary or divine flips occur.

Bazaar activity is posted as one summary every 10 minutes: orders placed, collected and cancelled, net profit, and the orders open right now (buy orders, sell offers and orders waiting to be claimed) as of the latest order check.

---

## Discord Integration (central backend)

Beyond per-bot webhooks, the bot can connect to the shared **BAF Discord backend**
so you control and monitor it from Discord — no port-forwarding or public web
panel required (the bot dials out, which is NAT/firewall friendly).

**Linking your bot to your Discord account:**

1. On startup the terminal prints a one-time **link code** (e.g. `A1B2C3`).
2. In the Discord server, run **`/link <code>`**. Your bot is now tied to your
   Discord account and the code is consumed.
3. From then on the bot reconnects automatically and only **you** (and anyone you
   allow) can control it.

**What you can do from Discord once linked:**

| Command | What it does |
|---|---|
| `/bots` | List your linked bots and online status |
| `/status` | Connection, accounts, and theoretical profit today |
| `/pause` · `/resume` | Pause/resume flipping |
| `/list` | Pick an inventory item from a dropdown and list it on the AH at a price |
| `/auctions` | View your active auctions (price, BIN/auction, time left) and cancel them |
| `/profit` · `/leaderboard` | Theoretical profit (value if every flip sells at target) |
| `/anonymous` | Hide your IGN on the public leaderboard |

> Profit is measured as **theoretical** — what you'd have if every flip sold at
> its Coflnet target — so it's comparable across bots regardless of how fast
> items actually sell.

---

## Multi-Account Support

To rotate between multiple accounts:

1. Set `ingame_name` to a comma-separated list of usernames:
   ```toml
   ingame_name = "Account1,Account2,Account3"
   ```
2. Set `multi_switch_time` to the number of hours between rotations:
   ```toml
   multi_switch_time = 6.0
   ```
3. Each account will be authenticated via Microsoft login on first use. The bot stores session tokens so you only need to authenticate once per account.

Set `multi_switch_time = 0` or leave it unset to disable rotation.

---

## Humanization / Rest Breaks

Enable random periodic breaks to simulate a human player stepping away:

```toml
humanization_enabled = true
humanization_min_interval_minutes = 45
humanization_max_interval_minutes = 120
humanization_min_break_minutes = 2
humanization_max_break_minutes = 10
```

When a break triggers, the bot disconnects from the server, waits a random duration within the configured range, and then reconnects. Discord webhook notifications are sent when breaks start and end.

### SkyBlock maintenance

When Hypixel answers a join with "SkyBlock is currently undergoing maintenance", the bot goes offline the same way a rest break does. While offline it polls [status.hypixel.net](https://status.hypixel.net) every 2-3 minutes over plain HTTPS, with no Minecraft connection, and reconnects:

- as soon as the page, having listed SkyBlock as down, lists it as up again;
- 15 minutes after a listed maintenance's scheduled end, if the page is late;
- after 30 minutes if the page never lists the outage or cannot be read;
- every 2 hours during a listed outage with no scheduled end.

Restarting the bot by hand during the wait connects immediately. Webhooks are sent when it goes offline and when it reconnects.

---

## Stealth Session Pacing

A reviewer checking an account for macros can see one thing without any behavioural data at all: the join/leave history. An account that is online around the clock, or that naps for the same few minutes on the same schedule from morning to night, looks machine-made on that evidence alone. Stealth mode randomises exactly those numbers:

```toml
stealth_enabled = true
stealth_min_session_minutes = 60      # online span range
stealth_max_session_minutes = 300
stealth_min_break_minutes = 30        # offline gap range
stealth_max_break_minutes = 180
stealth_daily_online_minutes = 600    # per-day online allowance, 0 = no cap
```

- Every online span and every offline gap is drawn from its range with a triangular distribution, so draws cluster in the middle of the range instead of bouncing between two fixed endpoints.
- The daily allowance is redrawn within ±9% every day (660 minutes gives 10–12 hours), so no two days match. Once it is spent the bot does not take another short nap: it logs off for the night. The night sits at a fixed time of day per account (starting between 02:00 and 04:00 UTC, ±45 minutes each day, lasting 7–9 hours), so days average 24 hours instead of drifting later. When the next nap plus one more session would run into the night, there is no nap: the last session goes on until the night starts (or the allowance runs out), like a player who stays on until bedtime, instead of logging off a mean 20 minutes early. While online, the bot pauses bazaar work for 1–3 minutes every 30–60 minutes; AH flips are still bought and items still listed and claimed.
- The day is persisted in `stealth_day.json` next to the executable, so a crash or a manual restart mid-day does not hand the account a fresh allowance, and only time spent online counts against it. The end of the current online span is kept too, so a restart does not draw a new, longer one. If the bot was off for a whole night, the next start begins a new day.
- It overrides the humanization ranges above for scheduled breaks while it is on (those still drive the panel's on-demand break button).

Off by default, and it changes WHEN the account is online, not what it does while online: movement, clicking and buy timing are untouched.

---

## Proxy Support

Route the bot's connection through a proxy:

```toml
proxy_enabled = true
proxy_address = "host:port"
proxy_credentials = "username:password"
```

---

## Configuration Reference

The `config.toml` file is created automatically on first run. You can edit it with a text editor or use the **Config** tab in the web panel. Most settings are read once at startup, so a change takes effect after the next break or restart. Applied right away when saved in the web panel: `enable_ah_flips`, `enable_bazaar_flips`, `only_claim_own_auctions`, `web_gui_password`, `auction_duration_hours` (for the listings Coflnet starts) and the limits for the private finder's flips.

The bot rewrites the file only when a setting changes (that drops comments). A setting it does not know, such as a typo or one from a newer version, stays in the file and is named in a warning in the log.

### General

| Field | Type | Default | Description |
|---|---|---|---|
| `ingame_name` | string | — | Minecraft username(s), comma-separated for multi-account |
| `multi_switch_time` | float | `0` | Hours between account switches (0 = disabled) |
| `web_gui_port` | integer | `8080` | Port for the web control panel |
| `web_gui_bind` | string | `"0.0.0.0"` | Address the panel listens on. `0.0.0.0` = reachable from other machines (needed for a VPS). `127.0.0.1` = this machine only; reach it remotely with `ssh -L 8080:127.0.0.1:8080 user@vps` |
| `web_gui_password` | string | random | Password for the web panel. Generated on first run; cannot be empty |
| `enable_console_input` | boolean | `true` | Allow typing commands in the terminal |
| `packet_dump` | boolean | `false` | Record the packets `tools/vanilla-oracle` checks (configuration phases, container traffic, clicks, keepalives, pings; never chat) to `logs/packets-<UTC time>.bin` on every start, restarts included. Observes only. Keeps the newest 2 GB of dumps (`BAF_PACKET_DUMP_KEEP_MB`). Read at start |
| `share_legendary_flips` | boolean | `true` | Share legendary/divine flips with the community |
| `websocket_url` | string | `wss://sky.coflnet.com/modsocket` | Coflnet WebSocket URL. Correct for every region — Coflnet redirects you to your nearest server automatically, so never set a regional host (`us-sky.coflnet.com`) here (advanced — don't change unless you know what you're doing) |

### Timing & Delays

| Field | Type | Default | Description |
|---|---|---|---|
| `command_delay_ms` | integer | `500` | Delay in ms between bot commands |
| `bed_spam_click_delay` | integer | `100` | Delay in ms between grace-period (bed) clicks when bedtiming is off |
| `bed_pre_click_ms` | integer | `30` | How many ms before the COFL `purchaseAt` deadline to start clicking (used with bedtiming) |
| `bedtiming` | boolean | `true` | Use COFL `purchaseAt` timing to pre-click grace-period (bed) auctions. Enabled by default. (Formerly `freemoney`.) |
| `skip` | boolean | `false` | Fast-buy: pre-click the Confirm Purchase button in the same packet burst as the buy click (alias: `fastbuy`) |
| `bed_skip` | boolean | `false` | Pre-confirm timed beds at `purchaseAt + 15 ms`. Requires `bedtiming` and local Chrony with estimated error at most 5 ms. The bot checks `chronyc -n -c tracking` at startup and every 30 seconds. A failed check, a reading aged 31 seconds or more, or a clock jump triggers ordinary bed timing. A suspected miss after sending disables the setting. Alias `bedskip`. |

### Auction House

| Field | Type | Default | Description |
|---|---|---|---|
| `auction_duration_hours` | integer | `48` | Duration for new auction listings (hours); also pushed to Coflnet as `/cofl set listhours` |
| `auction_listing_delay_ms` | integer | `1500` | Delay in ms between listing items |
| `new_item_lbin_relist` | boolean | `true` | List new items under the lowest BIN instead of at Coflnet's price (see Automatic Selling & Relisting) |
| `new_item_max_age_days` | integer | `30` | An item counts as new for this many days after its first recorded sale |
| `new_item_lbin_undercut_percent` | float | `5.0` | How far under the lowest BIN new items are listed (%) |
| `comparable_lbin_pricing` | boolean | `true` | List at max(Coflnet's price, cheapest comparable BIN − 1%), at most 10% above Coflnet's price (see Automatic Selling & Relisting) |
| `sold_median_pricing` | boolean | `true` | Also list 2% under the median of recent sales when that is 7-20% above Coflnet's price; dyes priced over 1.1x the median go down to it (see Automatic Selling & Relisting) |
| `ah_slot_swap_flip_profit` | integer | `5000000` | With a full AH, swap the worst listing out for a waiting fresh flip with at least this estimated profit; `0` = off |
| `only_claim_own_auctions` | boolean | `false` | Co-op profiles: never press "Claim All" and only claim auctions this account listed itself, leaving co-op members' sales for them |
| `max_items_in_inventory` | integer | `12` | Maximum flip items to hold in inventory |
| `max_auction_price` | integer | `0` | Never buy an auction above this many coins; `0` = no limit. Coflnet's own `maxCost` does not hold for flips that match a whitelist entry |

### Bazaar

| Field | Type | Default | Description |
|---|---|---|---|
| `bazaar_order_check_interval_seconds` | integer | `60` | How often to check bazaar order status (seconds) |
| `bazaar_order_cancel_minutes_per_million` | integer | `1` | Legacy: `0` turns every age-based cancel and relist off. Any other value turns them on; the timing comes from the two fields below |
| `bazaar_buy_order_max_minutes` | integer | `30` | Cancel an unfilled buy order after this many minutes (at least 5). Being outbid is no reason to cancel; a partly filled order is collected and the rest stays open until this age. `0` = never |
| `bazaar_sell_relist_minutes` | integer | `30` | Put a sell offer back lower only once it is this old and the market moved: someone offers lower (relist 0.1 under them) or Coflnet recommends at least 0.5% less. Never under break-even after tax while the lot is under 2 h old (then at most 5% under cost; no floor once the best offer has been more than 20% under cost for 15 minutes), never above the best offer, at most 6 relists per lot, then only the 2 h stale rule. Two offers of the same item each have their own clock. Never instasold. Offer records survive restarts (`bazaar_sell_offers.json`). `0` = only the 2 h stale rule |
| `bazaar_tax_rate` | float | `1.25` | Bazaar sell tax percentage: 1.25, minus 0.125 per Bazaar Flipper level (1.125 with one level). Used for the break-even sell floor |
| `startup_bazaar_cleanup` | bool | `true` | Run the login cleanup (collect, cancel undercut/outbid orders, re-offer, instasell the rest) before AH flips start. Only with bazaar flips on |
| `startup_cleanup_huge_flip_profit` | integer | `0` | During the login cleanup, only AH flips with at least this expected profit are bought. `0` holds none back: the cleanup's clicks give way to buys anyway, and holding flips cost 7–18M a week in the Dec 14–21 backtest |
| `bazaar_max_inventory_stacks` | integer | `6` | Inventory slots of bazaar items the bot bought (per the bazaar ledger) at which buy orders stop and the stacks are put up for sale after 2 minutes. `0` = no cap |
| `bazaar_sell_reserved_slots` | integer | `2` | Order slots that buy orders always leave free for sell offers, 0 to 4. While more lots wait for their offer, one is left free for each of them |
| `bazaar_pause_for_ah_flips` | bool | `true` | No bazaar work for about 20 s after each Coflnet countdown, so AH flips find the bot idle. `false`: bazaar work goes on and gives way to a buy when one arrives |
| `bazaar_instasell_leftovers` | bool | `false` | Instasell bazaar leftovers with "Sell Inventory Now" (login cleanup, more bazaar stacks than the cap). It sells every bazaar-sellable item, shards and books included |
| `bazaar_buy_min_margin_percent` | float | `2.0` | Minimum net margin after tax for a buy: (lowest offer − 0.1) × (1 − tax) ÷ buy price − 1 |
| `bazaar_buy_max_margin_percent` | float | `40.0` | Wider margins look manipulated and are skipped |
| `bazaar_buy_min_turnover_per_hour` | integer | `20000000` | Coins per hour the slower side of the item's book must trade |
| `bazaar_buy_max_spike_percent` | float | `10.0` | Skip items more than this % above their 24-hour median price |
| `bazaar_buy_max_over_week_percent` | float | `15.0` | Skip items the bot would pay more than this % above their weekly level for: the median of the last 7 days, of each day the median of the highest buy order. `0` = off |
| `bazaar_buy_volume_share_percent` | float | `5.0` | Buy-order size as % of the item's hourly instasell volume (at least Coflnet's amount) |
| `bazaar_buy_max_order_value` | integer | `15000000` | Largest single buy order; an item that costs more per unit is not bought |
| `bazaar_min_order_profit` | integer | `250000` | Smallest expected profit of one buy order after tax: order value × the lower of the net margin now and its 24-hour median. `0` = off |
| `bazaar_min_order_profit_busy` | integer | `500000` | The same while fewer than 6 order slots are free; the higher of the two counts. `0` = no extra minimum |
| `bazaar_own_picks` | string | `"log"` | The bot's own bazaar picks: `"on"` buys them next to Coflnet's recommendations, `"log"` only logs what it would buy and how that would have gone, `"off"` nothing |
| `bazaar_flip_orders` | string | `"off"` | Buy orders that filled completely: `"on"` turns them into their sell offer with the bazaar's "Flip Order" button instead of claiming the goods, `"probe"` only opens the options of up to 3 of them a session and logs what is there, `"log"` only logs what it would flip, `"off"` claims them |
| `bazaar_max_clicks_per_hour` | number | `560` | No own picks while the last hour of play had more clicks than this. A buy order takes about 12 with everything that follows |
| `craft_mode` | string | `"off"` | The craft engine: `"log"` only logs what it would craft, `"read"` also opens recipe pages without a click, `"one"` makes one real craft and then only reads, `"on"` crafts, `"off"` starts nothing |
| `craft_max_job_coins` | integer | `45000000` | Most coins the parts of one craft may cost |
| `craft_max_per_day` | integer | `8` | Most crafts within 24 hours |
| `craft_only` | list | `[]` | Craft only these recipes (product ids of the results); they need not be worth the time, but never lose |
| `npc_sell` | string | `"off"` | Buy orders under the price an NPC pays, sold through `/trades`: `"log"` only logs what it would order and how that would have gone, `"one"` makes one order of up to 3M with its sale and then only logs, `"on"` does it. Needs `bazaar_own_picks = "on"` |
| `npc_sell_max_coins_per_day` | integer | `100000000` | Most coins a day from the NPC (Hypixel's own limit is 500M) |
| `npc_sell_min_gap_percent` | float | `2.5` | How much more than the order the NPC has to pay, in % |
| `npc_sell_max_orders` | integer | `3` | Most such orders at a time |
| `npc_sell_least_profit` | integer | `150000` | Least an order has to bring, after the price of the daily bazaar limit it uses |
| `npc_sell_only` | list | `[]` | Only these goods (product ids). Empty = all |
| `book_combine` | string | `"off"` | Combining enchanted books: `"log"` buys nothing and only logs what it would buy, `"probe"` also opens the two pages and saves them, `"one"` makes one real set and then only logs, `"on"` makes sets within the limits, `"off"` stops and gives the books of a set to the sell offers |
| `book_max_set_coins` | integer | `8000000` | Most coins the books of one set may cost |
| `book_max_open_sets` | integer | `2` | Most sets that are bought and not sold yet |
| `book_max_per_day` | integer | `6` | Most sets within 24 hours |
| `book_only` | list | `["QUANTUM_3_5", "BIG_BRAIN_3_5"]` | Only these lines (enchantment, level to buy, level to sell). Empty = all that are known to combine |
| `book_anvil_lines` | list | `[]` | Lines on the anvil's "Combine Items" that may be there besides the known ones |
| `bazaar_night_orders` | integer | `0` | Buy orders of its own the bot puts up right before a rest break of 3 h or more and leaves open during it. `0` = off |
| `bazaar_break_orders` | integer | `0` | The same for shorter breaks from 5 min on: the best own picks of that moment. `0` = off |
| `bazaar_buy_skip_items` | list | see `src/bazaar_gates.rs` | Product ids or names never bought; attribute shards (`SHARD_*`, except the dragon shards) and essences are always skipped |
| `bazaar_sell_at_market_items` | list | `[]` | Product ids or names sold at the market price whatever they cost (no break-even hold, no 5% loss limit) |
| `bazaar_never_sell_items` | list | `[]` | Product ids or names never offered on the bazaar; they stay in the inventory |

### Private finder

Flips of your own flip finder (`finder_ws_url`). Coflnet's blacklist, minimum profit and price cap never see them, so the bot checks these limits itself, whatever the finder sends, together with `max_auction_price`. No such flip is bought in breaks, short pauses, the login cleanup or with 4 free inventory slots or less, and never a stack. The auction that opens must show the named item at the named price, otherwise it is closed without a click. It can also open late, so for 30 seconds after such a flip the next purchases must show their own item and price too. The bot lists what it bought itself, at the finder's target and never under the 5% loss limit, because Coflnet may not know the item; after three failed tries it leaves the item to Coflnet, like everything that would go up for more than 3 times its buy price or 1.5B. Dearer goods that wait for a slot go first. Every flip leaves lines starting with `[OwnFlip]` in the log: taken or not and why, times, result, listing and sale. The buys are kept in `own_flips.json` next to the bot.

| Field | Type | Default | Description |
|---|---|---|---|
| `finder_ws_url` | string | — | WebSocket address of your own finder |
| `finder_ws_token` | string | — | Its token |
| `finder_buy_flips` | boolean | `false` | Buy its flips. Off: they are only logged, with what the limits would have done. A flip that would be bought uses up its hour like a real buy |
| `finder_skip_items` | list | see `src/config/types.rs` | Never bought. An entry blocks every item with these words in its name or SkyBlock id (`Skin`, `Rune`, `Dye`, `Midas`, ...) |
| `finder_max_price` | integer | `20000000` | Highest price of one item. 0 buys nothing |
| `own_flips_per_hour` | integer | `3` | Buys per hour. At most 20 auctions an hour are opened, bought or not |
| `own_flips_max_waiting` | integer | `2` | It also buys while all 20 auction slots are taken, as long as fewer goods than this wait in the inventory for a slot. A stack counts once; goods held back by `ah_hold.json` and what cost less than 100k don't count. `0` buys nothing |
| `own_flips_max_open_coins` | integer | `200000000` | Coins in its unsold goods at most, the next buy included |
| `own_flips_minutes_before_break` | integer | `60` | No buys in the last minutes before a rest break. `0` = off |
| `own_flips_list_percent` | number | `98.5` | The bot lists its goods at this many percent of the finder's target (80 to 100) |
| `finder_day_stop_loss` | integer | `15000000` | No more buys for 24 hours once its sales of the last 24 hours, plus the losses its unsold ones would bring at their list price, reach this many coins |
| `finder_stop_after_losses` | integer | `3` | The same after this many losing buys in a row: sold at a loss, listed under cost, or still unsold 24 hours after the first listing. Any other unsold one doesn't count and doesn't end the row |
| `ah_hide_held_goods` | boolean | `false` | Leave items held back by `ah_hold.json` out of the inventory sent to Coflnet, which asks for one item at a time and would ask for a held one again and again. Items Hypixel refused to auction are always left out |
| `finder_auto_list` | boolean | `false` | Finder-only mode (no Coflnet): list the inventory at the finder's prices, never under the 5% loss limit. Ignored next to Coflnet |
| `finder_report_purse` | boolean | `false` | Tell the finder the purse, so it can size its flips. Never sent to Coflnet |

### Webhooks

| Field | Type | Default | Description |
|---|---|---|---|
| `webhook_url` | string | — | Discord webhook URL for flip notifications |
| `bazaar_webhook_url` | string | — | Separate Discord webhook for bazaar events |
| `discord_id` | string | — | Your Discord user ID for legendary/divine pings |

### Humanization

| Field | Type | Default | Description |
|---|---|---|---|
| `humanization_enabled` | boolean | `false` | Enable random rest breaks |
| `humanization_min_interval_minutes` | integer | `45` | Minimum minutes between breaks |
| `humanization_max_interval_minutes` | integer | `120` | Maximum minutes between breaks |
| `humanization_min_break_minutes` | integer | `2` | Minimum break duration in minutes |
| `humanization_max_break_minutes` | integer | `10` | Maximum break duration in minutes |

### Stealth

| Field | Type | Default | Description |
|---|---|---|---|
| `stealth_enabled` | boolean | `false` | Randomise online spans, offline gaps and daily online time |
| `stealth_min_session_minutes` | integer | `60` | Minimum online span in minutes |
| `stealth_max_session_minutes` | integer | `300` | Maximum online span in minutes |
| `stealth_min_break_minutes` | integer | `30` | Minimum offline gap in minutes. When the day is so tight that every gap would be this short, gaps vary ±30% around it instead |
| `stealth_max_break_minutes` | integer | `180` | Maximum offline gap in minutes |
| `stealth_nap_median_minutes` | integer | `0` | Median offline gap in minutes, for gaps as uneven as a person's: 5 to 75 minutes, mostly short (14 gives an average of about 17). `0` = the two limits above decide. Needs a daily cap (`stealth_daily_online_minutes`) |
| `stealth_night_shorter_minutes` | integer | `0` | Every night starts this many minutes later and ends as before (at most 60, so a night never gets under 6 h) |
| `stealth_daily_online_minutes` | integer | `600` | Online allowance per day before logging off for the night (`0` = no cap) |

### Proxy

| Field | Type | Default | Description |
|---|---|---|---|
| `proxy_enabled` | boolean | `false` | Enable proxy connection |
| `proxy_address` | string | — | Proxy address (`host:port`) |
| `proxy_credentials` | string | — | Proxy credentials (`username:password`) |

### Advanced

| Field | Type | Default | Description |
|---|---|---|---|
| `use_cofl_chat` | boolean | `true` | Use Coflnet in-game chat |
| `auto_cookie` | integer | `0` | Hours of booster cookie time left: at login the bot buys a cookie when less than this is left (0 = disabled) |
| `hypixel_api_key` | string | — | Hypixel API key for fetching active auctions |

---

## Troubleshooting

| Problem | Solution |
|---|---|
| **Authentication fails** | Re-run the bot and complete the Microsoft login flow again. Make sure you're using the Microsoft account linked to your Minecraft: Java Edition license. |
| **Bot won't connect to Hypixel** | Check your internet connection. If using a proxy, verify the address and credentials. Hypixel may be down — check [status.hypixel.net](https://status.hypixel.net). |
| **Web panel not loading** | Make sure the port (default 8080) is not blocked by a firewall. On a VPS, you may need to open the port: `sudo ufw allow 8080`. |
| **Bot keeps disconnecting** | The bot automatically reconnects a few seconds after an unexpected disconnect. If it keeps failing, check if your account is banned or the server is under maintenance. (Intentional disconnects, like humanization rest breaks, disable auto-reconnect for the duration of the break.) |
| **Inventory stuck / not selling** | The idle failsafe triggers every 30 minutes. If items are still stuck, restart the bot. |
| **Logs** | Check `logs/latest.log` in the same directory as the binary for detailed error information. |

---

## Building from Source

The repository pins the tested Rust toolchain in `rust-toolchain.toml`:

```bash
# Install Rust (if you don't have it)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Install the pinned nightly toolchain
rustup toolchain install nightly-2026-08-19 --component rustfmt,clippy

# Clone and build
git clone https://github.com/TreXito/frikadellen-baf-121.git
cd frikadellen-baf-121
cargo build --release
```

The compiled binary will be at `target/release/frikadellen_baf`.

### Launcher Script

A convenience script is included in the repo:

```bash
chmod +x run.sh
./run.sh
```

It checks for an existing binary, builds from source if needed, and runs the bot.

---

## Links

- **Discord**: [discord.gg/42DvX6T9jh](https://discord.gg/42DvX6T9jh)
- **Website**: [auctionflipper.bz](https://auctionflipper.bz)
- **Releases**: [GitHub Releases](../../releases)
- **Coflnet**: [sky.coflnet.com](https://sky.coflnet.com)

## License

This project is licensed under the **GNU Affero General Public License v3.0 (AGPLv3)**.
