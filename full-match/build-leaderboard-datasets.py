#!/usr/bin/env python3
"""Split scraped leaderboard boards (scrape-game-history.py output) into a fresh holdout and a training set.

Holdout: the most recent sim-compatible ranked boards at or after --cutoff, every placement, capped at --holdout
boards (newest first). The cutoff must be later than every board in the existing fixtures, so no holdout board can
share a game with anything we trained on before; boards are also content-deduped (unit names plus item multisets,
the same key as sim-rs holdout_guard.rs) against every fixture under full-match/benchmark.
Training: everything else, minus any board whose content matches any holdout board (old or new).

    python3 full-match/build-leaderboard-datasets.py --scraped ~/.capy/work/p9/scraped.json --out-dir ~/.capy/work/p9/data
"""
import argparse
from datetime import datetime, timezone
from hashlib import sha256
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BENCH = ROOT / "full-match/benchmark"
OLD_HOLDOUTS = ["recorded-ranked-winners-256.json", "holdout-public-elite-2026-11-23.json"]


def key(row):
    return tuple(sorted((u["name"].upper(), tuple(sorted(i.upper() for i in u.get("items", [])))) for u in row["units"]))


def fixture_rows():
    for path in sorted(BENCH.glob("*.json")):
        try:
            data = json.loads(path.read_text())
        except Exception:
            continue
        if isinstance(data, list) and data and isinstance(data[0], dict) and "units" in data[0]:
            rows = [r for r in data if all(isinstance(u, dict) and "name" in u for u in r.get("units", []))]
            if rows:
                yield path.name, rows


def sim_names():
    import re
    src = (ROOT / "sim-rs/src/enums.rs").read_text().split("\n")

    def names(enum):
        out, i = set(), 0
        while not src[i].startswith(f"impl {enum} "):
            i += 1
        while "pub fn parse" not in src[i]:
            i += 1
        while True:
            i += 1
            m = re.match(r'\s*"([A-Z0-9_]+)" => Some\(%s::' % enum, src[i])
            if m:
                out.add(m.group(1))
            elif "_ => None" in src[i] or src[i].strip() == "}":
                return out

    return names("Pkm"), names("Item")


def strip(row):
    return {k: row[k] for k in ("recordId", "elo", "place", "timeUtc", "units", "unholdableItems", "gameMode", "account") if k in row}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--scraped", type=Path, nargs="+", required=True)
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--cutoff", default=None, help="ISO time; default: newest fixture board time")
    ap.add_argument("--holdout", type=int, default=1000)
    ap.add_argument("--holdout-min-elo", type=int, default=1200)
    ap.add_argument("--name", default=None)
    ap.add_argument("--fixed-holdout", type=Path, default=None, help="keep this existing holdout file instead of picking a new one")
    ap.add_argument("--version", default="v6.11.2", help="only boards of this game version (sim-compatible)")
    ap.add_argument("--mode", default="RANKED", help="only boards of this game mode, for holdout and training alike")
    args = ap.parse_args()

    pkm, items = sim_names()
    fixtures = dict(fixture_rows())
    newest = max(r.get("timeUtc", "") for rows in fixtures.values() for r in rows)
    cutoff = args.cutoff or newest
    if cutoff < newest:
        raise SystemExit(f"cutoff {cutoff} is before the newest fixture board {newest}")
    fixture_keys = {key(r) for rows in fixtures.values() for r in rows}
    old_holdout_keys = {key(r) for n in OLD_HOLDOUTS for r in fixtures[n]}

    rows, seen = [], set()
    for path in args.scraped:
        for r in json.loads(path.read_text()):
            if r["recordId"] in seen:
                continue
            seen.add(r["recordId"])
            r.setdefault("gameMode", "RANKED")
            if r.get("version", "v6.11.2") != args.version or r["gameMode"] != args.mode:
                continue
            rows.append(r)
    ok = lambda r: 5 <= len(r["units"]) <= 10 and all(u["name"] in pkm and all(i in items for i in u["items"]) for u in r["units"])
    compatible = [r for r in rows if ok(r)]

    if args.fixed_holdout:
        holdout = json.loads(args.fixed_holdout.read_text())
        cand = []
    else:
        cand = [r for r in compatible if r["timeUtc"] > cutoff and r["elo"] >= args.holdout_min_elo and key(r) not in fixture_keys]
        holdout = []
    cand.sort(key=lambda r: r["timeUtc"], reverse=True)
    hkeys = {key(r) for r in holdout}
    for r in cand:
        if len(holdout) >= args.holdout:
            break
        if key(r) in hkeys:
            continue
        hkeys.add(key(r))
        holdout.append(strip(r))
    holdout.sort(key=lambda r: r["timeUtc"])
    all_holdout = hkeys | old_holdout_keys
    hold_ids = {r["recordId"] for r in holdout}
    train, tkeys, dropped = [], set(), 0
    for r in compatible:
        if r["recordId"] in hold_ids:
            continue
        if key(r) in all_holdout:
            dropped += 1
            continue
        if key(r) in tkeys:
            continue
        tkeys.add(key(r))
        train.append(strip(r))
    train.sort(key=lambda r: r["timeUtc"])

    args.out_dir.mkdir(parents=True, exist_ok=True)
    name = args.name or (args.fixed_holdout.stem if args.fixed_holdout else f"holdout-leaderboard-{holdout[0]['timeUtc'][:10]}")
    files = {f"{name}.json": holdout, f"{name}-top4.json": [r for r in holdout if r["place"] <= 4],
             "train-leaderboard.json": train, "train-leaderboard-top4.json": [r for r in train if r["place"] <= 4]}
    for fname, data in files.items():
        (args.out_dir / fname).write_text(json.dumps(data, indent=0) + "\n")
    count = lambda rs: {"boards": len(rs), "byPlace": {p: sum(r["place"] == p for r in rs) for p in range(1, 9)},
                        "elo": [min((r["elo"] for r in rs), default=0), max((r["elo"] for r in rs), default=0)],
                        "time": [rs[0]["timeUtc"] if rs else None, rs[-1]["timeUtc"] if rs else None],
                        "accounts": len({r.get("account") for r in rs})}
    summary = {"builtAtUtc": datetime.now(timezone.utc).isoformat(), "scraped": len(rows), "simCompatible": len(compatible),
               "cutoffUtc": cutoff, "holdoutMinElo": args.holdout_min_elo, "newestFixtureBoardUtc": newest, "holdout": count(holdout), "train": count(train),
               "trainDroppedAsHoldoutDuplicates": dropped,
               "sha256": {f: sha256((args.out_dir / f).read_bytes()).hexdigest() for f in files}}
    (args.out_dir / "datasets.summary.json").write_text(json.dumps(summary, indent=1) + "\n")
    print(json.dumps(summary, indent=1))


if __name__ == "__main__":
    main()
