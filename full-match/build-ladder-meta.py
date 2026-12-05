#!/usr/bin/env python3
"""Rebuild full-match/benchmark/ladder-meta.json (the human_meta unit/item prior) from RANKED boards only.

The site's /meta/items and /meta/pokemons aggregate every Elo-eligible game (RANKED, CLASSIC, CUSTOM_LOBBY, SCRIBBLE,
TOURNAMENT; see keldaanCommunity/pokemonAutoChessMetaReport src/data_loader.py, which reads detailledstatisticv2 with no
game-mode filter), so the prior is rebuilt here from scraped RANKED boards with the same per-unit statistics: appearance
count, mean placement, mean items held and the most-held items; per item (held or unholdable), count and mean placement of the boards that have it.

    python3 full-match/build-ladder-meta.py --boards train-leaderboard.json --out full-match/benchmark/ladder-meta.json
"""
import argparse
from collections import Counter, defaultdict
from datetime import datetime, timezone
import json
from pathlib import Path


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--boards", type=Path, required=True, help="training boards (build-leaderboard-datasets.py output)")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--min-elo", type=int, default=1150, help="LOVE_BALL and above, the tiers the old fixture used")
    ap.add_argument("--top-items", type=int, default=4)
    ap.add_argument("--min-unit-count", type=int, default=30, help="drop rarer units (the old fixture's floor was 60 on about twice the boards)")
    ap.add_argument("--min-item-count", type=int, default=40, help="drop rarer items")
    args = ap.parse_args()

    rows = json.loads(args.boards.read_text())
    modes = Counter(r.get("gameMode") for r in rows)
    if set(modes) != {"RANKED"}:
        raise SystemExit(f"non-ranked boards in {args.boards}: {dict(modes)}")
    rows = [r for r in rows if r["elo"] >= args.min_elo]
    units = defaultdict(lambda: {"count": 0, "rank": 0.0, "items": 0, "held": Counter()})
    items = defaultdict(lambda: {"count": 0, "rank": 0.0})
    for r in rows:
        for it in r.get("unholdableItems", []):
            items[it]["count"] += 1
            items[it]["rank"] += r["place"]
        for u in r["units"]:
            s = units[u["name"]]
            s["count"] += 1
            s["rank"] += r["place"]
            s["items"] += len(u["items"])
            for it in u["items"]:
                s["held"][it] += 1
                items[it]["count"] += 1
                items[it]["rank"] += r["place"]
    out = {
        "source": f"RANKED boards only: {args.boards.name}, {len(rows)} boards with Elo >= {args.min_elo}, built "
                  f"{datetime.now(timezone.utc).date()} by full-match/build-ladder-meta.py",
        "items": {k: {"count": v["count"], "rank": round(v["rank"] / v["count"], 3)} for k, v in sorted(items.items()) if v["count"] >= args.min_item_count},
        "pokemons": {k: {"count": v["count"], "rank": round(v["rank"] / v["count"], 3), "itemCount": round(v["items"] / v["count"], 3),
                         "items": [it for it, _ in v["held"].most_common(args.top_items)]} for k, v in sorted(units.items())
                     if v["count"] >= args.min_unit_count},
    }
    args.out.write_text(json.dumps(out, indent=1) + "\n")
    print(json.dumps({"boards": len(rows), "units": len(out["pokemons"]), "items": len(out["items"])}))


if __name__ == "__main__":
    main()
