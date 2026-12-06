#!/usr/bin/env python3
"""Scrape every-placement ranked final boards from the public Pokemon Auto Chess game history.

Same public endpoints as fetch-elite-boards.py (no login needed):
  /leaderboards/{elo,level,event}          top 100 accounts each
  /game-history/{uid}?gameMode=RANKED&page=N   10 games per page, newest first
Upstream: app/app.config.ts `app.get("/game-history/:playerUid")` returns DetailledStatistic rows
(time, rank, elo, pokemons[{name, avatar, items}], gameMode, unholdableItems). There is no lobby id,
no positions, no stars field and no version field; stars and synergies are derived from unit names
by the sim's unit table downstream, and the game version from the timestamp.

Raw pages are cached under --cache so reruns only fetch what is missing. The output keeps the
existing record format (recordId content hash, elo, place, timeUtc, units[{name, items}]) plus
unholdableItems, the leaderboards the source account came from and a salted account hash used only
for clustering and player-disjoint splits. No uid, name or avatar is written.

    python3 full-match/scrape-game-history.py --cache ~/.capy/work/p9/raw --output ~/.capy/work/p9/scraped.json
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from hashlib import sha256
import json
from pathlib import Path
import threading
from time import monotonic, sleep
from urllib.error import HTTPError
from urllib.request import Request, urlopen

SITE = "https://www.pokemon-auto-chess.com"
AGENT = "pac-research-client (polite scraper; contact via github ryanbrwr/pokemon)"
V7_LAUNCH_MS = 1795977000000  # 2026-11-29T18:30Z: last v6.11.2 ranked game 17:57, first v7-beta game 18:44
V701_MS = 1796547600000  # 2026-12-06T09:00Z: v7.0.1 (upstream 1afd1890, ranked re-enabled) after its 08:59 version bump; first ranked game 10:56


def version(time_ms):
    return "v6.11.2" if time_ms < V7_LAUNCH_MS else ("v7" if time_ms < V701_MS else "v7.0.1")


class Pacer:
    def __init__(self, per_second):
        self.gap, self.next, self.lock = 1 / per_second, monotonic(), threading.Lock()

    def wait(self):
        with self.lock:
            now = monotonic()
            delay = max(0.0, self.next - now)
            self.next = max(now, self.next) + self.gap
        sleep(delay)


def fetch(path, pacer, tries=5):
    for attempt in range(tries):
        pacer.wait()
        try:
            with urlopen(Request(SITE + path, headers={"User-Agent": AGENT}), timeout=30) as response:
                return json.load(response)
        except HTTPError as error:
            if error.code in (401, 403):
                raise SystemExit(f"{path} needs auth ({error.code}); stopping")
            if attempt == tries - 1:
                raise
        except Exception:
            if attempt == tries - 1:
                raise
        sleep(2 ** (attempt + 1))


def cached(cache, name, path, pacer, fresh=False):
    file = cache / name
    if file.exists() and not fresh:
        return json.loads(file.read_text())
    data = fetch(path, pacer)
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text(json.dumps(data))
    return data


def account_hash(uid, salt):
    return sha256(f"{salt}:{uid}".encode()).hexdigest()[:12]


def record_id(row, units):
    key = json.dumps([row["time"], row["elo"], row["rank"], sorted((u["name"], sorted(u["items"])) for u in units)])
    return "public-ranked-" + sha256(key.encode()).hexdigest()[:20]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--boards", default="elo,level,event")
    parser.add_argument("--accounts", type=Path, help="extra accounts (discover-players.py output: [{id, elo, level}])")
    parser.add_argument("--min-account-elo", type=int, default=0, help="only crawl --accounts entries at or above this Elo")
    parser.add_argument("--pages", type=int, default=40, help="max history pages (10 games) per account")
    parser.add_argument("--days", type=int, default=90, help="stop paging an account past this age")
    parser.add_argument("--rate", type=float, default=4.0, help="requests per second, all workers together")
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument("--salt", default="poke9")
    parser.add_argument("--game-mode", default="RANKED", help="RANKED, or ALL for every mode (QUICKPLAY, CUSTOM_LOBBY, ...)")
    parser.add_argument("--incremental", type=Path, help="previous output: fetch live pages per account only back to its newest known game, then merge (rows of other modes are dropped unless --game-mode ALL)")
    args = parser.parse_args()
    pacer = Pacer(args.rate)
    now = datetime.now(timezone.utc)
    since = (now.timestamp() - args.days * 86400) * 1000
    stamp = now.strftime("%Y%m%d")

    sources = {}
    for board in args.boards.split(","):
        rows = cached(args.cache, f"leaderboards/{board}-{stamp}.json", f"/leaderboards/{board}", pacer)
        for row in rows:
            entry = sources.setdefault(row["id"], {"boards": [], "leaderboardElo": None})
            entry["boards"].append(f"{board}:{row['rank']}")
            if board == "elo":
                entry["leaderboardElo"] = row["value"]
    if args.accounts:
        for row in json.loads(args.accounts.read_text()):
            if (row.get("elo") or 0) >= args.min_account_elo:
                entry = sources.setdefault(row["id"], {"boards": [], "leaderboardElo": None})
                entry["boards"].append("search")
    print(f"accounts {len(sources)}", flush=True)

    stats = {"requests": 0, "pages": 0, "failed": 0}
    allmodes = args.game_mode == "ALL"
    hdir = "history-all" if allmodes else "history"
    previous, newest = [], {}
    if args.incremental:
        previous = [r for r in json.loads(args.incremental.read_text()) if allmodes or r.get("gameMode", "RANKED") == args.game_mode]
        for r in previous:
            t = datetime.fromisoformat(r["timeUtc"]).timestamp() * 1000
            newest[r["account"]] = max(newest.get(r["account"], 0), t)
        hdir = f"{hdir}-{now.strftime('%Y%m%dT%H')}"
    query = "" if allmodes else f"gameMode={args.game_mode}&"

    def history(uid):
        rows = []
        known = newest.get(account_hash(uid, args.salt))
        for page in range(1, args.pages + 1):
            try:
                batch = cached(args.cache, f"{hdir}/{uid}/{page}.json", f"/game-history/{uid}?{query}page={page}", pacer,
                               fresh=page == 1 and not (args.cache / f"{hdir}/{uid}/.done-{stamp}").exists())
            except SystemExit:
                raise
            except Exception:
                stats["failed"] += 1
                break
            stats["pages"] += 1
            if not batch:
                break
            rows.extend(batch)
            if min(r["time"] for r in batch) < since or len(batch) < 10:
                break
            if known is not None and min(r["time"] for r in batch) <= known:
                break
        (args.cache / f"{hdir}/{uid}").mkdir(parents=True, exist_ok=True)
        (args.cache / f"{hdir}/{uid}/.done-{stamp}").touch()
        return uid, rows

    records, seen, scanned = list(previous), {r["recordId"]: r for r in previous}, 0
    for r in previous:
        r["version"] = version(datetime.fromisoformat(r["timeUtc"]).timestamp() * 1000)
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        for n, (uid, rows) in enumerate(pool.map(history, list(sources)), 1):
            if n % 20 == 0:
                print(f"{n}/{len(sources)} accounts, {stats['pages']} pages, {len(records)} boards", flush=True)
            for row in rows:
                scanned += 1
                if (not allmodes and row.get("gameMode") != args.game_mode) or row["time"] < since:
                    continue
                units = [{"name": u["name"], "items": u.get("items", [])} for u in row["pokemons"]]
                rid = record_id(row, units)
                if rid in seen:
                    seen[rid]["sourceCount"] += 1
                    continue
                rec = {"recordId": rid, "elo": row["elo"], "place": row["rank"],
                       "timeUtc": datetime.fromtimestamp(row["time"] / 1000, timezone.utc).isoformat(), "units": units,
                       "gameMode": row.get("gameMode"), "version": version(row["time"]), "unholdableItems": row.get("unholdableItems", []), "account": account_hash(uid, args.salt),
                       "leaderboards": sources[uid]["boards"], "sourceCount": 1}
                seen[rid] = rec
                records.append(rec)
    records.sort(key=lambda r: r["timeUtc"])
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(records) + "\n")
    summary = {"fetchedAtUtc": now.isoformat(), "previousBoards": len(previous), "newBoards": len(records) - len(previous), "publicSource": SITE, "accounts": len(sources), "days": args.days,
               "maxPagesPerAccount": args.pages, "historyPages": stats["pages"], "failedAccounts": stats["failed"],
               "historyRecordsScanned": scanned, "boards": len(records),
               "byPlace": {p: sum(r["place"] == p for r in records) for p in range(1, 9)},
               "elo1300plus": sum(r["elo"] >= 1300 for r in records),
               "byVersion": {v: sum(r["version"] == v for r in records) for v in ("v6.11.2", "v7", "v7.0.1")},
               "byMode": {m: sum(r.get("gameMode") == m for r in records) for m in sorted({str(r.get("gameMode")) for r in records})},
               "sha256": sha256(args.output.read_bytes()).hexdigest()}
    args.output.with_suffix(".summary.json").write_text(json.dumps(summary, indent=1) + "\n")
    print(json.dumps(summary))


if __name__ == "__main__":
    main()
