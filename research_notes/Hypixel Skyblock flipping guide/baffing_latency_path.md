# BAFFING latency path: Coflnet flip bytes -> confirm-purchase click on the Hypixel socket

Scope: read-only review of `/home/user/BAFFING` at HEAD `537ffcb` plus the pinned azalea checkout
(`~/.cargo/git/checkouts/azalea-c1df2b98315b5d34/f84e1a9/`, rev `f84e1a9b8442ee274c23175dad48bf325ef7215d`).
Nothing in the repository was modified apart from this notes file.

Fact-checked on 2026-12-18 against the same HEAD and checkout; see the "Verification log" at the end.
Items tagged [UNVERIFIED] could not be confirmed from code.

How to read the confidence labels used below:

- **[read]** = confirmed by reading the code at the quoted file:line.
- **[replica]** = measured in a small stand-alone timing replica of one loop (not the real bot, see section 5.2).
- **[comment]** = asserted by a comment or the README in the repo, not re-measured by me.
- **[guess]** = my order-of-magnitude estimate. The bot was never run against Hypixel in this review, so
  no end-to-end number here is a measurement of the live system.

---

## 0. The ten things that matter most

1. The bot's own hot path is already short. With an idle queue there is **no fixed sleep and no polling
   interval** between the websocket read and the `/viewauction` write; it is 5 task hops, 4 unbounded
   channels, one `Notify`, and one blocking ECS world write lock. Realistic cost: tens to a few hundred
   microseconds [guess], dominated by task wake-ups, not by parsing.
2. The **milliseconds** are in four places: (a) waiting behind a running non-interruptible command or
   earlier buys in the queue, (b) the inbound packet poll loop of the patched azalea client, (c) the
   default non-skip confirm click going through the slow `Event::Packet` pipeline, (d) a 150 ms
   `SafeClose` sleep when a window is still tracked open. In case (a) the queue processor also
   **busy-spins with no `.await`** (`src/main.rs:4907-4951`) for as long as a buy is queued behind a
   running command, which pins one worker of the main runtime; with one vCPU that is the only worker,
   so websocket reads stall for the duration.
3. The "300 FPS / ~1.65 ms packet detection" claim does not hold as written. Because of how
   `last_update` is assigned and tokio's 1 ms timer granularity, frames run in back-to-back pairs and
   the mean wait for an inbound packet is about **2.2 ms** (worst about 4.6-6.4 ms) [replica].
4. In default mode (`skip = false`) the Confirm Purchase click has **no observer fast path**: it waits
   for the packet to travel `packet_listener -> event_copying_task -> client_handler_task -> spawn_local
   event_handler -> tokio::spawn(handle_window_interaction)`. The BIN view click does have a fast path.
5. `skip = true` removes one full server round trip (network RTT plus up to one 50 ms tick) from the
   buy [UNVERIFIED as a measured saving: inference from the code path plus the comment at `src/bot/client.rs:125-131`; the saving is not
   measured in the repo]. It is a config flag, default off. Trade-off the code itself records: the
   pre-click targets a window id that is not open yet, which a vanilla client cannot do, and it
   sometimes does not land (`CONFIRM_PRECLICK_MISS_MS` guard). Weigh ban risk before enabling.
6. Every outbound packet is one `write_all` on a socket with `TCP_NODELAY` set, so there is nothing to
   gain from "flushing" and nothing is batched. Compression and AES-CFB8 on a ~40-100 byte packet are
   sub-microsecond to low-microsecond [guess].
7. Reaction timing (`[Timing] flip received -> /viewauction sent`) stops when the packet is pushed into
   the writer channel, not when the syscall happens, and starts after TLS/websocket decoding. It cannot
   see websocket transit, ECS lock wait on the read side, or anything after `/viewauction`.
8. The release profile is already `opt-level=3, lto=true, codegen-units=1`. Target-CPU flags, a
   different allocator and PGO would each move microseconds [guess]; none of them moves a server tick.
9. `tools/server` ships `nice -n -5`, restart limits and a port-8080 allow-list only. There is no CPU
   affinity, no scheduling policy, no clock sync, no sysctl tuning and no conntrack rule. None of the
   missing items is worth a server tick on its own; the OS-level factors that are (VPS-to-Hypixel round
   trip, a proxy in the path, 1 vCPU versus 2) are choices of host, not of script.
10. Hypixel processing actions on 50 ms ticks is asserted by code comments and the README, not measured
    in the repo. If true, a saving of `x` ms on any single stage converts to a one-tick (50 ms) gain
    with probability about `x / 50`; a 1 ms saving wins a tick roughly 2% of the time.

---

## 1. Process and thread layout (needed to read the timeline)

| Thread(s) | Created at | What runs there |
|---|---|---|
| Main tokio runtime, multi-thread, workers = CPU count | `src/main.rs:413` `#[tokio::main]` | websocket read tasks, multisocket forwarders, WS event loop, command-queue processor, web panel |
| Bot tokio runtime, multi-thread, workers = CPU count | `src/bot/client.rs:910-995` (`std::thread::spawn` + `tokio::runtime::Runtime::new()`) | `command_processor`, the buy fast-path task, `handle_window_interaction`, JSON cache rebuild tasks |
| Bot LocalSet thread (the thread that calls `block_on`) | azalea `azalea/src/swarm/builder.rs:453-600` (`LocalSet::new().run_until`), ECS runner `deps/azalea-client/src/client.rs:152` (`spawn_local`) | the ECS schedule loop **and** every `event_handler` invocation (`spawn_local`) |
| bevy `IoTaskPool` (25% of cores, clamped 1..4) | `deps/azalea-client/src/plugins/task_pool.rs` | the Hypixel socket `write_task`, the connection task |
| `async-compat/tokio-1` (global current-thread runtime) | async-compat 0.2.5 `src/lib.rs:456-469`, used at `deps/azalea-client/src/plugins/join.rs:161-163` | owns the IO registration (epoll readiness) of the Hypixel TCP socket |
| tracing-appender worker | `src/logging/logger.rs` (`NonBlockingBuilder::default().lossy(false)`) | file log writes |
| blocking pool | `src/main.rs:5030` (`spawn_blocking`, console input), web server | not on the buy path |

Two consequences [read]:

- A buy crosses from the main runtime to the bot runtime through an unbounded mpsc, then to an
  IoTaskPool thread through another one. On a 1-vCPU VPS all of these threads share one core.
- `event_handler` and the ECS loop share a single thread, so an event handler only runs while the ECS
  loop is asleep, and any synchronous work in the handler delays the next frame.

---

## 2. End-to-end timeline

Notation: **A** = await point, **C** = channel hop, **L** = lock, **S** = sleep/timeout/poll interval,
**M** = allocation-heavy step, **G** = log call, **K** = syscall.

### Stage 1 - Coflnet websocket (main runtime)

| # | Where | What happens | Kind |
|---|---|---|---|
| 1.1 | kernel -> `src/websocket/client.rs:222-333` read task | `tokio::select!{ switch_rx.changed(), read.next() }`; epoll wake, `recv` on the TLS socket, OpenSSL decrypt (native-tls, system libssl), tungstenite frame decode, UTF-8 validation, `String` allocation | A, K, M |
| 1.2 | `client.rs:252` | `match peek_msg_type(&text).as_deref()` -> `client.rs:102-108` does a **full** `serde_json::from_str::<Value>(text)` just to read `type` (envelope parse #1) | M |
| 1.3 | `client.rs:266` | `Self::handle_message(&text, &tx_clone)` | |
| 1.4 | `client.rs:443` | `let received_at = std::time::Instant::now();` - this is t0 of the reaction-time metric; it is taken **after** 1.1 and 1.2 | K (vDSO) |
| 1.5 | `client.rs:444` | `info!("[COFL <-] {}", text);` - whole message formatted inline, handed to the non-blocking file writer | G, M |
| 1.6 | `client.rs:451-452` | `serde_json::from_str(text)` into `Value` (envelope parse #2) | M |
| 1.7 | `client.rs:489-490` | `serde_json::from_value::<WebSocketMessage>(v)` (`msg_type`, `data: String`) | M |
| 1.8 | `client.rs:516` | `note_authenticated_traffic(tx)` (may send one extra event on the same channel) | C |
| 1.9 | `client.rs:517`, `src/websocket/messages.rs:23-35` | `parse_message_data::<serde_json::Value>(&msg.data)`: `from_str::<Value>(data)` then a `Value -> Value` `from_value` (inner parse #3 plus a conversion) | M |
| 1.10 | `client.rs:521`, `:973-989` | `normalize_flip_value(value)`: `value.get("auction").cloned()` deep-clones the whole auction object to read two fields | M |
| 1.11 | `client.rs:522` | `serde_json::from_value::<Flip>(normalized)` | M |
| 1.12 | `client.rs:523-525` | `flip.received_at = Some(received_at); ... tx.send(CoflEvent::AuctionFlip(flip))` | C (unbounded mpsc #1) |

Quoted, `src/websocket/client.rs:517-526`:

```rust
if let Ok(value) = parse_message_data::<serde_json::Value>(&msg.data) {
    ...
    let normalized = normalize_flip_value(value);
    if let Ok(mut flip) = serde_json::from_value::<Flip>(normalized) {
        flip.received_at = Some(received_at);
        debug!("Parsed auction flip: {:?}", flip.item_name);
        let _ = tx.send(CoflEvent::AuctionFlip(flip));
    }
}
```

The README says "each COFL message is parsed once instead of twice". That is true of `handle_message`
itself (commit `de49d1f` removed its second `from_str`), but on the socket the envelope is still
parsed twice per message (`peek_msg_type` at `:252`, then `handle_message` at `:451`), and the flip
payload goes through `Value` again in `parse_message_data` and `from_value::<Flip>`. Cost: tens of
microseconds per flip [guess]. It is not a tick-level problem.

Socket options on this leg [read]:

- `connect_async_tls_with_config(&full_url, None, false, cofl_tls_connector())` at `client.rs:205-206`
  and `:304-309`. The third argument is `disable_nagle`; `false` means `TCP_NODELAY` is **not** set
  (tokio-tungstenite 0.24 `src/connect.rs:93-95`: `if disable_nagle { socket.set_nodelay(true)?; }`).
  This only affects what the bot **sends** to Coflnet (pongs, uploads); it does not delay received flips.
- `None` config -> tungstenite defaults (128 KiB write buffer, 64 MiB max message). tungstenite 0.24
  has no permessage-deflate, so frames are never decompressed.
- TLS: `cofl_tls_connector()` at `client.rs:92-98` uses `danger_accept_invalid_certs(true)`. Not a
  latency item, but it is a security weakness on the socket that carries the session.
- No client-initiated ping, no read timeout and no TCP keepalive (the bot only answers Coflnet's
  application-level `ping` with a `pong`, `:253-259`). A half-open connection is not detected by
  the read loop at all until a write fails or the OS reports an error; reconnect starts with a fixed 5 s sleep
  (`client.rs:299-301`, `let mut backoff_secs = if switched { 0 } else { 5u64 };`), then doubles,
  clamped to 5..60 s.
- Finder feeds use plain `tokio_tungstenite::connect_async(&full_url)` (`src/main.rs:999-1094`), also
  without `TCP_NODELAY`, backoff 5 -> 60 s.

### Stage 2 - hand-off to the command queue (main runtime)

| # | Where | What happens | Kind |
|---|---|---|---|
| 2.1 | `src/main.rs:895-909` | primary forwarder task: `rx.recv().await` -> `flip_already_seen` (std `Mutex`, `HashSet` + `VecDeque`, cap `SEEN_FLIPS_CAP = 512`, two `String` allocations) -> `agg_tx.send(ev)` | A, C (mpsc #2), L, M |
| 2.2 | `src/main.rs:3234` | WS event loop: `while let Some(event) = ws_rx.recv().await` | A |
| 2.3 | `src/main.rs:3266-3363` | gates: AH disabled, intake paused, Coflnet unauthenticated, `is_startup_in_progress()`, `state() == Startup`, `is_inventory_full()` (`src/bot/client.rs:1287-1302`, atomics; may `info!`) | L, G |
| 2.4 | `src/main.rs:3368-3372` | `command_queue_clone.enqueue(CommandType::PurchaseAuction { flip: flip.clone() }, CommandPriority::Critical, false)` | M (Flip clone) |
| 2.5 | `src/state/command_queue.rs:40-139` | `Uuid::new_v4()` (getrandom), `command_type.clone()` (second Flip clone), `parking_lot::RwLock` write on the `VecDeque`, insert before the first non-buy, `self.notify.notify_one()` | L, M, K |
| 2.6 | `src/main.rs:3374+` | **after** the enqueue: `format!` + `print_mc_chat(&baf_msg)` (`src/logging/logger.rs:368-376`, synchronous `println!`), `chat_tx_ws.send`, flip tracker insert under a std `Mutex` | G, K (write to the `screen` pty) |

Queue ordering, `src/state/command_queue.rs:87-98` [read]:

```rust
let is_buy = matches!(command_type, CommandType::PurchaseAuction { .. });
let pos = if is_buy {
    queue
        .iter()
        .position(|c| !matches!(c.command_type, CommandType::PurchaseAuction { .. }))
        .unwrap_or(queue.len())
} else {
    queue.iter().position(|c| c.priority > priority).unwrap_or(queue.len())
};
```

So a buy jumps every non-buy command that is still **queued**, but buys are FIFO among themselves and
there is no staleness check for buys (`remove_stale_commands` only drops bazaar orders older than
60 s). `MAX_QUEUE_SIZE = 5`; trimming never drops buys. `critical_queued()` (`:204-209`) is true only
when the **front** of the queue is a `PurchaseAuction`.

The multisocket aggregator (`src/main.rs:860-1097`) adds one task hop and one channel for every source.
Secondary sockets log `info!("[Multisocket] Flip won by {}")` before forwarding.

### Stage 3 - queue processor (main runtime)

`src/main.rs:4599-4993`. Three cases.

**3a. Queue idle (the good case).** The processor is parked at
`src/main.rs:4990`: `let _ = tokio::time::timeout(Duration::from_millis(500), &mut notified).await;`.
`notify_one()` from 2.5 wakes it immediately; the 500 ms is only the idle re-check period, not a delay
on a buy. Then `start_current()` (`command_queue.rs:155-167`, `info!("Starting command ...")`, one
write lock), the defer/drop checks, and `bot_client_clone.send_command(cmd.clone())` at `:4874` ->
`src/bot/client.rs:1037-1041` `command_tx.send(command)` (unbounded mpsc #3, third Flip clone).
Cost: one task wake, microseconds [guess].

**3b. A command is running.** The processor is inside the wait loop at `src/main.rs:4908-4950`:

```rust
let woke = command_queue_processor.notified();
tokio::pin!(woke);
if !command_queue_processor.critical_queued() {
    tokio::select! {
        _ = sleep(Duration::from_millis(25)) => {}
        _ = &mut woke => {}
    }
}
let idle = bot_client_clone.state().allows_commands();
seen_busy |= !idle;
let finished =
    idle && (seen_busy || sent_at.elapsed() >= Duration::from_millis(250));
...
if cmd.interruptible {
    if let Some(next) = command_queue_processor.peek_queued() {
        if next.priority < cmd.priority { ... bot_client_clone.set_state(BotState::Idle); interrupted = true; break; }
```

The buy is only served early if the running command was enqueued with `interruptible = true`. Of
the 49 non-test `enqueue` call sites under `src/`, 44 pass `false`; exactly five pass `true`
(`src/main.rs:2571`, `:3175`, `:3565`, `:3929`, `:4440`). For every other
command the buy waits until the bot state returns to `Idle`/`GracePeriod` or the per-command timeout
expires (10 s for buys, longer for some others). **This is the largest tail in the whole path:
hundreds of milliseconds to seconds.** The in-code comment at `:4909-4911` already attributes "part of
the 22% of buys >100 ms to /viewauction" to this loop [comment].

**Busy spin [read; effect not measured].** The only `.await` in the loop body is inside
`if !command_queue_processor.critical_queued() { tokio::select! { ... } }`. `critical_queued()`
(`src/state/command_queue.rs:204-209`) is true whenever the front of the queue is a
`PurchaseAuction`, and `start_current()` (`:155-167`) has already popped the running command, so the
front is the **next** command. When a buy is queued behind a running command that cannot be
interrupted (44 of the 49 enqueue sites, and every buy, since buys are enqueued with `false` and
`next.priority < cmd.priority` is false for buy-behind-buy), each iteration skips the `select!`,
reads `state()`, finds the bot busy, and loops again without ever yielding to the runtime. Consequences:

- the task occupies one worker thread of the main runtime at 100% until the running command finishes
  or its timeout (10-60 s) expires;
- on a 1-vCPU VPS the main runtime has exactly one worker, so the websocket read tasks, the
  forwarders, the WS event loop and the panel do not run during the spin. Flips arriving then are
  read late, and because `received_at` is taken inside the stalled read task
  (`src/websocket/client.rs:443`), the reaction-time metric does not show the delay;
- the spinning thread competes for the single core with the bot-runtime and IoTaskPool threads that
  have to finish the blocking command, at equal priority inside the process.

This is exactly the flip-burst case (two flips within a few hundred milliseconds), which is when
speed matters most.

**3c. Between commands.** `rest_unless_critical` (`src/main.rs:397-411`) cuts every inter-command rest
short when a buy is at the front:

```rust
let woke = queue.notified();
tokio::pin!(woke);
if queue.critical_queued() { return true; }
tokio::select! {
    _ = tokio::time::sleep_until(deadline) => return false,
    _ = &mut woke => {}
}
```

`command_delay_ms` (default 500, README) and `auction_listing_delay_ms` are therefore not paid by a
buy (`src/main.rs:4970-4985`). Remaining fixed delays that a buy can still hit:

- macro paused: `sleep(500ms)` loop at `src/main.rs:4626-4628`;
- several defer/drop branches that call `rest_unless_critical(.., 50 or 250)` (cut short for buys);
- buys queued behind earlier buys: each earlier buy holds the processor until its purchase reaches
  `Idle` again, typically one to three server round trips, about 200-500 ms each [guess].

### Stage 4 - bot runtime: `/viewauction`

| # | Where | What happens | Kind |
|---|---|---|---|
| 4.1 | `src/bot/client.rs:3333-3337` | `state.command_rx.lock().await` (tokio `Mutex`) + `timeout(200ms, command_rx.recv())` - the 200 ms is only the disconnect re-check period; `recv` wakes immediately | A, L |
| 4.2 | `client.rs:3358+` | `execute_command`: `info!("Executing command: {:?}", command.command_type)` - `Debug`-formats the whole `Flip` | G, M |
| 4.3 | `client.rs:3372-3380` | SafeClose: if `state.handlers.current_window_id()` is `Some`, `warn!` (synchronous stdout), `send_raw_close`, then **`sleep(WINDOW_CLOSE_DELAY_MS)` = 150 ms** (`client.rs:149`) | S, G |
| 4.4 | `client.rs:3392-3412` | `format!("/viewauction {}", uuid)`, `info!("Sending chat command")`, clear `window_open_info` / `last_buy_via_bed` (parking_lot writes) | M, G, L |
| 4.5 | `client.rs:3425` | `*state.purchase_start_time.write() = Some(Instant::now());` | L |
| 4.6 | `client.rs:3430` -> `:7991-8012` | `send_raw_chat_command`: `command.to_string()`, then `bot.with_raw_connection_mut(...)` | M |
| 4.7 | azalea `azalea/src/client_impl/mod.rs:312-320`, `entity_query.rs:114-128` | `query_self` -> `query_entity`: **`self.ecs.write()`** (blocking `parking_lot::RwLock<World>` write lock) and a fresh `ecs.query::<D>()` `QueryState` built on every call | L, M |
| 4.8 | `deps/azalea-client/src/plugins/connection.rs:433-445` | `NetworkConnection::write`: `serialize_packet` (Vec) -> `PACKET_TAP` -> `write_raw` | M |
| 4.9 | azalea `azalea-protocol/src/write.rs:81-128` | `encode_to_network_packet`: copy, `compression_encoder` (below the threshold it only prefixes a zero length; above it `ZlibEncoder` with `Compression::default()`), `frame_prepender` (new Vec), `azalea_crypto::encrypt_packet` (AES-128-CFB8, `azalea-crypto/src/lib.rs:92-96`) | M |
| 4.10 | `connection.rs` `write_raw` | `network_packet_writer_tx.send(network_packet.into_boxed_slice())` | C (unbounded mpsc #4), M |
| 4.11 | `client.rs:3435-3441` | **reaction timing stops here**: `received_at.elapsed()` -> `reaction_timing::record` -> `info!("[Timing] flip received → /viewauction sent: {:.2}ms")` | G |
| 4.12 | `connection.rs:480-492` (IoTaskPool thread) | `write_task`: `rx.recv().await` -> `write_half.write_all(&network_packet).await` -> `send(2)` on the Hypixel socket | A, K |
| 4.13 | `client.rs:3472` | `tokio::spawn` of the fast-path task, which parks on `fast_state.window_open_notify.notified().await` (`:3478`) | A |

Quoted, the writer (`deps/azalea-client/src/plugins/connection.rs:480-489`):

```rust
async fn write_task(
    mut network_packet_writer_rx: mpsc::UnboundedReceiver<Box<[u8]>>,
    mut write_half: OwnedWriteHalf,
) {
    while let Some(network_packet) = network_packet_writer_rx.recv().await {
        if let Err(e) = write_half.write_all(&network_packet).await {
```

One packet = one `write_all` = one `send` syscall = (with `TCP_NODELAY`) one TCP segment. There is no
`BufWriter` on the write half, so there is nothing to flush and nothing is coalesced.

The comment at `client.rs:3414-3418` is the repo's statement of the tick model [comment]:

```rust
// Send /viewauction immediately — do NOT wait for tick alignment.
// The server processes incoming packets at the end of each 50ms
// tick anyway, so sending instantly means the packet lands in the
// very next tick window.  Waiting for a tick boundary only added
// up to 50ms of unnecessary latency.
```

About 4.7: the ECS loop holds `ecs.write()` for an entire frame
(`deps/azalea-client/src/client.rs:195-198`). A sender therefore waits for the current frame to end.
Frames run in back-to-back pairs (section 5.2) and parking_lot locks are not strictly fair, so a
sender can in principle wait through two frames. Real frame duration in the bot is not measured
anywhere; I expect tens of microseconds when no large packet is being decoded, more when a full
`ContainerSetContent` with NBT arrives [guess].

### Stage 5 - Hypixel answers with the auction window

Network one-way trip, server tick (0-50 ms wait), network one-way trip back. Then on the bot:

| # | Where | What happens | Kind |
|---|---|---|---|
| 5.1 | kernel -> `async-compat/tokio-1` thread | socket becomes readable; nothing wakes the ECS loop | |
| 5.2 | `deps/azalea-client/src/client.rs:184-198` | ECS loop wakes from `time::sleep(...)`; **wait 0 to about 4.6 ms, mean about 2.2 ms** [replica] | S |
| 5.3 | `deps/azalea-client/src/plugins/connection.rs:112`, `:116-227` | `(read_packets, poll_all_writer_tasks).chain()` in `PreUpdate`; `net_conn.reader.try_read()` in a loop | |
| 5.4 | azalea `azalea-protocol/src/read.rs:293-348` | `future::block_on(future::poll_once(framed.next()))` on a `FramedRead<_, BytesCodec>` -> `recv(2)`, AES decrypt, frame split, `ZlibDecoder` when compressed, packet deserialisation | K, M |
| 5.5 | `deps/azalea-client/src/plugins/packet/game/mod.rs:1326-1337` | `open_screen`: `commands.trigger(MenuOpenedEvent{...})`; `as_system` (`packet/mod.rs:62-78`) applies commands at once, so the observer runs inside `read_packets` | |
| 5.6 | `src/bot/client.rs:453-466` | observer `on_menu_opened`: writes `WindowOpenInfo { window_id, title, timestamp }`, `bridge.window_open_notify.notify_waiters()` | L |
| 5.7 | `packet/game/mod.rs:1164-1204`, `src/bot/client.rs:472-477` | `container_set_content` (clones the item list), observer `on_container_set_content` -> `slot_data_notify.notify_waiters()` | M |
| 5.8 | ECS loop releases the world write lock at the end of the frame | | L |

In parallel, the same packets also travel the slow path: `packet_listener`
(azalea `azalea/src/events.rs:232-241`, feature `packet-event`, on by default, every game packet) ->
`event_copying_task` (`azalea/src/swarm/mod.rs:217+`, spawned at `:208-210`) -> `client_handler_task` (`azalea/src/swarm/builder.rs:547-592`, takes
`ecs_mutex.write()`) -> `task::spawn_local((handler)(...))` on the LocalSet thread. The repo already
logs the difference between the two paths at `src/bot/client.rs:2772`:
`"[Timing] /viewauction → window: ECS observer {:.1}ms, Event::Packet handler {:.1}ms (+{:.1}ms pipeline overhead)"`.
The plugin comment claims 20-70 ms on busy servers [comment]; that number is the thing to read from
existing logs before deciding how much optimisation C1 below is worth.

### Stage 6 - buy click (fast path, bot runtime worker)

`src/bot/client.rs:3472-3601`.

| # | Where | What happens | Kind |
|---|---|---|---|
| 6.1 | `:3478` | wakes from `window_open_notify.notified().await` (cross-thread wake, LocalSet thread -> bot runtime worker) | A |
| 6.2 | `:3481-3497` | state check, `window_open_info.read().clone()`, `parse_window_title` (`src/bot/handlers.rs:132+`, a `serde_json` parse of the title component), title must contain `"BIN Auction View"` or `"Auction View"` | L, M |
| 6.3 | `:3502-3514` | set `bin_view_open_time`; **`info!("[Timing] /viewauction → fast-path started")` before the click** | L, G |
| 6.4 | `:3526-3547` | loop: `fast_bot.menu()` - azalea `client_impl/inventory.rs:13-15` **clones the whole `Menu`** under an ECS read lock - read slot 31, two `String` allocations; if still air, `select!{ slot_data_notify, sleep(remaining of 500 ms) }` | L, M, A |
| 6.5 | `:3551` | must be `gold_nugget`, otherwise return and leave it to the slow path (bed, potato, feather) | |
| 6.6 | `:3565` | `fast_buy_clicked.swap(true, Ordering::AcqRel)` claims the click | |
| 6.7 | `:3575-3580` | **`info!("[Timing] /viewauction → fast-path buy click")` before the click** | G |
| 6.8 | `:3583` -> `:8274-8352` | `send_raw_click(&fast_bot, window_id, 31)` | see below |
| 6.9 | `:3585-3597` | if `fast_state.skip`: `next_container_id(window_id)` (`:140-146`, wraps 100 -> 1), `info!`, `send_raw_click(&fast_bot, next_wid, 11)`, `skip_click_sent.store(pre_clicked)` | G |

`send_raw_click` (`src/bot/client.rs:8274-8352`) per call:

1. `click_gate(window_id, slot)` (`:8214-8249`; `BAF_CLICK_GAP_MS` floor, default 0 = off, `:8178-8186`).
2. `predicted_left_click(bot, window_id, slot)` (`:8111-8156`) -> `bot.query_self::<(&Inventory, Option<&mut ClickPrediction>), _>` -> **ECS world write lock #1**.
3. `bot.with_registry_holder(...)` (azalea `client_impl/mod.rs:508-515`) -> `self.world()` takes an **ECS world read lock** (`component::<WorldHolder>()`, `:348-351`), then a read lock on the game-world `RwLock`; `vanilla_stack::hashed_stack` per changed slot.
4. `bot.with_raw_connection_mut(...)` -> **ECS world write lock #2** -> `raw_conn.write(packet)` -> stage 4.8-4.10 again -> writer thread -> `send(2)`.
5. `info!("Raw-clicked slot {} in window {} (state_id {})")` (after the write, fine).

So one click = three acquisitions (write, read, write) of the ECS lock that the loop holds for whole frames, plus two fresh
`QueryState` constructions. In skip mode the buy click and the confirm pre-click are two separate
channel messages and two separate `send` syscalls a few tens of microseconds apart [guess]. They land
in the same server tick unless a tick boundary falls inside that gap (probability about gap / 50 ms,
on the order of 0.1% [guess]).

### Stage 7 - confirm click

**Skip mode (`skip = true`, alias `fastbuy`).** The confirm click on slot 11 of the predicted next
window id was already written in 6.9. When the Confirm Purchase window opens,
`handle_window_interaction` only supervises (`src/bot/client.rs:4395-4425`): it polls
`state.handlers.current_window_id() == Some(window_id)` every `CONFIRM_POLL_MS` = 5 ms, sends one
reactive click if no escrow message was seen after `CONFIRM_PRECLICK_MISS_MS` = 250 ms, and gives up
after `CONFIRM_PURCHASE_SETTLE_MS` = 1500 ms. None of those intervals delays the purchase itself.

**Default mode (`skip = false`).** The Confirm Purchase `OpenScreen` takes: network + tick ->
ECS poll wait (5.2) -> `read_packets` -> observer notifies **nobody** (the fast-path task finished
after the buy click) -> `packet_listener` -> `event_copying_task` -> `client_handler_task` ->
`spawn_local(event_handler)` on the LocalSet thread, which can only run once the ECS loop yields ->
`Event::Packet(OpenScreen)` arm at `src/bot/client.rs:2748-2947`: timing `info!` (`:2772`),
`handlers.handle_window_open` (`src/bot/handlers.rs:60-70`, `info!("[Window] Opened...")`, four
parking_lot writes), `info!("[Timing] OpenScreen handler overhead")` (`:2808`),
`tokio::spawn(rebuild_cached_window_json)` (`:2822`), a 5 s watchdog task (`:2858`), and finally
`tokio::spawn(handle_window_interaction(...))` (`:2932`) -> bot runtime worker ->
`src/bot/client.rs:4374-4398`:

```rust
} else if window_title.contains("Confirm Purchase") {
    if let Some(t0) = *state.purchase_start_time.read() {
        info!("[Timing] /viewauction → Confirm Purchase opened: {:.1}ms", ...);
    }
    ...
    let skip_was_sent = state.skip_click_sent.swap(false, Ordering::Relaxed);
    if !skip_was_sent {
        send_raw_click(bot, window_id, 11);
    }
```

-> `send_raw_click` (three lock acquisitions) -> writer thread -> **`send(2)`: the confirm-purchase
click is on the Hypixel TCP socket.** End of the timeline.

The purchase result is then observed in `Event::Chat` (`src/bot/client.rs:2087-2177`):
`"Putting coins in escrow"` sets `escrow_seen` and logs
`"[AH] Buy speed (view-open → escrow): {}ms"`; `"You purchased"` emits `BotEvent::ItemPurchased`.

**Bed (grace-period) auctions** take the slow path into the bed branch
(`src/bot/client.rs:4035-4293`): `BED_TIMING_CLICK_INTERVAL_MS = 20`, `BED_WAIT_POLL_MS = 20`,
`CLICK_BUDGET = 5` per `CLICK_WINDOW = 500 ms`, `DETECT_POLL_MS = 5`, lead = `best_ping_ms() + 20`
when adaptive, else `bed_pre_click_ms` (default 30, README), deadline 70 s. The target time is
Coflnet's `purchaseAt` in epoch milliseconds compared against `SystemTime::now()`
(`:4091-4099`), so for those flips the VPS wall-clock offset goes straight into the click timing.
The comment at `:4100-4105` says the `flip` message "almost never carries a `purchaseAt`"
[comment]; the usual path is the fallback at `:4106-4112`, which reads the bed item's own countdown
in **whole seconds** (`parse_bed_remaining_secs`, `secs.saturating_mul(1000)`). That gives up to one
second of uncertainty about the real grace end, which the 20 ms click interval and the
5-clicks-per-500 ms budget then have to cover. Bed timing precision is therefore limited by the
one-second countdown far more than by clock sync or ping.

### Competing work spawned at the same instant

When the auction window arrives, the slow path spawns `rebuild_cached_window_json` (`:2822`) and, on
`ContainerSetContent` (`:3031-3066`), both `rebuild_cached_inventory_json` (`:6968+`) and
`rebuild_cached_window_json` (`:7170+`). The comment there puts each at 20-50 ms of NBT extraction
and JSON building [comment]. Each starts with `bot.menu()` (ECS read lock, full clone). On a
multi-core machine they run on other workers. On 1 vCPU they compete directly with the fast-path
task and with the default-mode confirm click that follows one round trip later.

---

## 3. What each latency metric measures

| Metric | Start | Stop | Not included |
|---|---|---|---|
| `[Timing] flip received → /viewauction sent` (`src/state/reaction_timing.rs`, last 200 samples, p50/p90/max, panel "Reaction" tile) | `Instant::now()` at `websocket/client.rs:443`, after TLS/WS decode and after `peek_msg_type` | after `send_raw_chat_command` returns (`bot/client.rs:3435`), i.e. packet pushed into the writer channel | websocket transit and Coflnet's own delay; kernel receive -> task wake; writer-thread wake and the `send` syscall; everything after `/viewauction` |
| `[Timing] /viewauction → window: ECS observer / Event::Packet handler` (`bot/client.rs:2772`) | `purchase_start_time` (`:3425`) | observer timestamp and handler entry | includes network RTT + server tick + ECS poll wait, not separable |
| `[Timing] /viewauction → fast-path buy click` (`:3576`) | same | just before `send_raw_click` | lock waits inside the click, writer hop |
| `[Timing] /viewauction → Confirm Purchase opened` (`:4378`) | same | `handle_window_interaction` entry | |
| `[AH] Buy speed (view-open → escrow)` (`:2087-2177`) | `bin_view_open_time` (fallback `purchase_start_time`) | chat line seen in `Event::Chat` (slow path) | |
| `/hypixel ping`, SLP (`src/hypixel_ping.rs`) | new TCP connection, `set_nodelay(true)`, handshake + status, times only ping -> pong; `measure(4, 200ms)` | | never proxied; resolves the A record with getaddrinfo, no SRV, so it may hit a different front end than the game connection; rounds to whole ms; refresher (60 s, `main.rs:5615`) only runs while adaptive bed timing is on and no live ping exists |
| Live ping (`ServerboundPingRequest` every 3 s) | packet write | pong handled in the `Event::Packet` handler (`bot/client.rs:2949-2952`) | only active when `ADAPTIVE_BED_TIMING` is set by the backend; includes ECS poll wait and the event pipeline, so it overstates network RTT by a few ms |

Nothing in the repo timestamps the actual socket write, the websocket RTT, the ECS lock wait or the
inbound poll delay.

---

## 4. Azalea dependency

- Pinned: `azalea`, `azalea-protocol`, `azalea-inventory`, `azalea-client`, `azalea-chat` from
  `https://github.com/TreXito/azalea`, `rev = "f84e1a9b8442ee274c23175dad48bf325ef7215d"`
  (`Cargo.toml`); `bevy_app` / `bevy_ecs` 0.19.
- `[patch."https://github.com/TreXito/azalea"] azalea-client = { path = "deps/azalea-client" }`.
  `diff -ru` against the upstream checkout shows local changes in `Cargo.toml`, `client.rs` (the 300 Hz
  constant and a `ClickPrediction` bundle field), `chat_signing.rs`, `client_chat/handler.rs`,
  `connection.rs`, `disconnect.rs`, `inventory/mod.rs`, `join.rs`, `loading.rs`, `mod.rs`,
  `packet/config/mod.rs`, `packet/game/mod.rs`, plus added `known_packs.rs`,
  `vanilla_core_26_3_registries.bin` and `LICENSE.md`.
- TCP connect: `azalea-protocol/src/connect.rs:349-353`, `TcpStream::connect(address)` then
  `stream.set_nodelay(true)?`. The SOCKS path (`new_with_proxy`, `:361-373`) does not set it upstream;
  the local patch at `deps/azalea-client/src/plugins/join.rs:169-200` adds `stream.set_nodelay(true)`
  for the proxied socket ("Keep the proxy path consistent by setting it here"). `TCP_NODELAY` then
  covers the bot -> proxy hop only; the proxy -> Hypixel hop is the proxy's business.
- Write path: section 2 stage 4. Unbuffered write half, one `write_all` per packet, no flush call
  needed, no batching.
- Compression: `compression_encoder` (`azalea-protocol/src/write.rs:99-112`); packets under the
  server threshold are sent uncompressed with a zero length prefix, so chat commands and clicks skip
  zlib. `flate2` is built with the `zlib-rs` feature. Inbound window contents are inflated in
  `read.rs`.
- Encryption: AES-128-CFB8 via `aes 0.9.4` + `cfb8 0.9.1` (`Cargo.lock`), one block operation per byte; on packets
  this small it is negligible, and the `aes` crate picks AES-NI at run time on x86-64 without
  `target-cpu` flags [guess based on the crate's default behaviour, not checked in a disassembly].
- Read path: non-blocking poll from the ECS schedule (stage 5.3-5.4); the socket readiness is owned
  by the `async-compat/tokio-1` thread and is never used to wake the ECS loop.
- Scheduling (`deps/azalea-client/src/client.rs:176-200`):

```rust
const UPDATE_DURATION_TARGET: Duration = Duration::from_micros(1_000_000 / 300);
const GAME_TICK_DURATION_TARGET: Duration = Duration::from_micros(1_000_000 / 20);

loop {
    let now = Instant::now();
    if let Some(last_update) = last_update {
        let elapsed = now.duration_since(last_update);
        if elapsed < UPDATE_DURATION_TARGET {
            time::sleep(UPDATE_DURATION_TARGET - elapsed).await;
        }
    }
    last_update = Some(now);

    let mut ecs = ecs.write();
    ecs.run_schedule(outer_schedule_label);
```

  This is the only place the "300 FPS" setting lives; it is a compile-time constant in the vendored
  crate, not a config option. `Cargo.toml` and the README both quote "~1.65 ms" average detection
  latency, which is half of 1/300 s and assumes evenly spaced frames.
- DNS: `azalea-protocol/src/resolve.rs:23-66`. A static hickory `TokioResolver` (system config with a
  public fallback); `resolve_address` follows the `_minecraft._tcp.<host>` SRV record when the port is
  25565, then `lookup_ip` and takes `.next()`, the first record, with no latency-based choice.
  Resolution happens in `start_with_opts` on each (re)connect (`azalea/src/swarm/builder.rs:415-441`);
  `JoinOpts::custom_socket_addr` (`azalea/src/join_opts.rs:28`) can bypass DNS. DNS is not on the
  per-flip path at all; it only affects connect time and which Hypixel front end the session lands on.

---

## 5. Runtime and build

### 5.1 Build

- `Cargo.toml` `[profile.release]`: `opt-level = 3`, `lto = true`, `codegen-units = 1`,
  `strip = true`. No `panic = "abort"` (the code uses `catch_unwind`, so unwinding is required).
- No `.cargo/config.toml`, no `RUSTFLAGS`, no `target-cpu`. CI builds with
  `cargo build --release --target ${{ matrix.target }}` (`.github/workflows/release.yml:92`), i.e.
  baseline x86-64. `run.sh` and `tools/server/baf-ctl:218`
  (`nice -n 19 ionice -c3 cargo build --release`) add no flags either.
- No `#[global_allocator]`; the binary uses the system allocator (glibc malloc on Linux).
- `rust-toolchain.toml` pins `nightly-2026-08-19`.
- `tokio = { version = "1.40", features = ["full"] }` (lock: 1.52.3); `tokio-tungstenite 0.24` with
  `native-tls` (system OpenSSL, not vendored); `parking_lot 0.12`.

### 5.2 The ECS loop timing replica

I copied the loop above into a stand-alone program (synthetic 100 microsecond busy "frame", 1500
iterations, tokio 1.52.3, release build, 4-vCPU sandbox). This is a replica of one loop, not the bot.
The fact-check rebuilt an independent replica and got the same means within 0.05 ms (2.20 / 8.91 /
1.05 / 2.28 / 1.10 ms). The "gap p50" of the as-shipped rows sits on the 50/50 boundary between
short and long gaps, so it is not a stable figure (3.27 ms on the re-run); use the mean-wait column.

| Variant | frames/s | gaps under 0.5 ms | gap p50 | gap p90 | gap max | mean wait for a packet arriving at a random time |
|---|---|---|---|---|---|---|
| as shipped, 300 Hz | 431 | 50% | 3.54 ms | 4.58 ms | 6.37 ms | **2.24 ms** |
| upstream, 60 Hz | 111 | 50% | 17.25 ms | 18.45 ms | 20.58 ms | 8.94 ms |
| as shipped, target 1000 Hz | 883 | 50% | 1.23 ms | 2.33 ms | 3.29 ms | 1.06 ms |
| `last_update` fixed, 300 Hz | 221 | 0% | 4.32 ms | 5.31 ms | 6.12 ms | 2.28 ms |
| `last_update` fixed, 1000 Hz | 471 | 0% | 2.26 ms | 2.31 ms | 3.08 ms | 1.09 ms |

Reading: `last_update = Some(now)` stores the pre-sleep timestamp, so after each sleep the next
iteration sees a full period already elapsed and runs again immediately. Half of all frames are
wasted back-to-back duplicates, and the real gap is the sleep, which tokio rounds up to its 1 ms
timer wheel. The mean inbound wait at the "300 FPS" setting is about 2.2 ms, not 1.65 ms; fixing the
assignment alone does not help; a 1 ms target gets to about 1.1 ms; only waking the loop from socket
readiness gets below the timer floor.

### 5.3 Logging on the hot path

`src/logging/logger.rs`: the file layer formats on the calling thread and hands the bytes to a
background writer (`lossy(false)`, so a full buffer blocks the caller rather than dropping). The
stdout layer is filtered to `WARN` and is synchronous. `print_mc_chat` (`:368-376`) is a synchronous
`println!`. Under `screen`, stdout is a pty; if the pty ever stalls, any thread that prints blocks,
including the WS event loop (`main.rs:3374+`) and the LocalSet/ECS thread (`warn!` in handlers). I
did not observe this; it is a robustness risk, not a measured delay.

`info!` calls between "flip parsed" and "confirm click written" on a clean non-skip buy, roughly:
`[COFL <-]`, optional `[Multisocket]`, `Starting command`, `Executing command` (Debug of the Flip),
`Sending chat command`, `flip received → /viewauction sent`, `fast-path started`, `fast-path buy
click`, `Raw-clicked slot 31`, `gold_nugget confirmed`, `[Window] Opened`, two `[Timing]` lines in
the OpenScreen handler, `Confirm Purchase opened`, `Raw-clicked slot 11`. Each is a few microseconds
[guess]. Two of them sit directly before a click (`:3510`, `:3576`).

---

## 6. Proxy, DNS, ping

- `src/utils/proxy.rs`: SOCKS5 only. `azalea_proxy()` -> `azalea_protocol::connect::Proxy` ->
  `join_opts.proxy(proxy)` (`src/bot/client.rs:910-995`). The header comment states that the Coflnet
  and finder websockets, webhooks, updater and panel are deliberately **not** proxied. The proxy
  address is resolved once with std `to_socket_addrs`.
- With a proxy, every Hypixel packet takes the detour VPS -> proxy -> Hypixel in both directions. That
  is added to **each** of the two or three round trips of a buy, so a proxy that adds 15 ms one-way
  costs roughly 60-90 ms per purchase [arithmetic, not measured]. No code change removes this.
- The SLP ping is not proxied, so with a proxy configured it reports the direct VPS -> Hypixel time,
  not the path the game connection uses.
- DNS: see section 4. Coflnet's host is resolved through the system resolver at each websocket
  connect; nothing is cached by the bot and nothing needs to be, because no lookup happens per flip.

---

## 7. Server scripts (`tools/server/`)

What is there [read]:

- `baf.service`: `ExecStart=/usr/bin/screen -DmS baf /usr/bin/nice -n -5 /root/baf/frikadellen_baf`,
  `Restart=always`, `RestartSec=30`, `StartLimitIntervalSec=600`, `StartLimitBurst=5`,
  `TimeoutStopSec=60`, `After=network-online.target baf-panel-firewall.service`.
- `baf-ctl`: `:42-43` `screen -dmS "$SESSION" nice -n -5 "$BIN"`; `:218`
  `nice -n 19 ionice -c3 cargo build --release`.
- `baf-panel-firewall`: an iptables chain `BAF_PANEL` hooked with
  `iptables -I INPUT 1 -p tcp --dport 8080 -j BAF_PANEL`; ACCEPT loopback and an allow-list, DROP the
  rest. IPv4 only. It matches on destination port only: **no conntrack / state match**, so it adds no
  connection-tracking work and the game and websocket traffic never enter the chain.

What is absent [read]: `CPUAffinity`, `CPUSchedulingPolicy`, `IOSchedulingClass`, `LimitNOFILE`,
`OOMScoreAdjust`, `Nice=` at the unit level (it is done with `nice` inside `screen`), any sysctl
file, any time-sync setup (chrony / systemd-timesyncd check), any IPv6 rule, any watchdog. The README
suggests `ufw allow from <your-ip> to any port 8080`; ufw does enable conntrack for all traffic, at a
per-packet cost of well under a microsecond [guess].

---

## 8. Prioritised optimisations

Rule for reading "expected saving": Hypixel acts on 50 ms ticks [comment, `src/bot/client.rs:3414-3418`
and README line 100]. A saving of `x` ms on one stage gains a whole tick with probability about
`x / 50` and gains nothing otherwise, unless it removes a whole round trip. So "2 ms" below means "a
tick earlier about 4% of the time per stage it applies to", not "2 ms faster every time".

Common before/after method: collect at least a few hundred buys per variant from the existing
`[Timing]` log lines and compare p50/p90 and, more importantly, the share of buys won
(`You purchased` vs. the terminal-failure messages). Variance between Hypixel lobbies and times of
day is large, so alternate variants in blocks rather than comparing different days.

### 8.1 Code changes

Ordered by expected impact.

**C1. Observer fast path for Confirm Purchase in non-skip mode.**
Where: `src/bot/client.rs:3472-3601` (fast-path task ends after the buy click) and `:4374-4398`
(confirm click only in `handle_window_interaction`).
Change: after the buy click, keep the task alive and wait on `window_open_notify` a second time; when
the observer reports a window whose title contains `Confirm Purchase`, claim a new
`confirm_clicked` atomic (same pattern as `fast_buy_clicked.swap(true, AcqRel)` at `:3565`) and call
`send_raw_click(window_id, 11)`; make the `:4396` branch respect that flag.
Saving: the whole `Event::Packet` pipeline for that window. The bot already logs this overhead for the
auction window (`+{:.1}ms pipeline overhead`, `:2772`); the plugin comment says 20-70 ms on busy
servers [comment], I would expect low single-digit ms on a quiet multi-core host [guess]. Milliseconds.
Measure: read the existing `pipeline overhead` values first; after the change compare
`/viewauction → Confirm Purchase opened` against a new "confirm click written" timestamp.
Risk: the exactly-one-confirm-click invariant documented at `:4383-4394` (a second click runs a second
escrow transaction). The claim flag must be reset per purchase and checked on both paths.

**C2. Stop buys waiting behind non-interruptible commands.**
Where: `src/main.rs:4907-4951` (wait loop, `if cmd.interruptible`), the 44 `enqueue(.., false)` sites,
`src/state/command_queue.rs:204-209`.
Change, first and cheap: remove the busy spin. Always await something in the loop, for example a
`Notify` fired from `set_state` when the bot state changes, with a 1-5 ms sleep as the fallback
when a buy is queued. That keeps the fast pickup and gives the worker back to the runtime.
Change, second: audit each non-interruptible command and mark the ones that are safe to abandon
(read-only GUIs, bazaar order checks) as interruptible; for the rest, add explicit safe preemption
points instead of waiting for the full timeout.
Saving: spin removal is worth milliseconds to hundreds of milliseconds on a 1-vCPU host during flip
bursts (the stalled websocket read) and roughly nothing but a wasted core on 2+ vCPU [guess, not
measured]. The interruptibility work is worth hundreds of milliseconds to seconds on the affected
buys; the in-code comment attributes part of "22% of buys >100 ms to /viewauction" to this loop
[comment]. This is the biggest tail.
Measure: add "queue wait" (enqueue -> `start_current`) and the name of the blocking command to the
reaction-timing record; compare the p90/p99 of `flip received → /viewauction sent`. For the spin,
watch per-thread CPU (`top -H`) while two flips arrive close together, and log the gap between the
kernel receive time of a websocket frame and `received_at`.
Risk: high if done carelessly. Interrupting a listing or a claim mid-GUI can leave items on the cursor
or orders half-placed; each command needs its own analysis.

**C3. Skip the 150 ms SafeClose sleep for buys.**
Where: `src/bot/client.rs:3372-3380`, `WINDOW_CLOSE_DELAY_MS = 150` (`:149`).
Change: for `PurchaseAuction`, send the close packet and `/viewauction` back to back.
[UNVERIFIED] that Hypixel accepts the command in the same tick as the close; nothing in the repo
tests it.
Saving: 150 ms (three ticks) on every buy that finds a window still tracked; frequency unknown, count
the `[SafeClose]` warnings that are followed by a purchase.
Measure: the same reaction-time histogram filtered on those buys.
Risk: medium to high. The comment above the block says commands sent with a window open can fail
silently, and the comment at `src/main.rs:4898-4905` ties overlapping-window click patterns to a
Watchdog ban. Verify on a test account before shipping.

**C4. Drop or re-rank stale buys.**
Where: `src/state/command_queue.rs:87-98` (FIFO among buys), `remove_stale_commands`,
`src/bot/client.rs:3392+`.
Change: before sending `/viewauction`, drop a buy whose `flip.received_at.elapsed()` exceeds a
threshold (for example 500-1000 ms for non-bed flips); optionally order queued buys by profit.
Saving: does not speed up one buy; frees the 200-500 ms [guess] that a dead flip would occupy, which
is the head-of-line delay for the next flip during bursts.
Measure: win rate of buys as a function of queue wait; pick the threshold from that curve.
Risk: low; bed flips must be exempt because they are deliberately early.

**C5. Wake the ECS loop from socket readiness (or at least run it at a true 1 ms).**
Where: `deps/azalea-client/src/client.rs:180-193`, reader in
`deps/azalea-client/src/plugins/connection.rs:116-227`.
Change, small: set the target to 1 ms (mean wait about 1.05-1.1 ms [replica]). Fixing `last_update`
to the post-sleep time is optional: it removes the duplicate back-to-back frame (about half the CPU)
but does not change the wait. Change, proper: have a task await readability of the read half
and signal a `Notify` that the loop selects on next to its sleep, so a packet is processed within
scheduler latency instead of on the next timer tick.
Saving: about 1 ms (small change) or about 2 ms (event-driven) per inbound packet that the bot reacts
to; a buy has two or three of those. Low milliseconds, i.e. a tick gained a few percent of the time.
Measure: histogram of the gap between consecutive `read_packets` runs; `/viewauction → fast-path
started` p50 should drop by the same amount.
Risk: medium. It is a patch to the vendored client; higher frame rate costs CPU (measure it on the
target VPS), and the read half is currently owned by an ECS component, so the event-driven variant
needs a careful ownership change.

**C6. Keep heavy work off the click path during a purchase.**
Where: `src/bot/client.rs:2822`, `:3055`, `:3062` (three `tokio::spawn` JSON rebuilds), comment says
20-50 ms each.
Change: while `BotState::Purchasing`, defer these rebuilds until the purchase reaches `Idle`.
Saving: on 1 vCPU, up to tens of milliseconds of contention removed from the confirm click
[guess]; on 2+ vCPU close to nothing.
Measure: `/viewauction → Confirm Purchase opened` and the buy-speed line, on the smallest VPS size in use.
Risk: low; the panel shows a slightly older inventory for a moment.

**C7. Websocket liveness.**
Where: `src/websocket/client.rs:299-301` (5 s first backoff), no ping/read timeout anywhere;
`src/main.rs:999-1094` finder feeds.
Change: send a websocket ping every few seconds and reconnect when no frame arrives for N seconds;
retry the first reconnect immediately; enable TCP keepalive.
Saving: not per-flip latency; it shortens blind periods from "until the OS notices" (minutes on a
half-open connection) to seconds. Counted in missed flips, not milliseconds.
Measure: log disconnect -> first message after reconnect.
Risk: low; avoid a reconnect storm (keep the exponential backoff after the first retry).

**C8. Microsecond clean-ups** (do them for tidiness, do not expect a visible effect):

- Parse a Coflnet message once into typed structs: `src/websocket/client.rs:102-108`, `:451-452`,
  `:517-522`, `:973-989`, `src/websocket/messages.rs:23-35`. Tens of microseconds [guess].
- Move the two `info!` calls after the click: `src/bot/client.rs:3510`, `:3576`. A few microseconds.
- Use the non-cloning `open_menu_slot_kind` (`:8053-8070`) instead of `fast_bot.menu()` at `:3527`
  and in the fallback path. Microseconds, plus less time under the ECS read lock.
- Take the ECS lock once per click instead of three times: `src/bot/client.rs:8274-8352`. Removes two
  chances of waiting a frame for the lock, usually microseconds, occasionally up to a frame.
- Write the buy click and the skip pre-click as one buffer: removes one syscall and the roughly 0.1%
  [guess] case where a tick boundary splits them.
- `disable_nagle = true` on the Coflnet sockets: `src/websocket/client.rs:206`, `:304-309`,
  `src/main.rs:1014`. Affects only bot -> Coflnet messages.
- Drop the `Debug` formatting of the whole `Flip` in `info!("Executing command: {:?}")`
  (`src/bot/client.rs:3358+`) and trim `[COFL <-]` to a prefix at `info` level.
- Route `println!`/WARN console output through a non-blocking writer (`src/logging/logger.rs:98`,
  `:368-376`) so a stalled pty cannot block the ECS thread.

### 8.2 Build and profile

| Change | Where | Expected saving | Measure | Risk |
|---|---|---|---|---|
| `-C target-cpu=x86-64-v3` (or `native`) for binaries built on the VPS | add `RUSTFLAGS` at `tools/server/baf-ctl:218`; keep CI release builds generic | microseconds, mostly in JSON/NBT work [guess] | `perf stat` on a replayed flip parse; reaction-time p50 | `native` binaries crash with SIGILL if copied to an older CPU |
| `mimalloc` or `jemalloc` as `#[global_allocator]` | `src/main.rs`, `Cargo.toml` | microseconds per buy; possibly lower tail under allocation-heavy JSON rebuilds [guess] | same; also RSS | low; one more dependency |
| PGO | build script | single-digit percent CPU [guess], not a latency item | CPU time per flip | build complexity on a nightly toolchain |
| `panic = "abort"` | not applicable | none | | would break the `catch_unwind` call sites; do not do it |
| Runtime sizing | `src/main.rs:413`, `src/bot/client.rs:911` | on 1 vCPU, fewer threads fighting for one core; on small boxes consider a dedicated current-thread runtime for the buy chain | reaction-time p90 on the smallest VPS | low |

The profile itself (`opt-level = 3`, fat LTO, one codegen unit) is already at the sensible ceiling.

### 8.3 systemd / OS (what `tools/server` could ship)

| Change | Expected saving | Measure | Risk |
|---|---|---|---|
| Time sync: verify chrony / `timedatectl` reports synchronised in `baf-ctl`; log the offset at start | milliseconds, but only for the bed flips that carry `purchaseAt` (compared with `SystemTime::now()` at `src/bot/client.rs:4091-4099`); the code comment at `:4100` says that is rare, and the usual whole-second countdown fallback is not clock-dependent | `chronyc tracking` offset; share of bed buys logged with "no COFL purchaseAt" | none |
| At least 2 vCPU | removes most of the 1-vCPU contention in C6 and the queue spin in C2 [guess: ms-scale tails] | reaction-time p90/p99 before and after resizing | cost |
| `CPUAffinity=` on a 2+ vCPU box, `Nice=-5` in the unit instead of `nice` inside `screen` | tens of microseconds of scheduler jitter [guess] | `perf sched latency` | low; pinning to one core on a 1-vCPU box does nothing |
| `CPUSchedulingPolicy=fifo` | not recommended: the queue loop can spin (C2) and would starve the machine | | high |
| `RestartSec=30` -> 5-10 s | 20+ s less downtime after a crash | restart log | Hypixel login throttling if it crash-loops; keep `StartLimitBurst` |
| sysctls (`tcp_slow_start_after_idle=0`, BBR/fq, busy polling) | effectively nothing: the buy path sends packets of about 100 bytes on an already-open, idle connection, far below any congestion window | | adds maintenance for no gain; say so in the guide |
| conntrack bypass | nothing to bypass: the shipped firewall has no state match | | none |
| IPv6 rule for port 8080 | not latency; the shipped chain is IPv4 only, so the panel may be reachable over IPv6 if the host has it | `ip6tables -S` | security, not speed |

The dominant OS-level factor is outside the repo: the network round trip between the VPS and
Hypixel, paid two or three times per buy, and whether a SOCKS proxy is in the path (section 6).

### 8.4 New measurements

1. **Socket-write timestamp.** Record `Instant::now()` after `write_all` in `write_task`
   (`deps/azalea-client/src/plugins/connection.rs:485`) for tagged packets, so "reaction time" ends
   at the syscall rather than at the channel push.
2. **Per-buy timeline in one log line**: flip received -> enqueued -> dequeued (with the name of the
   command that was running, if any) -> `/viewauction` written -> OpenScreen observed -> buy click
   written -> Confirm observed -> confirm click written -> escrow chat. Everything except "written"
   already exists as separate lines.
3. **ECS lock wait** inside `with_raw_connection_mut` callers (`src/bot/client.rs:8002`, `:8323`):
   time from call to closure entry, as a histogram.
4. **Frame-gap histogram** for the ECS loop (`deps/azalea-client/src/client.rs:184-198`), to replace
   the replica numbers in section 5.2 with real ones.
5. **Queue wait and cause** in `reaction_timing`: split the single number into parse, queue wait and
   execution, so the p90 can be attributed.
6. **Websocket RTT** per socket (ping/pong) and the multisocket win count per source
   (`src/main.rs:926-976`), to decide which Coflnet region or feed is actually first.
7. **Clock offset** at start-up and hourly, logged next to bed-buy results.
8. **Pipeline overhead for Confirm Purchase**: the `:2772` line exists for the auction window only;
   add the same pair of timestamps for the confirm window to size C1 before building it.

---

## 9. Things I did not verify

- No live run: every per-stage duration other than the replica table is an estimate.
- The 50 ms tick model and the "45-114 ms, p50 60 ms" confirm-window close time
  (`src/bot/client.rs:112-116`) are taken from repo comments.
- Whether Hypixel processes the buy click and a pre-click for a not-yet-open window in the same tick
  is the premise of skip mode; the repo's own guard (`CONFIRM_PRECLICK_MISS_MS`) shows it sometimes
  does not land. The miss rate is not recorded anywhere I could find.
- Real ECS frame duration and real lock-wait times in the bot.
- `src/handlers/flip_handler.rs` and `src/gui/*` contain 1100/150/250 ms sleeps, but
  `FlipHandler::new` is only constructed in its own tests; I treated them as dead code on the live
  buy path.

---

## Verification log

Checked 2026-12-18 by opening each cited file at HEAD `537ffcb` and the azalea checkout `f84e1a9`,
plus the crates under `~/.cargo/registry`. Verdicts: confirmed / corrected / unverified / removed.

| # | Claim | Verdict | Source opened |
|---|---|---|---|
| 1 | Idle queue: no fixed sleep between WS read and `/viewauction`; 500 ms is only the idle re-check | confirmed | `src/main.rs:4636-4637`, `:4990`; `src/state/command_queue.rs:132` |
| 2 | Wait loop busy-spins with no `.await` when a buy is queued behind a non-interruptible command | confirmed (code path; effect still not measured) | `src/main.rs:4907-4951`; `command_queue.rs:155-167`, `:204-209` |
| 3 | "About 35 enqueue sites, 27 non-interruptible", with eight example lines | corrected: 49 sites, 44 `false`, 5 `true` (`:2571`, `:3175`, `:3565`, `:3929`, `:4440`); `:2729`, `:2868`, `:6439` are not `enqueue` calls | script over `src/**/*.rs`, each hit opened |
| 4 | Buys jump non-buys, FIFO among buys, `MAX_QUEUE_SIZE = 5`, only bazaar orders expire (60 s) | confirmed | `command_queue.rs:10-16`, `:87-98`, `:105-127`, `:231-251` |
| 5 | Per-command timeouts 10 s (default, buys) up to 60 s; 25 ms poll; 250 ms never-busy rule | confirmed | `src/main.rs:4880-4932` |
| 6 | `rest_unless_critical` cuts the inter-command rest for buys; `command_delay_ms` default 500 | confirmed | `src/main.rs:397-411`, `:4970-4985`; `README.md:435` |
| 7 | `received_at` taken at `client.rs:443` after `peek_msg_type`; envelope parsed twice | confirmed; README wording softened (the fork did remove one parse inside `handle_message`, commit `de49d1f`) | `src/websocket/client.rs:102-108`, `:252`, `:441-452`, `:489-490`, `:516-526`; `messages.rs:23-35` |
| 8 | Coflnet socket: `disable_nagle = false`, tungstenite defaults 128 KiB / 64 MiB, no permessage-deflate, `danger_accept_invalid_certs(true)`, 5 s first backoff clamped 5..60 | confirmed | `client.rs:92-98`, `:205-206`, `:299-325`; `tokio-tungstenite-0.24.0/src/connect.rs:93-95`; `tungstenite-0.24.0/src/protocol/mod.rs:80-83` |
| 9 | No client ping / read timeout / keepalive on the Coflnet socket | confirmed; "noticed when the server stops answering" corrected (nothing in the read loop notices) | grep of `src/websocket/client.rs`; `:253-259`, `:276` |
| 10 | SafeClose: `WINDOW_CLOSE_DELAY_MS = 150` slept before any command when a window is tracked | confirmed | `src/bot/client.rs:149`, `:3372-3380` |
| 11 | Reaction timing stops after the channel push, not the syscall; last 200 samples | confirmed | `src/bot/client.rs:3430-3442`; `deps/azalea-client/src/plugins/connection.rs:447-456`; `src/state/reaction_timing.rs:16` |
| 12 | Fast path exists for the BIN view click only; non-skip confirm click goes through `Event::Packet` | confirmed | `src/bot/client.rs:3472-3601`, `:2748-2947`, `:4374-4398` |
| 13 | Skip mode constants: `CONFIRM_POLL_MS = 5`, `CONFIRM_PRECLICK_MISS_MS = 250`, `CONFIRM_PURCHASE_SETTLE_MS = 1500`; id wraps 100 -> 1; `skip` default false, alias `fastbuy` | confirmed | `src/bot/client.rs:112-146`, `:4395-4425`; `src/config/types.rs:191-192`, `:670` |
| 14 | "Skip removes one full round trip; largest lever" | unverified as a number (no measurement in repo); caveat on non-vanilla pre-click added | `src/bot/client.rs:125-131`, `:3585-3597` |
| 15 | One packet = one `write_all`; `TCP_NODELAY` on direct and (via local patch) proxied socket | confirmed | `connection.rs:480-489`; `azalea-protocol/src/connect.rs:349-373`; `deps/azalea-client/src/plugins/join.rs:178-183` |
| 16 | `send_raw_click` takes the ECS lock three times | confirmed; lock kinds clarified (write, read, write) | `src/bot/client.rs:8111-8156`, `:8274-8352`; azalea `client_impl/mod.rs:312-320`, `:348-351`, `:508-515`; `entity_query.rs:114-128` |
| 17 | ECS loop: 300 Hz constant, `last_update = Some(now)` pre-sleep, world write lock held per frame, packets only read in `PreUpdate` | confirmed | `deps/azalea-client/src/client.rs:180-198`; `connection.rs:112-227`; azalea `azalea-protocol/src/read.rs:339-350` |
| 18 | Replica table: mean inbound wait 2.24 ms at "300 Hz", not 1.65 ms; 1.06 ms at 1000 Hz; fixing `last_update` alone does not help | confirmed by an independent re-run (2.20 / 8.91 / 1.05 / 2.28 / 1.10 ms); p50 column flagged as unstable; C5 corrected (the `last_update` fix is not needed for the 1 ms gain) | own replica, tokio 1.52.3, release, 4 vCPU |
| 19 | Socket readiness owned by the `async-compat/tokio-1` thread | confirmed | `async-compat-0.2.5/src/lib.rs:456-469`; `join.rs:159-163` |
| 20 | Release profile `opt-level=3, lto=true, codegen-units=1, strip=true`; no allocator, no `.cargo/config.toml`; toolchain `nightly-2026-08-19`; `catch_unwind` in use | confirmed | `Cargo.toml:83-87`; `rust-toolchain.toml`; `src/bot/client.rs:2939`; grep for `global_allocator` |
| 21 | `aes 0.9.1` | corrected to `aes 0.9.4` | `Cargo.lock:12-13` |
| 22 | Bed branch constants (20 ms interval, 5 clicks / 500 ms, `DETECT_POLL_MS = 5`, 70 s deadline, lead = ping + 20) and whole-second countdown fallback | confirmed | `src/bot/client.rs:4058-4112`, `:4167-4174` |
| 23 | Live game ping runs only while `ADAPTIVE_BED_TIMING` is on; SLP probe is not proxied, `measure(4, 200 ms)`, 60 s refresher | confirmed | `src/bot/client.rs:2012-2030`; `src/hypixel_ping.rs:193-194`, `:279-299`; `src/main.rs:5615`; commit `410fed8` |
| 24 | Suggestion 8.4 #7 "always-on Hypixel ping" | removed: commit `410fed8` deliberately stopped the always-on ping because a vanilla client never sends it | `git show 410fed8` |
| 25 | C3: close packet and `/viewauction` "handled in order within the same tick" | unverified, tagged; risk raised | `src/bot/client.rs:3367-3380`; `src/main.rs:4898-4905` |
| 26 | `tools/server`: `nice -n -5`, `RestartSec=30`, burst 5 / 600 s, firewall has no conntrack match, IPv4 only | confirmed | `tools/server/baf.service`; `baf-ctl:42-43`, `:218`; `baf-panel-firewall:12-29` |
| 27 | `FlipHandler` is dead code on the live path | confirmed | grep: only `src/handlers/flip_handler.rs:608` (test) constructs it |
| 28 | Line refs `src/main.rs:3230`, `:4908-4950`, `swarm/mod.rs:208-224` | corrected to `:3234`, `:4907-4951`, `:208-210` / `:217+` | files opened |

Not checkable from code, left as labelled by the original author: every [guess] duration, the 50 ms
tick model and the `x / 50` rule, the "20-70 ms" pipeline overhead and "20-50 ms" JSON rebuild cost
(both are code comments), the AES-NI runtime detection, and all expected-saving figures in section 8.
