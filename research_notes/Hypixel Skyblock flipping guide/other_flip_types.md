# Other flip types in Hypixel SkyBlock (everything except plain bazaar order flipping and plain AH BIN sniping) — state as of 2026-12-18

Read this first (applies to every section):

- **The official wiki is gone.** `wiki.hypixel.net` now redirects to the forum thread "End of the Official Hypixel Wiki - July 2026" (2026-07-21; redirect re-checked 2026-12-18). Mechanics below come from the community wiki `hypixelskyblock.minecraft.wiki` ([UNVERIFIED] that it moved off Fandom to Weird Gloop on 2026-04-20; the date came from a search summary) — [Hypixel forum](https://hypixel.net/threads/end-of-the-official-hypixel-wiki-july-2026.6112020/).
- **All prices are dated snapshots.** "Coflnet snapshot 2026-12-18" means the page as fetched on 2026-12-18; the numbers move hourly. Coflnet's list pages show gross margins: its Kat guide says the `/kat` page "does not subtract Auction House fees".
- **Vendor bias.** Coflnet (SkyCofl) and NotEnoughCoins sell or promote flipping tools; their ROI and coins/hour figures are claims, not measurements.
- **Quotation marks are not always verbatim.** The first pass read pages through a summarising fetch tool, so many quoted phrases are close paraphrases, and tables past 100,000 characters were missed. A second pass on 2026-12-18 re-opened the sources directly (raw wikitext, Coflnet pages and API, Hypixel API) and re-read the Kat and Forge tables in full; verdicts are in the Verification log at the end. `[UNVERIFIED]` marks claims the second pass could not confirm.
- **Three late-2026 patches changed many inputs** used by older guides: 0.27.3 (2026-11-17, NPC price cuts, Magic Find rework), the Scorpius verdict (2026-12-07, Darker Auction removed) and 0.28 Mining Remastered (2026-12-08). Anything written before November 2026 should be re-checked against them (details in the "2026 updates" section).

---

## 1. NPC flips (NPC → bazaar/AH, and bazaar → NPC "reverse NPC")

### Takeaway
Two hard caps define NPC flipping: 640 purchases per item per day from an NPC shop, and 500,000,000 coins per day of NPC sell value (raised from 200M on 2025-10-15). The reverse direction (bazaar buy order below NPC sell price, then sell to NPC) is the only flip with a guaranteed exit price, and it still works after the 0.27.3 patch (2026-11-17), which cut crop NPC prices by more than half: bazaar prices followed the floor down, so crop items still show small margins at the new prices (Hypixel API, 2026-12-18), but per-unit coin figures in older guides are wrong.

### Cited Findings
- Daily buy limit: "generally there is a limit of buying the same item 640 times per day from the same NPC, which resets at 00:00 UTC+0". It applies to stackable coin-priced items tradeable on the Bazaar (plus Block of Quartz, Glowstone, Sugar, Wet Sponge) and to anything obtainable from Minions (added 2020-03-09, v0.7.7) — [SkyBlock Wiki: Shop](https://hypixelskyblock.minecraft.wiki/w/Shop).
- Exceptions: most Builder products have no limit; unstackable items, items sold for a non-coin currency and stackables not on the Bazaar have no stock limit; Mine Merchant and Iron Forger have separate stock (1,280 Iron Ingots/day); Farm Merchant and Windmill Operator share stock — [SkyBlock Wiki: Shop](https://hypixelskyblock.minecraft.wiki/w/Shop).
- Mayor Diaz's "Shopping Spree" perk raises the daily limit for most items by 10x — [SkyBlock Wiki: Shop](https://hypixelskyblock.minecraft.wiki/w/Shop).
- Daily NPC sell cap: 500,000,000 coins per day, reset 00:00 UTC. It was 200,000,000 when added on 2021-04-06 and was raised to 500,000,000 in v0.23.5 (2025-10-15) — [SkyBlock Wiki: Shop](https://hypixelskyblock.minecraft.wiki/w/Shop). The wiki's Coins page and Coflnet's April 2026 guide also say 500M — [SkyBlock Wiki: Coins](https://hypixelskyblock.minecraft.wiki/w/Coins), [Coflnet: NPC flipping guide](https://sky.coflnet.com/guides/npc-flipping-guide).
- All merchants buy all sellable items at the same price — [SkyBlock Wiki: Shop](https://hypixelskyblock.minecraft.wiki/w/Shop).
- Coflnet's three routes (guide last updated 2026-04-19): NPC → Bazaar (rated speed Fast, risk Low), NPC → AH (Slow, Medium; niche items, pay AH fees), Reverse NPC (bazaar buy order below NPC price, sell to NPC; "Safest route", "eliminating market risk once the items are secured"). Commands: `/cofl npc`, `/cofl reverseNpc`; the mod tracks the 500M cap — [Coflnet: NPC flipping guide](https://sky.coflnet.com/guides/npc-flipping-guide).
- Reverse NPC worked example (Coflnet, April 2026): Enchanted Snow Block, NPC pays 600; the bazaar buy order price sometimes "drops to around 590 to 595 coins"; 71,680 blocks at 592 = about 42.4M outlay, about 573,000 coins profit — [Coflnet: NPC flipping guide](https://sky.coflnet.com/guides/npc-flipping-guide).
- Forum guide (2026-06-15): NPC flips "work all the time"; margins exist on items "sold in Brobdingnagian quantities that people can't be bothered to sell to NPC"; because of the 500M cap "it's nice to have a large margin, like 30 coins or more"; in-season crops during Harvest Feast fill "max orders... within minutes". Named candidates: Enchanted Snow Blocks, Enchanted Mushroom Blocks, Polished Pumpkins, Enchanted Hardstone, Enchanted Seeds, any Rough Gemstone; under Cole, buying Flawed/Fine gemstones and selling to NPC — [Hypixel forum: GiantWizard's Flips](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- 0.27.3 (2026-11-17) NPC sell price changes: Wheat 6→2.5, Seeds 3→1, Carrot 3→1.5, Potato 3→1.5, Pumpkin 10→3, Melon Slice 2→0.5, Sugar Cane 4→1.5, Cactus 4→1.5, Cocoa Beans 3→1, Mushroom 10→3.5, Nether Wart 4→1.5; Rough Amber/Amethyst/Jade/Opal/Sapphire 3→4, Rough Topaz 3→5, Rough Jasper/Aquamarine/Onyx/Citrine/Peridot 4→6; "Re-enabled the NPC Sell Prices on Flawless Gemstones". Designer note: farming "contributes to nearly half of SkyBlock's created Coins (inflation)" — [SkyBlock Wiki: Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17).
- 0.28 (2026-12-08) NPC sell prices: Iron Ingot 2→3, Emerald 4→6, Lapis Lazuli 1→0.5, Sponge 50→20, new Copper Ingot 0.5 — [SkyBlock Wiki: Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).
- Hypixel API check, 2026-12-18 13:40 UTC. Item NPC sell prices: Wheat 2.5, Pumpkin 3, Nether Wart 1.5, Rough Topaz 5, Rough Jasper 6, Iron Ingot 3, Emerald 6, Lapis 0.5, Sponge 20, Copper Ingot 0.5, Enchanted Snow Block 600 (unchanged), Enchanted Hard Stone 576, Enchanted Nether Wart 240, Enchanted Seeds 160, Polished Pumpkin 76,800 — [Hypixel API: items](https://api.hypixel.net/v2/resources/skyblock/items). Bazaar top buy order vs NPC price at the same time: Enchanted Snow Block 565.0 (one order of 961,374 units; next 500.5) vs 600; Enchanted Hard Stone 558.1 vs 576; Enchanted Nether Wart 227.4 vs 240; Enchanted Seeds 148.9 vs 160; Polished Pumpkin 75,017.7 vs 76,800. Enchanted Snow Block sell offers started at 578.4, also below the NPC price. Instant-sell volume over 7 days: Enchanted Snow Block 72.0M units, Enchanted Hard Stone 55.1M — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar).
- NPC → market snapshot (Coflnet `/npc`, 2026-12-18, 46 flips listed at the first fetch and 42 at a 13:37 UTC re-fetch, top 3 "starter premium or better"): the list is dominated by AH items bought with coins plus other items or event currency, not bulk bazaar goods. Examples as shown (cost → median sale, volume/day): Black Cat 24,533,600 → 29,987,999 (124); Treasure Hook 12,447,070 → 17,640,000 (43); Candy Relic 14,364,403 → 18,335,800 (57); Scare Fragment 80,001 → 1,920,048 (106) at the first fetch but → 979,999 at the re-fetch; Jungle Amulet 1,637,292 → 2,822,398 (119); Bat Artifact 1,422,075 → 2,177,778 (188); Wood Singularity 4,952,288 → 5,606,314 (459); Dungeonbreaker 957,450 → 1,470,000 (206); Stonk 499,999 → 979,020 (70) — [Coflnet: NPC flips](https://sky.coflnet.com/npc).
- Coflnet notes on that page: displayed cost is coins plus the value of any required item; "many NPC items have a limit to how many items you can buy from them per day. This is usually 640 items per day for bazaar items"; some NPCs exist only during events ("Buy more when the event is active and sell them later") — [Coflnet: NPC flips](https://sky.coflnet.com/npc).
- Coflnet's capital guide puts NPC flips in the 0–5M tier ("NPC, minions, farming, instant craft flips") — [Coflnet: making a lot of money with flipping](https://sky.coflnet.com/guides/making-a-lot-of-money-with-flipping).

### Inferences
- Ceiling for reverse NPC: profit/day ≤ 500M × margin. Coflnet's April example (592 → 600, 1.33%) tops out near 6.7M/day (833,333 blocks × 8 coins). On the 2026-12-18 API quotes a filled buy order just above 565 would earn about 35 coins per Enchanted Snow Block (6.2%), a ceiling near 29M/day; a 30-coin margin on a 1,000-coin item would be about 15M/day. These are top-of-book quotes at one moment: a competing buy order closer to 600 removes the margin, and the flip needs the full 500M of turnover.
- The June 2026 crop examples (Enchanted Nether Wart, Mushroom Blocks, Polished Pumpkins, Enchanted Seeds) used NPC prices that were cut 55–75% on 2026-11-17. Re-checked on 2026-12-18: the items still trade below their new NPC prices (Enchanted Nether Wart 227.4 vs 240, Enchanted Seeds 148.9 vs 160, Polished Pumpkin 75,018 vs 76,800), so the method survives at 2–7% margins; only the old coin amounts are dead. Rough-gemstone NPC floors rose 33–67%; Enchanted Snow Block stayed at 600.
- NPC → bazaar bulk flips are tiny: 640 units/day per item caps profit at 640 × spread, so only items with a large absolute spread matter. That is why Coflnet's live list is almost all AH items.
- Activity: reverse NPC is semi-passive (orders fill while offline, selling is manual clicks); NPC → AH is slow and slot-limited.

### Gaps
- Coflnet's live reverse-NPC list is a Premium feature ("Reverse NPC Flips" on the plan page), so it was not read; the December 2026 reverse-NPC examples above come from the Hypixel API instead — [Coflnet: premium](https://sky.coflnet.com/premium).
- Coflnet's guide example "Promising Pickaxe bought for 35 coins... Bazaar price around 80,000 to 100,000" looks wrong (not verified; the Mining Merchant was also reworked on 2026-12-08). Do not reuse it.
- The "Margin" column on Coflnet's `/npc` page mixes units (e.g. Sleepy Hollow 2,400,030 → 8,000,000 shown as "2.33%"); ignore that column.

---

## 2. Craft flips

### Takeaway
A craft flip buys ingredients (bazaar buy orders or AH), crafts, and sells the output; the margin is payment for collection/slayer unlocks, tedium and capital. Coflnet's live list on 2026-12-18 shows 42 crafts with gross spreads of 8M–118M, mostly slayer gear, accessories and fishing/Kuudra items with only 3–60 sales a day, so the exit (AH volume and 2–3.5% fees) decides the real profit.

### Cited Findings
- Definition and logic: "Buying ingredients, crafting an item, and selling the finished good"; buyers pay "a premium for skipped effort"; it "sits between bazaar and auction-house flipping" — [NotEnoughCoins: craft flipping guide](https://notenoughcoins.net/guides/craft-flipping-guide-2026) (page first published 2026-01-19; its worked quote is dated 2026-10-29; the definition phrases here are paraphrases).
- Reddit bazaar-flipping series (2026-04-28): flips exist "because there is a degree of 'work' inherent in an item" (waiting for buy orders, a required collection, a script to price bundles, tedium); "The more 'work' it takes, typically the better the flip"; example "flipping normal hard stone to silexes is very profitable, but... do you really want to go through millions of hard stone?"; the author's minimum margin is 10–12% — [Reddit: Bazaar flipping day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/).
- Procedure and stop rules (NotEnoughCoins): confirm the recipe and that your account can craft it; price every ingredient for an instant route and an order route; reject any craft with a missing or negative input price; test one craft before scaling; keep a ledger. Stop on an invalid quote, an unavailable recipe, an exit that no longer covers cost, or a test output that will not sell — [NotEnoughCoins](https://notenoughcoins.net/guides/craft-flipping-guide-2026).
- Tools named: SkyCofl (crafts, forge, fusion, book flips), BazaarPro (craft and forge flips), Skyblock.bz (crafts), BazaarTracker (crafts) — [NotEnoughCoins](https://notenoughcoins.net/guides/craft-flipping-guide-2026). Forum guide also names Skyhelper for forge flips and skyblock.bz for volume checks — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Coflnet `/crafts` page: columns Craft Cost, Sell Price, Volume, requirements (collection tier or slayer level); sort by Profit, Profit × Volume, Sell Offer (Bazaar); top 3 need Starter premium; the in-game mod filters by the collections you have — [Coflnet: craft flips](https://sky.coflnet.com/crafts).
- Coflnet snapshot 2026-12-18 (craft cost → sell price, volume/day, requirement; spread = sell − cost, before fees):
  - Astraea 489,362,179 → 607,197,075 (3), none
  - Flaming Flay 72,853,051 → 98,000,000 (6), Raw Fish 8
  - Terminator 304,588,108 → 326,340,000 (39), Ender Pearl 7 + Enderman 7
  - Ethologist Artifact 102,580,742 → 123,480,000 (4), Wolf 8
  - Potato Ring 22,494,259 → 40,954,199 (11), none
  - Kuudra's Heart 166,425,841 → 183,651,020 (12), none
  - Annihilation Cloak 207,643,255 → 221,153,333 (24), Blaze 7
  - Shriveled Cornea 58,006,338 → 71,236,974 (20), Spider 8
  - Anguish Artifact 35,711,235 → 48,019,999 (38), none
  - Warden Helmet 63,739,118 → 75,615,000 (16), Rotten Flesh 6 + Zombie 8
  - Hephaestus Remedies 52,111,085 → 63,699,018 (62), none
  - Bobbin' Time III 63,692,316 → 74,999,989 (52), Raw Fish 8
  - Etherwarp Conduit 12,599,868 → 22,980,000 (39), Obsidian 4 + Enderman 7
  - Overflux Power Orb 25,662,744 → 33,800,200 (55), Emerald 4 + Wolf 7
  - Hotspot Artifact 38,532,829 → 47,038,922 (30), Clay Ball 9
  — [Coflnet: craft flips](https://sky.coflnet.com/crafts).
- Coflnet margin bands (vendor claim, April 2026): high-volume recipes 5–20%; high-margin recipes 20–50%; "dungeon prep crafts" 30–60%; drop recipes under 8% — [Coflnet: making a lot of money with flipping](https://sky.coflnet.com/guides/making-a-lot-of-money-with-flipping). Starter level: enchanted books and simple potions at 8–15%, 100–200k per craft — [Coflnet: starter items under 10M](https://sky.coflnet.com/guides/starter-items-under-10m).
- Community examples (Reddit comment, 2026-04-30, self-described "probably outdated"): mastiff armor, golden teeth (buy-order materials, sell-order output on bazaar), tara armor, souls rebound, soulflow accessories, explosive bow, eternal hooves, "any good accessories with large margins"; "if you list like 20 things at once, you can make like 20-30m an hour doing nothing" — [Reddit: bazaar flipping tips day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).
- Accessory crafts (forum, 2026-06-15): "many people don't realize crafting them is cheaper"; Burststopper Talismans need high collections; Master Skulls, Treasure Talismans, Scarf's Thesis named as "free profit opportunities" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536). Demand logic: players filling accessory bags or the Museum do not craft one by one — [Reddit: Bazaar flipping day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/).
- Bazaar-only craft example with a thin margin: Enchanted Diamond from 160 Diamonds at 8.1 = 1,296 coins; margin −25.8 coins instant route, +270 coins order route (quote 2026-10-29 14:36 UTC, fees not established) — [NotEnoughCoins](https://notenoughcoins.net/guides/craft-flipping-guide-2026).
- Flip life cycle: found → others pile in → price drops → flippers leave → correction → repeat; "Craft flipping exemplifies this, meta craft flips have completely changed over the years" — [Reddit: day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/), [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Recipe changes that can make tool data stale: 0.28 changed Enchanted Charcoal to 160 Charcoal and Enchanted Sponge to 160 Sponge (from 40) — [SkyBlock Wiki: Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8). The 0.27.3 Magic Find rework made overworld slayer bosses roll all drops per kill and raised many rare-drop base rates, which shifts slayer-material input prices — [SkyBlock Wiki: Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17).

### Inferences
- After AH fees (1% / 2% / 2.5% listing by price band plus up to 1% claim tax, per the sibling AH notes) the listed spreads shrink sharply on expensive items: Terminator 326.34M × 3.5% ≈ 11.4M of fees against a 21.75M spread leaves about 10.3M (≈3.4% on 304.6M of capital); Astraea ≈ 21.3M of fees leaves about 96.6M but with 3 sales/day.
- Best practical crafts are the ones with volume ≥ 20–60/day and no multi-day wait (Hephaestus Remedies, Bobbin' Time III, Overflux, Anguish Artifact, Etherwarp Conduit in this snapshot); the top-of-list items are capital traps for anyone under ~1B.
- Requirements are the moat: every listed craft needs a recipe unlock (collection 4–12 or slayer 6–8). An account without Wolf 7–8, Enderman 7, Blaze 7, Spider 8 can do only a minority of the list.
- Craft flips are semi-passive: buying and crafting is active (minutes), selling uses AH slots (14 per the sibling notes) or bazaar sell orders.

### Gaps
- No independent coins/hour measurement for craft flipping; only vendor bands and one Reddit claim (20–30M/h with 20 listings).
- NEU (NotEnoughUpdates) recipe-profit features: not confirmed from a current source; the NotEnoughCoins tool list does not mention NEU.
- "Super Compactor 3000 Craft Flip", "Best Enchant Book Craft Flips" (March 2026) and "Seasonal Craft Flips 2026" guides exist on NotEnoughCoins but were not read.

---

## 3. Forge flips (Dwarven Mines forge)

### Takeaway
The forge turns bought materials into a product over a fixed real-time duration in a limited number of slots, so the metric is profit per slot-hour. On Coflnet's 2026-12-18 snapshots most listed flips show 0.1–0.6M profit/hour per slot, and the order changed within hours (Tungsten Plate 604k/h at the first fetch, 290k/h at 13:37 UTC), with drill parts showing the largest absolute spreads (46M–95M) but low listed profit/hour. Cole is mayor on 2026-12-18, so Molten Forge (−25% forge time) is active now.

### Cited Findings
- Slots: 2 slots at Heart of the Mountain tier 2; "each Heart of the Mountain tier grants another forge slot, up to Tier 7" — [SkyBlock Wiki: The Forge](https://hypixelskyblock.minecraft.wiki/w/The_Forge).
- Time reductions stack additively: Quick Forge (HotM perk) −10.5% to −30%, applied retroactively; Cole's "Molten Forge" −25%, only for processes started after his term begins; Gemstone Gauntlet "Kinetic" −0.5 s per Perfect Gemstone or kill (1 s cooldown), applied after the others — [SkyBlock Wiki: The Forge](https://hypixelskyblock.minecraft.wiki/w/The_Forge). Cole perk text: "forging takes 25% less time" — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor).
- Durations and requirements (wiki): Refined Diamond 8 h (HotM 2); Refined Mithril 6 h; Refined Titanium 12 h; Refined Tungsten 1 h (HotM 7, Tungsten collection 3); Golden Plate 6 h (HotM 3); Mithril Plate 18 h; Tungsten Plate 3 h (HotM 7, Tungsten collection 6); Perfect Plate 30 min (HotM 10); Fuel Canister 10 h; Drill Motor 1 d 6 h; Gemstone Mixture 4 h (HotM 4); Bejeweled Handle 30 s; Mithril Drill SX-R226 4 h; Ruby Drill TX-15 4 h (HotM 4) — [SkyBlock Wiki: The Forge](https://hypixelskyblock.minecraft.wiki/w/The_Forge).
- Coflnet's method: pick a flip with good profit and volume, buy ingredients, start the forge, list at or above the shown sell price; profit/hour is "Adjusted for forge time" and duration "Includes forging cheaper-to-forge inputs yourself (sub-forges)"; a "No-wait flips only" toggle requires all inputs to be instantly purchasable; the mod filters by collections and HotM level — [Coflnet: forge flips](https://sky.coflnet.com/forge).
- Coflnet snapshot 2026-12-18 (42 flips; item, duration, input cost → sell price, profit, listed profit/hour, HotM):
  - Tungsten Plate, 3 h, 13,325,214 → 16,699,119, 3,373,905, 603,876/h, HotM 7 (Tungsten coll. 6)
  - Mithril Gauntlet, 1 h, 165,993 → 588,000, 422,007, 566,277/h, HotM 2 (Mithril Cloak 394,563; Necklace 363,205; Belt 324,007 on the same 165,993 input)
  - Refined Tungsten, 1 h, 2,865,120 → 2,939,600, 74,480, 471,386/h, HotM 7
  - Umber Plate, 3 h, 13,859,806 → 15,910,738, 2,050,932, 415,627/h, HotM 7
  - Glacite Amalgamation, 4 h, 1,007,242 → 1,950,000, 942,757, 343,305/h, HotM 7
  - Will O Wisp, 1 d 11 h 30 min incl. sub-forges, 114,844,237 → 161,690,200, 46,845,963, 326,291/h, HotM 10
  - Gleaming Crystal, 6 h, 41,548,978 → 48,999,987, 7,451,009, 300,809/h, HotM 4
  - Divan Powder Coating, 1 d 12 h, 47,042,611 → 57,232,966, 10,190,355, 299,779/h, HotM 4
  - Gemstone Mixture, 4 h, 1,434,956 → 2,241,890, 806,934, 272,342/h, HotM 4
  - Mithril Lantern, 30 min, 706,327 → 2,057,997, 1,351,670, 262,979/h, HotM 2
  - Divan Helmet, 1 d, 21,097,688 → 30,370,101, 9,272,413, 199,326/h, HotM 6
  - Divan Pendant, 7 d, 635,699,257 → 676,758,049, 41,058,793, 187,970/h, HotM 10
  - Perfect Plate, 30 min, 35,009,720 → 43,230,262, 8,220,542, 145,172/h, HotM 10
  - Golden Plate, 6 h, 1,380,572 → 2,566,432, 1,185,860, 119,467/h, HotM 3
  - Forge Travel Scroll, 5 h, 239,744 → 588,000, 348,256, 109,045/h, HotM 2
  — [Coflnet: forge flips](https://sky.coflnet.com/forge).
- Drill-part rows in the same snapshot: Amber Polished Drill Engine, 30 s, 241,010,978 → 336,409,499, profit 95,398,521, 116,206/h, HotM 9; Perfectly Cut Fuel Tank, 30 s, 92,129,288 → 142,982,000, profit 50,852,712, 137,759/h, HotM 8; Gemstone Drill 2, 30 s, 8,226,097 → 15,484,000, profit 7,257,903, HotM 4; Gemstone Drill 1, 4 h, 3,356,255 → 7,840,000, profit 4,483,745, HotM 4 — [Coflnet: forge flips](https://sky.coflnet.com/forge).
- Current mayor: Cole (elected Year 531; perks Prospection, Mining Fiesta, Molten Forge), minister Aatrox (Pathfinder). The Year 532 election is open with Paul leading (440,919 votes; Diana 182,590) — [Hypixel API: election](https://api.hypixel.net/v2/resources/skyblock/election) (2026-12-18).
- Re-fetch at 13:37 UTC the same day (42 flips; profit/hour, forge profit, input → sell, duration, volume/day): Skeleton Key 2,814,054/h, 930,195, 43,486,610 → 44,416,805, 30 min, 748; Mithril Gauntlet 470,688/h, 323,763, 166,234 → 489,997, 1 h, 161; Tungsten Plate 289,584/h, 1,165,135, 14,034,865 → 15,200,000, 3 h, 111; Divan Pendant 219,880/h, 34,715,888, 643,991,302 → 678,707,190, 7 d, 45; Perfect Plate 125,611/h, 6,616,510, 30 min, 133; Perfectly Cut Fuel Tank 128,146/h, 45,815,160, 30 s, 28; Amber Polished Drill Engine 113,416/h, 92,525,472, 30 s, 42. Profits on the same rows moved by up to 65% between the two fetches — [Coflnet: forge flips](https://sky.coflnet.com/forge).
- Player reports: "I mine for all the stuff tho so at minimum I make 7m a day on forge... you can never go wrong with refined forges" ([UNVERIFIED]: Reddit comment, 2026-01-21, search-result snippet; the thread returned a bot wall on re-fetch) — [Reddit](https://reddit.com/r/HypixelSkyblock/comments/1qjcwel/guess_who_the_idiot_was_that_spent_12b_coins_and). "ghost grind with quick forge maxed and forge slots full, using the reduced forge timers to make around 20m/hour from forge alone" (Reddit comment, 2026-08-06, needs a Gemstone Gauntlet with full Perfect gems; the quote is confirmed, the figure is one player's claim) — [Reddit: niche craft flips](https://www.reddit.com/r/HypixelSkyblock/comments/1vhd2zo/niche_craft_flips_good_mmms_that_have_a_cheap/).
- Mayor effect: "glossy forged items go up. Mark my words, divan powder coatings go up during Cole" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/). "Forge flips are also potentially lucrative here with the occasional Molten Forge perk" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Coflnet's stage guide gives no figure for forge: "Profit depends on current prices and sale volume" (2026-11-28) — [Coflnet: money making by stage](https://sky.coflnet.com/guides/money-making-methods-by-stage).
- 0.28 (2026-12-08) did not list forge slot, duration or recipe changes; it changed pure-ore drops (4 items instead of 5 for Pure Coal/Iron/Gold/Emerald/Diamond/Quartz), HotM/HotF swap cooldown had already gone from 30 s to 10 min in 0.26 — [SkyBlock Wiki: Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8), [SkyBlock Wiki: Changelog 2026-07-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/July_8).

### Inferences
- Slot count is 7 at HotM 7 (2 at tier 2, +1 per tier through tier 7); the wiki states the rule, not the total.
- With Quick Forge maxed (−30%) and Cole (−25%) the additive reduction is −55%, i.e. about 2.2x throughput while Cole is mayor; Quick Forge alone is about 1.43x.
- Rough ceiling from the snapshot: 7 slots × 0.3–0.6M per slot-hour ≈ 2–4M/h, or about 50–100M/day if every slot is refilled on time and the output market absorbs it. The unverified Reddit "7M a day" figure would be the low end for a casual player; the "20M/hour" figure depends on the Kinetic timer skip and endgame gear.
- Coflnet's profit/hour column is not profit ÷ duration (Mithril Gauntlet: 422,007 profit, 1 h, shown as 566,277/h; Tungsten Plate: 3,373,905 over 3 h, shown as 603,876/h). It likely folds in Quick Forge, sub-forge time or sales volume, so rank with it but recompute for your own setup.
- Low-HotM entry: Mithril equipment (HotM 2, about 166k input, 1 h) is the cheapest listed forge flip; the question is whether 500k–590k outputs actually sell (volume not captured).
- Forge is the most passive flip here: a few minutes per cycle, capital locked for the duration, output sold via bazaar or AH.

### Gaps
- Per-level Quick Forge values and the exact slot-unlock table: the wiki page was truncated; only the range and rule were read.
- Sales volume for forge outputs is on the page (examples in the re-fetch line above); the first fetch missed it. Mithril equipment sells about 160 a day, drill parts 28–42 a day.
- Whether 0.28 Mining Remastered changed any forge input economics enough to reorder the list: the snapshot is 10 days after the patch, so it already reflects it, but stability is unknown.
- The "4.87M coins/hour" forge figure seen in a search snippet could not be traced to a page.

---

## 4. Kat flips (pet rarity upgrades)

### Takeaway
Kat upgrades one pet at a time in real time for coins plus materials; the flip is buy low-rarity pet, upgrade, sell. On Coflnet's 2026-12-18 list the typical Epic → Legendary flip shows 5–7M gross (lowest BIN minus costs, before AH fees) on a 1–4M pet over 5–20 days, which is only about 25–70k coins per slot-hour, so Kat is a small passive side income unless time skips (Kat Flower/Bouquet) are cheap enough.

### Cited Findings
- Mechanics: one pet in Kat's care at a time; real time, not SkyBlock time; cumulative XP is kept and the level recalculated — [SkyBlock Wiki: Kat](https://hypixelskyblock.minecraft.wiki/w/Kat).
- Max target rarity by Taming level: Uncommon 1, Rare 5, Epic 10, Legendary 20, Mythic 25 — [SkyBlock Wiki: Kat](https://hypixelskyblock.minecraft.wiki/w/Kat).
- Not upgradable: pets holding a Tier Boost; Bingo, Grandma Wolf, Kuudra, Montezuma and Wisp pets — [SkyBlock Wiki: Kat](https://hypixelskyblock.minecraft.wiki/w/Kat).
- Cost: "each level removes 0.3% of the upgrade cost", so cost = base × (1 − 0.003 × level), up to 30% off at level 100; pet items and candy do not change it — [SkyBlock Wiki: Kat](https://hypixelskyblock.minecraft.wiki/w/Kat).
- Example schedule (Armadillo): Common → Uncommon 3 h / 10,000; Uncommon → Rare 10 h / 30,000; Rare → Epic 2 d / 250,000; Epic → Legendary 5 d / 1,000,000; Legendary → Mythic 1 h / 1,500,000 + 1 Frozen Scute — [SkyBlock Wiki: Kat](https://hypixelskyblock.minecraft.wiki/w/Kat).
- Time skips: Kat Flower skips 1 day (about 700k coins), Kat Bouquet skips 5 days (about 3.0M coins), "roughly 600k to 700k per day skipped"; "Skips only pay off if the freed slot gets used" (2026-11-28) — [Coflnet: Kat flips guide](https://sky.coflnet.com/guides/kat-flips). Bits Shop prices: Kat Flower 500 Bits, Kat Bouquet 2,500 Bits — [SkyBlock Wiki: Elizabeth](https://hypixelskyblock.minecraft.wiki/w/Elizabeth).
- Profit formula: resale − (pet + Kat coins + materials + AH fees); profit/hour = profit ÷ upgrade hours. The `/kat` page's profit is the lowest BIN at the target rarity minus purchase price, Kat cost and materials; it "does not use the median price" and "does not subtract Auction House fees" — [Coflnet: Kat flips guide](https://sky.coflnet.com/guides/kat-flips).
- Mayor: "Mayor Aura's Fundraising perk, which made Kat upgrades cost 50% more coins, was removed in January 2026"; no current perk changes Kat cost or time — [Coflnet: Kat flips guide](https://sky.coflnet.com/guides/kat-flips).
- Coflnet snapshot 2026-12-18 (42 flips, all targeting Legendary; pet (level), buy, Kat coins, materials → displayed median, profit, time). The profit column is computed from the lowest BIN at the target rarity, not from the median, so it does not equal median minus the listed costs:
  - Scatha (100): 240,000,000 + 350,000 + 72,078,478 (32× Gemstone Mixture) → 317,900,000, profit 11,991,522, 168 h
  - Magma Cube (1): 1,400,000 + 498,500 + 206,528 (64× Enchanted Magma Cream) → 9,900,000, profit 7,394,972, 240 h
  - Enderman (1): 2,498,000 + 498,500 + 2,865,261 (64× Absolute Ender Pearl) → 13,555,555, profit 7,138,239, 288 h
  - Squid (1): 3,200,000 + 2,991,000 + 1,088,621 (64× Enchanted Ink Sack) → 25,711,795, profit 6,720,379, 120 h
  - Parrot (78): 16,980,000 + 11,490,000 + 7,152 (16× Enchanted Feather) → 50,000,000, profit 6,581,596, 336 h
  - Hound (1): 1,000,000 + 498,500 + 1,497,730 (8× Weak Wolf Catalyst) → 18,999,000, profit 6,303,770, 240 h
  - Megalodon (1): 1,000,000 + 9,970,000 + 0 → 21,000,000, profit 4,972,500 (5,405,572 at a 13:37 UTC re-fetch), 480 h
  — [Coflnet: Kat flips](https://sky.coflnet.com/kat).
- Daily sales volume from Coflnet's Kat API at 13:37 UTC: Legendary Magma Cube 10, Squid 131.5, Enderman 78, Megalodon 106 — [Coflnet API: kat/profit](https://sky.coflnet.com/api/kat/profit).
- Conflict to resolve in game before using these rows: the 0.28 patch notes list new Kat paths for pets that now drop as Common (Bal, Enderman, Flying Fish, Ghoul, Hound, Magma Cube, Megalodon, Scatha, Slug, Squid, Tarantula): 50,000 / 100,000 / 250,000 / 500,000 coins and 1 hour / 6 hours / 1 day / 7 days per step, with new materials (Epic → Legendary: Magma Cube 64 Enchanted Magma Cream, Enderman 64 Absolute Ender Pearl, Hound 8 Weak Wolf Catalyst, Scatha 32 Gemstone Mixture, Squid 1 Enchanted Ink Puddle, Megalodon 8 Great White Shark Tooth). Coflnet's rows use the new coin cost and materials for Magma Cube, Enderman, Hound and Scatha but still show 240 h, 288 h and 240 h for the first three (patch notes: 168 h), and its Squid (3M coins, 64 Enchanted Ink Sack, 120 h) and Megalodon (10M coins, no material, 480 h) rows are the pre-0.28 values. The wiki's Kat table is also still pre-0.28 for these pets — [SkyBlock Wiki: Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8), [SkyBlock Wiki: Kat](https://hypixelskyblock.minecraft.wiki/w/Kat).
- Coflnet guide's 2026-11-28 snapshot (Epic → Legendary; time, lowest buy, median sale, shown profit, profit/hour, volume): Endermite 30 min, ~2M, ~6M, ~5.3M, volume ~14; Sheep 30 min, ~2.7M, ~6M, ~1.6M, volume ~300; Mooshroom Cow 12 h, ~5M, ~8M, ~1.9M, ~161k/h, ~118; Crow 5 d, ~19M, ~55.6M, ~11M, ~91k/h, ~20; Glacite Golem 5 d, ~12M, ~37.8M, ~5.9M, ~49k/h, ~158; Turtle 10 d, ~2.4M, ~25.9M, ~12.5M, ~52k/h, ~22; Giraffe 12 d, ~3.5M, ~20M, ~11M, ~38k/h, ~36; Parrot 14 d, ~21M, ~50M, ~11.9M, ~35k/h, ~34. Rare → Epic Blue Whale and Tiger also showed multi-million margins — [Coflnet: Kat flips guide](https://sky.coflnet.com/guides/kat-flips).
- Community picks (forum, 2026-06-15): Glacite Golem, Rabbit, Blaze; buying part-levelled pets priced barely above level-1 LBIN lowers Kat's fee; "You can find the flips on Coflnet for free!" (the same paragraph refers to "late 2023", so parts of the guide's Kat section are older than its date); under Aatrox, Kat-flip Wolf, Blaze, Spider; under Marina, Squid and Hermit Crab — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536). Reddit (2026-09-25): "craft sheep and upgrade them to legendary (use kat as abiphone contact) and buy mats from bz, you should make 2-4m an hour instead of a day" — [Reddit](https://reddit.com/r/HypixelSkyblock/comments/1wq5zf9/how_does_everyone_have_so_much_money).
- Risks per Coflnet: low volume, manipulated single listings, price moves during long waits, forgotten pets blocking the slot — [Coflnet: Kat flips guide](https://sky.coflnet.com/guides/kat-flips).
- 0.28 (2026-12-08): most pets that used to drop at several rarities "now drop as COMMON", with drop rates raised. For the 11 pets listed above the Kat steps cost 50,000 (Common → Uncommon), 100,000, 250,000 and 500,000 (Epic → Legendary) coins. George's Dolphin buy prices were cut (Legendary 5,000,000 → 100,000) — [SkyBlock Wiki: Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).

### Inferences
- Per slot-hour from the 2026-12-18 list: Scatha ≈ 71k/h, Squid ≈ 56k/h, Magma Cube ≈ 31k/h, Hound ≈ 26k/h, Enderman ≈ 25k/h, Megalodon ≈ 10k/h (profit ÷ hours, before AH fees). One slot therefore yields roughly 0.6–1.7M/day. If the 0.28 durations (168 h) apply, Magma Cube, Enderman and Hound come to about 44k, 42k and 38k per hour.
- Skipping the whole wait with Bouquets costs about what the flip earns: Magma Cube needs 10 days ≈ 2 Bouquets ≈ 6.0M against 7.39M gross, leaving about 1.4M per pet but in minutes, limited by pet supply (few listings at the low price) and Legendary sales volume. Bits-earned Bouquets (2,500 Bits) make this better than buying them.
- The 30-minute upgrades (Endermite, Sheep in the November snapshot) are effectively craft flips; their constraint is AH volume and slots, not Kat time.
- 0.28 makes 11 pets drop only at Common with cheap fixed Kat fees, so supply of low-rarity copies of those pets rises; Kat margins on them may widen short-term and then compress. The four steps from Common to Legendary take 8 days 7 hours of slot time in total on the patch-note figures.
- Kat is passive (two visits per cycle), cannot be parallelised beyond one slot per profile, and needs Taming 20 for Legendary targets.

### Gaps
- The wiki's per-pet Kat table was read in full on the second pass but has not been updated for 0.28; per-pet costs for the 11 reworked pets should be taken from the patch notes or checked in game.
- Whether Kat's single slot is per profile or per account, and any cap on Flowers/Bouquets per upgrade: not stated in the sources read.
- A third-party blog lists "LEG → LEG" Kat paths (Seal, Pig, Spider) and a Seal example with ~25M margin; that does not match Kat mechanics on the wiki and is treated as unreliable — [lowball.in](https://lowball.in/blog/pet-leveling-math).

---

## 5. Pet leveling flips

### Takeaway
Buying a level-1 pet, levelling it passively while doing other content, and selling at 100 (or 200 for dragons) is a slow, low-attention flip whose margin is set by how far level-100 sellers undercut each other. The classic Golden Dragon version (egg or level 1 → level 200) was hit by the 2026-09-17 patch that made Golden Dragon Eggs unlimited "to combat scalping", and the 2026-12-08 Pet Growth change altered pet XP rates.

### Cited Findings
- [UNVERIFIED] Method as described in a forum reply (2026-11-13, search-result snippet; only the opening question was visible on re-fetch): "find a foraging pet that has the highest margin between the lvl 1 buy price and the lvl 100 sell price. buy two of them, one with a foraging xp boost" — [Hypixel forum: Pet leveling](https://hypixel.net/threads/pet-leveling.6172074).
- Golden Dragon, older figures: [UNVERIFIED: old source, search snippet] "You can buy level one golden dragon pet for 600 mil and sell level 200 one... with no candy on it for around 780 mil" (YouTube guide dated 2025-08-23, search-result snippet) — [YouTube](https://youtube.com/watch?v=aaarhfFdaYo). Reddit (2026-07-08): "Egg is worth about 600m to buy and sell at 200 for 1.05B"; a commenter mocks scalpers for wanting "150mil profit per egg" — [Reddit: STOP scalping gdrags](https://www.reddit.com/r/HypixelSkyblock/comments/1uqg8n3/stop_scalping_gdrags/).
- Patch 2026-09-17: "Golden Dragon Eggs can now be purchased infinite times in Crystal Hollows"; the wiki's summary adds "to combat scalping" — [SkyBlock Wiki: Changelog 2026-09-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/September_17).
- The Golden Dragon starts as an egg: "From level 1 to level 99, the Golden Dragon Egg has no stats nor abilities, and cannot hold Pet Items"; it hatches at level 100 — [SkyBlock Wiki: Golden Dragon Pet](https://hypixelskyblock.minecraft.wiki/w/Golden_Dragon_Pet). Pets cap at level 100 except the Golden, Jade and Rose Dragon, which go to 200 — [SkyBlock Wiki: Pets](https://hypixelskyblock.minecraft.wiki/w/Pets).
- Forum guide (2026-06-15): Ender Dragon levelling "for over 100 million in profit" is "absolutely outdated (... back when eggs were 700m-900m)"; the technique "can still be applied to pets like lv102 Rose Dragons"; the Caducous Feeder lets other players feed Ultimate Carrot Candy without adding to the candy count, twice per 20 hours per player, 16 candies to reach level 102 — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- [UNVERIFIED: old source, 2023-11-21; quote confirmed verbatim] Forum view carried in the sibling notes: "a lot of the profit tends to come from people who undercut level 100s by a ton" — [Hypixel forum](https://hypixel.net/threads/auction-flipping-a-guide-make-millions-scouring-the-auction-house.5542673/).
- Pricing rules of thumb (third-party blog, 2026-05-16, cites the old Fandom lowballing tutorial): fair value of a level-100 pet = the higher of 85% of lowest level-100 BIN or 125% of lowest level-1 BIN; pets under level 95 price as level 1, 95+ as level 100; XP to level 100 ≈ 25.3M (Legendary), ≈ 18.6M (Epic); "Coin-equivalent floor using mid-2026 XP-source averages: Legendary ~7–12M, Epic ~5–9M" — [lowball.in](https://lowball.in/blog/pet-leveling-math).
- 0.28 (2026-12-08): Pet Growth replaces Pet Luck, each point gives all pets +1% Pet XP; sources include All Skills Exp Boost (+10), Super-Boost (+20), Hephaestus Urn (+60), Cretan Urn (+30), Diana's perk (+25, named "Frenzied Growth" in the patch notes), Pet Growth Potions (+2.5 to +10) — [SkyBlock Wiki: Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8). Diana on the wiki: "Pet XP Buff: Gain +25 Pet Growth"; "Sharing is Caring: You can have up to 3 EXP Shared Pets active at once. Your EXP Share rate is increased by 10%" — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor).
- 0.24.1 (2026-01-27) added swappable pet items — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog).
- A player claims pet levelling adds to a ghost-grinding setup "making a grand total of 55-60m/hour" together with forge and drops (unverified) — [Reddit](https://www.reddit.com/r/HypixelSkyblock/comments/1vhd2zo/niche_craft_flips_good_mmms_that_have_a_cheap/).

### Inferences
- Pet levelling is passive income layered on an activity you already do; its coins/hour is (level-100 price − level-1 price − fees) ÷ hours of that activity needed for the XP. With Pet Growth stacking (+25 under Diana, +60 Hephaestus Urn) the same pet levels faster after 0.28, which should compress the level-1 vs level-100 gap.
- The Golden Dragon egg-to-200 margin quoted in July 2026 (≈450M) almost certainly shrank after eggs became unlimited on 2026-09-17; do not quote it as current.
- The blog's "candy-hide" claim (a Legendary pet reaching level 100 by raw XP hides the Candy Used tag) is unverified; treat as a lead, not a fact.

### Gaps
- No current (December 2026) level-1 vs level-100 price pairs for any pet were captured; no reliable XP/hour table by activity.
- The blog's XP totals for Common/Uncommon/Rare (10.1M / 18.1M / 29.9M) are internally implausible (Rare above Legendary) and are not used.
- Current Golden/Rose/Jade Dragon egg and level-200 prices: not captured.

---

## 6. Bits flips (Booster Cookie → Bits → Community Shop items)

### Takeaway
A Booster Cookie gives 4,800 base Bits times a Fame Rank multiplier (1.0x to 2.4x), paid out at 250 × multiplier per 30 minutes of play. Community figures put Bits at roughly 1,100–1,400 coins each, while a cookie cost about 14.2M coins on 2026-12-18, so buying cookies only to convert Bits loses money at low Fame ranks and is about break-even at the very top; the real "flip" is spending Bits you earn anyway on the best coins-per-Bit item.

### Cited Findings
- Consuming a Booster Cookie adds a base value of 4,800 Bits to the pool, multiplied by the Bits Multiplier; the multiplier rises with Fame Rank and Museum Milestones — [SkyBlock Wiki: Bits](https://hypixelskyblock.minecraft.wiki/w/Bits).
- Payout: 250 Bits × multiplier every 30 minutes (5.2083% of the cookie's Bits); "on average, it takes 10 hours of idle playtime to gain the full potential of a Booster Cookie without a Bits Talisman"; on login, if 30 minutes have passed, one interval is granted regardless of offline time; activity rewards (dungeon runs, slayers, commissions 5, garden visitors 5, etc.) draw from the same pool, they speed up earning without adding Bits — [SkyBlock Wiki: Bits](https://hypixelskyblock.minecraft.wiki/w/Bits).
- Fame Rank multipliers (fame required → multiplier → Bits per cookie): New Player 1.0x (4,800); Settler 20,000 → 1.1x (5,280); Citizen 80,000 → 1.2x (5,760); Contributor 200,000 → 1.3x (6,240); Philanthropist 400,000 → 1.4x (6,720); Patron 800,000 → 1.6x (7,680); Famous Player 1.5M → 1.8x (8,640); Attaché 3M → 1.9x (9,120); Ambassador 10M → 2.0x (9,600); Statesperson 20M → 2.04x; Senator 33M → 2.08x; Dignitary 50M → 2.12x (10,176); Councilor 72M → 2.16x; Minister 100M → 2.2x (10,560); Premier 135M → 2.22x; Chancellor 170M → 2.24x; Supreme 230M → 2.26x; Overseer 250M → 2.28x; Regent 290M → 2.3x; Viceroy 330M → 2.32x; Sovereign 370M → 2.34x; Archon 410M → 2.36x; Imperator 450M → 2.38x; Paragon 500M → 2.4x (11,520) — [SkyBlock Wiki: Fame Rank](https://hypixelskyblock.minecraft.wiki/w/Fame_Rank).
- Fame sources: 1 Fame per Bit spent in the Community Shop, 200 Fame per SkyBlock Gem spent there, 200 Fame per City Project contribution; Fame is account-wide. Reaching Ambassador (2.0x) takes 2,084 cookies at 4,800 Bits each, or 1,096 counting the rising multiplier — [SkyBlock Wiki: Fame Rank](https://hypixelskyblock.minecraft.wiki/w/Fame_Rank).
- Bits Shop (Elizabeth) prices, unlimited stock: Kat Flower 500; Kat Bouquet 2,500; Heat Core 3,000; Hyper Catalyst Upgrade 300; Ultimate Carrot Candy Upgrade 8,000; Colossal Experience Bottle Upgrade 1,200; Jumbo Backpack Upgrade 4,000; Minion Storage X-pender 1,500; God Potion 1,500; Kismet Feather 1,350; Matriarch's Perfume 1,200; Hologram 2,000; Ditto Blob 600; Builder's Wand 12,000; Block Zapper 5,000; Bits Talisman 15,000; Bitbug Shard 5,000 (goes straight to the Hunting Box); Portalizer 4,800; Pocket Sack-in-a-Sack 8,000; Dungeon/Rune/Flower/Dwarven/Crystal Hollows Sack 14,000 each; Abiphone Contacts Trio 6,450; Sumsung G3 Abicase 5,000; Sumsung GG Abicase 25,000; Rezar Abicase 26,000; Blue Abicase variants 17,000; Autopet Rules 2-Pack 21,000; Pure Black / Pure White Dye 250,000; Inferno Fuel Block 75 (64 for 3,600); stacking enchant books Expertise/Compact/Cultivating/Absorb/Champion/Toxophilite I 4,000 and Hecatomb I 6,000; Accessory Enrichment 5,000 — [SkyBlock Wiki: Elizabeth](https://hypixelskyblock.minecraft.wiki/w/Elizabeth) (the Bits Shop page redirects there).
- 0.27.3 (2026-11-17): "Reduced the cost of the Sumsung G3 Abicase to 5,000 Bits to compensate" — [SkyBlock Wiki: Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17).
- Coins per Bit, community figures: forum reply 2026-07-17: G3 Abicase "1200 coins pre bit if you sold it for 18m", strength enrichment "only... 1100 coins per bit" — [Hypixel forum: Best Bits for money](https://hypixel.net/threads/best-bits-for-money.6126064). [UNVERIFIED] Fandom Bits Shop page (search snippet, page dated 2026-11-19): by the price of Heat Core "bits are worth ≈1.1k coins each" — [Fandom: Bits Shop](https://hypixel-skyblock.fandom.com/wiki/Bits_Shop). [UNVERIFIED] Community wiki (older snapshot, not found on the current Elizabeth page): Kat Bouquet 2,500 Bits vs about 2.5M; Heat Core 3,000 Bits vs about 3.43M; sack values "≈1.2k Coins each per Bit" — [SkyBlock Wiki: Bits Shop](https://hypixelskyblock.minecraft.wiki/w/Bits_Shop) (via search summary). Coflnet 2026-11-28: Kat Flower ≈ 700k, Kat Bouquet ≈ 3.0M — [Coflnet: Kat flips guide](https://sky.coflnet.com/guides/kat-flips).
- Booster Cookie price: last-24-hour range 13.89M–14.46M, average ≈ 14.23M, median ≈ 14.30M (Coflnet, fetched 2026-12-18) — [Coflnet: Booster Cookie](https://sky.coflnet.com/item/BOOSTER_COOKIE). Hypixel bazaar at 13:40 UTC: lowest sell offer 14,074,513, top buy order 13,615,036 — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar). Earlier: 12.5M on 2026-10-09, at 325 Gems per cookie = 38.6k coins per Gem — [Hypixel forum: best things to buy with gems](https://hypixel.net/threads/best-things-to-buy-with-skyblock-gems-10-9-26.6161124).
- Gem prices rose about 15% per gem on 2026-04-08 — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog).
- Other Bits sinks: Tuning Templates 10,000 Bits each (maximum 8; first one free since 0.26, with refunds); pet slot upgrade 5,000 Bits (twice); dye application 100 Bits per piece — [SkyBlock Wiki: Bits](https://hypixelskyblock.minecraft.wiki/w/Bits), [SkyBlock Wiki: Changelog 2026-07-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/July_8).
- The SkyCofl mod displays "Coins per bit" (sibling notes) — [Coflnet: mod](https://sky.coflnet.com/wiki/mod).

### Inferences
- Implied coins per Bit from the dated prices: Kat Flower 700k ÷ 500 = 1,400; Kat Bouquet 3.0M ÷ 2,500 = 1,200; Heat Core ≈ 1,100–1,143. Working range 1,100–1,400.
- Break-even coins per Bit for a purchased cookie at 14.23M: 2,965 at 1.0x; 1,482 at 2.0x (Ambassador); 1,348 at 2.2x; 1,235 at 2.4x (Paragon). At 1,200 coins/Bit even Paragon loses slightly (11,520 × 1,200 = 13.8M); at 1,400 coins/Bit break-even needs about 2.12x (Dignitary, 50M Fame). So "cookie → Bits → coins" is not a profit flip for normal accounts; the cookie pays for itself through its other perks (the sibling notes cover AH/bazaar access rules).
- Hourly value of Bits while playing: 500 Bits/hour at 1.0x ≈ 0.55–0.7M coins/hour; 1,200 Bits/hour at 2.4x ≈ 1.3–1.7M coins/hour. It is fully passive but capped by playtime (about 9.6 hours of play per cookie).
- The July 2026 "G3 Abicase = 1,200 coins/Bit at 18M" implies a 15,000-Bit price at the time; after the cut to 5,000 Bits on 2026-11-17 the item's coin price must have fallen. Re-check before recommending it.
- Kat Flower/Bouquet are natural Bits outputs for a Kat flipper (use them instead of selling them).

### Gaps
- No December 2026 ranked coins-per-Bit table was found (needs the mod's live display or current AH/BIN prices for each shop item).
- Size of the Museum-milestone Bits multiplier, and whether it stacks additively with Fame: not captured.
- Bits Talisman effect size: not captured.

---

## 7. Garden (Copper/Brass, visitors, Composter), gemstone and mining flips, essence shops

### Takeaway
These are mostly "work" conversions, not pure flips: Garden visitors convert bought crops into currency and items (about 6M/h gross on Coflnet's tracker), the Composter converts organic matter and fuel into Compost at up to 63/hour, and gemstone/mining flips are either NPC-floor arbitrage or forge/craft flips. No guide documents an essence-shop flip; the one candidate found is Growth VII from the Safari Essence Shop (added 2026-12-07), which is about break-even on 2026-12-18 prices.

### Cited Findings
- Garden Visitors: about 6M coins/hour gross (293 tracked hours, SkyBlock level 5 required), Coflnet tracker snapshot 2026-11-28 — [Coflnet: money making by stage](https://sky.coflnet.com/guides/money-making-methods-by-stage).
- The Garden currency Copper was renamed Brass in 0.28 (alpha 2026-12-01, release 2026-12-08); Brass "is co-op soulbound and cannot be traded between players" — [SkyBlock Wiki: Brass](https://hypixelskyblock.minecraft.wiki/w/Brass). SkyMart prices items in Brass, coins and Gems: e.g. Dedication I 250 Brass, Green Thumb I 1,500 Brass, crop tools Mk. I 250 Brass each, Brass Talisman 5,000 / Ring +20,000 / Artifact +50,000 Brass, Biofuel 5,000 coins — [SkyBlock Wiki: SkyMart](https://hypixelskyblock.minecraft.wiki/w/SkyMart). Finnegan's Blooming Business: "Garden Visitors will give out Fine Flour. Additional visitors may visit your Garden. Higher rarity Visitors are more likely to show up & will provide 10% more Brass" — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor).
- A Reddit post from 2026-04-28 still says "copper flipping" and that it needs "rose dragon and 30m sowdust" — [Reddit: day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/). Sowdust was added with the Greenhouse update (alpha 2025-12-05) — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog).
- Ghost Visitors and Visitor Upgrades were added on 2026-10-27; Greenhouse coin gain was reduced on 2026-08-20 — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog). Greenhouse estimate: "20-25M per day for all three plots" (community estimate, Garden level 7) — [Coflnet: money making by stage](https://sky.coflnet.com/guides/money-making-methods-by-stage).
- Composter: base 10 minutes per Compost, 4,000 Organic Matter and 2,000 fuel each, 6 Compost/hour; upgrades: Speed +20% per tier to +500%, Multi Drop 3% per tier to 75%, Fuel Cap to 850,000, Organic Matter Cap to 790,000, Cost Reduction −1% per tier to −25% (3,000 OM and 1,500 fuel per Compost); fully maxed average 63 Compost/hour, using 108,000 OM and 54,000 fuel per hour; unattended OM runs out after 5 hours (about 315 Compost). All five upgrades need 178,250 Brass plus materials — [SkyBlock Wiki: Composter](https://hypixelskyblock.minecraft.wiki/w/Composter).
- Cheapest organic matter (first-pass reading of a value the wiki computes live): Enchanted Bread, 60 OM each, 4,000 OM for about 3,314 coins. Hypixel bazaar on 2026-12-18: Enchanted Bread about 50 coins to buy instantly; Compost top buy order 5,792.7, lowest sell offer 5,828.8, NPC price 4 — [SkyBlock Wiki: Composter](https://hypixelskyblock.minecraft.wiki/w/Composter), [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar).
- Gemstone NPC flips: "buying flawed or fine gemstones then selling to NPC may be too tedious for a midgame player but early on it can be a wonderful way to make a quick buck" (forum, 2026-06-15) — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536). Rough gemstone NPC prices rose and Flawless NPC prices were re-enabled on 2026-11-17 — [SkyBlock Wiki: Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17). Glossy Gemstone drop rates were rebalanced on 2026-10-14 — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog).
- Gemstone forge products on Coflnet 2026-12-18: Gemstone Mixture (4 h, 1,434,956 → 2,241,890), Gleaming Crystal (6 h, 41.5M → 49.0M), Rock Gemstone (6 h, 5.03M → 5.91M), Amber Necklace / Sapphire Cloak / Amethyst Gauntlet / Jade Belt (1 d, ≈ 45M → ≈ 48M, ≈ 3.35M each) — [Coflnet: forge flips](https://sky.coflnet.com/forge). Fine Ruby Gemstone is listed as a bazaar flip at 19.3% margin, 2k+ daily volume (April 2026) — [Coflnet: starter items](https://sky.coflnet.com/guides/starter-items-under-10m).
- Mining-related price drivers: Cole's Mining Fiesta gives possible Refined Mineral and Glossy Gemstone drops — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor); "Glossies go down, obviously. However, glossy forged items go up"; Enchanted Titanium "is (in)famously unstable in price" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/), [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- 0.28 mining economy changes: Gold Mine became Golemforge, Deep Caverns overhauled; new Golemheart chain (9 Golemheart Chambers → 1 Reassembled Golemheart, a shop currency); new collection items (Trade Token at Emerald VI, Living Alloy at Gold VI, Diamond Flesh at Diamond VIII, Liquid Tuning at Redstone IX, etc.) — [SkyBlock Wiki: Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).
- Essence: Fossil Essence and a Fossil Essence Shop were added in 0.24.4 (2026-04-28); the Catacombs Gobbler (0.27.3) returns 10% of consumed Essence; Forest Essence "Axed" perk cost was halved in 0.28 with refunds — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog), [Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17), [Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).
- Essence-shop item with a bazaar exit: after the Scorpius verdict (2026-12-07) Growth VII comes from the "Safari Essence Shop (10,000 Safari Ess. + 16x Helixis)" — [SkyBlock Wiki: Changelog 2026-12-07](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_7/0). Bazaar on 2026-12-18 13:40 UTC: Safari Essence 2,212.8 (top buy order) / 2,840.1 (lowest sell offer); Helixis 512,000.8 / 519,199.6; Growth VII book 32,134,483 / 37,097,993, with 134 instant sells and 460 instant buys in 7 days — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar).

### Inferences
- "Copper flipping" in older guides means buying crops to satisfy visitors and converting the visitor currency (now Brass) into sellable SkyMart items; Brass itself cannot be traded. With crop NPC prices cut in November 2026 the input side got cheaper only where bazaar crop prices followed.
- Composter economics on 2026-12-18 quotes: Compost sells for about 5,790 (instant) to 5,830 (sell offer) before the 1.25% bazaar tax. At max Cost Reduction one Compost uses 3,000 OM (50 Enchanted Bread, about 2,500 coins bought instantly) plus 1,500 fuel, which was not priced. Output ceiling 63/hour (about 1,512/day, roughly 8.7M/day gross) with a refill every 5 hours; Compost instant-sell volume was 1.64M in 7 days, so the market can absorb it.
- Essence shops are mostly cost reductions for your own upgrades. Growth VII is the exception found: 10,000 Safari Essence plus 16 Helixis costs about 36.7M bought instantly or about 30.3M through filled buy orders; the book returns about 31.7M sold instantly or 36.6M through a sell offer after 1.25% tax. That is −5.0M to +6.3M depending on route, on a book that trades about 85 times a day in both directions combined. Shop unlock requirements were not checked.

### Gaps
- Composter fuel prices, and therefore net Composter profit per hour: not captured.
- Which SkyMart items are tradable and their coin value per Brass: not captured.
- Safari Essence Shop requirements and purchase limits for Growth VII: not checked. No source found for a gemstone craft ladder flip (Fine → Flawless → Perfect) with current numbers.

---

## 8. Shard / attribute flips (what replaced gear attributes, and fusion flips)

### Takeaway
The June 2025 Foraging update (0.23) moved attributes off gear and into a per-profile Hunting system: each attribute has a Shard, shards sit in the Hunting Box, are syphoned to level the attribute (up to level 10) or fused into other shards. Shards trade on the Bazaar, so fusion flips are bazaar buy order → Fusion Machine → bazaar sell order; Coflnet's 2026-12-18 list shows 16 such flips with small per-fusion spreads (a few thousand to about 50,000 coins) but five-figure daily volumes on some outputs.

### Cited Findings
- 0.23 (2025-06-23): Hunting "transforms attributes into permanent buffs tied to your profile"; each hunted creature has its own Shard; shards go to the Hunting Box and are syphoned to unlock or level the attribute; attributes "are no longer tied to items"; existing attribute owners used a Transfer System; "Godrolls" were compensated with Ananke Feathers — [SkyBlock Wiki: Changelog 2025-06-23](https://hypixelskyblock.minecraft.wiki/w/Changelog/2025/June_23).
- Shard sources: hunting tools (Critter Capsules, Fishing Nets, Lassos, Black Holes), mobs via Charm Chance, bosses and slayer bosses, Huntraps (including Torrhus Canyon), the Fusion Machine, Tree Gifts, Kuudra and Dungeon reward chests, NPC shops (Agatha, Miria, Kiara, Sanger), crafting recipes, fishing — [SkyBlock Wiki: Attribute Shard](https://hypixelskyblock.minecraft.wiki/w/Attribute_Shard). Kuudra: "1 to 3 Kraken Shards will now drop from every Paid Chest, based on the fight's tier" — [Changelog 2025-06-23](https://hypixelskyblock.minecraft.wiki/w/Changelog/2025/June_23).
- Syphon requirements (Hunting level): Common 0, Uncommon 5, Rare 10, Epic 15, Legendary 20. Shards to reach attribute level 10: Common 96, Uncommon 64, Rare 48, Epic 32, Legendary 24 — [SkyBlock Wiki: Attribute Shard](https://hypixelskyblock.minecraft.wiki/w/Attribute_Shard).
- Hunting Box: shards are stored automatically; `/huntingbox`; right-click a shard to take it out as an item — [SkyBlock Wiki: Attribute Shard](https://hypixelskyblock.minecraft.wiki/w/Attribute_Shard).
- Fusion Machine: at the Fusion House in Tangleburg (Galatea) or remotely through Kysha's Abiphone contact. Inputs per side: Chameleon 1 shard; Reptile, Amphibian and Elemental families 2 shards; all others 5 shards. Outputs: ID Fusion and Chameleon Fusion 1 shard, Special Fusion 2 shards; up to 3 possible outputs are offered and one is chosen; recipes never output one of their inputs — [SkyBlock Wiki: Fusion Machine](https://hypixelskyblock.minecraft.wiki/w/Fusion_Machine).
- Pure Reptile: using any Reptile-type shard can trigger a 2%–20% chance to double the output — [SkyBlock Wiki: Fusion Machine](https://hypixelskyblock.minecraft.wiki/w/Fusion_Machine); "20% chance to duplicate shard results when maxed" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Fusion gives a small amount of Hunting XP (wiki table: Common 18.75, Uncommon 37.5, Rare 75, Epic 125, Legendary 250). The 2026-08-19 patch "Reduced Hunting XP given by the Fusion Machine by 75%", with a designer note that fusion was "never intended" as a way to level Hunting; the wiki does not say whether its table is before or after that cut — [SkyBlock Wiki: Fusion Machine](https://hypixelskyblock.minecraft.wiki/w/Fusion_Machine), [SkyBlock Wiki: Changelog 2026-08-19](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/August_19).
- Fusion flip steps (Coflnet): pick a fusion with positive profit; place a bazaar buy order for each input shard; fuse at the Galatea machine; place a bazaar sell order for the output; repeat while margins and volume hold. "Shard prices can fluctuate throughout the week" — [Coflnet: fusion flips](https://sky.coflnet.com/fusion). Command `/cofl fusionflip` — [Coflnet: mod](https://sky.coflnet.com/wiki/mod).
- Coflnet snapshot 2026-12-18 (16 flips; output ← inputs; input cost → output value, output count, volume/day):
  - Quartzfang ← 5 Troglobyte + 5 Ghost; 189,535 → 239,455; ×2; 14,446
  - Tenebris ← 2 Doomspiral + 5 Cinder Bat; 404,308 → 415,276; ×2; 990
  - Grove ← 5 Foxtrot + 5 Salmon; 42,523 → 49,706; ×2; 55,601
  - Falcon ← 5 Glacite Walker + 5 Parakeet; 182,736 → 189,841; ×2; 3,276
  - Kiwi ← 5 Salmon + 5 Parakeet; 160,499 → 167,377; ×2; 3,336
  - Bullfrog ← 2 Treefrog + 5 Hideyho; 107,697 → 114,560; ×2; 2,099
  - Sprawl ← 5 Verdant + 5 Ember; 63,008 → 68,418; ×1; 25,152
  - Bramble ← 5 Solsnatcher + 5 Glacite Walker; 70,490 → 74,847; ×2; 11,926
  - Cavernshade ← 10 Ghost; 102,268 → 105,388; ×2; 3,879
  - Sylvan ← 5 Hideyho + 5 Sphinx; 126,449 → 126,775; ×2; 3,927
  — [Coflnet: fusion flips](https://sky.coflnet.com/fusion).
- Re-fetch at 13:37 UTC the same day: 18 flips, and the top of the list had turned over. Quartzfang and Tenebris were gone; the leaders were Pandarai ← 5 Fluffling + 5 Sphinx (304,911 → 349,665; ×2; 2,893), Hideondra ← 5 Hideonleaf + 5 Gazer (282,842 → 323,351; ×2; 1,645) and Giant Water Bug ← 5 Cod + 5 Troodon (124,325 → 138,471; ×1; 7,539); Grove was 44,641 → 49,713 and Sylvan was no longer listed — [Coflnet: fusion flips](https://sky.coflnet.com/fusion).
- Shards are Bazaar products: the Hypixel bazaar API listed 325 `SHARD_*` products on 2026-12-18. Pandarai's top buy order was 176,821.6 and its lowest sell offer 226,615.0; Coflnet's Output Value for the ×2 Pandarai fusion (349,665) is twice the instant-sell price — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar).
- Forum guide (2026-06-15, before the August cut to fusion XP): "Fusing is pretty decent for money and Hunting XP"; it is "mostly just copying the calculator"; check buy/sell volume because "ten items at 80k profit per is only 800k"; the calculator "sometimes has weird things happen" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Shards as plain bazaar flips: "Shard drops" 187k–260k each, 8–12% margin, 2–5k+ daily volume, 60–120 minute hold (April 2026) — [Coflnet: starter items](https://sky.coflnet.com/guides/starter-items-under-10m).
- Signals that shard flipping is an established niche: "high hunting equals shard flipper" when reading a rival's profile; a player "found a flip by watching people enter the galatea fusion thing and then checking their inventory and hunting box" — [Reddit: day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/), [Reddit: niche craft flips](https://www.reddit.com/r/HypixelSkyblock/comments/1vhd2zo/niche_craft_flips_good_mmms_that_have_a_cheap/).
- Event-locked shards as speculation: Cretan Bull, Harpy, Minotaur, Sphinx, King Minos are "unobtainable outside the event" (Diana) — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- 2026 additions: Torrhus Canyon (second Galatea island) and Critter Safari released 2026-08-04 (0.27); "Attribute Fusion fixes" 2026-08-11; a third Galatea island, Lunarise, is listed as upcoming; 0.28 added the Packmaster Shard, whose attribute unlocks Slayer Fragments — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog), [Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).
- Ananke Feathers: the June 2026 forum guide describes an RNG-meter arbitrage (buy Feathers under about 22–23M, need 500k+ profit per Feather); 0.27.3 (2026-11-17) changed that: Ananke Feathers "Now only work towards the Experimentation Table RNG Meter" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536), [SkyBlock Wiki: Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17).

### Inferences
- Per-fusion profit in the snapshot is input cost vs output value with no bazaar tax shown: Quartzfang ≈ 49,920; Tenebris ≈ 10,968; Grove ≈ 7,183; most others 2,000–7,000; Sylvan ≈ 326. After the bazaar sell tax (1.0–1.25% per the bazaar notes) several of the thin ones are negative. Only fusions with a spread above about 3% of output value are real.
- "Output Value" is the total for the whole output count, valued at the instant-sell price (checked for Pandarai against the Hypixel API). Selling through a sell offer instead would add the bid-ask spread, which was 22% for Pandarai, if the offer fills.
- Scaling limits: each fusion is a manual menu action consuming 4–10 input shards; throughput is bounded by clicks, by input buy-order fill rate and by the output's daily volume (e.g. 990/day for Tenebris). A max Pure Reptile attribute adds an expected +20% output, which turns many zero-margin fusions positive, so the flip favours accounts with high Hunting progress.
- The old "attribute god-roll gear" AH flip no longer exists; the replacement is commodity-style shard trading on the Bazaar, which is closer to bazaar flipping than to AH flipping.
- The Ananke Feather arbitrage in the June guide is dead as written after 2026-11-17.

### Gaps
- Whether any shards are AH-only was not checked; 325 shard products are on the Bazaar.
- Fusion coin cost per use, any cooldown or daily limit: the wiki page lists none; not confirmed.
- Per-level Pure Reptile values and how much Hunting investment a 20% chance requires: not captured.
- Coins/hour for fusion flipping from any measured source: none found.

---

## 9. Dungeon / Kuudra item upgrade flips and other value-add flips

### Takeaway
Adding upgrades (recombobulator, stars, enchants, potato books, gems, cosmetics) to an item and reselling it works only when buyers pay close to the upgrade's cost, and the available evidence says they usually do not: Coflnet weights a recombobulator at 0.5 of its cost and most other modifiers about 20% below cost, and lowballers discount cosmetics to 30–70% of their raw value. The profitable version is buying already-upgraded items that sellers price as clean, not paying for upgrades yourself.

### Cited Findings
- Coflnet's CraftCost defaults: recombobulator weighted 0.5, accessory enrichments 0.1, skins and runes 0.5, other modifiers "20% lower" by default; an item under craft cost "does not guarantee the item will sell for the target price" — [Coflnet: filters](https://sky.coflnet.com/wiki/filters), [Coflnet: flip finders](https://sky.coflnet.com/wiki/flip-finders) (from the sibling AH notes).
- Coflnet's upgrade-path tool: `/cofl attributeflip` "Shows auction items that can be bought, some enchant or other modifier applied and sold for profit" (Premium) — [Coflnet: mod](https://sky.coflnet.com/wiki/mod) (sibling notes).
- Lowballer valuation practice (forum, 2026-06-15): filter by expensive star upgrades first ("10-star Burning Crimson, 9-star Necron"), then gem slots and Art of Peace; ignore cheap upgrades; count only "expensive T7s" (Sharpness 7 = one T7, Thunderlord 7 ≈ a quarter, Execute 6 ≈ half, Chimera 3 ≈ three); for dyes/skins over 50M "add around 30-70% of the value of the raw item" if no comparable listing exists — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Cheap value-add that helps sell: "Putting <200k enchants on a Daedalus Blade allows you to sell for a bit more than BIN while making it more appealing to buyers" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Convenience premium on finished gear: "People are lazy and will prefer buying maxed or maxed looking Hyperions" — [Coflnet: making a lot of money](https://sky.coflnet.com/guides/making-a-lot-of-money-with-flipping).
- A third-party blog says the "Recombobulator premium gets discounted 30–50% in lowball math" and that a Tier Boost or other held pet item left on a pet is often not priced in by sellers — [lowball.in](https://lowball.in/blog/pet-leveling-math).
- Dungeon supply shocks: Paul's "Marauder" makes dungeon reward chests 20% cheaper — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor); "Paul decreases prices of most items, especially books" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/). Dungeon-chest books bought under Paul (Ultimate Wise I/II, Last Stand I, Wisdom I, Legion I, Rejuvenate I–III, Soul Eater I, Fuming Potato Book): "the cheaper stuff being 50-100% profit in just a few weeks; the others you can expect to make around 20%" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- 0.27.3 (2026-11-17) raised the base rarity of many dungeon items (e.g. Ice Spray Wand → Legendary; Silent Death, Sniper Bow, Zombie Knight/Commander/Lord armor → Epic; Skeleton Master and Skeletor armor → Legendary) and of two reforge stones (Midas Jewel Epic → Legendary, Diamond Atom Rare → Epic) — [SkyBlock Wiki: Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17).
- 0.28 (2026-12-08) added a new upgrade path: Slayer Fragments (from tier IV/V slayer minibosses, unlocked by the Packmaster Shard attribute); upgrading a full armor set costs 16 Fragments + 128 tier-II guaranteed boss drops, weapons 18 + 128, Warden Helmet / Primordial / Vengeful Monarch Necklace / Annihilation Cloak 20 + 128; Fragment drops ignore Magic Find — [SkyBlock Wiki: Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).
- Kuudra: loot table overhauled in 0.23; attributes no longer roll on gear — [SkyBlock Wiki: Changelog 2025-06-23](https://hypixelskyblock.minecraft.wiki/w/Changelog/2025/June_23). Kuudra T5 gross loot ≈ 80M/h on thin data (4 tracked hours); a key costs about 3M plus materials — [Coflnet: money making by stage](https://sky.coflnet.com/guides/money-making-methods-by-stage).
- Coflnet margin claim for dungeon gear: "1M–10M range. 20–60% margins in first 2 weeks" after balance changes — [Coflnet: making a lot of money](https://sky.coflnet.com/guides/making-a-lot-of-money-with-flipping).

### Inferences
- Rule for the guide: upgrades resell at roughly 50–80% of cost (recombobulator ≈ 50%, cosmetics 30–70%, generic modifiers ≈ 80%), so applying them yourself is normally a loss unless the upgraded version sells much faster or the upgrade is a cheap "appeal" enchant. The profitable direction is the reverse: buy items whose modifiers the seller under-priced (covered by AH sniping/lowballing).
- Slayer Fragment upgrades are a new value-add path as of 2026-12-08; whether the upgraded gear recovers 16–20 Fragments plus 128 drops on resale is unknown this early, and prices for it will be unstable for weeks.
- A rarity bump from 0.27.3 does not change an item's recombobulated status but does change reforge-stone application cost tiers and salvage/essence values, so pre-November price history for those dungeon items is unreliable.

### Gaps
- No measured resale-recovery percentages for stars, master stars, hot/fuming potato books, gemstones or enchants in 2026; only Coflnet's default weights and lowballer rules of thumb.
- Kuudra armor tier upgrade (crimson tiers) economics and `/kuudratransfer` effects on flips: not researched here.
- Slayer Fragment prices and upgraded-item prices: too new, not captured.

---

## 10. Enchanted book combining, reforge stone flips, drill part flips

### Takeaway
Book combining (buy low-tier books, combine in an anvil, sell the higher tier on the Bazaar) is the best-documented low-capital flip, but its headline numbers do not survive a check: a June 2026 forum guide claims 15–30M/hour active and 5–10M/hour passive from about 5–10M of capital, while Hypixel bazaar data on 2026-12-18 shows one of its two named routes losing money and the other limited by volume to about 2M/hour for the whole market, and Coflnet's live list shows only 8 thin flips worth 0–49k coins/hour each. Drill parts are forge flips with very large per-item spreads; no source describes a reforge-stone flip.

### Cited Findings
- Book flipping requirements (forum, 2026-06-15): Booster Cookie for `/av` (or use an anvil), starting capital "ideally 5-10m", Enchanting 36. Four routes: instabuy–instasell, instabuy–sell order, buy order–instasell, buy order–sell order. "Instabuying Duplex I books... will net you about 200k/Duplex V. Combined with some other books, such as Ultimate Wise II -> V, one can expect to make around 15-30m/h"; buy order–sell order is "completely passive... netting 5-10m passively an hour" for "maybe 5 minutes of effort" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Hypixel bazaar check of the two named routes, 2026-12-18 13:40 UTC (lowest sell offer / top buy order; Duplex is `ULTIMATE_REITERATE` in the API): Ultimate Wise II 46,882 / 40,000; Ultimate Wise V 728,648 / 559,853, with 2,040 instant sells and 9,061 instant buys in 7 days; Duplex I 217,405 / 150,008; Duplex V 4,899,593 / 3,105,002, with 74 instant sells and 890 instant buys in 7 days — [Hypixel API: bazaar](https://api.hypixel.net/v2/skyblock/bazaar).
- Coflnet Book Flips (WIP) snapshot 2026-12-18, 8 flips (end book ← start book, profit/hour, hourly volume): Green Thumb 4 ← Green Thumb 2, 47k, 4; Pristine 5 ← Pristine 4, 30k, 3; Green Thumb 5 ← 4, 20k, 3; Prosperity 5 ← 4, 14k, 13; Pristine 3 ← 2, 13k, 9; Dedication 3 ← 2, 6k, 4; Pristine 2 ← 1, 5k, 480; Quantum 5 ← 4, 2k, 8 (a 13:37 UTC re-fetch showed the same eight within a few thousand coins, plus Infinite Quiver 8 ← 6 at 0). The figure is the estimated profit per hour "for combining 2 of these book type using bazaar data". The page says fees are already included and "Book markets can saturate faster than commodity markets" — [Coflnet: book flips](https://sky.coflnet.com/bookFlips).
- Coflnet's steps: place a buy order for the start book, combine in an anvil, create a sell order; if the output book is too niche "the apparent profit can sit unsold for too long" — [Coflnet: book flips](https://sky.coflnet.com/bookFlips).
- [UNVERIFIED: old source] Older figure (third-party summary of a roughly 2025 YouTube video, seen only through a search summary, not opened): book flipping "one of the most effective methods for early game players with a budget of 5 to 100 million coins"; Pest Terminator V around 4M vs ingredient books — [magica.com video summary](https://magica.com/youtube-summarizer/maximize-your-earnings-how-to-make-100-million-coins-per-hour-in-hypixel-skyblock-Mq7-Jez53NE).
- Stacking-enchant books are a Bits Shop output (Expertise, Compact, Cultivating, Absorb, Champion, Toxophilite I at 4,000 Bits; Hecatomb I 6,000) — [SkyBlock Wiki: Bits Shop](https://hypixelskyblock.minecraft.wiki/w/Bits_Shop).
- Dark Auction book pool changed on 2026-10-06 (0.27.2): Sharpness VI and Protection VI removed; Prosecute VI and Execute VI added — [SkyBlock Wiki: Dark Auction](https://hypixelskyblock.minecraft.wiki/w/Dark_Auction).
- Enchantments can be removed via the enchanting menu since 0.26 (2026-07-08) — [SkyBlock Wiki: Changelog 2026-07-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/July_8).
- Reforging changes: the Reforge Anvil was removed in 0.24.3 (2026-03-31); since 0.28 reforging (basic and stones) requires Mining V, and the Smithmonger sells three reforge stones (Watermen's Encyclopedia, Gordian Knot, Blade Oil) for Trade Tokens from the Emerald collection — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog), [Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).
- Drill parts and drills as forge flips (Coflnet 2026-12-18): Amber Polished Drill Engine 241.0M → 336.4M (profit 95.4M, 30 s, HotM 9); Perfectly Cut Fuel Tank 92.1M → 143.0M (profit 50.9M, 30 s, HotM 8); Gemstone Drill 2 8.2M → 15.5M (30 s, HotM 4); Gemstone Drill 1 3.36M → 7.84M (4 h, HotM 4); Divan Powder Coating 47.0M → 57.2M (1 d 12 h, HotM 4) — [Coflnet: forge flips](https://sky.coflnet.com/forge).

### Inferences
- The forum's 15–30M/hour claim fails on 2026-12-18 prices. Ultimate Wise II → V needs 8 books: 375,059 bought instantly, 552,855 back after 1.25% tax when sold instantly, about +178k per book, but only about 12 Ultimate Wise V per hour are sold into buy orders market-wide (2,040 in 7 days), so that route is worth about 2M/hour for all players combined. Duplex I → V needs 16 books: 3,478,472 bought instantly against 3,066,190 sold instantly, a loss of about 412k per book; it is positive only with buy-order inputs (2.40M, about +666k) or a sell-offer exit (about +1.36M), on a book with about 138 trades a day in both directions. Treat 5–10M/hour passive as unproven, price both ends in the API before each batch, and size to the output book's volume. Under Paul (leading the Year 532 election on 2026-12-18) dungeon-drop tier-I books should get cheaper, which helps the input side.
- Combining needs 16 tier-I books for one tier-V (doubling per tier), plus anvil XP cost; the Enchanting 36 requirement suggests XP-level costs are the gate.
- The 30-second drill-part forges with 50M–95M spreads have listed profit/hour of only 116k–138k, which implies Coflnet is rate-limiting them by sales volume or sub-forge time. They are capital-heavy (92M–241M), HotM 8–9 gated and slow to sell.
- Reforge stones: with three stones now buyable for Trade Tokens (0.28), any craft/forge flip producing those stones gets a new supply source; no evidence of a standing reforge-stone flip.

### Gaps
- Reforge stone flips: no source found describing a method or margins.
- The XP/anvil cost per combine in December 2026 was not checked; the per-book figures above are single-moment top-of-book quotes.
- NotEnoughCoins "Best Enchant Book Craft Flips" (March 2026) was not read.

---

## 11. Museum, Rift, Dark Auction, Fire Sale and cosmetics, mayor and event speculation, seasonal investing

### Takeaway
These are speculation, not arbitrage. Experienced flippers on Reddit rank investing last for capital efficiency (bazaar, then AH, then gear, then investments) and say to invest only once bazaar limits and AH slots are full; the edge comes from predicting mayors, events and patches. Scorpius was removed as a special mayor on 2026-12-07 and Darker Auctions were deleted, which ends the Scorpius cycle trades.

### Cited Findings
**General stance**
- "The overall efficiency tier list in terms of your money is Bazaar → AH → Gear, if you're grinding something → Investments"; "only invest once you have so much money that you're hitting bz limit every day and your AH is chock-full"; invest on information others lack; prefer "one-time volatile events. Updates, for example" over cyclical ones (Reddit, 2026-04-30) — [Reddit: bazaar flipping tips day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).
- Typical event-item price path: starts high, falls during the event, rises near the end, "peaks right after the event ends", then drifts down as investors give up — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).
- Forum rules for recurring events (2026-06-15): rare drops plummet with the supply influx; "The best buying window is usually 1-2 hours into the event when panic selling and supply peaks occur"; "Prices rebound sharply after the event ends, often bouncing back by 20-30% within a week"; out-of-season items rise — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Coflnet: mayor events "1–3M per spike", hold 5–10M in reserve; new boss releases 20–40% margins after 1–2 weeks; rare-item investing only "for players with multiple billions" (vendor claim, April 2026) — [Coflnet: making a lot of money](https://sky.coflnet.com/guides/making-a-lot-of-money-with-flipping). `/cofl mayorflips` is a Premium feature (sibling notes) — [Coflnet: premium](https://sky.coflnet.com/premium).

**Mayors (election mechanics and perks)**
- One election per SkyBlock year (124 real hours), 5 candidates; the runner-up becomes Minister with one random perk; special candidates run every 8 SkyBlock years in the order Derpy, Jerry, Scorpius; wiki's speculated timetable: Derpy Year 512 → 536, Jerry 520 → 544, Scorpius 528 → 552 — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor).
- State on 2026-12-18: mayor Cole (elected Year 531), minister Aatrox (Pathfinder); Year 532 election candidates Paul 440,919 votes, Diana 182,590, Foxy 19,765, Diaz 38,808, Marina 38,727 — [Hypixel API: election](https://api.hypixel.net/v2/resources/skyblock/election).
- Scorpius was "found GUILTY" on 2026-12-07 and "can no longer appear as a Special candidate" — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor).
- Derpy: "QUAD TAXES!!!" (4x taxes), "TURBO MINIONS!!!" (double minion output), "DOUBLE MOBS HP!!!", "MOAR SKILLZ!!!" (+50% skill XP) — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). Derpy ideas (forum): Enchanted Coal, Hypergolic Gabagool, Catalysts; alchemy inputs; slayer token drops (Derelict Ashe, Null Sphere, Tarantula Web, Revenant Flesh) rise with double mob HP; old sugar-cane/catalyst holds "made about 20k coins each, a miserable 10-20%" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Jerry "Perkpocalypse": all perks of another mayor rotate every 18 SkyBlock days (6 hours), excluding special mayors, Foxy and Diaz — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). "Do those flips during Jerry, on a shorter time scale" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536). Mayor Jerry was changed on 2026-06-19 — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog).
- Diana: sells the Griffin Pet, +25 Pet Growth, EXP share perk — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). Trades: Daedalus Blades, Mythos gear, Deific Spades; Daedalus Sticks "only for the first day"; Looting 5 bought before Diana used to make "+80-100m" and is now "alright"; buy during Diana: Chimera I, Mythos Fragments; event-only shards — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536). Griffin Feathers bought right after Diana: "In my experience... it's always a profit"; consumables like feathers, glossy gemstones and Stock of Stonks "go UP during the mayors" because that is when they are used — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/). Sun Gecko shurikens "jump from 50k to 80k-100k" during Diana — [Reddit](https://www.reddit.com/r/HypixelSkyblock/comments/1vhd2zo/niche_craft_flips_good_mmms_that_have_a_cheap/).
- Marina: Fishing Festival in the first 3 days of each month with Sharks — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). Trades: fishing gear crafts (Shark Scale Armor, Gillsplash/Finwave equipment, hooks/lines/sinkers, Rod of the Sea/Legends, Magma Lord), Squid and Hermit Crab Kat flips, Water Hydra Heads — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Paul: Marauder (chests 20% cheaper), EZPZ (+10 score), Benediction (blessings 25% stronger) — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). Buy dungeon-chest books during Paul; also Recombobulators (during), boss drops; "a mid mayor for investing" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Cole: Prospection (mining minions 25% faster), Mining Fiesta (+25 Mining Wisdom, +25% Mining Fortune, Refined Mineral and Glossy Gemstone drops), Molten Forge (−25% forge time) — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). Trades: Mineral/Glossy armor and talisman crafts, Glossy Gemstone, Refined Mineral, Precursor Apparatus; "aren't amazing investments" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Foxy: Sweet Benevolence (+30% Candy, Gifts, Chocolate), Extra Event (extra Spooky or Fishing Festival), Chivalrous Carnival — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). "Foxy is useless" for investing (Reddit); only masks (Frog Mask, Armadillo Mask) "can skyrocket in price if Foxy is out of office for long enough" (forum) — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/), [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Finnegan: Pest Eradicator, GOATed, Blooming Business (Fine Flour, +10% Brass, more visitors), Grand Feast (year-long Harvest Feast) — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). Trades: Fine Flour, sometimes Dedication; "a bad mayor for investments" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Aatrox: SLASHED Pricing (half-price slayer quests), Slayer XP Buff (+25%), Pathfinder (+20 Magic Find, doubled on slayer bosses) — [SkyBlock Wiki: Mayor](https://hypixelskyblock.minecraft.wiki/w/Mayor). Trades: craft slayer gear (Final Destination Armor, Halberd of the Shredded, Pooch Sword, Scorpion Foil, Blaze Daggers), Reaper Orbs (during), slayer-pet Kat flips; token drops fall at the start of the term and usually rebound — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536). "Aatrox typically decreases prices of slayer items, judgement cores" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).
- Diaz: bid about 7M for 5 Stock of Stonks worth "11-12m passively" (forum); but Stonks end each Diaz term lower ("1.8m right after the last diaz, they'll be 1.6m right after this one") (Reddit) — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536), [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).

**Dark Auction**
- Every 3 SkyBlock days at minute 55 of each real hour; entry needs 400,000 coins in purse; 5 rounds (raised from 4 on 2024-04-24); 5 items per auction; predetermined bid steps; losing bids refunded — [SkyBlock Wiki: Dark Auction](https://hypixelskyblock.minecraft.wiki/w/Dark_Auction).
- 2026 changes: lobby size cut from 10–20 to 5–12 players (2026-01-19); minimum bids added (2026-01-22); server count roughly tripled after a bug fix (2026-01-27); book pool changed (2026-10-06); Darker Auctions removed on 2026-12-07 and "The Hegemony Artifact and Midas Staff now appear in regular Dark Auctions"; Plasma Nucleus moved to Wolf Slayer tier V — [SkyBlock Wiki: Dark Auction](https://hypixelskyblock.minecraft.wiki/w/Dark_Auction), [Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).
- Minimum bids (examples): Hegemony Artifact 100,000,000; Dark Purple Dye 20,000,000; Ender Artifact 20,000,000; Wither and Nether Artifact 10,000,000; Vicious V 10,000,000; Flower Minion 2,500,000; tier-VI books 500,000; Midas' Sword and Staff 100,000 — [SkyBlock Wiki: Dark Auction](https://hypixelskyblock.minecraft.wiki/w/Dark_Auction).
- A flipper reports making "about 4b scalping DA" in early 2026 by buying when prices tanked after the patch and selling on the rebound, twice — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/). Hegemony Artifacts were about 450M during Scorpius and 550M the day after (as of April 2026) — same source.

**Fire Sales, skins, dyes, gems**
- Gem-to-coin table (forum, 2026-10-09, a first post from an account created that day; figures confirmed as posted, not independently priced): Booster Cookie 325 Gems → 12.5M (38.6k coins/Gem); best Fall 2026 bundle items 42–50k coins/Gem (Wisp Spirit Skin 950 Gems → 47.4M; Spirit Dye 375 → 17.8M; Hunter Skin 1,350 → 57.0M); weak Taylor's Collection skins 9.6k–19.3k coins/Gem (Strong Drake Skin 1,350 → 13.0M) — [Hypixel forum: best things to buy with gems](https://hypixel.net/threads/best-things-to-buy-with-skyblock-gems-10-9-26.6161124).
- Opinions ([UNVERIFIED]: none of these three quotes could be re-read; the first was not in the visible part of its thread and the other two threads returned a bot wall): "firesale dyes are the best investment. Skins are just too volatile, target a small portion of player base, and isn't backed up by a recipe" (Reddit, 2026-06-05); "og skins are really good, not the new fire sales or bundle skins... buy... Taylor dyes... they usually go up as soon as they are out of season" (Reddit, 2026-04-23, snippet); "Buy anything that has had high demand / low amount during the firesale" (Reddit, 2026-01-02, snippet) — [Reddit: 100B portfolio](https://www.reddit.com/r/HypixelSkyblock/comments/1txckhe/exposing_my_100billion_coin_investment_portfolio/), [Reddit](https://reddit.com/r/HypixelSkyblock/comments/1styi8l/items_that_generally_appreciate_in_skyblock), [Reddit](https://reddit.com/r/HypixelSkyblock/comments/1q1xsmo/guys_if_i_want_to_leave_the_game_for_like_a_year).
- Counter-examples: after the "skin investing craze" every fire sale sold out, "Yet, each item dropped. Tons of items still haven't recovered, for example the midnight dolphin skin"; a commenter "lost 700m when portal dye came out"; one large investor spent "like 8 billion" on Golden Powder and wrote it off — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/), [Reddit: 100B portfolio](https://www.reddit.com/r/HypixelSkyblock/comments/1txckhe/exposing_my_100billion_coin_investment_portfolio/).
- Supply risk from Hypixel: an oversold Sheep fire sale was explained in "Regarding Stocks of Sheep Firesales" (2025-09-16); the Abiphone can now call when a Fire Sale starts (2026-03-23) — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog), [SkyBlock Wiki: Bits Shop](https://hypixelskyblock.minecraft.wiki/w/Bits_Shop). Coflnet has `Skin`, `PetSkin` and `IntroductionAgeDays` filters ("usually new items drop in value") (sibling notes) — [Coflnet: filters](https://sky.coflnet.com/wiki/filters).
- Pet skins are "illiquid": "you can hold a 200M skin for two months waiting for the one buyer" — [lowball.in](https://lowball.in/blog/pet-leveling-math).

**Seasonal events and Year-of events**
- Uncapped event items fail as investments: Witch Artifacts sold for 40M during the event, peaked near 50M about 7 days after, then fell to 37M because "witch artifacts are literally printable"; "Seal rings get the same sort of treatment" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).
- Forum picks: Traveling Zoo pets (Legendary Lion, Blue Whale) "drop in value during the event because everyone can buy them"; Bouncy Balls and Seal pets around Year of the Seal; Witch pets mid Year of the Witch; Year of the Pig: Potato Talismans, Harvesting 6, Farming for Dummies, Art of War, Blood God Crests; Harvest Feast: Feastfungus drops heavily during the event, Freshly-Baked Heirlooms rise out of season — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Spooky Festival conversion (forum, 2026-06-15): Bat Firework costs 100 Green Candy (buy under 2,000 each), yields 11.1099 Purple Candy on average, 1-minute cooldown bypassed by lobby swaps (about 12 per minute); 720 Fireworks/hour ≈ 8,000 Purple Candy ≈ 4 Black Cat pets (2,000 candies each) at about 50M → claimed 56M/hour — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536). Coflnet's 2026-12-18 NPC list prices the same Black Cat route at 24,533,600 cost → 29,987,999 sale — [Coflnet: NPC flips](https://sky.coflnet.com/npc).
- 2026 event calendar facts: Year of the Witch arrived with 0.24.2 (2026-02-24); Harvest Feast added 2026-04-28 and reworked 2026-05-14 and 2026-07-22; Year 500 "Raffle of the Century" 2026-07-01; Chocolate Factory improvements 0.27.1 (2026-09-01); Great Spook started 2026-10-14 — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog).
- Update speculation examples: Digested Mosquitos went from 13M to 40M around the tier-5 Tarantula release; Rift Prisms and other top accessories spiked when the magic-power cap rose — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/), [Reddit: day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/). 0.27.3 then removed the Rift Prism's permanent-consume bonus ("can no longer be permanently consumed for +11 Accessory Power") — [SkyBlock Wiki: Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17).

**Museum and Rift**
- The Museum was restructured with the Hub revamp (0.24.2, 2026-02-24); Museum milestones raise the Bits multiplier — [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog), [SkyBlock Wiki: Bits](https://hypixelskyblock.minecraft.wiki/w/Bits). Museum completion is a demand source for odd items ("if someone is filling out their museum") — [Reddit: day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/).
- Motes are the Rift currency: 25 Motes per orb; Highlite sells to the Motes Grubber for 25,000 Motes; Enchanted Vampiric Melon 21,000; Ubik's Cube split 25,000–45,000; McGrubber's Burgers raise Motes from orbs and Grubber sales — [SkyBlock Wiki: Motes](https://hypixelskyblock.minecraft.wiki/w/Motes).
- A forum guide rates book flipping as excellent "even when compared to popular MMMs such as rift" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).

### Inferences
- Timing: the Hypixel API shows the Year 532 election open on 2026-12-18, and a SkyBlock year is 124 hours. The next special election would be Derpy at Year 536, roughly early-to-mid January 2027, then Jerry at Year 544 (around mid-February 2027). With Scorpius removed, what fills the Year 552 slot is unknown. Paul is the likely next regular mayor on current votes.
- Scorpius-cycle trades (buying Hegemony/Ender/Wither Artifacts cheap during Darker Auctions) are over. Hegemony Artifacts now enter through regular Dark Auctions with a 100M minimum bid, which sets a floor on new supply cost; the long-run price effect is unknown.
- Derpy's 4x tax applies to the AH claim tax (sibling notes), so AH-exit flips (craft, Kat, forge outputs sold on AH) should be claimed before or after his term; Derpy trades themselves are bazaar-based.
- The Bat Firework route's claimed 56M/hour used a 50M Black Cat; at the 2026-12-18 median of about 30M the same arithmetic gives 4 × 30M − 144M of Green Candy (at 2,000 each) = negative, unless Green Candy is far cheaper now. It only works in a window during or after Spooky when candy is cheap and Black Cats are dear.
- Cosmetics: dyes with fixed, ended supply are the community's preferred store of value; new fire-sale skins tend to fall after release. This needs billions and months, and exits are thin (a handful of sales a day).

### Gaps
- No documented "Museum flip" (buying, donating or lending items for profit) was found; no source for Museum-driven arbitrage.
- Motes → coins conversion (which Rift items are tradable outside, rates, per-day limits): the Motes wiki page does not cover it and search found no reliable 2026 guide.
- New Year Cake, Jerry's Workshop gift, Hoppity/Chocolate Factory and Traveling Zoo investing: no 2026 numbers found; only the qualitative forum notes above.
- Fire Sale schedule, stock sizes and resale history for 2026 items: not captured.

---

## 12. Lowballing and trade-based flipping

### Takeaway
Lowballing means buying items by direct trade from players who want coins immediately, typically 10–14% under market for items around 100M and 7–9% under for items of several hundred million, then relisting on the AH. It needs price knowledge and trade-limit headroom, not speed; the risks are manipulated price history, item-swap scams and overvaluing odd upgrades.

### Cited Findings
- Discount rule of thumb (forum, 2026-06-15): "the general rule of thumb is 10-14%. For items under or around 100m, your % lowball will default to around 14%. For higher demand items... 10%"; "I start to switch to around 7-9% when I'm in the 270-360 range"; add a few points for very slow sellers or odd upgrades; take points off for high-volume items such as Handles — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Minimum item value by purse: under 100M take everything; 100M–500M purse → 20M+ items; 500M–1B → 50M+; 1B+ → 100M+ ("value your auction slots by profit: eg, you expect to make 20m per slot") — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Pricing method: use Coflnet; "ALWAYS check an item's price"; "Take the mode or median price, not the mean"; filter stars first, then gem slots/Art of Peace, ignore cheap upgrades; ask the seller to "come with a price in mind" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Coflnet's lowball price logic (default 10% under LBIN with adjustments by value and volume) and `/cofl lowball` matching are documented in the sibling AH notes — [Coflnet: mod](https://sky.coflnet.com/wiki/mod).
- Where: "hub one" lobbies — [NotEnoughCoins: lowballing](https://notenoughcoins.net/guides/lowballing-and-flip-discovery) (last verified 2026-04-18); Discord servers for cosmetics negotiations and for buying DA items "a little under BIN" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Efficiency: "if you're lowballing AH > Bazaar since you have quite a bit more turnover coin-wise" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/). Treat it "as a passive MMM to fill your auction house slots" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Trade limits: direct trades have a daily coin limit of 100,000,000 by default, 1,000,000,000 at SkyBlock level 50 and 10,000,000,000 at level 100, resetting at midnight GMT (wiki Coins page, from the sibling notes) — [SkyBlock Wiki: Coins](https://hypixelskyblock.minecraft.wiki/w/Coins). Direct trades carry no AH tax — [Coflnet: avoid taxes and losses](https://sky.coflnet.com/guides/avoid-taxes-and-losses).
- Scams and bad deals (forum): manipulated items ("ALWAYS check the price history"); sellers asking LBIN or more; item-swap scams (e.g. Terminator vs Juju/Spirit Shortbow); "If a person agrees too quickly to a price, check their item carefully"; do not lowball exotics without expertise — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Coflnet's scam list (2026-04-19): market manipulation of low-volume items; look-alike fake items; Discord/verification phishing; low-volume item traps; account breaches; "too good to be true" direct trades; plus flipper-specific ones: flash-crash buy orders at about 50% of market, influencer hype-and-dump, unclaimed large buy orders on niche items, "guaranteed profit" schemes — [Coflnet: how to avoid scams](https://sky.coflnet.com/guides/how-to-avoid-scams).
- Hypixel's own security guidance (article re-read 2026-12-18, dated 2026-06-26): do not buy coins, items or services from third-party sellers ("It violates the rules and can result in your profile being wiped"); beware fake Discord invites sent by DM; only download mods on the Allowed Modifications Guide; co-op members get full access to the island. The article does not discuss direct trades or middlemen — [Hypixel Support: SkyBlock Security Measures](https://support.hypixel.net/hc/en-us/articles/36641400116498-Hypixel-SkyBlock-Security-Measures). 0.26 (2026-07-08) added a Security Quest that rewards a soulbound Booster Cookie and an accessory — [SkyBlock Wiki: Changelog 2026-07-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/July_8).
- Pet-specific lowball rules: refuse level 91–94 pets or price them as level 1; treat skins as zero value unless you know the market; a lowball band of 70–85% of fair value depending on velocity — [lowball.in](https://lowball.in/blog/pet-leveling-math).
- Reputation: lowballing is "frowned-upon"; some call it "legal scamming" — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536), [minecraftiplist blog](https://minecraftiplist.com/blog/understanding-lowballing-in-hypixel-skyblock-a-comprehensive-guide) (search summary).
- Scale claim: a Reddit commenter says a top-100 net worth is "like 250b nw or something, unless you lowball 24/7"; another: "just craft flip and lowball" — [Reddit: day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/), [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).

### Inferences
- Net margin per lowball after resale fees: a 14% discount on a sub-100M item minus about 3% AH fees ≈ 11% if it resells at market; a 7–9% discount on a 300M item minus 3.5% ≈ 3.5–5.5%, so high-value lowballs depend on accurate pricing and fast resale.
- Limits: the daily trade coin limit (100M below SkyBlock level 50 scale-up) is the hard cap for new or low-level accounts; AH slots (14) cap inventory; human negotiation makes it active and not automatable in any allowed way.
- Lowballing complements passive flips: it fills AH slots with stock bought at a discount while forge/Kat/orders run.

### Gaps
- No measured coins/hour for lowballing; no 2026 data on typical acceptance rates.
- Hypixel's rules text on trading and scamming, and any 2026 trade restriction for new profiles: the security article does not cover them, and the changelog pages read list no new trade restrictions.
- How the trade limit scales between SkyBlock levels (only three points are cited).

---

## 13. 2026 updates and economy changes relevant to flipping

### Takeaway
2026 added three islands or areas (Lotus Atoll, Torrhus Canyon with Critter Safari, and the Golemforge/Deep Caverns rework), a Hub rebuild on modern Minecraft, and in November–December a deliberate anti-inflation pass: NPC crop prices cut, Magic Find reworked, accessory-bag costs cut, Scorpius and Darker Auctions removed, and death coin loss reduced. I found no change to bazaar tax, AH fees or trade limits in the 2026 changelog index.

### Cited Findings
Chronology (all from [SkyBlock Wiki: Changelog](https://hypixelskyblock.minecraft.wiki/w/Changelog) unless another link is given):
- 2026-01-19 / 01-22 / 01-27: Dark Auction lobby size reduced, minimum bids added, server count increased — [SkyBlock Wiki: Dark Auction](https://hypixelskyblock.minecraft.wiki/w/Dark_Auction).
- January 2026: Fundraising perk (Kat costs +50%) removed — [Coflnet: Kat flips guide](https://sky.coflnet.com/guides/kat-flips).
- 2026-01-27: 0.24.1, swappable pet items, Garden changes.
- 2026-01-29: announcement on moving SkyBlock to the latest Minecraft versions during 2026.
- 2026-02-24: 0.24.2, Hub Revamp, latest Minecraft, Year of the Witch, Museum restructure, Frozen Corpse changes, Stranded end-of-life.
- 2026-03-18: Tier 1 Mutation and Sowdust obtaining nerfs.
- 2026-03-31: 0.24.3, Abiphone contacts, Littlefoot's Den, Jerry's Workshop fishing changes, Reforge Anvil removal.
- 2026-04-08: SkyBlock Gem price increase, about 15% per gem.
- 2026-04-28: 0.24.4, Harvest Feast event, Fossil Essence Shop, Farming Toolkit.
- 2026-05-06: 0.24.5, QoL. 2026-05-14: Harvest Feast, Pests and Overbloom rebalance.
- 2026-05-26: 0.25, Lotus Atoll (new fishing island), Trophy Frogs.
- 2026-06-19: Ender Pearl and Mayor Jerry changes; "many bugged items made Co-op Soulbound".
- 2026-07-01: Year 500 Century Celebration, Raffle of the Century.
- 2026-07-08: 0.26, official resource pack, Loadouts, Security Quest; enchantments removable in the enchanting menu; HotM/HotF swap cooldown 30 s → 10 min; an emergency fix after some players received 2 billion powder/whispers — [Changelog 2026-07-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/July_8).
- 2026-07-21: official Hypixel wiki closed — [Hypixel forum](https://hypixel.net/threads/end-of-the-official-hypixel-wiki-july-2026.6112020/).
- 2026-07-22: 0.26.1, new player improvements, Harvest Feast changes, Healing (Vitality) revamp; Bestiary reductions alpha.
- 2026-08-04: 0.27, Torrhus Canyon (second Galatea island) and Critter Safari. 2026-08-11: Attribute Fusion fixes. 2026-08-19: Critter Safari changes with more Hunting XP there; Fusion Machine Hunting XP cut by 75% — [Changelog 2026-08-19](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/August_19). 2026-08-20: Greenhouse balance changes "that reduce overall coin gain".
- 2026-09-01: 0.27.1, Chocolate Factory improvements. 2026-09-17: unlimited Golden Dragon Eggs in the Dragon's Lair "to combat scalping".
- 2026-10-06: 0.27.2, Minister Update (Minister perks), Mob Level changes, Greenhouse QoL; Dark Auction book pool changed.
- 2026-10-14: Great Spook starts; Glossy Gemstone drop-rate rebalance. 2026-10-27: Ghost Visitors and Visitor Upgrades.
- 2026-10-29 to 11-17: Accessory Bag revamp and economy testing, released as 0.27.3 on 2026-11-17: crop and gemstone NPC price changes (section 1); many item NPC prices cut (Automaton Parts 50,000 → 10,000; Kelvin Inverter 100,000 → 25,000; Etherwarp Merger 100,000 → 50,000; Transmission Tuner 45,000 → 10,000; Null Atom 33,333 → 5,000; Soul String 5,000 → 2,500; Bundle of Magma Arrows 50,000 → 32,000) and some raised (Helianthus 275k → 500k; Enderman Cortex Rewriter 80,000 → 100,000); Jacobus accessory-bag slots capped at 10M each (max total about 1.8B → about 870M, refunds given); Magic Find applies to all drops, cap 900 → 500, base rates of many rare drops raised, overworld slayer bosses roll all drops per kill; pest Farming Fortune cut; Personal Compactors no longer use accessory slots; Rift Prism permanent-consume bonus removed; Ananke Feather limited to the Experimentation Table meter; dungeon item rarities raised — [Changelog 2026-11-17](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/November_17).
- 2026-12-07: Trial of Scorpius ends GUILTY; Darker Auctions removed, their exclusive items redistributed — [SkyBlock Wiki: Dark Auction](https://hypixelskyblock.minecraft.wiki/w/Dark_Auction).
- 2026-12-08: 0.28, Mining Remastered (Gold Mine → Golemforge, Deep Caverns overhaul), Wolf Slayer tier V (Sven Packmaster) and Slayer Fragments, Fishing Outpost revamp, Pet Luck → Pet Growth, Garden Copper renamed Brass, 11 droppable pets made Common-only with new Kat costs, Clover Helmet split into three items; coins lost on death 50% → 10%; shift-clicking a Bazaar order moves contents to Sacks; Bazaar Minion Upgrades split into more categories; reforging requires Mining V; Zog's shop prices set (Bubblegum 1,000,000; Big Teeth / Iron Claws / Sharpened Claws 100,000) — [Changelog 2026-12-08](https://hypixelskyblock.minecraft.wiki/w/Changelog/2026/December_8).
- 2026-12-15 / 12-16: Mining Remastered bug fixes; experimental "Latest Blocks & Block Breaking" alpha for Private Islands.
- Upcoming: Lunarise, listed as the third Galatea island.
- Taxes and limits: the 2026 and late-2025 changelog index contains no entry about bazaar tax, AH fees or trade limits (per the fetch summary). The last cited limit change is the NPC sell cap 200M → 500M on 2025-10-15 — [SkyBlock Wiki: Shop](https://hypixelskyblock.minecraft.wiki/w/Shop). Coflnet (April 2026): bazaar tax 1.25% base, 1.125% with a free community upgrade, lower with a paid one; AH BIN tiers 1% under 10M, 2% for 10M–100M, 2.5% over 100M — [Coflnet: avoid taxes and losses](https://sky.coflnet.com/guides/avoid-taxes-and-losses).
- Late 2025 context: 0.23 Foraging Update and Galatea (2025-06-23); 0.23.5 Dungeonbreaker and `/pity` system (2025-10-15); 0.23.6 Mythological Ritual v2 and Vesuvius (2025-11-04); MVP++ monthly Gems (2025-11-20); 0.24 Greenhouse (2025-12-15).

### Inferences
- New flip surfaces created in 2026: Lotus Atoll and Torrhus Canyon items and shards (new craft and fusion inputs), Slayer Fragments upgrades, Golemforge collection items and the Reassembled Golemheart shop, Fossil Essence shop, Ghost Visitors. New content is where margins are widest for the first 1–2 weeks (Coflnet's "20–40% after a 1–2 week stabilization" claim), and 0.28 is 10 days old on 2026-12-18.
- Flips removed or weakened in 2026: crop reverse-NPC flips (11-17), Ananke Feather arbitrage (11-17), Rift Prism speculation (11-17), Golden Dragon egg scalping (09-17), Scorpius/Darker Auction trades (12-07), Fundraising-dependent Kat timing (January).
- The direction of developer policy is anti-inflation and anti-scalping (stated designer note on farming inflation; unlimited eggs "to combat scalping"). Flips that depend on artificial scarcity or NPC coin creation are the most exposed to future patches.

### Gaps
- The changelog index page was only read to 100,000 of 163,410 characters, so some early-2026 or 2025 entries may be missing; individual patch pages other than 07-08, 11-17 and 12-08 were not opened.
- Whether any 2026 patch changed bazaar order limits, the bazaar daily coin limit, AH slot counts or trade limits: not found, not ruled out.
- Hypixel forum patch threads were not read directly; patch facts come from the community wiki's copies of the patch notes, which carry the forum post IDs. The pages for 2026-07-08, 08-19, 09-17, 11-17, 12-07 and 12-08 were opened as raw wikitext on the second pass.

---

## 14. Passive vs active, automation, and scaling limits by method

### Takeaway
Forge, Kat, order-based book/NPC/fusion flips, minions and Bits are passive (minutes per cycle); craft flips, lowballing, Dark Auction and event conversions are active. Hypixel prohibits macros and automated buying or relisting; the only allowed "automation" is advisory mods where the player performs every action. Each method has a hard cap: slots, daily limits or market depth.

### Cited Findings
- Rules and risk (Coflnet, 2026-04-19): QoL mods such as NotEnoughUpdates and the SkyCofl mod are described as zero ban risk "because the player performs every action"; custom scripts simulating GUI clicks are "medium risk"; macro clients "(TPM, BAF)" that automate auction buying and selling are "high risk" and "against the server rules but hard to detect"; Watchdog looks at playtime patterns, click timing and implausible activity; bans can cost all coins and items; "the Hypixel API is read-only and... tools claiming to place orders through it are lying" — [Coflnet: automating flips](https://sky.coflnet.com/guides/automating-flips).
- "Hypixel prohibits macros and automation such as auto-buying or auto-relisting" — [Coflnet: Kat flips guide](https://sky.coflnet.com/guides/kat-flips).
- Manual effort estimate: reviewing suggestions and placing orders takes "roughly 30-60 minutes a day for 20-30 flips" — [Coflnet: automating flips](https://sky.coflnet.com/guides/automating-flips).
- "The biggest limitation of flipping on hypixel skyblock is the limited order/auction slots" — [Coflnet: making a lot of money](https://sky.coflnet.com/guides/making-a-lot-of-money-with-flipping). Large flippers report "hitting bz limit every day" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).
- Hard limits cited in earlier sections: NPC buy 640 per item per day and NPC sell 500M coins per day ([Shop](https://hypixelskyblock.minecraft.wiki/w/Shop)); forge 2 slots at HotM 2, +1 per tier to tier 7 ([The Forge](https://hypixelskyblock.minecraft.wiki/w/The_Forge)); Kat one pet at a time ([Kat](https://hypixelskyblock.minecraft.wiki/w/Kat)); Bits 250 × multiplier per 30 minutes of play ([Bits](https://hypixelskyblock.minecraft.wiki/w/Bits)); Composter 63 Compost/hour maxed with a 5-hour unattended window ([Composter](https://hypixelskyblock.minecraft.wiki/w/Composter)); Dark Auction once per hour, 5 items, 5–12 players per lobby ([Dark Auction](https://hypixelskyblock.minecraft.wiki/w/Dark_Auction)); direct trades 100M / 1B / 10B coins per day by SkyBlock level ([Coins](https://hypixelskyblock.minecraft.wiki/w/Coins)); fusion inputs 2 or 5 shards per side ([Fusion Machine](https://hypixelskyblock.minecraft.wiki/w/Fusion_Machine)).
- Other passive income benchmarks: Experimentation Table roughly 26M per hour of play (charges regenerate after 24 h, Enchanting X); Greenhouse 20–25M/day community estimate; Matriarch pearls about 1M per daily run (2026-11-28) — [Coflnet: money making by stage](https://sky.coflnet.com/guides/money-making-methods-by-stage). Minions (forum, June 2026): 30 T7 Lily Pad minions about 64M/day at 60k lily pads ("may be outdated"); low-tier Inferno about 220k per minion per day on T1 fuel; high-tier Inferno needs about 3.2B and about 800M of fuel a week — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Active-method benchmarks for comparison (gross, Coflnet tracker, 2026-11-28): Dungeon M7 about 33M/h (190 tracked hours), Blaze Slayer about 27M/h (206 h), Glacite Mineshafts about 22M/h (330 h), Sven Slayer about 21M/h (169 h), Garden Visitors about 6M/h (293 h) — [Coflnet: money making by stage](https://sky.coflnet.com/guides/money-making-methods-by-stage).

### Inferences
Summary table (classification is my synthesis of the cited mechanics; "allowed automation" means none beyond advisory mods for every row):

| Method | Passive or active | Binding limit | Capital locked for |
|---|---|---|---|
| Reverse NPC (bazaar → NPC) | Semi-passive (orders fill offline, selling is manual) | 500M coins/day NPC sell cap; order fill rate | Hours |
| NPC → bazaar/AH | Active, small | 640 per item per day; AH volume for AH exits | Hours to days |
| Craft flips | Active to buy and craft, passive to sell | Recipe unlocks; AH slots; output volume (3–60/day on listed items) | Hours to days |
| Forge | Passive | 2–7 slots; duration 30 s to 7 d; output volume | Forge duration plus sale time |
| Kat | Passive | 1 slot; 30 min to 20 d per upgrade; Taming level | Days to weeks |
| Pet levelling | Passive alongside play | Play time and XP rate; level-100 price gap | Days to weeks |
| Bits | Fully passive | 250 × multiplier per 30 min of play; cookie duration | None (by-product) |
| Shard fusion | Semi-passive (orders) plus manual fusing | Input fills; output volume; clicks; Pure Reptile level | Hours |
| Book combining | Passive with orders, active with instabuy | Enchanting level and XP; book volume | Hours |
| Lowballing | Active (negotiation) | Daily trade limit; AH slots; knowledge | Days (resale) |
| Dark Auction | Active, hourly | One auction per hour; 5 items; minimum bids | Days |
| Mayor/event/update speculation | Passive holding | Information edge; exit liquidity; bazaar daily limit | Weeks to months |
| Cosmetics | Passive holding | Thin buyer pool; Hypixel re-releases | Months |

- For a project that automates AH buying, the relevant fact for the guide is that every source classifies BAF/TPM-style clients as rule-breaking with ban risk, and Coflnet additionally delays macro clients (sibling notes). None of the passive methods above needs automation to work.

### Gaps
- Exact bazaar daily coin/order limits and AH slot counts are covered by other researchers' notes; not re-verified here.
- Hypixel's own rule text on macros was not fetched; the statements are from tool vendors' guides.

---

## 15. Ranked summary: which flip types pay best by budget tier

### Takeaway
No source ranks these methods by the requested budget tiers with measured data. Combining Coflnet's capital table, the June 2026 forum guide and the 2026 Reddit series gives a consistent ordering: under 10M use floor-priced and low-capital conversions (reverse NPC, cheap forge and Kat, book combining only after pricing both ends); 10M–100M craft flips plus forge/Kat/books on the side; 100M–1B lowballing and large crafts with forge drill parts; above 1B lowballing 100M+ items and only then long-term investments.

### Cited Findings
- Coflnet's capital ladder (vendor targets, April 2026): 0–5M → "NPC, minions, farming, instant craft flips", 5–10% daily ROI; 5M–100M → "Bazaar, crafts, and minor AH", 12–18%; 100M–1B → "AH primary, Bazaar maintenance", 8–15%; over 1B → "High-margin plays only, limited risk", 5–10%. Example allocation at 5M–100M: Bazaar about 60%, crafts about 25%, AH about 10%, reserve about 5%. Reinvest 100% until 50M — [Coflnet: making a lot of money with flipping](https://sky.coflnet.com/guides/making-a-lot-of-money-with-flipping).
- Under 10M (Coflnet, April 2026): high-volume bazaar items, craft flips at 8–20% with 100–200k per craft, and at most 10% of capital in cheap AH books; profit targets 150–400k per day in the first 40 days — [Coflnet: starter items under 10M](https://sky.coflnet.com/guides/starter-items-under-10m).
- Book flipping from 5–10M capital: claimed 15–30M/h active, 5–10M/h passive (forum, 2026-06-15; not supported by 2026-12-18 bazaar data, see section 10) — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- NPC flips are described as "not worth higher-level players' time" and "a wonderful way to make a quick buck" early — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Craft flipping with many listings: "20-30m an hour doing nothing"; "just craft flip and lowball" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).
- Lowball thresholds by purse: under 100M take everything; 100M–500M → 20M+ items; 500M–1B → 50M+; 1B+ → 100M+ — [Hypixel forum: GiantWizard](https://hypixel.net/threads/6-000-special-giantwizards-flips-for-the-beggardly-non-update-readability.6110536).
- Investments last: "Bazaar → AH → Gear... → Investments"; invest only when the bazaar limit and AH slots are saturated; "they aren't going to make you 5b a week" — [Reddit: day 5](https://www.reddit.com/r/HypixelSkyblock/comments/1szn0f2/bazzar_flipping_tips_day_5_investments/).
- Forge and Kat figures are per slot and small: forge 0.3–0.6M per slot-hour (top of the 2026-12-18 list), Kat 25–71k per slot-hour (same date) — [Coflnet: forge flips](https://sky.coflnet.com/forge), [Coflnet: Kat flips](https://sky.coflnet.com/kat).
- Coflnet's method list rates craft flipping "Varies (highly variable); 5M–100M; 10–30 min" a day and gives no figures for forge, Kat, fusion, NPC or Bits (page titled 2027, updated 2026-12-07) — [Coflnet: money making methods](https://sky.coflnet.com/guides/money-making-methods).
- A top-net-worth commenter's view: flipping skill is "experience"; "5b/week is only doable if u are spending multiple hours every day" — [Reddit: day 3](https://www.reddit.com/r/HypixelSkyblock/comments/1sxsav4/bazaar_flipping_day_3_all_about_flips/).

### Inferences
Ranking by tier (my synthesis; best first; all figures are the dated claims cited above, not guarantees):

**Under 10M**
1. Reverse NPC flips (guaranteed exit; on 2026-12-18 quotes Enchanted Snow Block showed about 35 coins per unit under the 600 NPC price, a ceiling near 29M/day at the 500M cap if orders fill; margins vanish when buy orders compete).
2. Book combining with buy orders (needs Enchanting 36; the claimed 5–10M/h passive is not supported by current volumes; Ultimate Wise II → V showed about +178k per book at about 12 books an hour market-wide).
3. Low-HotM forge (Mithril equipment at about 166k input per slot, Forge Travel Scroll, Golden Plate) if HotM 2–3 is unlocked.
4. Cheap Kat flips (1–3.4M pets, 5–7M gross over 10–12 days, one slot) if Taming 20.
5. Shard fusion with the calculator (inputs 40k–400k per fusion; thin margins; better with Pure Reptile).
6. Spend earned Bits on the best coins-per-Bit item (about 0.5–0.7M per hour of play at 1.0x).

**10M–100M**
1. Craft flips with real volume (accessories and mid-tier items at 12M–75M craft cost; 8–18M listed spread before 2–3.5% AH fees), gated by collections and slayer levels.
2. Book combining at scale and dungeon-book buys during Paul.
3. Forge on all slots with HotM 7 recipes (Tungsten/Umber Plate about 13M input, Glacite Amalgamation, Gemstone Mixture); roughly 50–100M/day ceiling on the first snapshot's arithmetic, lower for most rows on the re-fetch; Cole's Molten Forge is active on 2026-12-18.
4. Kat with better pets (Squid, Hound, Glacite Golem, Crow) and Bits-bought Bouquets.
5. Small lowballs (purse under 100M: take everything at about 14% under).
6. Mayor/event bazaar positions with 5–10% of capital.

**100M–1B**
1. Lowballing 20M–50M+ items at 10–14% under market, resold on AH (active; trade limit needs SkyBlock level 50 for 1B/day).
2. Large crafts (slayer gear, Kuudra and fishing items at 150M–300M craft cost) and drill-part forges (Perfectly Cut Fuel Tank 92M input, Amber Polished Drill Engine 241M, HotM 8–9).
3. Expensive Kat (Scatha at 240M buy plus 72M materials for about 12M gross in 7 days is poor per coin; cheap pets remain better per coin).
4. Mayor-cycle and update speculation (Diana items, Derpy slayer drops, new-island items), Dark Auction buying on dips.
5. Forge/Kat/Bits continue as background income.

**1B+**
1. Lowballing 100M+ items at 7–9% under (largest turnover per trade).
2. Many parallel craft listings and "price-gouging" thin bazaar items after supply cuts (Reddit claim of about 1B/week; not manipulation per the author, unverified).
3. Dark Auction scalping and patch-driven trades (one report of about 4B in early 2026).
4. Long-term stores of value: fire-sale dyes, old skins, capped-supply items; avoid uncapped event items.
5. Capital-heavy minion setups (Inferno at about 3.2B) and week-long forges (Divan Pendant 636M input for about 41M in 7 days).

- Per coin of capital, Kat and forge are low-yield but nearly free in attention; lowballing and craft flipping are the highest-yield non-sniping methods according to every community source read; investments are explicitly ranked last by the flippers who do them.

### Gaps
- No independent, measured coins/hour data exists in the sources for craft, forge, Kat, fusion, book or lowball flipping; every number is a vendor target, a single author's claim, or arithmetic on a one-day snapshot.
- No 2026 guide uses the exact tiers under 10M / 10M–100M / 100M–1B / 1B+; the mapping above is mine.
- YouTube money-making guides from late 2026 were not summarised (only titles surfaced in search; several results were clickbait about "dupe mods" or macros and were ignored).
- Reddit threads were readable only individually; no systematic survey of r/HypixelSkyblock opinion for November–December 2026 (after 0.27.3 and 0.28) was possible, so the ranking does not reflect the last month's patches.

---

## Verification log

Second pass, 2026-12-18 (about 13:30–13:45 UTC). Each claim was checked against a source opened directly in this pass: raw wikitext from `hypixelskyblock.minecraft.wiki`, Coflnet pages and API, the Hypixel public API, and the forum, Reddit and vendor pages. Coflnet list pages are live, so "confirmed" for a snapshot means the page shows the same items and magnitudes, not identical numbers.

| # | Claim | Verdict | Source used |
|---|---|---|---|
| 1 | `wiki.hypixel.net` redirects to the closure thread; closure dated 2026-07-21 | Confirmed | Direct fetch of `wiki.hypixel.net/Shop`; wiki Changelog index |
| 2 | Community wiki moved from Fandom to Weird Gloop on 2026-04-20 | Unverified | No source opened; tagged |
| 3 | NPC buy limit 640 per item per day, reset 00:00 UTC; Diaz 10x; Iron Ingot 1,280 | Confirmed; quote reworded to the wiki text | Wiki: Shop (raw) |
| 4 | NPC sell cap 500M/day, raised from 200M on 2025-10-15 (0.23.5) | Confirmed | Wiki: Shop history |
| 5 | "The wiki's Coins trivia still says 200M" | Corrected: the Coins page says 500M | Wiki: Coins (raw) |
| 6 | 0.27.3 crop and gemstone NPC prices; item NPC cuts; Jacobus cap; Magic Find cap 900 → 500; Abicase 5,000 Bits; Rift Prism; Ananke; dungeon rarities | Confirmed; three quotes reworded | Wiki: Changelog 2026-11-17 (raw); Hypixel API items (Wheat 2.5, Pumpkin 3, Nether Wart 1.5, Rough Topaz 5, Rough Jasper 6) |
| 7 | 0.28 NPC prices (Iron 3, Emerald 6, Lapis 0.5, Sponge 20, Copper Ingot 0.5); pure-ore drops; Enchanted Sponge 160; reforging needs Mining V; death loss 10%; Slayer Fragment costs | Confirmed | Wiki: Changelog 2026-12-08 (raw); Hypixel API items |
| 8 | Crop reverse-NPC flips "dead until re-checked"; Enchanted Snow Block price unknown | Corrected: still positive at new prices; Snow Block NPC price is 600; live quotes added | Hypixel API items and bazaar |
| 9 | Coflnet NPC guide: three routes, snow-block example, 500M cap, Promising Pickaxe example | Confirmed; route quotes reworded | Coflnet: NPC flipping guide |
| 10 | Coflnet `/npc` snapshot (46 flips, Black Cat, Stonk, Sleepy Hollow margin "2.33%") | Confirmed with drift: 42 flips on re-fetch; Scare Fragment sale price 979,999, not 1,920,048 | Coflnet: `/npc` |
| 11 | Forge: 2 slots at HotM 2, +1 per tier to tier 7; Quick Forge −10.5% to −30%; Cole −25%; Kinetic; listed durations | Confirmed; slot quote reworded | Wiki: The Forge (raw and rendered) |
| 12 | Coflnet forge snapshot and "0.3–0.6M per slot-hour" | Corrected: list is unstable within hours (Tungsten Plate 604k/h → 290k/h); re-fetch rows and volumes added | Coflnet: `/forge` |
| 13 | Forge output volume "not returned" | Corrected: volume is on the page | Coflnet: `/forge` |
| 14 | Reddit "7m a day on forge" | Unverified (bot wall); tagged | — |
| 15 | Kat: one pet at a time, real time, Taming thresholds, 0.3% per level, Flower 1 day / Bouquet 5 days, excluded pets, Armadillo schedule | Confirmed | Wiki: Kat (raw and rendered) |
| 16 | Coflnet Kat snapshot rows, shown as "→ median sale, profit" | Corrected: profit is computed from lowest BIN, not the median; rows otherwise match the page; volumes added | Coflnet: `/kat`, API `kat/profit`, Kat guide |
| 17 | Kat guide quotes (skip rule, Fundraising removal) | Corrected to the guide's wording | Coflnet: Kat flips guide; Wiki: Candidate Aura |
| 18 | 0.28 Kat costs 50k/100k/250k/500k, "does not say which pets" | Corrected: 11 named pets, with times and materials; Coflnet and wiki Kat data conflict with the patch notes for several of them | Wiki: Changelog 2026-12-08 (raw) |
| 19 | Reddit "craft sheep and upgrade them to legendary" | Confirmed; quote completed (2–4M an hour) | Reddit thread 1wq5zf9 |
| 20 | Golden Dragon Eggs unlimited from 2026-09-17; egg has no stats until hatching; dragons cap at 200 | Confirmed; Fandom snippet replaced with community-wiki pages; patch quote reworded | Wiki: Changelog 2026-09-17, Golden Dragon Pet, Pets |
| 21 | Reddit gdrag thread: "100 mil profit per egg" | Removed: not in the thread; "150mil" and "600m … 1.05B" confirmed | Reddit thread 1uqg8n3 |
| 22 | Forum pet-levelling reply; 2025 YouTube Golden Dragon figures; 2023 forum quote | Unverified or old source; tagged | Forum thread 6172074 (reply not visible); forum thread 5542673 (quote present, dated 2023-11-21) |
| 23 | Bits: 4,800 base, 250 × multiplier per 30 min, about 10 hours per cookie; Fame multipliers and thresholds; Fame sources; 2,084 / 1,096 cookies | Confirmed | Wiki: Bits, Fame Rank |
| 24 | Bits Shop price list | Confirmed; source is the Elizabeth page | Wiki: Elizabeth (raw) |
| 25 | Coins-per-Bit figures from a Fandom snippet and an "older snapshot" of the community wiki | Unverified; tagged | Not on the current Elizabeth page |
| 26 | Forum "1200 coins pre bit" for the G3 Abicase at 18M | Confirmed | Forum thread 6126064 |
| 27 | Booster Cookie about 14.2M | Confirmed | Coflnet item API; Hypixel bazaar (14,074,513 / 13,615,036) |
| 28 | Gem table (cookie 325 Gems → 12.5M; Fall 2026 items 42–50k coins/Gem) | Confirmed as posted; author is a one-post account | Forum thread 6161124 |
| 29 | Copper "appears to have been renamed or replaced by Brass" | Corrected: renamed in 0.28; Brass is not tradable | Wiki: Brass (raw); Changelog 2026-12-08 |
| 30 | Composter rates, caps, 63/hour, 178,250 Brass; "Compost price not captured" | Confirmed; Compost price added (about 5,790–5,830) | Wiki: Composter (raw); Hypixel bazaar |
| 31 | "No essence-shop flip exists" | Corrected: Growth VII from the Safari Essence Shop is a candidate, about break-even | Wiki: Changelog 2026-12-07; Hypixel bazaar |
| 32 | Attribute shards: syphon levels, shards to level 10, Hunting Box, sources; Fusion inputs and outputs; Pure Reptile 2–20% | Confirmed | Wiki: Attributes, Fusion Machine |
| 33 | 2026-08-19: fusion "now grants 25% of the Hunting XP … more Hunting XP" | Corrected: Fusion Machine Hunting XP was reduced by 75% | Wiki: Changelog 2026-08-19 (raw) |
| 34 | Coflnet fusion snapshot (16 flips, Quartzfang top) | Confirmed with heavy drift: 18 flips, different leaders on re-fetch | Coflnet: `/fusion` |
| 35 | "Output Value" is the total for the output count | Confirmed (2 × instant-sell price for Pandarai) | Coflnet: `/fusion`; Hypixel bazaar |
| 36 | "No source states shards are Bazaar items" | Corrected: 325 `SHARD_*` bazaar products | Hypixel bazaar API |
| 37 | `/cofl fusionflip` cited to the fusion page | Corrected: documented on the mod wiki page | Coflnet: wiki/mod |
| 38 | Book combining 15–30M/hour active, 5–10M/hour passive; Duplex I → V nets about 200k | Quote confirmed; figures not supported on 2026-12-18 (Duplex route negative when bought and sold instantly; Ultimate Wise route about 2M/hour market-wide) | Forum thread 6110536; Hypixel bazaar |
| 39 | Coflnet book-flip list (8 flips, 2k–47k/hour) | Confirmed | Coflnet: `/bookFlips` |
| 40 | Dark Auction: minute 55 hourly, 400k entry, 5 rounds since 2024-04-24, lobby 5–12, minimum bids, book pool, Darker Auctions removed 2026-12-07 | Confirmed | Wiki: Dark Auction; Changelog 2026-12-07 |
| 41 | Mayor mechanics and perk texts; Scorpius removed; Derpy 536 / Jerry 544 | Confirmed; Diana and Finnegan quotes reworded | Wiki: Mayor |
| 42 | "Current mayor not captured"; year arithmetic "unverified" | Corrected: Cole mayor, Aatrox minister, Year 532 election open with Paul leading | Hypixel election API |
| 43 | Forum guide: lowball 10–14% / 7–9%, purse thresholds, Bat Firework 56M/hour, minion figures, NPC and gemstone notes | Confirmed as written by the author | Forum thread 6110536 |
| 44 | Reddit day 3 and day 5 quotes (tier list, 4B from Dark Auction, Witch Artifacts, mayor effects, craft examples) | Confirmed | Reddit threads 1sxsav4, 1szn0f2 |
| 45 | Reddit quotes on fire-sale dyes, old skins and fire-sale demand | Unverified; tagged | Thread 1txckhe (quote not visible); threads 1styi8l, 1q1xsmo (bot wall) |
| 46 | Hypixel support article "returned 403"; warns about trades outside the trade menu and middlemen | Corrected: article opened; it covers third-party sellers, phishing, mods and co-op, not trades or middlemen | Hypixel Support article 36641400116498 |
| 47 | Trade limits 100M / 1B / 10B per day by SkyBlock level | Confirmed | Wiki: Coins (raw) |
| 48 | Coflnet guides: capital ladder, margin bands, tracker coins/hour, automation risk classes, tax rates, CraftCost weights | Confirmed | Coflnet guides and wiki pages listed in the sections |
| 49 | 2026 chronology (January to December entries) | Confirmed; 08-19 and 12-08 lines amended | Wiki: Changelog index (rendered) and patch pages |
| 50 | lowball.in pricing rules and XP totals | Confirmed as the blog's content; the blog's Rare XP figure and "LEG → LEG" Kat paths remain unreliable | lowball.in |
