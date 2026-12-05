#!/usr/bin/env python3
"""Discover Pokemon Auto Chess accounts through the logged-in player search, for scrape-game-history.py --accounts.

`/players?name=<prefix>` (upstream app/app.config.ts) needs a Firebase ID token and returns at most 100 accounts
whose display name starts with the prefix (case-insensitive), highest level first, with uid, elo and level. The
search walks prefixes breadth-first and only extends a prefix that came back full (100 rows) and still had accounts
at or above --min-level, since only those can hide more high-level, high-Elo players.

The session comes from a JSON file kept outside the repo and the drive ({apiKey, idToken, refreshToken, exp}); the
script refreshes the ID token through Google's securetoken endpoint when it is about to expire and writes it back
to the same file. It never logs tokens. Responses are cached per prefix under --cache, so runs resume.

    python3 full-match/discover-players.py --session ~/.capy/work/p9/auth/session.json --cache ~/.capy/work/p9/raw \
        --output ~/.capy/work/p9/accounts.json
"""
import argparse
import json
import string
import time
from collections import deque
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import Request, urlopen

SITE = "https://www.pokemon-auto-chess.com"
AGENT = "pac-research-client (polite scraper; contact via github ryanbrwr/pokemon)"
ALPHABET = string.ascii_lowercase + string.digits + "_-. "


class Session:
    def __init__(self, path: Path):
        self.path = path
        self.s = json.loads(path.read_text())

    def token(self):
        if self.s["exp"] / 1000 - time.time() < 300:
            body = f"grant_type=refresh_token&refresh_token={quote(self.s['refreshToken'])}".encode()
            req = Request(f"https://securetoken.googleapis.com/v1/token?key={self.s['apiKey']}", data=body,
                          headers={"Content-Type": "application/x-www-form-urlencoded"})
            with urlopen(req, timeout=30) as r:
                d = json.load(r)
            self.s.update(idToken=d["id_token"], refreshToken=d["refresh_token"], exp=(time.time() + int(d["expires_in"])) * 1000)
            self.path.write_text(json.dumps(self.s))
            self.path.chmod(0o600)
        return self.s["idToken"]


def search(prefix, session, cache: Path, gap):
    f = cache / "players" / (prefix.encode().hex() + ".json")
    if f.exists():
        return json.loads(f.read_text())
    for attempt in range(5):
        time.sleep(gap)
        try:
            req = Request(f"{SITE}/players?name={quote(prefix)}",
                          headers={"User-Agent": AGENT, "Authorization": f"Bearer {session.token()}"})
            with urlopen(req, timeout=30) as r:
                rows = json.load(r)
            break
        except HTTPError as e:
            if e.code == 401 and attempt < 4:
                session.s["exp"] = 0
                continue
            if e.code in (401, 403):
                raise SystemExit(f"/players needs a fresh login ({e.code}); stopping")
            if attempt == 4:
                raise
            time.sleep(2 ** (attempt + 1))
    rows = [{k: r.get(k) for k in ("id", "elo", "level")} for r in rows]
    f.parent.mkdir(parents=True, exist_ok=True)
    f.write_text(json.dumps(rows))
    return rows


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--session", type=Path, required=True)
    ap.add_argument("--cache", type=Path, required=True)
    ap.add_argument("--output", type=Path, required=True)
    ap.add_argument("--min-level", type=int, default=30, help="only extend prefixes whose page still has accounts at this level")
    ap.add_argument("--max-requests", type=int, default=8000)
    ap.add_argument("--rate", type=float, default=2.0, help="requests per second")
    args = ap.parse_args()
    session = Session(args.session)
    accounts, queue, done = {}, deque(ALPHABET.strip()), 0
    while queue and done < args.max_requests:
        prefix = queue.popleft()
        rows = search(prefix, session, args.cache, 1 / args.rate)
        done += 1
        for r in rows:
            accounts[r["id"]] = r
        if len(rows) == 100 and max(r["level"] or 0 for r in rows) >= args.min_level and len(prefix) < 6:
            queue.extend(prefix + c for c in ALPHABET if not (c == " " and prefix.endswith(" ")))
        if done % 200 == 0:
            n13 = sum((a["elo"] or 0) >= 1300 for a in accounts.values())
            print(f"{done} queries, queue {len(queue)}, accounts {len(accounts)}, elo>=1300 {n13}", flush=True)
    out = sorted(accounts.values(), key=lambda a: -(a["elo"] or 0))
    args.output.write_text(json.dumps(out))
    bands = {b: sum(b <= (a["elo"] or 0) < b + 100 for a in out) for b in range(1000, 1600, 100)}
    print(json.dumps({"queries": done, "queueLeft": len(queue), "accounts": len(out), "byEloBand": bands,
                      "elo1300plus": sum((a["elo"] or 0) >= 1300 for a in out)}))


if __name__ == "__main__":
    main()
