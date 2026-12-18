#!/usr/bin/env python3
"""Rank Hypixel SkyBlock Bazaar order flips and NPC flips from the public API.

Standard library only. Fetches https://api.hypixel.net/v2/skyblock/bazaar and
https://api.hypixel.net/v2/resources/skyblock/items (no API key needed), or
reads saved copies, and prints markdown tables:

  1. Bazaar order flips: buy with a buy order just above the highest bid, sell
     with a sell offer just below the lowest ask, pay the tax on the sale.
  2. NPC flips: Bazaar products that cost less than their NPC sell price.

Book sides in the API (checked on every run): `sell_summary` holds the standing
BUY orders (highest bid first), `buy_summary` holds the standing SELL offers
(lowest ask first). `sellMovingWeek` counts units instant-sold in 7 days (they
fill buy orders), `buyMovingWeek` counts units instant-bought (they fill sell
offers).

Every units/hour, coins/hour and profit/day figure is an ESTIMATE, labelled
"Est." in the tables. Assumptions: you capture --capture-share (default 10%)
of the slower side's 7-day flow, spread evenly over 168 hours; both orders
fill at the current top-of-book prices plus or minus one tick; the tax is paid
on the sale; order slots, the 71,680-unit order size cap and the daily order
value limit are ignored. The API has no fill data, so the capture share cannot
be measured. Prices move within minutes, so re-run before acting.

Usage:
  python3 -I bazaar_scan.py
  python3 -I bazaar_scan.py --tax 1.0 --budget 5m,50m --top 20
  python3 -I bazaar_scan.py --bazaar-file bazaar.json --items-file items.json
"""

import argparse
import datetime
import gzip
import http.client
import json
import re
import sys
import time
import urllib.error
import urllib.request

BAZAAR_URL = "https://api.hypixel.net/v2/skyblock/bazaar"
ITEMS_URL = "https://api.hypixel.net/v2/resources/skyblock/items"
HOURS_PER_WEEK = 168.0
DEPTH_BAND = 0.01  # order book depth is measured within 1% of the top price
SUSPICIOUS_SPREAD_PCT = 50.0  # ask more than double the bid
INVENTORY_UNITS = 2240  # 35 free slots x 64, for items that stack to 64


def parse_coins(text):
    """Parse '5m', '50M', '0.5b', '250k' or a plain number into coins."""
    match = re.fullmatch(r"\s*([0-9]*\.?[0-9]+)\s*([kKmMbB]?)\s*", text)
    if not match:
        raise argparse.ArgumentTypeError("not a coin amount: %r" % text)
    scale = {"": 1, "k": 1e3, "m": 1e6, "b": 1e9}[match.group(2).lower()]
    return float(match.group(1)) * scale


def parse_budgets(text):
    return [parse_coins(part) for part in text.split(",") if part.strip()]


def fetch_json(url, attempts=4):
    """GET a JSON document, with gzip and a simple backoff on errors."""
    delay = 2.0
    for attempt in range(1, attempts + 1):
        request = urllib.request.Request(url, headers={
            "User-Agent": "bazaar-scan/1.0 (python-urllib)",
            "Accept": "application/json",
            "Accept-Encoding": "gzip",
        })
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                body = response.read()
                if response.headers.get("Content-Encoding") == "gzip":
                    body = gzip.decompress(body)
            return json.loads(body.decode("utf-8"))
        except (OSError, http.client.HTTPException, EOFError,
                ValueError) as error:
            # OSError covers URLError, HTTPError, timeouts, connection resets
            # and bad gzip data; ValueError covers malformed JSON.
            if attempt == attempts:
                raise SystemExit("failed to fetch %s: %s" % (url, error))
            time.sleep(delay)
            delay *= 2


def load_json(path, url):
    if path:
        with open(path, "r", encoding="utf-8") as handle:
            return json.load(handle)
    return fetch_json(url)


def clean_name(name):
    """Drop Minecraft colour codes and table-breaking characters."""
    return re.sub(r"\u00a7.", "", name).replace("|", "/").strip()


def fallback_name(product_id):
    return product_id.replace("_", " ").title()


def num(value, digits=1):
    """Format a number for a table: thousands separators, trimmed decimals."""
    if value is None:
        return "-"
    if abs(value) >= 1000 or float(value).is_integer():
        return "{:,.0f}".format(value)
    return "{:,.{d}f}".format(value, d=digits)


def short(value):
    """Compact coin/unit amounts: 1.23M, 45.6k."""
    if value is None:
        return "-"
    magnitude = abs(value)
    for limit, suffix in ((1e9, "B"), (1e6, "M"), (1e3, "k")):
        if magnitude >= limit:
            return "{:.2f}{}".format(value / limit, suffix)
    return "{:.0f}".format(value)


def table(headers, rows):
    lines = ["| " + " | ".join(headers) + " |",
             "|" + "|".join(["---"] * len(headers)) + "|"]
    for row in rows:
        lines.append("| " + " | ".join(str(cell) for cell in row) + " |")
    return "\n".join(lines)


def depth_near_top(levels, top_price, above, total_orders):
    """Units resting within DEPTH_BAND of the top price on one side.

    The API returns only the top of each side (at most 30 price levels, often
    fewer orders than `quick_status` counts). Returns (units, capped); capped
    is True when every returned level is inside the band and more orders
    exist than are shown, so the real depth is larger.
    """
    if above:  # sell offers: prices rise away from the top
        limit = top_price * (1 + DEPTH_BAND)
        inside = [lvl for lvl in levels if lvl["pricePerUnit"] <= limit]
    else:  # buy orders: prices fall away from the top
        limit = top_price * (1 - DEPTH_BAND)
        inside = [lvl for lvl in levels if lvl["pricePerUnit"] >= limit]
    units = sum(lvl["amount"] for lvl in inside)
    shown_orders = sum(lvl.get("orders", 1) for lvl in levels)
    capped = len(inside) == len(levels) and total_orders > shown_orders
    return units, capped


def usable_levels(levels):
    """Keep only well-formed order book levels with a positive price."""
    out = []
    for lvl in levels or []:
        if not isinstance(lvl, dict):
            continue
        price, amount = lvl.get("pricePerUnit"), lvl.get("amount")
        if (isinstance(price, (int, float)) and price > 0
                and isinstance(amount, (int, float)) and amount >= 0):
            out.append(lvl)
    return out


def sanitize_products(products):
    """Drop malformed levels so a damaged or hand-edited file cannot crash
    the scan or put a zero price into a division."""
    clean = {}
    for product_id, product in products.items():
        if not isinstance(product, dict):
            continue
        copy = dict(product)
        copy["sell_summary"] = usable_levels(product.get("sell_summary"))
        copy["buy_summary"] = usable_levels(product.get("buy_summary"))
        if not isinstance(copy.get("quick_status"), dict):
            copy["quick_status"] = {}
        clean[product_id] = copy
    return clean


def check_book_sides(products):
    """Confirm which summary is which side by comparing top prices."""
    both = ordered = crossed = one_sided = 0
    for product in products.values():
        bids, asks = product.get("sell_summary"), product.get("buy_summary")
        if not bids or not asks:
            one_sided += 1
            continue
        both += 1
        if asks[0]["pricePerUnit"] >= bids[0]["pricePerUnit"]:
            ordered += 1
        else:
            crossed += 1
    return both, ordered, crossed, one_sided


def build_order_flips(products, names, args):
    """One row per product that has orders on both sides of the book."""
    tax = args.tax / 100.0
    rows = []
    for product_id, product in products.items():
        bids = product.get("sell_summary") or []  # standing buy orders
        asks = product.get("buy_summary") or []   # standing sell offers
        if not bids or not asks:
            continue
        quick = product.get("quick_status") or {}
        bid = bids[0]["pricePerUnit"]
        ask = asks[0]["pricePerUnit"]
        buy_at = bid + args.tick          # our buy order, one tick above
        sell_at = ask - args.tick         # our sell offer, one tick below
        if bid <= 0 or ask <= 0 or buy_at <= 0:
            continue
        profit_unit = sell_at * (1 - tax) - buy_at
        insta_sell_week = quick.get("sellMovingWeek", 0)  # fills buy orders
        insta_buy_week = quick.get("buyMovingWeek", 0)    # fills sell offers
        units_hour = (args.capture_share
                      * min(insta_sell_week, insta_buy_week) / HOURS_PER_WEEK)
        bid_depth, bid_capped = depth_near_top(
            bids, bid, False, quick.get("sellOrders", 0))
        ask_depth, ask_capped = depth_near_top(
            asks, ask, True, quick.get("buyOrders", 0))
        rows.append({
            "id": product_id,
            "name": names.get(product_id) or fallback_name(product_id),
            "bid": bid,
            "ask": ask,
            "buy_at": buy_at,
            "spread": ask - bid,
            "spread_pct": (ask - bid) / ask * 100.0,
            "profit_unit": profit_unit,
            "margin_pct": profit_unit / buy_at * 100.0,
            "insta_sell_week": insta_sell_week,
            "insta_buy_week": insta_buy_week,
            "units_hour": units_hour,
            "coins_hour": units_hour * profit_unit,
            "capital_hour": units_hour * buy_at,
            "bid_depth": bid_depth,
            "ask_depth": ask_depth,
            "bid_capped": bid_capped,
            "ask_capped": ask_capped,
            "buy_orders": quick.get("sellOrders", 0),
            "sell_orders": quick.get("buyOrders", 0),
        })
    return rows


def passes_filters(row, args):
    return (row["profit_unit"] > 0
            and row["insta_sell_week"] >= args.min_weekly_volume
            and row["insta_buy_week"] >= args.min_weekly_volume
            and row["buy_orders"] >= args.min_orders
            and row["sell_orders"] >= args.min_orders
            and row["spread_pct"] <= args.max_spread_pct)


def flip_table(rows, budget=None):
    headers = ["#", "Product", "Bid", "Ask", "Spread %", "Net margin %",
               "Wk insta-sell", "Wk insta-buy", "Est. units/h",
               "Est. coins/h", "Est. capital/h", "Bid depth 1%",
               "Ask depth 1%", "Orders B/S",
               "Flag"]
    body = []
    for index, row in enumerate(rows, 1):
        if budget is None:
            units, coins, capital = (row["units_hour"], row["coins_hour"],
                                     row["capital_hour"])
        else:
            units, coins, capital = (row["b_units"], row["b_coins"],
                                     row["b_capital"])
        flag = "WIDE" if row["spread_pct"] > SUSPICIOUS_SPREAD_PCT else ""
        body.append([
            index,
            "%s (`%s`)" % (row["name"], row["id"]),
            num(row["bid"]),
            num(row["ask"]),
            "%.2f" % row["spread_pct"],
            "%.2f" % row["margin_pct"],
            short(row["insta_sell_week"]),
            short(row["insta_buy_week"]),
            num(units),
            short(coins),
            short(capital),
            short(row["bid_depth"]) + ("+" if row["bid_capped"] else ""),
            short(row["ask_depth"]) + ("+" if row["ask_capped"] else ""),
            "%d/%d" % (row["buy_orders"], row["sell_orders"]),
            flag,
        ])
    return table(headers, body)


def budget_rows(rows, budget):
    """Re-rank for a bankroll: one product, capital turning once per hour."""
    out = []
    for row in rows:
        affordable = int(budget // row["buy_at"])
        if affordable < 1:
            continue
        units = min(row["units_hour"], affordable)
        if units <= 0:
            continue
        copy = dict(row)
        copy["b_units"] = units
        copy["b_coins"] = units * row["profit_unit"]
        copy["b_capital"] = units * row["buy_at"]
        out.append(copy)
    out.sort(key=lambda r: r["b_coins"], reverse=True)
    return out


def build_npc_flips(products, items, args):
    """Products whose NPC sell price beats the Bazaar purchase price."""
    order_rows, instant_rows = [], []
    for product_id, product in products.items():
        item = items.get(product_id)
        if not item:
            continue
        npc = item.get("npc_sell_price")
        if not npc or npc <= 0:
            continue
        name = clean_name(item.get("name") or fallback_name(product_id))
        quick = product.get("quick_status") or {}
        bids = product.get("sell_summary") or []
        asks = product.get("buy_summary") or []
        cap_units = args.npc_daily_cap / npc  # units sellable per day
        if bids:
            cost = bids[0]["pricePerUnit"] + args.tick
            profit = npc - cost
            if profit > 0 and cost > 0:
                week = quick.get("sellMovingWeek", 0)
                day_units = min(cap_units, args.capture_share * week / 7.0)
                order_rows.append({
                    "id": product_id, "name": name, "npc": npc, "cost": cost,
                    "profit": profit, "pct": profit / cost * 100.0,
                    "week": week, "day_units": day_units,
                    "day_profit": day_units * profit,
                    "inventories": day_units / INVENTORY_UNITS,
                    "buy_orders": quick.get("sellOrders", 0),
                })
        if asks:
            ask = asks[0]["pricePerUnit"]
            profit = npc - ask
            if profit > 0:
                cheap = [lvl for lvl in asks if lvl["pricePerUnit"] < npc]
                units = sum(lvl["amount"] for lvl in cheap)
                sweep_cost = sum(lvl["amount"] * lvl["pricePerUnit"]
                                 for lvl in cheap)
                sweep_profit = units * npc - sweep_cost
                instant_rows.append({
                    "id": product_id, "name": name, "npc": npc, "cost": ask,
                    "profit": profit, "pct": profit / ask * 100.0,
                    "units": units, "sweep_cost": sweep_cost,
                    "sweep_profit": sweep_profit,
                    "capped": (len(cheap) == len(asks)
                               and quick.get("buyOrders", 0)
                               > sum(lvl.get("orders", 1) for lvl in asks)),
                    "week": quick.get("buyMovingWeek", 0),
                })
    order_rows.sort(key=lambda r: r["day_profit"], reverse=True)
    instant_rows.sort(key=lambda r: r["sweep_profit"], reverse=True)
    return order_rows, instant_rows


def print_report(bazaar, items_doc, args):
    products = sanitize_products(bazaar["products"])
    items = {item["id"]: item for item in items_doc.get("items", [])
             if isinstance(item, dict) and "id" in item}
    names = {item_id: clean_name(item.get("name", ""))
             for item_id, item in items.items() if item.get("name")}
    stamp = datetime.datetime.fromtimestamp(
        bazaar["lastUpdated"] / 1000.0, datetime.timezone.utc)
    both, ordered, crossed, one_sided = check_book_sides(products)

    print("# Bazaar flip scan")
    print()
    print("- Data timestamp (bazaar `lastUpdated`): %s UTC (%d)"
          % (stamp.strftime("%Y-%m-%d %H:%M:%S"), bazaar["lastUpdated"]))
    print("- Products: %d; with orders on both sides: %d; one side empty: %d"
          % (len(products), both, one_sided))
    if both and ordered >= 0.99 * both:
        verdict = ("so `buy_summary` = sell offers (asks) and `sell_summary` "
                   "= buy orders (bids)")
    else:
        verdict = ("CHECK FAILED: the side assumption is not supported by "
                   "this file, so do not trust the tables below")
    print("- Book-side check: lowest `buy_summary` price >= highest "
          "`sell_summary` price in %d of %d two-sided books (%d crossed), %s"
          % (ordered, both, crossed, verdict))
    print("- Parameters: tax %.3f%% on the sale, tick %.1f, capture share "
          "%.0f%%, min weekly volume %s units on each side, min %d orders on "
          "each side, max spread %.0f%%"
          % (args.tax, args.tick, args.capture_share * 100,
             num(args.min_weekly_volume), args.min_orders,
             args.max_spread_pct))
    print("- Formulas: buy_at = bid + tick; sell_at = ask - tick; "
          "profit/unit = sell_at x (1 - tax) - buy_at; net margin % = "
          "profit/unit / buy_at; spread % = (ask - bid) / ask; units/h = "
          "capture_share x min(sellMovingWeek, buyMovingWeek) / 168; "
          "coins/h = units/h x profit/unit; capital/h = units/h x buy_at")
    print("- Every units/h, coins/h, capital/h and per-day figure below is "
          "an ESTIMATE, not a measurement. Assumptions: you capture %.0f%% "
          "of the slower side's 7-day flow (the API has no fill data, so "
          "this share is a guess and the result is linear in it), spread "
          "evenly over 168 hours; both orders fill at the top-of-book "
          "prices of this one instant; order slots (14 to 28), the "
          "71,680-unit order cap and the daily order value limit are "
          "ignored; your own orders do not move the price"
          % (args.capture_share * 100))
    print("- Depth columns: units resting within 1%% of the top price; a "
          "trailing + means every price level the API returned is inside "
          "the band and more orders exist, so the real depth is larger. "
          "Orders B/S = count of buy orders / sell offers. Flag WIDE = "
          "spread over %.0f%% (ask more than double the bid; often a thin "
          "or manipulated book)" % SUSPICIOUS_SPREAD_PCT)
    print()

    all_rows = build_order_flips(products, names, args)
    good = [row for row in all_rows if passes_filters(row, args)]
    positive = [row for row in all_rows if row["profit_unit"] > 0]
    wide = [row for row in all_rows
            if row["spread_pct"] > SUSPICIOUS_SPREAD_PCT]
    print("## 1. Bazaar order flips")
    print()
    print("%d two-sided products; %d profitable after tax at top of book; "
          "%d pass all filters; %d have a spread over %.0f%% (flagged WIDE)."
          % (len(all_rows), len(positive), len(good), len(wide),
             SUSPICIOUS_SPREAD_PCT))
    print()

    by_coins = sorted(good, key=lambda r: r["coins_hour"], reverse=True)
    print("### 1a. Top %d by estimated coins/hour" % args.top)
    print()
    print("Est. coins/h is an estimate under the assumptions listed at the "
          "top (%.0f%% capture share, top-of-book prices, no slot or order "
          "limits). Rows flagged WIDE usually have a collapsed or "
          "manipulated side and rarely fill at the listed prices."
          % (args.capture_share * 100))
    print()
    print(flip_table(by_coins[:args.top]))
    print()

    by_margin = sorted(
        (row for row in good
         if row["spread_pct"] <= SUSPICIOUS_SPREAD_PCT
         and row["coins_hour"] >= args.roc_min_coins_hour),
        key=lambda r: r["margin_pct"], reverse=True)
    print("### 1b. Top %d by return on capital (net margin per round trip)"
          % args.top)
    print()
    print("Capital/h = units/h x buy_at, so coins/h divided by capital/h is "
          "the net margin: this ranks by profit per coin deployed per cycle. "
          "Only unflagged products (spread <= %.0f%%) estimated at %s "
          "coins/h or more are listed, so tiny or broken books do not fill "
          "the table. The Est. columns are the same estimates as in 1a."
          % (SUSPICIOUS_SPREAD_PCT, short(args.roc_min_coins_hour)))
    print()
    print(flip_table(by_margin[:args.top]))
    print()

    for budget in args.budget:
        ranked = budget_rows(good, budget)
        print("### 1c. Top %d for a budget of %s coins"
              % (args.budget_top, short(budget)))
        print()
        print("One product at a time, capital turning over once per hour: "
              "units/h = min(estimated units/h, floor(budget / buy_at)). "
              "Estimates under the same assumptions as 1a, plus the "
              "assumption that the whole budget completes one buy-and-sell "
              "round trip every hour.")
        print()
        print(flip_table(ranked[:args.budget_top], budget=budget))
        print()

    excluded = [row for row in all_rows
                if row["profit_unit"] > 0 and not passes_filters(row, args)
                and row["spread_pct"] > SUSPICIOUS_SPREAD_PCT]
    excluded.sort(key=lambda r: r["coins_hour"], reverse=True)
    print("### 1d. Excluded by the filters and flagged WIDE (top %d by "
          "raw estimated coins/hour, for manual review only)"
          % min(args.top, 15))
    print()
    print("These estimates are the least reliable in the report: the books "
          "are thin or one side is far from its usual price.")
    print()
    print(flip_table(excluded[:min(args.top, 15)]))
    print()

    order_rows, instant_rows = build_npc_flips(products, items, args)
    print("## 2. NPC flips (buy on the Bazaar, sell to an NPC)")
    print()
    print("No Bazaar tax applies because the sale is to an NPC. A daily NPC "
          "sell limit applies (assumed %s coins per day, --npc-daily-cap), so "
          "max units/day = cap / NPC price. NPC prices are the "
          "`npc_sell_price` field of the items resource; the script cannot "
          "check that an item is really sellable to an NPC in game."
          % short(args.npc_daily_cap))
    print()
    print("### 2a. Via buy order (cost = highest bid + tick): %d products"
          % len(order_rows))
    print()
    print("Estimates, assuming your buy orders at the top bid fill with "
          "the capture share of the 7-day insta-sell flow: "
          "est. units/day = min(cap / NPC price, capture share x weekly "
          "insta-sell volume / 7); est. profit/day = units/day x profit/unit. "
          "The cap is shared by everything you sell to NPCs in a day, so the "
          "rows are alternatives, not a sum. Inventories/day = units/day / "
          "%d (a full inventory of a 64-stacking item): cheap items need "
          "many trips." % INVENTORY_UNITS)
    print()
    headers = ["#", "Product", "NPC price", "Buy-order cost", "Profit/unit",
               "Profit %", "Wk insta-sell (supply)", "Buy orders",
               "Est. units/day", "Inventories/day", "Est. profit/day"]
    body = []
    for index, row in enumerate(order_rows[:args.top], 1):
        body.append([index, "%s (`%s`)" % (row["name"], row["id"]),
                     num(row["npc"]), num(row["cost"]), num(row["profit"], 2),
                     "%.2f" % row["pct"], short(row["week"]),
                     row["buy_orders"], num(row["day_units"]),
                     num(row["inventories"]), short(row["day_profit"])])
    print(table(headers, body))
    print()
    print("### 2b. Via instant buy (cost = lowest ask): %d products"
          % len(instant_rows))
    print()
    print("Sweepable units = units offered below the NPC price right now; "
          "sweep profit = sum of (NPC price - offer price) x units. A "
          "trailing + means every returned level is below the NPC price and "
          "more offers exist than the API shows.")
    print()
    headers = ["#", "Product", "NPC price", "Lowest ask", "Profit/unit",
               "Profit %", "Sweepable units", "Sweep cost", "Sweep profit",
               "Wk insta-buy"]
    body = []
    for index, row in enumerate(instant_rows[:args.top], 1):
        body.append([index, "%s (`%s`)" % (row["name"], row["id"]),
                     num(row["npc"]), num(row["cost"]), num(row["profit"], 2),
                     "%.2f" % row["pct"],
                     short(row["units"]) + ("+" if row["capped"] else ""),
                     short(row["sweep_cost"]), short(row["sweep_profit"]),
                     short(row["week"])])
    print(table(headers, body))
    if not instant_rows:
        print()
        print("No product can be instant-bought below its NPC sell price.")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Rank Hypixel SkyBlock Bazaar order flips and NPC flips "
                    "from the public API (markdown output).")
    parser.add_argument("--bazaar-file", help="saved bazaar JSON to read "
                        "instead of fetching " + BAZAAR_URL)
    parser.add_argument("--items-file", help="saved items JSON to read "
                        "instead of fetching " + ITEMS_URL)
    parser.add_argument("--tax", type=float, default=1.25,
                        help="sell-side tax in percent (default 1.25; 1.125 "
                             "or 1.0 with the Bazaar Flipper upgrade)")
    parser.add_argument("--budget", type=parse_budgets,
                        default=[5e6, 50e6, 500e6],
                        help="comma-separated bankrolls for the budget "
                             "tables, e.g. 5m,50m,500m (default)")
    parser.add_argument("--capture-share", type=float, default=0.10,
                        help="share of the slower side's flow you expect to "
                             "capture, 0-1 (default 0.10)")
    parser.add_argument("--min-weekly-volume", type=float, default=10000,
                        help="minimum 7-day volume in units on each side "
                             "(default 10000)")
    parser.add_argument("--min-orders", type=int, default=5,
                        help="minimum number of orders on each side "
                             "(default 5)")
    parser.add_argument("--max-spread-pct", type=float, default=75.0,
                        help="drop products whose spread (ask-bid)/ask "
                             "exceeds this percent (default 75)")
    parser.add_argument("--roc-min-coins-hour", type=parse_coins,
                        default=500e3,
                        help="coins/hour floor for the return-on-capital "
                             "table (default 500k)")
    parser.add_argument("--tick", type=float, default=0.1,
                        help="price step used to outbid/undercut the top "
                             "order (default 0.1)")
    parser.add_argument("--npc-daily-cap", type=parse_coins, default=500e6,
                        help="daily NPC sell limit in coins (default 500m)")
    parser.add_argument("--top", type=int, default=30,
                        help="rows in the main tables (default 30)")
    parser.add_argument("--budget-top", type=int, default=15,
                        help="rows in each budget table (default 15)")
    args = parser.parse_args(argv)
    if not 0 < args.capture_share <= 1:
        parser.error("--capture-share must be in (0, 1]")
    if not 0 <= args.tax < 100:
        parser.error("--tax is a percentage, e.g. 1.25")
    if args.tick < 0:
        parser.error("--tick must be 0 or more")
    if args.top < 1 or args.budget_top < 1:
        parser.error("--top and --budget-top must be 1 or more")
    if args.npc_daily_cap <= 0:
        parser.error("--npc-daily-cap must be more than 0")

    bazaar = load_json(args.bazaar_file, BAZAAR_URL)
    items_doc = load_json(args.items_file, ITEMS_URL)
    if (not isinstance(bazaar, dict) or not bazaar.get("success", True)
            or not isinstance(bazaar.get("products"), dict)
            or "lastUpdated" not in bazaar):
        raise SystemExit("bazaar response has no products or timestamp")
    if (not isinstance(items_doc, dict) or not items_doc.get("success", True)
            or not isinstance(items_doc.get("items"), list)):
        raise SystemExit("items response has no item list (needed for names "
                         "and NPC sell prices)")
    print_report(bazaar, items_doc, args)
    return 0


if __name__ == "__main__":
    sys.exit(main())
