#!/usr/bin/env python3
"""Build a first ah_ledger.json from the bot's logs.

The AH ledger (src/ah_ledger.rs) starts empty, so items bought before it existed
would sell with an unknown buy price. This replays the logs through the same
rules and writes, into --out:

  ah_ledger.json     the unsold items, and the realised profit since --since
  profit_stats.json  matching totals (AH and BZ) for the running session

--since must be the moment the session uptime started at 0. Copy both files next
to the executable while the bot is stopped, then start it: it saves
profit_stats.json every minute and would overwrite them. Items still held at the
end are printed; check them against the inventory and Manage Auctions.

Hypixel's "You purchased" line is sometimes missing. Such buys can be passed as
--extra-buys FILE: a JSON list of ["2026-12-21T20:14:20", "Scarf's Thesis",
12000000]. One that the logs do have (same item and price within 2 minutes) is
skipped.
"""
import argparse
import glob
import json
import os
import re
import time
from collections import defaultdict
from datetime import datetime, timezone

BUY = re.compile(r"You purchased (.+?) for ([\d,]+) coins!")
BACK = re.compile(r'"(?:You canceled your auction for (.+?)!|You claimed (.+?) back from your expired auction!)')
COLLECT = re.compile(r"\[HypixelChat\] You collected ([\d,]+) coins from selling (.+) to .+? in an auction!")
LISTED = re.compile(r"\[HypixelChat\] BIN Auction started for (.+)!")
CONFIRMED = re.compile(r'Chat confirmed listing of "(.+?)" @ (\d+) coins')
FLIP = re.compile(r'"type":"flip","data":(".*")\}\s*$')
BZ_BUY = re.compile(r"\[HypixelChat\] \[Bazaar\] Claimed ([\d,]+)x (.+?) worth ([\d,.]+) coins bought for")
BZ_SELL = re.compile(r"\[HypixelChat\] \[Bazaar\] Claimed ([\d,.]+) coins from selling ([\d,]+)x (.+?) at [\d,.]+ each!")
BZ_INSTA = re.compile(r"\[HypixelChat\] \[Bazaar\] Sold ([\d,]+)x (.+?) for ([\d,.]+) coins!")


def num(s):
    return float(s.replace(",", ""))


def key(name, stars="✪➊➋➌➍➎"):
    name = re.sub("§.", " ", name).lower()
    return " ".join(re.sub(f"[^a-z0-9{stars}]+", " ", name).split())


def fee(p):
    return p // 100 if p < 10_000_000 else p * 2 // 100 if p < 100_000_000 else p * 25 // 1000


def after_tax(p):
    return p if p < 1_000_000 else p - p // 100


def unix(s):
    return int(datetime.fromisoformat(s).replace(tzinfo=timezone.utc).timestamp())


def read(logs):
    """Events as (unix, kind, name, coins, count), in log order."""
    files = sorted(glob.glob(os.path.join(logs, "20*.log")))
    events, targets, listed = [], {}, None
    for path in files + [os.path.join(logs, "latest.log")]:
        with open(path, errors="replace") as fh:
            for line in fh:
                # Batches over 300 bytes are cut off in the log, before "chatBatch".
                if not ("[HypixelChat]" in line or '[COFL ->] {"data":"[' in line
                        or '"type":"flip"' in line or "Chat confirmed listing" in line):
                    continue
                try:
                    t = unix(line[:19])
                except ValueError:
                    continue
                if "[COFL ->]" in line:
                    for m in BUY.finditer(line):
                        price = int(num(m[2]))
                        events.append((t, "buy", m[1], price, targets.get((key(m[1]), price))))
                    for m in BACK.finditer(line):
                        events.append((t, "back", m[1] or m[2], 0, 0))
                elif "[COFL <-]" in line:
                    if m := FLIP.search(line):
                        try:
                            f = json.loads(json.loads(m[1]))
                            targets[(key(f["itemName"]), int(f["startingBid"]))] = int(f["target"])
                        except (ValueError, KeyError, TypeError):
                            pass
                elif m := COLLECT.search(line):
                    events.append((t, "collect", m[2], int(num(m[1])), 0))
                elif m := LISTED.search(line):
                    listed = m[1]
                elif m := CONFIRMED.search(line):
                    events.append((t, "list", listed or m[1], int(m[2]), 0))
                    listed = None
                elif m := BZ_BUY.search(line):
                    events.append((t, "bzbuy", m[2], num(m[3]), int(num(m[1]))))
                elif m := BZ_SELL.search(line):
                    events.append((t, "bzsell", m[3], num(m[1]), int(num(m[2]))))
                elif m := BZ_INSTA.search(line):
                    events.append((t, "bzsell", m[2], num(m[3]), int(num(m[1]))))
    return events


def find(lots, k, pred):
    return next((lot for lot in lots if key(lot["name"]) == k and pred(lot)), None)


def unlisted(lots, k, price):
    """The copy in the inventory that `price` fits best (its last list price,
    else Coflnet's target); the oldest one on a tie. See Ledger::list."""
    free = [lot for lot in lots if lot["listed_price"] is None and key(lot["name"]) == k]
    return min(free, key=lambda l: abs((l["target"] or price * 2) - price), default=None)


def replay(events, since):
    lots = []
    session = dict(realised_profit=0, sales=0, wins=0, losses=0,
                   unknown_cost_sales=0, unknown_cost_proceeds=0)
    bz_lots, bz_total = defaultdict(list), 0.0
    for t, kind, name, coins, extra in events:
        k = key(name)
        if kind == "buy":
            lots.append(dict(name=name.strip(), cost=coins, target=extra, fees=0,
                             listed_price=None, touched_unix=t))
        elif kind == "list":
            lot = unlisted(lots, k, coins) or find(lots, k, lambda l: True)
            if lot is None:
                lot = dict(name=name.strip(), cost=None, target=None, fees=0, listed_price=None)
                lots.append(lot)
            lot["fees"] += fee(coins)
            lot["listed_price"], lot["touched_unix"] = coins, t
        elif kind == "back":
            if lot := find(lots, k, lambda l: l["listed_price"] is not None):
                lot["target"], lot["listed_price"] = lot["listed_price"], None
        elif kind == "collect":
            slack = coins // 1000 + 2
            lot = (find(lots, k, lambda l: l["listed_price"] is not None
                        and abs(after_tax(l["listed_price"]) - coins) <= slack)
                   or find(lots, k, lambda l: l["listed_price"] is not None)
                   or find(lots, k, lambda l: True))
            if lot:
                lots.remove(lot)
            net = coins - (lot["fees"] if lot else 0)
            if t < since:
                continue
            if lot and lot["cost"] is not None:
                profit = net - lot["cost"]
                session["realised_profit"] += profit
                session["sales"] += 1
                session["wins" if profit >= 0 else "losses"] += 1
            else:
                session["unknown_cost_sales"] += 1
                session["unknown_cost_proceeds"] += net
                print(f"  sale without a buy price: {name} {coins:,}")
        elif kind == "bzbuy":
            bz_lots[key(name, "")].append([extra, coins / extra])
        elif kind == "bzsell":
            left, cost, book = extra, 0.0, bz_lots[key(name, "")]
            while left and book:
                n = min(left, book[0][0])
                cost += n * book[0][1]
                left -= n
                book[0][0] -= n
                if not book[0][0]:
                    book.pop(0)
            if not left and t >= since:
                bz_total += coins - cost
    return lots, session, bz_total


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--logs", required=True)
    ap.add_argument("--ign", required=True, help="key in profit_stats.json")
    ap.add_argument("--since", required=True, help="UTC, e.g. 2026-12-21T10:17:33")
    ap.add_argument("--held-since", required=True, help="UTC; drop unsold items last bought or listed before this")
    ap.add_argument("--extra-buys")
    ap.add_argument("--drop", action="append", default=[], help="unsold item that is not held any more (repeatable)")
    ap.add_argument("--out", required=True, help="directory for the two files")
    a = ap.parse_args()

    events = read(a.logs)
    seen = [(e[0], key(e[2]), e[3]) for e in events if e[1] == "buy"]
    if a.extra_buys:
        with open(a.extra_buys) as fh:
            for when, name, price in json.load(fh):
                t = unix(when)
                dup = next((s for s in seen if s[1] == key(name) and s[2] == price and abs(s[0] - t) <= 120), None)
                if dup:
                    seen.remove(dup)
                else:
                    events.append((t, "buy", name, price, None))
    events.sort(key=lambda e: e[0])
    lots, session, bz = replay(events, unix(a.since))

    drop, held = [key(d) for d in a.drop], []
    for lot in lots:
        if lot["touched_unix"] < unix(a.held_since):
            continue
        if key(lot["name"]) in drop:
            drop.remove(key(lot["name"]))
            continue
        held.append(lot)
    print("Unsold:")
    for lot in held:
        print(f"  {lot['name']}: cost {lot['cost'] or 0:,}, fees {lot['fees']:,}, listed {lot['listed_price'] or 0:,}")
    print(f"AH realised {session['realised_profit']:,} over {session['sales']} sales"
          f" ({session['unknown_cost_sales']} more with unknown cost), BZ {bz:,.0f}")

    os.makedirs(a.out, exist_ok=True)
    stats = {a.ign: dict(ah_total=session["realised_profit"], bz_total=round(bz), saved_at=int(time.time()),
                         bz_from_ledger=True, ah_from_ledger=True, period_start_secs=0)}
    for name, data in (("ah_ledger.json", dict(lots=held, session=session)), ("profit_stats.json", stats)):
        with open(os.path.join(a.out, name), "w") as fh:
            json.dump(data, fh, indent=2, ensure_ascii=False)
    print("Written to", a.out)


if __name__ == "__main__":
    main()
