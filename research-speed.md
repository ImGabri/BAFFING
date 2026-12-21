# Research: buying auctions faster than other bots

2026-12-21. Based on 811 real buy attempts (Dec 15–21, 62 online hours), a read of the buy path in this code (commit 405aa19), Coflnet's open-source backend (SkyModCommands db0144b, SkyFlipTracker 0ea180d) and network tests from the VPS. Detailed reports: `/root/backtest/speed/log-timings.md`, `code-path.md`, `web-research.md`.

## Short answer

The bot's own part of a buy is already close to the floor. It needs about **1 ms** from Coflnet's flip message to sending `/viewauction`, and the buy click leaves within the frame that brings in the button. A buy takes **183 ms** median from flip to escrow (p90 361 ms). About 5 ms of that is the bot; the rest is two round trips to Hypixel.

Most lost auctions are lost **before the flip reaches us**. Of the normal flips we lose, the auction was already sold when our window opened in 65% of attempts. For 46% of that lost value the auction sold more than 0.5 s before Coflnet even sent the flip. Faster clicking can't win those. Only earlier delivery can: Coflnet's delay, Pre-API, bed timing.

| | |
|---|---|
| Win rate | 26.6% overall: normal flips 24%, bed flips 41% |
| Flip → `/viewauction` | 0.6–0.8 ms |
| `/viewauction` → auction window | 110 ms median (65% of the path) |
| Buy click → Confirm window | 51 ms median (30%) |
| Flip arrival after the auction became buyable | median 22–28 s (most flips come from the 60 s API cycle) |
| Flips arriving within 1 s of becoming buyable | win 40% |
| Value of 100 ms saved | ≈ 4M per online hour ≈ 40M/day (rough; the 95% range includes zero) |

## What to do, ranked

### Safe (no change in how the bot looks to Hypixel)

1. **Keep Coflnet's delay at zero.** It decides far more than our click speed: it was 1.57 s on Dec 18 and is 0 now. Coflnet adds delay for:
   - **Sell ratio.** If the auctions you start are under 35% of the flips bought over about 2 h, it adds up to +1 s. Bazaar sales don't count. A clogged inventory or full AH slots therefore slows flips down. This is another reason for the 2-stack bazaar rule and the relist job.
   - **Receiving flips without buying.** This brings random +6 s "dropouts" and **challenge flips**: real auctions overvalued on purpose by 15M+. 4 came on Dec 14 during a stretch without buys, and none was bought. Pausing flips (`/cofl flip off`) while the bot can't buy (AH 20/20, low purse) avoids this.
   - **Slow display settings.** `/cofl delay` warns about `showlbin`, `showslbin` and `showseller`. Check that they are off.
2. **Bed flips earlier: `/cofl set modnoBedDelay true`.** While the delay is above 0.7 s, Coflnet holds 80% of bed flips until the bed ends. 78 of 200 bed flips arrived 66 ms after the bed end and won 32%; those that arrived about 2.9 s early won 42%. The bot already times bed clicks from `purchaseAt` (`bedtiming = true`), so early flips need no new code. Estimated gain: ≈ +1M/h while delayed; nothing while the delay is 0. Worth a 24 h A/B test.
3. **Don't let listings and claims block buys** (code fix). A listing (SellToAuction, about 5.4 s) and claims can't be interrupted by a buy. 13 flips waited about 2.8 s behind a listing and none was won (≈ 6M/day). 60% of flips arrive between :18 and :22 of each minute, so non-urgent GUI work should wait out that window. So far only bazaar work does. A claim also hung for 60 s during a Hypixel restart, and two flips waited 48 s behind it. Estimate: ≈ +0.3–0.5M/h.
4. **CPU busy-loop while a buy is queued** (`src/main.rs` queue loop). When a buy waits behind another command, the loop stops sleeping and spins one of the VPS's two cores at 100% until that command ends. That adds jitter to the buy in progress. A 1–2 ms sleep fixes it.
5. **Close windows left open.** 4.7% of buys pay a fixed 150 ms close-before-buy wait because a listing, an interrupted ManageOrders or a lost buy left a window open.
6. **Most profitable flip first.** Buys queued in a burst are taken in arrival order, not by profit.
7. **Pre-API only when nobody else is on.** Pre-API allows 2 users at once, and its flips are split between them round-robin. The second user gets theirs too late. Check `/cofl preapi online` and `/cofl preapi profit` before buying hours. That explains part of the weak results on Dec 19–20.

### Infrastructure

8. **VPS in Chicago.** Hypixel's servers are in Chicago, and so are both Coflnet US servers. The bot already uses `sky-us`. From this New Jersey VPS:
   - the real Minecraft ping to Hypixel is 25–30 ms (the 2 ms ping only reaches Cloudflare's proxy in Newark);
   - Coflnet US is 17–22 ms away.

   A Chicago VPS should save about 20 ms per Hypixel round trip, so ≈ 40 ms per buy, roughly 15–20M/day by the value above (an estimate). It matters most for the 20% of big flips (>25M profit) that Coflnet sends without any delay, which are pure speed races. Before moving, rent one for a day and measure.

### Known ban risk: don't add, and think about what's already on

- **Already on:** `skip = true` clicks Confirm in the same burst as the buy, before Hypixel has opened the Confirm window. That saves about 50 ms per buy. TPM's own config calls this "50 ms faster but higher ban rate". When the buy fails, the click goes to a window that never opens. A click into a window that never opened is what preceded the 30-day Watchdog ban on 2026-12-01 (commit d07ab68).
- **Already on:** bed clicks go 20 ms apart, and 3–4 of them land after Hypixel already switched to the Confirm window.
- **Don't add:** `bed_skip` (pre-confirm on beds; it was the 12-01 pattern), window-ID prediction, sub-tick multi-clicks, middle-click packets, spontaneous transaction packets, or faking a non-macro client to Coflnet. Coflnet tracks that and gives a permanent 8 s delay.

Turning `skip` off would cost about 50 ms on every buy (≈ 2M per online hour by the estimate above) in exchange for removing the riskiest packet pattern the bot still sends. That is a decision for the account owner.
