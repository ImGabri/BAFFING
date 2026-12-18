# BAFFING flip logic: what decides profit (other than raw network speed)

Source: read-only pass over `/home/user/BAFFING` at HEAD `537ffcb` (package `frikadellen_baf` v3.0.0,
`Cargo.toml`). All references are `file:line` relative to the repository root. Identifiers and default
values are quoted from the code, not from the README. Nothing in the repository was modified.

Reading guide: `src/main.rs` (7158 lines) holds intake gates, the command processor and all periodic
tasks; `src/bot/client.rs` (10663 lines) holds the in-game GUI flows; `src/websocket/client.rs` is the
Coflnet socket; `src/state/command_queue.rs` is the priority queue.

---

## 0. The one-paragraph summary

The bot has **no local flip selection at all**. Every AH flip Coflnet (COFL) sends is bought if the bot
is online, authenticated, past startup and has inventory room; every bazaar recommendation is placed
verbatim (item, amount, unit price) if the order book has room. All selection (min profit, min %, max
cost, finders, blacklist) lives in the owner's COFL account settings, and the only selection-like value
the bot pushes to COFL is `maxitemsininventory` and `listhours`. Profit is therefore decided by:
(1) COFL-side filter settings, (2) how much of the time the bot is actually free to buy (queue,
inventory-full "selling mode", AH slot limit, rest breaks), (3) how well it sells (relist price comes
from COFL, items that fail to list are dropped rather than retried, inventory-full fallback instasells on
bazaar), and (4) bazaar order housekeeping, which is slow (one order per `/bz` cycle) and
conservative. Profit accounting is theoretical for AH (target minus buy minus fee at purchase time), so
there is currently no data set from which to tune anything.

---

## 1. Where flips come from

### 1.1 Connection

| Item | Value | Reference |
|---|---|---|
| Default socket | `"wss://sky.coflnet.com/modsocket"` | `src/config/types.rs:518-520` |
| Connect URL | `format!("{}?player={}&version={}&SId={}", url, username, version, session_id)` | `src/websocket/client.rs:198-201` |
| `version` | `VERSION = "af-3.0"` | `src/main.rs:26` |
| `SId` | UUID v4 per IGN persisted in `config.sessions`, 180-day expiry | `src/main.rs:793-828` |
| Scheme | `normalize_ws_url` forces `wss://` for Coflnet | `src/websocket/client.rs:69-84` |
| COFL vs private finder | `is_cofl_url`: URL contains `coflnet` or `/modsocket`; anything else speaks the private "finder" protocol | `src/websocket/client.rs:55-61` |
| TLS | `cofl_tls_connector` uses `danger_accept_invalid_certs(true)` (certificate not verified) | `src/websocket/client.rs:92-98` |
| Reconnect | 5 s backoff doubling to 60 s | `src/websocket/client.rs:299-330` |
| Extra sockets | `multisocket_urls` (default empty), `finder_ws_url` / `finder_ws_token`; merged with UUID dedupe, `SEEN_FLIPS_CAP = 512`; secondary sockets contribute **only AH flips** and `Authenticated` | `src/main.rs:860-1097` |

`received_at = Instant::now()` is taken as the first statement of `handle_message`
(`src/websocket/client.rs:441`) and travels with the flip, so reaction time is measured end to end.

### 1.2 Inbound COFL message types (`src/websocket/client.rs:441-694`)

`{type, data}` where `data` is a JSON string (double-encoded).

| `type` | Line | Effect |
|---|---|---|
| `loggedIn` | 493 | `CoflEvent::Authenticated` |
| `flip` | 513 | AH flip; `normalize_flip_value` (973-989) promotes `auction.itemName` / `auction.startingBid` |
| `bazaarFlip`, `bzRecommend`, `placeOrder` | 529 | one bazaar recommendation |
| `getbazaarflips` | 555 | array of bazaar recommendations |
| `cancelOrder`, `cancelorder` | 542 | targeted bazaar order cancel |
| `chatMessage`, `writeToChat` | 565 | chat lines (also parsed for licences and for chat-format bazaar recs) |
| `execute` | 623 | run a command (in-game or `/cofl`) |
| `getInventory` | 642 | upload inventory |
| `createAuction` | 662 | relist instruction (price, duration, slot, id) |
| `countdown` | 674 | AH flip window about to open |
| `collectAuctions` | 680 | claim sold auctions |
| `tradeResponse`, `privacySettings`, `swapProfile`, `trade`, `runSequence` | 650-672 | handled, not profit relevant |
| `ping`, `registerKeybind` | 252-264 | answered/ignored at socket layer |
| anything else | 686 | `warn!` unknown type |

Private finder protocol (`src/websocket/client.rs:454-486`): `{type:"flip", flip:{itemName, price, target,
roiPct, uuid, listAt, purchaseAt}}` becomes a `Flip` with `finder: "BAF_FINDER"`; requires
`starting_bid > 0 && target > 0 && uuid.is_some()`. `listInstructions` becomes
`CoflEvent::ListInstructions`. `welcome | filters | pong` are ignored.

### 1.3 Fields parsed

AH flip, `struct Flip` (`src/types.rs:5-49`): `itemName`, `startingBid`, `target`, `finder`,
`profitPerc`, `purchaseAt` (RFC 3339, unix seconds or unix ms, stored as `purchase_at_ms`), `uuid`
(aliases `auctionUuid`, `auction_uuid`, `auctionId`, `id`), `listAt` (finder only), plus local
`received_at`.
**Not parsed:** volume, median, lowest BIN, second-lowest BIN, sell-time estimate, confidence. Even if
COFL sends them they are discarded, so no local risk filter can be written without extending this struct.

Bazaar recommendation, `struct BazaarFlipRecommendation` (`src/types.rs:131-159`): `itemName|item|name`,
`itemTag`, `amount`, `pricePerUnit|price|unitPrice` (number or comma string), `totalPrice`,
`isBuyOrder|isBuy`, `isSell`. `effective_is_buy_order()` (192-198) prefers `!isSell`. Chat-format
recommendations are parsed by `BazaarFlipHandler::parse_bazaar_flip_message` (`src/main.rs:3844`,
regexes in `src/handlers/bazaar_flip_handler.rs:26-35`).

### 1.4 What the bot sends back to COFL

`send_message` (`src/websocket/client.rs:697`). Types used: `uploadScoreboard` and `uploadTab` every 5 s
(`src/main.rs:5274-5298`; COFL reads purse from this), `uploadInventory`, `UploadBazaarOrders`
(`src/main.rs:2036-2040`), `chatBatch` every 2 s (`src/main.rs:5426-5454`), `set`
(`maxitemsininventory N`, `listhours N`, `src/main.rs:2154-2190`), `profit`, `bz` (`l`, `h <ign> <days>`),
`sellinventory`, `licenses` / `license`, and the echo of any `/cofl ...` command.
Finder sockets only: `{type:"inventory", items, force}` (`src/websocket/client.rs:733`) and a purse report
every 5 s `{"type":"purse","purse","locked","worth","invFree","auctions","invUsed","auctionAtLimit"}`
(`src/main.rs:1152-1180`).

### 1.5 Third parties wired in by default (owner should know)

- `backend_enabled` default **true**, `backend_url` default `"wss://backend.auctionflipper.bz/ws"`
  (`src/config/types.rs:440-444`, `522`). It receives purchase/sale reports (`report_purchase`,
  `src/backend/mod.rs:122`) and accepts remote commands: `pause`, `resume`, `toggle_ah`, `toggle_bazaar`,
  `list_item`, `cancel_auction`, `claim_purchases`, `collect_bz_orders`, `switch_account`, `shutdown`,
  `get_inventory`, `get_auctions`, `get_logs`, `get_status`, `status`, `set_discord_id`,
  `set_adaptive_timing` (`src/backend/mod.rs:374-605`).
- `set_adaptive_timing` is the **only** way to turn on ping-adaptive bed timing
  (`ADAPTIVE_BED_TIMING`, `src/hypixel_ping.rs:39`, set at `src/backend/mod.rs:463-466`). There is no
  config key for it.
- `share_legendary_flips` default true (`src/config/types.rs:404`); thresholds
  `LEGENDARY_PROFIT_THRESHOLD = 100_000_000`, `DIVINE_PROFIT_THRESHOLD = 1_000_000_000`
  (`src/webhook.rs:1321-1324`); relay `DEFAULT_NOTIFY_RELAY_URL = "https://backend.auctionflipper.bz/relay"`
  (`src/webhook.rs:37`).
- COFL auth links get a hard-coded referral id `refId=9KKPN9` (`src/websocket/client.rs:33-38`,
  `src/websocket/messages.rs:40-52`).

---

## 2. AH flip handling

### 2.1 Local filtering: there is none

Intake is `CoflEvent::AuctionFlip` at `src/main.rs:3266-3394`. The gates, in order, are:

1. `enable_ah_flips` off -> drop (`FlipDropReason::AhDisabled`)
2. `flip_intake_paused` (code comment: "the web panel's Disconnect button paused intake") -> `IntakePaused`
3. COFL not authenticated -> `CoflUnauthenticated` (bypassed when `finder == "BAF_FINDER"`)
4. `is_startup_in_progress()` -> `StartupInProgress`
5. `BotState::Startup` -> `StartupState`
6. `is_inventory_full()` -> `InventoryFull`

Anything that survives is enqueued immediately
(`CommandType::PurchaseAuction { flip }`, `CommandPriority::Critical`, not interruptible,
`src/main.rs:3368-3372`). **No check of profit, profit %, price, purse, finder or item name.**

The only code that has thresholds (`SkipConfig { always, min_profit, user_finder, skins,
profit_percentage, min_price }`, `src/handlers/flip_handler.rs`) is a dead skeleton: `FlipHandler` is
never constructed outside its own module, its `click_slot` / `confirm_click` only log. A config test
asserts the absence of such keys (`default_config_has_no_skip_field`, `src/config/types.rs:1398-1403`).

Prioritisation is FIFO among buys: `enqueue` inserts a `PurchaseAuction` ahead of every non-buy command
but behind earlier buys (`src/state/command_queue.rs:87-98`). A 500k-profit flip that arrived 20 ms
before a 50M-profit flip is attempted first. Buys are exempt from the `MAX_QUEUE_SIZE = 5` trim
(`src/state/command_queue.rs:16`, `105-127`).

### 2.2 Purchase execution (`src/bot/client.rs`)

1. `execute_command` closes any stale window first and sleeps `WINDOW_CLOSE_DELAY_MS = 150`
   (`client.rs:149`, `3372-3380`). This costs 150 ms on a buy whenever a previous GUI was still open.
2. `/viewauction <uuid>` is sent raw, with no tick alignment (`client.rs:3404-3430`). Reaction time
   `flip received -> /viewauction sent` is recorded (`client.rs:3435-3442`, last 200 samples in
   `src/state/reaction_timing.rs`, p50/p90/max shown in the panel at `src/web/server.rs:1066`).
3. Fast path: a spawned task waits on `window_open_notify` (ECS observer, fires before the normal
   packet event), waits up to 500 ms for slot 31 to populate, and only clicks if slot 31 is
   `gold_nugget` (`client.rs:3469-3601`). The normal handler (`client.rs:3945-4373`) is the fallback;
   the two paths race on `fast_buy_clicked.swap(true)` so exactly one buy click is sent.
4. `skip` (alias `fastbuy`, default **false**): in the same burst as the buy click, pre-click slot 11 on
   the predicted next container id (`next_container_id`, wraps 100 -> 1, `client.rs:140-146`,
   `3585-3597`, `4318-4326`). This saves roughly one round trip on the Confirm Purchase window.
5. Confirm Purchase (`client.rs:4374-4430`): exactly one confirm click. If a skip pre-click went out,
   wait `CONFIRM_PRECLICK_MISS_MS = 250`; if no "Putting coins in escrow" was seen by then, send one
   reactive click (`reactive_confirm_due`, `client.rs:132-134`). Settle ceiling
   `CONFIRM_PURCHASE_SETTLE_MS = 1500`, poll `CONFIRM_POLL_MS = 5`.
6. Slot 31 states: `gold_nugget` buyable; `bed` grace period; `potato` already bought;
   `poisonous_potato` cannot afford; `feather` not available (`client.rs:4331-4370`). Non-buyable -> close
   window, go `Idle`, emit a chat line. **Nothing is counted.**

There is no purse check before `/viewauction`: an unaffordable flip costs a full open/close cycle and
ends in `poisonous_potato` or "You cannot afford this auction!". `get_purse()` exists
(`client.rs:1114-1132`) but is only used for reporting.

### 2.3 Bed / grace-period flips (`client.rs:4035-4293`)

| Constant / setting | Value | Reference |
|---|---|---|
| `bedtiming` (alias `freemoney`) | default **true** | `src/config/types.rs:200` |
| `BED_TIMING_CLICK_INTERVAL_MS` | 20 | `client.rs:4058` |
| `CLICK_BUDGET` / `CLICK_WINDOW` | 5 clicks per 500 ms | `client.rs:4061-4063` |
| `DETECT_POLL_MS` | 5 | `client.rs:4174` |
| `bed_pre_click_ms` | default 30 | `src/config/types.rs:580` |
| `bed_spam_click_delay` | default 100 (only used when `bedtiming = false`, and in that mode the loop does not pre-click at all, it only waits for `gold_nugget`) | `src/config/types.rs:576`, `client.rs:4064-4068`, `4269-4273` |
| Give-up deadline | 70 s | `client.rs:4166-4167` |
| `MAX_FAILED_CLICKS` | 5 unexpected slot states | `client.rs:4060` |

Lead time: `pre_click_lead_ms = best_ping_ms() + 20` **only if** `adaptive_bed_enabled()` (backend
toggled, see 1.5), else the static `bed_pre_click_ms` (`client.rs:4082-4089`). Remaining time comes from
COFL `purchaseAt`, with a fallback to the bed item's own countdown, which has one-second resolution
(`parse_bed_remaining_secs`, `client.rs:4091-4112`; the comment at 4103 says COFL "almost never" sends
`purchaseAt`). So on the default configuration bed flips are timed with a 30 ms static lead against a
countdown rounded to seconds. The bot is locked in `Purchasing` for the whole wait (up to 70 s), during
which every other queued buy waits behind it.

### 2.4 Failure handling

`is_terminal_purchase_failure_message` (`src/bot/client/item_text.rs:896-904`): "You didn't participate
in this auction!", "This auction wasn't found!", "The auction wasn't found!", "You cannot view this
auction!" (also raises `NoCookieDetected`), "You cannot afford this auction!", "don't have the space
required to claim", "Your inventory is full!". Result: close window, `Idle` (`client.rs:2178-2215`).
Otherwise the processor times a buy out after 10 s (`src/main.rs:4880-4891`, `_ => 10`; `SellToAuction`
gets 15 s, claims and `CheckCookie` 60 s).

Lost races, unaffordable flips and timeouts are **not recorded anywhere** (`FlipDropReason`,
`src/state/flip_diag.rs`, counts intake drops only). The flip-tracker entry for a failed buy is never
removed (the only `tracker.remove` is on sale, `src/main.rs:2582`).

### 2.5 After a purchase (`BotEvent::ItemPurchased`, `src/main.rs:2215-2565`)

- Tracker updated with the real price; `expected_profit = target - price - calculate_ah_fee(target)`.
- `ClaimPurchasedItem` enqueued at `Normal` unless `is_inventory_near_full()`
  (`NEAR_FULL_SLOT_THRESHOLD = 4`, `client.rs:273`). Duplicate claims collapse
  (`src/state/command_queue.rs:55-69`).
- `record_ah_profit(p)` adds the theoretical profit to the session total (`src/main.rs:2394-2396`).
- Finder flips wait `COFL_LISTING_GRACE_SECS = 150` and then ask the finder for fresh pricing
  (`src/main.rs:2316-2369`).
- Purchase is reported to the backend; legendary/divine webhooks fire.

### 2.6 Relisting

Sell price and duration are **COFL's**, not local:

- `CoflEvent::CreateAuction` (`src/main.rs:4140-4329`) takes `price` and `duration` from the message and
  enqueues `SellToAuction { ..., priced_count: 1 }` at `High`. The duration is whatever COFL was told via
  `/cofl set listhours <auction_duration_hours>` (default 24, `src/config/types.rs:600`,
  `src/main.rs:2158-2190`).
- Skipped when the original flip's `target - buy - fee < 0` (`src/main.rs:4204-4244`): "Don't list - keep
  item in inventory". There is no fallback (no list at lowest BIN, no alert beyond a chat line), so the
  item occupies an inventory slot indefinitely.
- Skipped by `relist_block_reason` (`src/config/types.rs:848-876`): item id in `do_not_relist_ids`
  (default `["HYPERION","TERMINATOR"]`), finder in `do_not_relist_finders` (default `["craftcost"]`),
  or expected profit over `do_not_relist_over_profit` (default `200_000_000`).
- Skipped for `is_unauctionable` item ids (in-memory set, `client.rs:163-179`).
- Deferred up to 30 s during an AH flip window.
- Finder flips: `ListInstructions` (`src/main.rs:4509-4592`) and the auto-lister
  (`src/main.rs:6446-6634`) list at the finder's `listAt` with `auction_duration_hours`, 300 s per-name
  cooldown.

GUI flow (`BotState::Selling`, `client.rs:5266-5618`): `/ah` -> slot 15 -> "Create Auction" -> slot 48
(BIN) -> item -> slot 31 price sign -> slot 33 -> slot 16 duration sign -> slot 29 -> slot 11. Every
window event costs a fixed `300 ms` wait (`client.rs:5272`) plus a fixed `200 ms` before each click
(`5300`, `5320`, `5336`/`5404`, `5541`, `5562`, `5571`, `5588`, `5607`), another `300 ms` between placing the
item and opening the price sign (`5385`/`5463`/`5545`) and `500 ms` after the final confirm (`5609`).
Summing those sleeps over the 8 window events gives roughly 4 to 5 s per listing before network round
trips (an estimate from the constants, not a measured figure; the processor's own ceiling for
`SellToAuction` is 15 s). No buy can run in that time: the command is enqueued `High` and not
interruptible, and `Selling` does not `allows_commands()` (`src/types.rs:272-274`).
After a listing the processor rests `max(command_delay_ms, auction_listing_delay_ms)` = 1500 ms by
default, cut short only if a buy is queued (`rest_unless_critical`, `src/main.rs:397-411`).

Fees: `calculate_ah_fee` (`src/app/util.rs:12-20`): `< 10M` 1 %, `< 100M` 2 %, else 2.5 %. It models the
listing fee only. It does not model the duration fee or any claim tax on collected coins, so
"expected profit" may be optimistic. [UNVERIFIED] Whether Hypixel currently charges a duration fee and a
claim tax, and at what rates, was not confirmed here: the official wiki (`wiki.hypixel.net`) now redirects
to a shutdown notice, so check in game before trusting the model for thin-margin flips.

Slot limits:
- "Create Auction" lore containing `maximum` or `limit` sets `auction_at_limit` (`client.rs:5308-5317`).
- While `is_auction_at_limit()` every `SellToAuction` is **dropped, not deferred**
  (`src/main.rs:4694-4706`); same for `is_auction_slot_blocked()` (`src/main.rs:4859-4871`). Relisting
  then depends on COFL re-sending `createAuction`, or the inventory upload / `sellinventory` cycle.
- The flag clears on a sale (`client.rs:2330-2333`), a cancel (`client.rs:2253-2256`), a successful
  listing (`client.rs:2493`) or the idle failsafe.
- "You already have an item in the auction slot": click slot 13, close, retry after
  `AUCTION_RETRY_AFTER_STUCK_ITEM_MS = 2000`, up to `MAX_AUCTION_STUCK_ITEM_RETRIES = 3`, then set
  `auction_slot_blocked` (`client.rs:2367-2426`).
- "You cannot auction this item" -> `mark_unauctionable(id)` until restart (`client.rs:2341-2366`).

Sold / unsold:
- `ItemSold` (`src/main.rs:2566-2715`) enqueues `ClaimSoldItem` at `High`. Realised profit
  `price - buy_price - calculate_ah_fee(price)` and `time_secs` are computed for the webhook, chat line
  and backend report only.
- Periodic `ClaimSoldItem` every `PERIODIC_AH_CLAIM_CHECK_INTERVAL_SECS = 300`, only when idle and the
  queue is empty (`src/main.rs:27`, `5484-5509`). "Claim All" is used unless `only_claim_own_auctions`
  (`client.rs:5026-5040`).
- Expired auctions are claimed back (`is_claimable_auction_slot` matches expired status) and then rely on
  COFL to send a new `createAuction`. **There is no local reprice / undercut logic.** An item that does
  not sell in `auction_duration_hours` is simply relisted at whatever COFL says next.
- Idle failsafe (`INVENTORY_IDLE_SELLINVENTORY_SECS = 30*60`, `src/main.rs:30`, `5511-5608`): after
  30 min without a listing it clears `auction_at_limit`, `auction_slot_blocked`, `bazaar_at_limit`,
  enqueues both claims, uploads inventory and sends `sellinventory`.

---

## 3. Bazaar flipping

### 3.1 Intake (`CoflEvent::BazaarFlip`, `src/main.rs:3395-3589`; duplicated for chat-parsed recs at `3838-3952`)

Gates in order: `enable_bazaar_flips` -> intake paused -> COFL authenticated -> startup ->
BUY while `is_bazaar_at_limit()` -> `is_bazaar_daily_limit()` (both sides) -> BUY while
`bazaar_tracker.has_filled_orders()` -> `bazaar_flips_paused` (AH flip window) -> BUY while
`is_inventory_near_full()` -> unstackable items capped at `empty_slots - 2`.

**Amount and unit price are taken verbatim from COFL.** No local sizing against purse, no spread or
margin check against the live order book, no check that the price is still top of book when the order is
finally placed. BUY is enqueued at `Normal`, SELL at `Critical`, both interruptible.

### 3.2 Placement (`BotState::Bazaar`, `client.rs:4432-4753`)

`/bz <itemTag>` when a tag is present, else title-cased name (`client.rs:3626-3637`). Flow: search result
-> "Create Buy Order" / "Create Sell Offer" -> "Custom Amount" sign (buy only) -> "Custom Price" sign ->
confirm slot 13. Polling is tight (20 ms) with caps of 1500 ms / 800 ms. A 250 ms wait after confirm
catches the rejection chat lines (`client.rs:4668`).

- "Your price isn't competitive enough" sets `bazaar_order_rejected` (`client.rs:2622-2629`). The order
  is abandoned; **no retry at an adjusted price** (`client.rs:4672-4673`).
- "You reached your maximum of N Bazaar orders" sets `bazaar_at_limit`; it clears when coins are
  collected (`client.rs:2594-2610`) or when a Manage Orders pass finds nothing actionable
  (`client.rs:5878`).
- `BAZAAR_ITEM_RECLICK_MS = 1000`: one re-click if the item page did not open (comment: Hypixel ignores
  about 9 % of those clicks, `client.rs:4579-4601`).
- `is_duplicate_sell` suppresses an identical SELL within `DUPLICATE_SELL_WINDOW = 120 s`
  (`client.rs:187`, `3650-3660`).
- Sell method is always a **sell offer** at COFL's price. Instasell is used only as an
  inventory-full fallback (3.5).

### 3.3 Queue rules that drop bazaar work (`src/state/command_queue.rs`, `src/main.rs:4599-4993`)

- `BAZAAR_RECOMMENDATION_MAX_AGE_MS = 60_000`: queued bazaar buy/sell older than 60 s is dropped
  (`command_queue.rs:10`, `231-259`, only evaluated from `peek()`).
- `MAX_QUEUE_SIZE = 5`: excess trimmed from the back, except `BazaarSellOrder | SellToAuction |
  ManageOrders | PurchaseAuction` (`command_queue.rs:16`, `105-127`). So bazaar BUY orders are the first
  thing lost under load.
- During an AH flip window (`countdown`, 20 s, extendable, `src/main.rs:4352-4433`)
  `should_drop_bazaar_command_during_ah_pause` **drops** `BazaarBuyOrder` and defers `ManageOrders`
  (`src/main.rs:326-344`).
- Per-command timeouts: bazaar orders 20 s, `ManageOrders` 15 s (`src/main.rs:4880-4891`).

### 3.4 Fill detection, collection, cancel, re-price

- Fill: chat "[Bazaar] Your Buy Order/Sell Offer for X was filled!" -> `BazaarOrderFilled`
  (`client.rs:2631-2643`) -> tracker marks filled, requests `/cofl bz l` and `/cofl bz h`, enqueues
  `ManageOrders { cancel_open: false }` at `High` (`src/main.rs:3095-3185`).
- Periodic check every `bazaar_order_check_interval_seconds` (default 60; the comment at
  `src/main.rs:5323` says 30) after a 120 s startup delay, with an extra 90 s wait when the inventory is
  full (`src/main.rs:5322-5401`). It is skipped entirely when nothing is filled and
  `bazaar_order_cancel_minutes_per_million == 0` (`src/main.rs:5362`).
- **Manage Orders processes exactly one order per cycle** (`client.rs:5651-5654`), then closes the window,
  goes `Idle` and re-queues itself at `Normal` if nothing is queued (`client.rs:6478-6491`). Internal
  deadline 10 s (`client.rs:3824-3825`), external 15 s. With N filled orders this is N full `/bz` round
  trips. The code comment gives the reason: "so bazaar flips aren't blocked".
- Pick order in collect-only mode (`client.rs:5820-5863`): claimable SELL, claimable BUY (skipped when
  inventory full), then age-cancel SELL, then age-cancel BUY.
- Age cancel, `should_cancel_open_order_due_to_age` (`client.rs:7724-7759`): never before
  `MIN_ORDER_AGE_BEFORE_CANCEL_SECS = 300`; then
  `cancel_secs = bazaar_order_cancel_minutes_per_million * max(total_value / 1M, 1.0) * 60`. With the
  default `1`, a 1M order is cancelled after 5 min (the floor), a 20M order after 20 min, a 100M order
  after 100 min. Orders with no placement log entry are never age-cancelled. This is purely time based:
  **it does not look at whether the order has been undercut**.
- Re-price: there is no local re-price. A cancelled order's coins/items return and COFL may recommend
  again. COFL-initiated `cancelOrder` is honoured (`src/main.rs:3590-3664`, targeted `ManageOrders` at
  `Critical`).
- Partial fills: collected via the "Order options" Collect button with `claimed_amount` from the
  "Filled: X/Y" lore (`client.rs:6144-6168`). **A partially filled BUY order is then cancelled**
  if older than 5 min ("prefer immediate sell via cofl", `client.rs:6169-6235`), which gives up the queue
  position of the remainder.
- `MAX_CANCEL_RETRIES = 5`, `ORDER_ACTION_CONFIRMATION_TIMEOUT_SECS = 8` (`client.rs:260-264`).
- Startup runs `ManageOrders { cancel_open: true }` (`client.rs:9299-9311`, skipped when bazaar flips are
  off): open orders are cancelled on every (re)start, one per cycle via the self re-queue at
  `client.rs:6478-6491`, except orders with a placement log entry younger than 5 min
  (`is_order_below_min_cancel_age`, `client.rs:7766-7783`; an order with no log entry counts as old
  enough). This also happens after every humanization rest break, since a rest break restarts the process
  (`src/main.rs:6126-6129`).

### 3.5 Inventory full ("selling mode", `src/main.rs:4708-4820`)

When `is_inventory_full()` (flag set by chat lines "don't have the space required to claim", "stashed
away", "Inventory full?" and fewer than `MIN_FREE_SLOTS_FOR_BUY = 2` empty slots, `client.rs:269`,
`2645-2700`), the processor drops everything except `SellToAuction | BazaarSellOrder | ManageOrders |
ClaimSoldItem | SellInventoryBz | CancelAuction`, asks COFL for `sellinventory` at most every 60 s, and
**enqueues `SellInventoryBz` at most once per `FORCE_INSTASELL_SECS = 90`** = bazaar "Sell Inventory Now"
(`src/main.rs:4618`, `4799-4817`; GUI flow `client.rs:6504-6548`, which confirms "Selling whole inventory").
Two details the name hides: (a) this is not a timer, it runs only at the moment a non-selling command is
dequeued and dropped in selling mode; (b) `last_instasell_clear` starts at `now - 300 s`
(`src/main.rs:4617`), so the **first** such drop triggers the instasell immediately, with no 90 s of
waiting first. It sells whatever the bazaar accepts from the inventory at instant-sell prices, so it can
realise a loss on bazaar stock that was bought with buy orders, and the proceeds are not accounted
anywhere.
`SELLING_MODE_RECHECK_SECS = 30` force-clears the flag to recheck (`src/main.rs:4623`, `4715-4721`).

### 3.6 Bazaar accounting defects

- `BazaarOrderCollected` (`src/main.rs:2856-3045`): sell profit =
  `sell_total * (1 - bazaar_tax_rate/100) - buy_ppu * actual_amount`.
- `take_buy_cost` removes the **whole** cost-basis entry (`src/bazaar_tracker.rs:345-352`) even when only
  part of the stock was sold, so the remainder later falls back to `/cofl bz l` per-item totals
  (`src/main.rs:2926-2932`) or `None`.
- `ProfitTracker::record_bz_profit` is never called; `bz_total` is overwritten from `/cofl bz l`
  (`src/main.rs:3804`) or `/cofl bz h` "Total Profit" (`src/main.rs:1879-1880`).
- `BazaarFlipConfig::default()` (`max_buy_orders: 10, max_sell_orders: 10`,
  `src/handlers/bazaar_flip_handler.rs:81-88`) is dead config; the real cap is whatever Hypixel rejects.

---

## 4. Config options that affect profit or selection

File: `config.toml` next to the executable, rewritten on every load (`src/config/loader.rs:17-36`).
Field definitions `src/config/types.rs:55-508`, defaults `518-646`.

| Name (aliases) | Type | Default | What it does | Where read |
|---|---|---|---|---|
| `websocket_url` | String | `"wss://sky.coflnet.com/modsocket"` | Primary flip source | `types.rs:95`, `websocket/client.rs:198` |
| `multisocket_urls` | Vec<String> | `[]` | Extra COFL sockets (extra accounts/regions), AH flips only, UUID deduped | `types.rs:105`, `main.rs:860-1097` |
| `finder_ws_url`, `finder_ws_token` | Option<String> | None | Private finder socket | `types.rs:113-117` |
| `finder_report_purse` | bool | `false` | Send purse/worth/slots to the finder every 5 s | `types.rs:126`, `main.rs:1152-1180` |
| `finder_auto_list` | bool | `true` | Auto-list finder purchases at `listAt` | `types.rs:135`, `main.rs:6446-6634` |
| `enable_ah_flips` | bool | `true` | Master switch for AH buys | `types.rs:175`, `main.rs:3266+` |
| `enable_bazaar_flips` | bool | `true` | Master switch for bazaar orders | `types.rs:170`, `main.rs:3395+` |
| `skip` (`fastbuy`) | bool | `false` | Pre-click Confirm in the same burst as the buy click | `types.rs:192`, `main.rs:1128-1134`, `client.rs:3585`, `4318` |
| `bedtiming` (`freemoney`) | bool | `true` | Timed 20 ms click burst at grace-period end; `false` = passive wait for the nugget | `types.rs:200`, `client.rs:4064-4273` |
| `bed_pre_click_ms` | u64 | `30` | Static lead before `purchaseAt` | `types.rs:216`, `client.rs:4082-4089` |
| `bed_spam_click_delay` | u64 | `100` | Interval variable used only when `bedtiming = false` (effectively unused: that mode does not click) | `types.rs:210`, `client.rs:4067` |
| `command_delay_ms` | u64 | `500` | Rest after every queue command (cut short when a buy is queued) | `types.rs:207`, `main.rs:4604` |
| `auction_listing_delay_ms` | u64 | `1500` | Rest after a listing (`max` with `command_delay_ms`) | `types.rs:222`, `main.rs:4605` |
| `auction_duration_hours` | u64 | `24` | Sent as `/cofl set listhours`; used directly for finder listings | `types.rs:243`, `main.rs:2158-2190`, `4540`, `6469` |
| `max_items_in_inventory` | u64 | `12` | Sent as `/cofl set maxitemsininventory`; COFL stops sending flips above it | `types.rs:260`, `main.rs:2154-2176` |
| `do_not_relist_ids` | Vec<String> | `["HYPERION","TERMINATOR"]` | Hold instead of relisting | `types.rs:147`, `848-876`, `main.rs:4248+` |
| `do_not_relist_finders` | Vec<String> | `["craftcost"]` | Hold flips from these finders | `types.rs:154` |
| `do_not_relist_over_profit` | u64 | `200_000_000` | Hold when expected profit exceeds this | `types.rs:161` |
| `remove_drill_parts` | bool | `false` | Strip drill parts before listing | `types.rs:186`, `client.rs:2132` |
| `only_claim_own_auctions` | bool | `false` | Co-op: never press "Claim All" | `types.rs:254`, `client.rs:5026` |
| `bazaar_order_check_interval_seconds` | u64 | `60` | Period of the Manage Orders check | `types.rs:226`, `main.rs:5335` |
| `bazaar_order_cancel_minutes_per_million` (`bazaar_order_cancel_minutes`) | u64 | `1` | Age-cancel scale; `0` disables age cancel and the periodic check when nothing is filled | `types.rs:232`, `client.rs:7724`, `main.rs:5362`, `5408` |
| `bazaar_tax_rate` | f64 | `1.25` | Tax % used in bazaar profit maths only (does not change behaviour) | `types.rs:239`, `main.rs:2907` |
| `auto_cookie` | u64 | `0` | Buy a booster cookie when under N hours (no cookie = cannot view auctions) | `types.rs:263`, `client.rs:3769` |
| `humanization_enabled` | bool | `false` | Random rest breaks | `types.rs:456`, `main.rs:6126+` |
| `humanization_min/max_interval_minutes` | u64 | `45` / `120` | Time between breaks | `types.rs:460-464` |
| `humanization_min/max_break_minutes` | u64 | `2` / `10` | Break length | `types.rs:468-472` |
| `stealth_enabled` | bool | `false` | Session pacing with long breaks and a daily cap | `types.rs:482` |
| `stealth_min/max_session_minutes` | u64 | `60` / `300` | Online session length | `types.rs:486-490` |
| `stealth_min/max_break_minutes` | u64 | `30` / `180` | Offline break length | `types.rs:494-498` |
| `stealth_daily_online_minutes` | u64 | `600` | Daily online budget | `types.rs:504` |
| `proxy_*`, `account_proxies` | | off | Route the game connection through a proxy (adds latency) | `types.rs:295-330` |
| `backend_enabled`, `backend_url` | bool, String | `true`, `"wss://backend.auctionflipper.bz/ws"` | Third-party backend, remote control, adaptive bed toggle | `types.rs:440-444` |
| `share_legendary_flips` | bool | `true` | Publish >= 100M flips | `types.rs:404` |

Environment variables: `BAF_MAX_GAIN_PER_HOUR` and `BAF_RAMP_HOURS` (default 6, ramps 25 % -> 100 %)
(`src/state/earnings.rs:55-59`). **The cap is not enforced**: `ENVELOPE.capped()` is only called from the
dead `FlipHandler::handle_flip` (`src/handlers/flip_handler.rs:336`); the live code only samples and logs
"CAPPED" (`src/main.rs:1219-1241`). `BAF_CLICK_GAP_MS` (default 0 = off) is a minimum spacing between
clicks (`click_gate`, `client.rs:8178-8187`, `8214-8248`): a click closer than the floor to the previous
one is dropped. Any non-zero floor therefore drops the skip pre-click (sent in the same burst as the buy
click), and a floor above 20 ms also drops bed-burst clicks (`BED_TIMING_CLICK_INTERVAL_MS = 20`); the
doc comment suggests 60. `BAF_VANILLA_CLICK` (`client.rs:8017`).

**Settings that do not exist** (and that owners usually expect): min profit, min profit %, max buy price,
purse reserve, finder whitelist/blacklist, item/tag blacklist for buying, max AH slots to use, max
concurrent bazaar orders, max coins per bazaar order, bazaar margin floor. All of those must be set on
the COFL side (`/cofl set ...` or the Coflnet website).

---

## 5. Profit accounting

`src/profit.rs` (`ProfitTracker`, `MAX_POINTS = 5000`):

| Number | What it really is | Source |
|---|---|---|
| `ah_total` | **Theoretical**: sum of `target - buy - fee(target)` accrued at purchase | `main.rs:2283-2284`, `2394-2396` |
| `realized_ah` | Parsed from COFL's chat reply to `/cofl profit <ign> <days>` | `main.rs:1864-1875` |
| `bz_total` | Overwritten from `/cofl bz l` sum or `/cofl bz h` "Total Profit" | `main.rs:3804`, `1879-1880` |
| Per-sale realised profit and time-to-sell | Computed in `ItemSold`, sent to webhook / chat / backend, **not stored** | `main.rs:2566-2715` |
| Reaction time | last 200 samples, in memory | `src/state/reaction_timing.rs`, `client.rs:3437` |
| Buy speed (view open -> escrow) | chat line + webhook field | `client.rs:2148-2177` |
| Intake drops | counters per `FlipDropReason`, log throttled to `LOG_THROTTLE_SECS = 120` | `src/state/flip_diag.rs` |
| Click fingerprint | sent / under 50 ms apart / suppressed | `client.rs:8189-8207` |

Known corruption: the flip tracker is keyed by lower-cased colour-stripped **item name**
(`src/main.rs:3387-3393`), so two concurrent flips of the same item overwrite each other's `target`,
buy price, finder and timestamps; relist blocking, the negative-profit skip and the sale profit then use
the wrong flip.

Missing for a data-driven tuning loop:

1. A persistent per-flip record keyed by **auction UUID**: received_at, finder, item tag, `startingBid`,
   `target`, `profitPerc`, attempt outcome (bought / lost to another buyer / unaffordable / not found /
   timeout / bed gave up), timings (reaction, view open, buy click, confirm, escrow), list price, list
   time, sold price, sold time, fees.
2. Win rate per finder, per price band, per bed/non-bed, per hour of day.
3. Realised versus expected profit per flip (how often COFL's `target` is reached; average haircut).
4. Time-to-sell and capital-lock per flip (coins x hours), expiry count, relist count.
5. Losses: negative-profit items held, instasell dumps, cancelled bazaar orders, undercut orders.
6. Opportunity cost: flips dropped because inventory was full, AH at limit, in a rest break, or queued
   behind a bed wait; bazaar recs dropped by the 60 s age rule, queue trim or AH window.
7. Bazaar per-order record: placed price/amount, fill time, fill fraction, cancel reason, round-trip
   profit with FIFO cost basis.

---

## 6. Rate limits and pacing that cost profit

| Mechanism | Cost | Reference |
|---|---|---|
| Single serial command queue; a buy only pre-empts commands enqueued as *interruptible*. `SellToAuction` is enqueued `High, false` (not interruptible, `main.rs:4310-4317`), the periodic `ClaimSoldItem` is not interruptible (`main.rs:5504`), the sale-triggered one is (`main.rs:2574`), bazaar orders are | A flip that arrives mid-listing waits for the listing to finish (about 5 s estimated from the fixed sleeps, 15 s timeout ceiling) | `main.rs:4599-4993`, `4896-4935`, `types.rs:272-274` |
| `WINDOW_CLOSE_DELAY_MS = 150` before any command when a window is open | +150 ms on a buy that follows GUI work | `client.rs:3372-3380` |
| Post-command rest `command_delay_ms = 500`, after listing 1500 | Throughput of sell/claim/bazaar work only; a queued buy ends the rest at once (`rest_unless_critical`) | `main.rs:4604-4605`, `397-411` |
| Completion poll 25 ms while a command runs (`main.rs:4908-4922`); bot command channel `recv` with a 200 ms timeout (`client.rs:3336`) | **No dispatch latency for buys**: both waits end the moment a command is enqueued (`notified()` / `recv`), and the 25 ms sleep is skipped while a buy is queued. Already fixed in this fork (README "Less waiting in the queue") | `main.rs:397-411`, `4630-4638`, `4908-4922` |
| Fixed sleeps in listing flow (300 ms per window + 200 ms per click) | about 4-5 s per listing | `client.rs:5272-5609` |
| Fixed 300 ms sleeps in claim flows; 1.5 s follow-up watchdog | about 1-2 s per claim | `client.rs:4908`, `4999`, `5016`, `5078`, `5126` |
| One bazaar order per Manage Orders cycle | N filled orders = N `/bz` round trips | `client.rs:5651-5654` |
| 5 s GUI watchdog on stuck windows | Worst-case stall per failed GUI step | comments at `client.rs:185-186`, `4372-4373` |
| Bed wait holds `Purchasing` up to 70 s | Blocks all other buys | `client.rs:4166-4167` |
| AH window `countdown`: bazaar paused 20 s, BUY orders dropped | Lost bazaar recs | `main.rs:4352-4433`, `326-344` |
| Bazaar rec max age 60 s, `MAX_QUEUE_SIZE = 5` | Lost bazaar recs under load | `command_queue.rs:10`, `16` |
| Inventory-full selling mode | **All AH flips dropped at intake**, bazaar BUYs dropped | `main.rs:3266-3394`, `4708-4820` |
| `is_inventory_near_full()` (<= 4 empty) | Purchased items not claimed; bazaar BUYs dropped | `client.rs:273`, `1313-1316` |
| AH slot limit | `SellToAuction` dropped; inventory then fills; then flips are dropped | `main.rs:4694-4706` |
| Humanization break (off by default) | Full process restart; intake paused, queue cleared, flips during the break discarded; all open bazaar orders older than 5 min cancelled at restart | `main.rs:6126-6444`, `1499-1513` |
| Stealth (off by default) | 30-180 min offline blocks, 600 min/day budget | `types.rs:482-504` |
| Login pacing | `BASE_GAP 5 s`, `MAX_GAP 300 s`, `MAX_PER_WINDOW 6` per `WINDOW 600 s` | `src/login_pacing.rs:25-33` |
| `BAF_CLICK_GAP_MS` (off) | Suppresses sub-floor clicks, including the skip pre-click | `client.rs:8178-8248` |
| `STALL_THRESHOLD_SECS = 15*60` | Stall detection only after 15 min | `main.rs:87` |

---

## 7. Tests and tooling

- Toolchain: `rust-toolchain.toml` pins `nightly-2026-08-19` (later rustc fails on azalea-core
  `FixedBitSet<const N>`, E0284; same pin in `.github/workflows/ci.yml`).
- Build: `cargo build --release` (`run.sh`); release profile `opt-level=3, lto=true, codegen-units=1,
  strip=true` (`Cargo.toml`). Binaries: `frikadellen_baf` (`src/main.rs`), `FrikadellenBAF-loader`
  (`src/loader.rs`). Azalea comes from git (`TreXito/azalea` rev `f84e1a9b`) with a local patch
  `deps/azalea-client`.
- CI (`.github/workflows/ci.yml`): `cargo test --verbose`, `cargo fmt --all -- --check`, clippy.
- Tests: 443 `#[test]` / `#[tokio::test]` functions in 35 source files (largest: `src/bot/client.rs` 95,
  `src/config/types.rs` 54, `src/main.rs` 35, `src/websocket/client.rs` 27, `src/web/server.rs` 27,
  `src/bazaar_tracker.rs` 27, `src/state/command_queue.rs` 10) and 18 integration tests in `tests/`
  (`vanilla_chat_checksum.rs`, `vanilla_click_prediction.rs`, `vanilla_known_packs.rs`,
  `vanilla_profile_hash.rs`, `vanilla_quick_move.rs`), which are all protocol-fidelity tests.
  They cover parsing, queue ordering, config defaults, tracker reconciliation and helper predicates such
  as `reactive_confirm_due`. **No test exercises a flip decision end to end**, because there is no
  decision function to test: intake logic is inline in a 7000-line `main()` closure. There is no
  replay harness, no recorded-session fixture, no simulator of the Hypixel GUI.
- Build check in this checkout (run 2026-12-18, as reported by the first pass; [UNVERIFIED] except the
  `cargo test ... command_queue` line, which was re-run and reproduced):
  - `cargo metadata --offline` **failed**: the azalea git dependency was not in the local cargo cache
    ("can't checkout from 'https://github.com/TreXito/azalea': you are in the offline mode").
  - `cargo metadata --locked` (online) succeeded: 501 packages resolved, `Cargo.lock` unchanged. This
    step downloaded the pinned nightly toolchain and the crates into `~/.rustup` / `~/.cargo`.
  - `cargo check --locked --offline --bin frikadellen_baf` then **passed** in 1 m 31 s (dev profile), one
    future-incompat warning for `nix v0.29.0` / `v0.30.1`, no errors.
  - `cargo test --locked --offline --lib command_queue` **passed**: 10 passed, 0 failed, 398 filtered
    out (so the library target holds 408 unit tests), test build 1 m 46 s.
  - Not run: the full `cargo test` (bin tests and the `tests/` integration files), `cargo build
    --release` (LTO, single codegen unit; expect it to be much slower), `cargo fmt --check`, clippy.
  - Only `target/` (gitignored) was created inside the repository; `git status` shows no tracked change.

---

## 8. Improvement opportunities, in priority order

Each entry: where, why it helps, how to measure, risk. Items 1 and 2 are prerequisites for measuring
everything else.

### P0. Per-flip ledger keyed by auction UUID
- Where: tracker insert `src/main.rs:3387-3393`; purchase `2215-2565`; sale `2566-2715`; failure paths
  `src/bot/client.rs:2178-2215`, `4331-4370`, `4181-4187`; new module next to `src/profit.rs`.
- Why: fixes the name-collision corruption and creates the data set every other change needs (win rate
  per finder, realised vs target, time to sell, capital lock).
- Measure: append-only JSONL/SQLite row per flip; verify row count equals `flip_diag.accepted`; compare
  ledger realised total against `/cofl profit`.
- Risk: low (additive). Needs the item UUID carried from purchase to listing to sale; sale chat lines
  carry only the name, so matching must go through the listing record (`note_listing_time`,
  `auction_ownership`).

### P1. Record lost races and failure reasons
- Where: `src/bot/client.rs:4331-4370` (slot 31 potato / poisonous_potato / feather), `2178-2215`
  (terminal chat failures), `src/main.rs:4880-4891` (timeouts), `src/state/flip_diag.rs`.
- Why: today a lost flip is invisible. Win rate per finder/price band tells the owner which COFL
  finders and price ranges are actually winnable from this VPS, which is the single most useful tuning
  input.
- Measure: `attempted`, `bought`, `lost_already_bought`, `lost_unaffordable`, `not_found`, `timeout`
  counters per finder; win rate = bought / attempted.
- Risk: low.

### P2. Local buy-side guard rails (configurable, default permissive)
- Where: intake `src/main.rs:3266-3372`; config `src/config/types.rs`.
- What: `min_profit`, `min_profit_percent`, `max_buy_price`, `purse_reserve`, finder allow/deny list,
  item deny list; affordability check using `get_purse()` (`src/bot/client.rs:1114`) before enqueueing.
- Why: skips flips that cannot be afforded (each costs a full `/viewauction` cycle and blocks the queue)
  and lets the owner cut finders that the ledger shows to be losers without touching COFL settings.
  [UNVERIFIED] How often unaffordable flips actually arrive is unknown: the bot uploads the scoreboard
  (purse) to COFL every 5 s and COFL may already filter on it. Measure with P1 before building this.
- Measure: fraction of attempts ending in `poisonous_potato` / "cannot afford" before vs after; realised
  profit per attempt.
- Risk: medium. A filter that is too strict silently removes volume; ship with defaults that change
  nothing, log every local reject with a reason (`FlipDropReason` variants).

### P3. Do not drop `SellToAuction` at the AH limit; queue and retry on slot free
- Where: `src/main.rs:4694-4706`, `4859-4871`; clear points `src/bot/client.rs:2253-2256`, `2330-2333`.
- Why: a dropped listing leaves the item in the inventory until COFL re-sends or the 30 min idle
  failsafe fires; meanwhile inventory fills and AH flips are dropped at intake.
- Measure: time from purchase to listed (ledger), minutes per day spent in inventory-full mode, count
  of `FlipDropReason::InventoryFull`.
- Risk: low-medium; must avoid the `/ah` spam loop the drop was added to prevent (keep a parked list,
  release one entry per freed slot).

### P4. Replace the 90 s forced bazaar "Sell Inventory Now"
- Where: `src/main.rs:4618`, `4799-4817`; flow `src/bot/client.rs:6504-6548`.
- Why: instaselling the whole inventory crosses the spread plus `bazaar_tax_rate` on every bazaar
  position; it can also sell items the owner wanted to hold. Prefer sell offers for the specific items,
  and instasell only items whose spread is under a threshold, or only after N minutes.
- Measure: coins received by instasell vs the tracked buy cost (needs P0 bazaar rows); frequency of
  the "Inventory still full" log line.
- Risk: medium; the fallback exists because inventories did get stuck, so keep a last resort with a
  longer timer and a per-item loss cap.

### P5. Bazaar order book awareness (undercut detection and re-price)
- Where: `should_cancel_open_order_due_to_age` `src/bot/client.rs:7724-7759`; Manage Orders
  `5619-6500`; rejection `2622-2629`, `4672-4673`.
- Why: orders are cancelled on age only. An order undercut after one minute sits dead for at least
  5 min (longer for big orders); an order that is still top of book is cancelled when the timer expires.
  "price isn't competitive enough" abandons the rec instead of retrying one tick better.
- How: use the public Hypixel bazaar API (`hypixel_api_key` exists in config) or the item page top
  order to decide cancel/re-place.
- Measure: fill rate and median time to fill per order; share of orders cancelled unfilled.
- Risk: medium; more order actions per hour, and re-pricing races other bots (order-update cooldowns).

### P6. Collect more than one bazaar order per Manage Orders visit
- Where: `src/bot/client.rs:5651-5654` and the per-order close/Idle at `5873-5880`, `6253-6260`.
- Why: N fills cost N full `/bz` cycles plus `command_delay_ms` between them, so coins and order slots
  are recycled late. [UNVERIFIED] The per-cycle duration (the earlier draft said 1-2 s) was not measured.
  The effect on buys is smaller than it looks: the fill-triggered `ManageOrders` is enqueued
  interruptible (`src/main.rs:3176-3182`), so a buy pre-empts it; only the periodic and re-queued ones
  (`main.rs:5391-5397`, `client.rs:6482-6489`) are not interruptible.
- Measure: time from "was filled!" chat line to "Claimed" chat line; ManageOrders commands per hour.
- Risk: medium; the single-order design was chosen so buys are not blocked, so loop only while
  `critical_queued()` is false and keep the 10 s deadline.

### P7. Stop cancelling the remainder of partially filled BUY orders by default
- Where: `src/bot/client.rs:6169-6235`.
- Why: cancelling gives up queue priority on an order that is demonstrably filling.
- Measure: A/B by item: realised profit per coin-hour with and without the cancel.
- Risk: low; make it a config flag.

### P8. Fix bazaar cost basis (FIFO / partial consumption)
- Where: `take_buy_cost` `src/bazaar_tracker.rs:345-352`, `record_buy_cost` `326-341`, consumer
  `src/main.rs:2856-3045`; unused `record_bz_profit` in `src/profit.rs`.
- Why: realised bazaar profit is wrong after any partial sell, so bazaar tuning cannot be evaluated.
- Measure: unit tests with partial fills; reconcile against `/cofl bz h`.
- Risk: low.

### P9. Prioritise queued buys by expected value, not arrival order
- Where: `src/state/command_queue.rs:87-98`.
- Why: when two flips arrive in the same burst the larger one may wait behind the smaller; a bed flip
  can hold the queue for up to 70 s (`src/bot/client.rs:4166`).
- How: order pending `PurchaseAuction` by `target - starting_bid` (non-bed first), and skip a bed wait
  when a ready nugget flip is queued.
- Measure: ledger: profit of flips lost while another buy was in progress.
- Risk: medium; a late attempt on the first flip is usually a loss anyway, so reorder only among
  commands not yet started.

### P10. Bed timing: expose adaptive lead locally and tune `bed_pre_click_ms`
- Where: `src/bot/client.rs:4082-4089`; `src/hypixel_ping.rs:39-73`; `src/backend/mod.rs:454-466`.
- Why: adaptive lead (`ping + 20`) can only be enabled by the third-party backend.
  [UNVERIFIED] Whether the static 30 ms lead is right for a given VPS ping is a guess; only the bed win
  rate per lead value can answer it.
- Measure: bed win rate (`via_bed` already exists on `ItemPurchased`) per lead value.
- Risk: low; clicking early on a bed is harmless within the 5-per-500 ms budget.

### P11. Enable and measure `skip` (`fastbuy`)
- Where: `src/config/types.rs:192`; `src/bot/client.rs:3585-3597`, `4395-4425`.
- Why: default `false` costs about one round trip on every non-bed buy. The code already guards against
  double escrow (`reactive_confirm_due`).
- Measure: buy speed p50/p90 and win rate with `skip = true` vs `false`.
- Risk: the pre-click targets a predicted container id; a wrong prediction clicks a non-existent
  window (anti-cheat exposure noted in code comments). Owner decision.

### P12. Trim fixed sleeps in listing and claim flows
- Where: `src/bot/client.rs:5272-5609` (listing), `4908`, `4999`, `5016`, `5078` (claims). The
  post-command rests (`main.rs:4604-4605`) are **not** a target for buy latency: they already end the
  moment a buy is queued.
- Why: replace fixed 300/200 ms waits with the slot-populated polling already used in the bazaar flow
  (`client.rs:4460-4528`), which shortens the window in which a flip must wait behind a
  non-interruptible listing. [UNVERIFIED] The size of the saving (the earlier draft said 4-5 s down to
  1.5-2 s) is an estimate; no listing duration has been measured.
- Measure: `SellToAuction` duration; reaction-time p90 (it includes queue wait).
- Risk: medium; these pauses are also the "human pacing" of non-critical GUI work. Keep jitter
  (`human_pause`, `client.rs:8732`).

### P13. Unsold and negative-expected items: explicit policy
- Where: `src/main.rs:4204-4244` (negative-profit skip), expired-auction reclaim in
  `src/bot/client.rs:5013-5073`.
- Why: negative-expected items sit in inventory forever and count against `max_items_in_inventory`;
  expired listings are relisted at COFL's next price with no local floor or step-down.
- How: configurable policy (list at lowest BIN minus epsilon after N hours, or alert), and a step-down
  schedule for relists bounded by buy price plus fees.
- Measure: number and coin value of held items; expiry count; recovered coins.
- Risk: medium (can lock in losses; that is the point, but it must be opt-in).

### P14. Enforce or remove `BAF_MAX_GAIN_PER_HOUR`
- Where: `src/state/earnings.rs`; dead gate `src/handlers/flip_handler.rs:336`; live sampler
  `src/main.rs:1219-1241`.
- Why: the owner may believe an earnings cap is active; it is not. Either wire `ENVELOPE.capped()` into
  intake (`src/main.rs:3266`) or delete the knob.
- Risk: enforcing it reduces profit by design.

### P15. AH fee model
- Where: `src/app/util.rs:12-20`.
- Why: models listing fee only; add duration fee and claim tax if current Hypixel rules have them, so
  expected profit and the negative-profit skip are accurate on thin flips.
- Measure: purse delta across a list -> sell -> claim cycle vs predicted.
- Risk: low.

### P16. Structural: extract decision functions and add a replay harness
- Where: intake closures in `src/main.rs:3266-3589`, processor `4599-4993`.
- Why: every item above needs unit tests; today the logic cannot be called from a test. Pure functions
  `decide_ah_flip(flip, snapshot) -> Accept | Reject(reason)` and
  `decide_bazaar_rec(rec, snapshot) -> ...` plus a JSONL replay of recorded COFL messages give an
  offline evaluation loop.
- Risk: refactor risk in a 7000-line file; do it behind identical-behaviour tests first.

### P17. Dead code to delete or wire up
- `src/handlers/flip_handler.rs` (639 lines) and most of `src/handlers/bazaar_flip_handler.rs` (842
  lines) except `parse_bazaar_flip_message`; `BazaarFlipConfig`; `record_bz_profit`;
  `CommandType::DiscoverOrders | ExecuteOrders` (`src/bot/client.rs:3867-3872`);
  `bed_spam_click_delay` (no effect in either mode).

### Owner-tunable today without code changes
- COFL side: min profit, min profit %, max cost, finders, blacklist, `maxitemsininventory`.
- `config.toml`: `skip`, `bedtiming`, `bed_pre_click_ms`, `auction_duration_hours`,
  `max_items_in_inventory`, `command_delay_ms`, `auction_listing_delay_ms`,
  `bazaar_order_check_interval_seconds`, `bazaar_order_cancel_minutes_per_million`,
  `do_not_relist_*`, `multisocket_urls`, `enable_bazaar_flips` (bazaar work competes with AH buys for the
  single queue), `humanization_*` / `stealth_*`, `backend_enabled`, `share_legendary_flips`.

---

## Verification log

Adversarial re-check on 2026-12-18 against the working tree at HEAD `537ffcb`. Every `file:line` below was
opened and read; nothing else in the repository was changed.

| # | Claim | Verdict | Source used |
|---|---|---|---|
| 1 | No local AH flip selection; six intake gates, then `PurchaseAuction` at `Critical`, not interruptible | confirmed (gate 2 wording corrected to the code comment) | `src/main.rs:3266-3394` |
| 2 | Buys go ahead of all non-buy commands, FIFO among buys; `MAX_QUEUE_SIZE = 5` trim exempts buys, sell offers, listings, `ManageOrders`; bazaar recs dropped after 60 s | confirmed | `src/state/command_queue.rs:10-16`, `87-127`, `231-259` |
| 3 | Default socket, connect URL, `VERSION = "af-3.0"`, 180-day session, forced `wss://`, TLS not verified, 5 s -> 60 s reconnect backoff, `SEEN_FLIPS_CAP = 512` | confirmed | `src/config/types.rs:518-520`, `src/websocket/client.rs:55-98`, `198-201`, `299-330`, `src/main.rs:26`, `804`, `868` |
| 4 | Inbound message types and line numbers; finder protocol fields | confirmed | `src/websocket/client.rs:252-264`, `441-694` |
| 5 | `Flip` parses only name, bid, target, finder, profit %, `purchaseAt`, uuid, `listAt` | confirmed | `src/types.rs:5-49` |
| 6 | Backend on by default with remote commands; adaptive bed timing only via backend; legendary share thresholds; `refId=9KKPN9` | confirmed (command list completed) | `src/config/types.rs:404`, `440-444`, `522`, `src/backend/mod.rs:374-605`, `src/hypixel_ping.rs:36-40`, `src/webhook.rs:37`, `1321-1324`, `src/websocket/client.rs:33-38` |
| 7 | Buy path constants: `WINDOW_CLOSE_DELAY_MS = 150`, `CONFIRM_PRECLICK_MISS_MS = 250`, `CONFIRM_PURCHASE_SETTLE_MS = 1500`, `CONFIRM_POLL_MS = 5`; fast path and fallback race on `fast_buy_clicked`; exactly one confirm click | confirmed | `src/bot/client.rs:116-149`, `3372-3380`, `3469-3601`, `4305-4430` |
| 8 | `skip` default false, `bedtiming` default true, `bed_pre_click_ms = 30`, `bed_spam_click_delay = 100` and unused for clicking | confirmed | `src/config/types.rs:191-200`, `576-582`, `src/bot/client.rs:4064-4068`, `4244-4273` |
| 9 | Bed burst 20 ms, 5 clicks per 500 ms, 5 ms detect poll, 70 s give-up, adaptive lead `ping + 20` gated on backend flag | confirmed (comment line 4100 -> 4103) | `src/bot/client.rs:4058-4112`, `4166-4174`, `4244-4263` |
| 10 | Terminal failure messages; default buy timeout 10 s; failed buys not counted; tracker entry only removed on sale | confirmed (other timeouts added) | `src/bot/client/item_text.rs:896-904`, `src/main.rs:2582`, `4880-4891` |
| 11 | Flip tracker keyed by lower-cased, colour-stripped item name | confirmed | `src/main.rs:3387-3393`, `2578-2582`, `4205` |
| 12 | Negative-expected flips are not listed; `relist_block_reason` defaults | confirmed | `src/main.rs:4204-4244`, `src/config/types.rs:550-560`, `848-876` |
| 13 | Listing flow "300 ms per window + 200 ms per click, about 4 to 5 s" | corrected: line 5609 is 500 ms, extra 300 ms sleeps listed, figure labelled as an estimate | `src/bot/client.rs:5266-5612` |
| 14 | `calculate_ah_fee` tiers 1 % / 2 % / 2.5 % | confirmed for the code; the Hypixel duration-fee / claim-tax part is unverified (official wiki now redirects to a shutdown notice) | `src/app/util.rs:12-20` |
| 15 | `SellToAuction` dropped (not deferred) at the AH limit or blocked slot | confirmed | `src/main.rs:4694-4706`, `4859-4871` |
| 16 | Bazaar intake gate order; BUY at `Normal`, SELL at `Critical`, both interruptible | confirmed | `src/main.rs:3395-3589` |
| 17 | Manage Orders handles one order per cycle, 10 s internal deadline | confirmed; added the self re-queue and the stated design reason | `src/bot/client.rs:3824-3825`, `5651-5654`, `6253-6262`, `6468-6491` |
| 18 | Age cancel: 300 s floor, `minutes_per_million * max(value/1M, 1) * 60`; no undercut check | confirmed | `src/bot/client.rs:7722-7759` |
| 19 | Startup cancels all open orders older than 5 min | corrected: one per cycle via re-queue, skipped when bazaar flips are off, unlogged orders count as old | `src/bot/client.rs:9291-9316`, `7766-7783` |
| 20 | Forced instasell "every 90 s" when the inventory is full | corrected: debounce of 90 s, event driven, and the first one fires immediately because the timer starts expired | `src/main.rs:4617-4618`, `4735-4820`, `src/bot/client.rs:6504-6548` |
| 21 | `take_buy_cost` removes the whole cost-basis entry; `record_bz_profit` never called | confirmed | `src/bazaar_tracker.rs:326-352`, `src/main.rs:2907-2922`, `src/profit.rs:97` |
| 22 | `BAF_MAX_GAIN_PER_HOUR` cap not enforced (only the dead `FlipHandler` calls `capped()`) | confirmed | `src/state/earnings.rs:54-63`, `src/handlers/flip_handler.rs:336`, `src/main.rs:1219-1241` |
| 23 | "`BAF_CLICK_GAP_MS`: any non-zero value suppresses bed-burst clicks" | corrected: only floors above the 20 ms burst interval do; any non-zero floor drops the same-burst skip pre-click | `src/bot/client.rs:8178-8248`, `4058` |
| 24 | "Queue poll 25 ms; command channel poll 200 ms: small latency on dispatch" | removed as a latency cost: both waits are woken by enqueue, and this fork's README lists that fix | `src/main.rs:397-411`, `4630-4638`, `4908-4922`, `4990-4994`, `src/bot/client.rs:3333-3337`, `README.md` "Changes in this fork" |
| 25 | Post-command rests listed as a P12 latency target | corrected: rests already end when a buy is queued | `src/main.rs:397-411`, `4965-4985` |
| 26 | Periodic intervals: scoreboard upload 5 s, `chatBatch` 2 s, bazaar check default 60 s (comment says 30), AH claim 300 s, idle failsafe 30 min, AH window 20 s | confirmed | `src/main.rs:27-30`, `4352-4370`, `5274-5298`, `5322-5401`, `5426-5454`, `5484-5509` |
| 27 | Login pacing constants, `STALL_THRESHOLD_SECS`, `LOG_THROTTLE_SECS = 120`, 200 reaction samples, `MAX_POINTS = 5000` | confirmed | `src/login_pacing.rs:25-33`, `src/main.rs:87`, `src/state/flip_diag.rs:80`, `src/state/reaction_timing.rs:16`, `src/profit.rs:12` |
| 28 | 443 test functions in 35 source files, 18 integration tests, per-file counts, toolchain pin, release profile, azalea rev | confirmed by recount | `grep` over `src/` and `tests/`, `rust-toolchain.toml`, `Cargo.toml` |
| 29 | `cargo test --locked --offline --lib command_queue`: 10 passed, 398 filtered out | confirmed by re-running it | local run, 2026-12-18 |
| 30 | `cargo metadata` / `cargo check` results and timings in section 7 | unverified: not re-run in this pass | none |
| 31 | P2 benefit (unaffordable flips are common), P6 "1-2 s per cycle", P10 "30 ms may be near right", P12 "4-5 s down to 1.5-2 s" | unverified: no measurement exists in the repository; tagged in place | none |
