#!/usr/bin/env bash
# Daily incremental re-scrape of Pokemon Auto Chess final boards (cron-style; safe to rerun, resumable).
#
#   PAC_DATA=~/.capy/work/p9 scripts/pac-daily-scrape.sh
#   crontab:  17 9 * * *  cd /workspace/pokemon && PAC_DATA=$HOME/.capy/work/p9 scripts/pac-daily-scrape.sh >> $HOME/.capy/work/p9/daily.log 2>&1
#
# Layout under $PAC_DATA:
#   raw/                    cached API pages (leaderboards per day, player search per ISO week, history per run)
#   auth/session.json       optional Firebase session read from a logged-in browser (mode 0600, never committed);
#                           without it the run uses only the public leaderboards
#   scraped-latest.json     merged RANKED boards so far (`version` v6.11.2, v7 for the 11-29 beta, or v7.0.1 from 2026-12-06T09:00Z); each run writes
#                           scraped-YYYYMMDD.json and repoints this link
#
# Public mode (no login): set PAC_ACCOUNTS to a JSON list of [{"id": uid}] to crawl alongside the public leaderboards;
# with PAC_ACCOUNTS set, discovery is skipped even if a session file exists.
#
# Steps: refresh account discovery once per ISO week (logged-in /players prefix search), then fetch every
# account's history live back to its newest known game, merge and dedupe by recordId. The holdout fixtures
# are never written here; build-leaderboard-datasets.py does the holdout/training split.
set -euo pipefail
cd "$(dirname "$0")/.."
data=${PAC_DATA:?set PAC_DATA}
min_elo=${PAC_MIN_ACCOUNT_ELO:-1100}
day=$(date -u +%Y%m%d)
week=$(date -u +%G-W%V)
accounts=()
if [[ -n ${PAC_ACCOUNTS:-} ]]; then
  accounts=(--accounts "$PAC_ACCOUNTS" --min-account-elo 0)
elif [[ -f $data/auth/session.json ]]; then
  if python3 full-match/discover-players.py --session "$data/auth/session.json" --cache "$data/raw/discover-$week" \
      --output "$data/accounts-$week.json" --max-requests "${PAC_DISCOVER_MAX:-12000}"; then
    accounts=(--accounts "$data/accounts-$week.json" --min-account-elo "$min_elo")
  else
    echo "discovery failed (login expired?); continuing with public leaderboards" >&2
    [[ -f $data/accounts-latest.json ]] && accounts=(--accounts "$data/accounts-latest.json" --min-account-elo "$min_elo")
  fi
  [[ -f $data/accounts-$week.json ]] && ln -sfn "accounts-$week.json" "$data/accounts-latest.json"
fi
prev=()
[[ -e $data/scraped-latest.json ]] && prev=(--incremental "$data/scraped-latest.json")
python3 full-match/scrape-game-history.py --cache "$data/raw" --output "$data/scraped-$day.json" --game-mode "${PAC_GAME_MODE:-RANKED}" \
  --days 3650 --pages 2000 --rate "${PAC_RATE:-4}" --workers 4 "${accounts[@]}" "${prev[@]}"
ln -sfn "scraped-$day.json" "$data/scraped-latest.json"
python3 - "$data/scraped-latest.json" <<'EOF'
import json, sys, collections
rows = json.load(open(sys.argv[1]))
band = lambda e: "<1100" if e < 1100 else ("1300+" if e >= 1300 else f"{e // 100 * 100}-{e // 100 * 100 + 99}")
c = collections.Counter((r.get("version"), band(r["elo"])) for r in rows)
print(json.dumps({"boards": len(rows), "byVersionEloBand": {f"{v} {b}": n for (v, b), n in sorted(c.items())}}))
EOF
