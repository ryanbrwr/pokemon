#!/usr/bin/env python3
"""Fetch final boards of highly rated players from the public Pokemon Auto Chess game history.

Benchmark only: these boards are a test set. Keep them out of training and model selection.

Reads the public Elo and level leaderboards, then each listed account's ranked history, and keeps every
ranked game whose recorded rating is at least --min-elo. Each record keeps its rating, finishing place,
time and final units with items. Account identifiers, names and avatars are not kept; a record is
identified by a hash of its content. Positions and the stage the player was eliminated at are not in the
public data.

    python3 full-match/fetch-elite-boards.py --min-elo 1450 --pages 40
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from hashlib import sha256
import json
from pathlib import Path
from time import sleep
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
SITE = "https://www.pokemon-auto-chess.com"
AGENT = "pac-research-client"


def get(path, tries=4):
    for attempt in range(tries):
        try:
            with urlopen(Request(SITE + path, headers={"User-Agent": AGENT}), timeout=30) as response:
                return json.load(response)
        except Exception:
            if attempt == tries - 1:
                raise
            sleep(2 ** attempt)


def history(account, pages, since):
    rows = []
    for page in range(1, pages + 1):
        batch = get(f"/game-history/{account}?gameMode=RANKED&page={page}")
        if not batch:
            break
        rows.extend(batch)
        if min(row["time"] for row in batch) < since:
            break
        sleep(.2)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--min-elo", type=int, default=1450)
    parser.add_argument("--pages", type=int, default=40, help="History pages (10 games each) per account.")
    parser.add_argument("--days", type=int, default=365)
    parser.add_argument("--output", default=str(ROOT / "full-match/benchmark/public-elite-boards.json"))
    args = parser.parse_args()
    accounts = []
    for board in ("elo", "level"):
        for row in get(f"/leaderboards/{board}"):
            if row["id"] not in accounts:
                accounts.append(row["id"])
    now = datetime.now(timezone.utc)
    since = (now.timestamp() - args.days * 86400) * 1000
    with ThreadPoolExecutor(max_workers=6) as pool:
        histories = list(pool.map(lambda account: history(account, args.pages, since), accounts))
    records, seen, scanned = [], set(), 0
    for rows in histories:
        for row in rows:
            scanned += 1
            if row.get("gameMode") != "RANKED" or row["time"] < since or row.get("elo", 0) < args.min_elo:
                continue
            units = [{"name": unit["name"], "items": unit.get("items", [])} for unit in row["pokemons"]]
            key = json.dumps([row["time"], row["elo"], row["rank"], sorted((u["name"], sorted(u["items"])) for u in units)])
            digest = sha256(key.encode()).hexdigest()[:20]
            if digest in seen:
                continue
            seen.add(digest)
            records.append({"recordId": f"public-ranked-{digest}", "elo": row["elo"], "place": row["rank"],
                            "timeUtc": datetime.fromtimestamp(row["time"] / 1000, timezone.utc).isoformat(), "units": units})
    records.sort(key=lambda record: record["timeUtc"])
    Path(args.output).write_text(json.dumps(records, indent=1) + "\n")
    provenance = {"purpose": "Frozen benchmark only. Keep out of training and model selection.", "fetchedAtUtc": now.isoformat(),
                  "publicSource": SITE, "leaderboards": ["/leaderboards/elo", "/leaderboards/level"],
                  "history": "/game-history/{publicLeaderboardAccountId}?gameMode=RANKED&page={page}",
                  "queryAccounts": len(accounts), "maximumPagesPerAccount": args.pages, "days": args.days,
                  "historyRecordsScanned": scanned, "minimumRecordedRating": args.min_elo, "boards": len(records),
                  "fixtureSha256": sha256(Path(args.output).read_bytes()).hexdigest(),
                  "limitations": "Positions and elimination stage are absent. No account identifiers, names or avatars are kept."}
    Path(args.output).with_suffix(".provenance.json").write_text(json.dumps(provenance, indent=1) + "\n")
    print(json.dumps({k: provenance[k] for k in ("queryAccounts", "historyRecordsScanned", "boards")}))


if __name__ == "__main__":
    main()
