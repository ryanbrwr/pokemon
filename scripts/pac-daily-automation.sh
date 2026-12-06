#!/usr/bin/env bash
# One daily public re-scrape run against a drive-held state directory (no credentials). Prints one summary line.
#
#   PAC_STATE=~/.capy/drive/project-pokemon/pac-scrape scripts/pac-daily-automation.sh
#
# PAC_STATE holds scraped-latest.json.gz (merged RANKED boards, version-tagged) and accounts.json ([{id}]).
# Only RANKED games are kept (crew rule): rows of any other mode in the previous state are dropped on the next run.
# The run works in ~/.capy/work/pac-daily, then writes back: scraped-latest.json.gz, v7-ranked-boards.json.gz,
# train-leaderboard.json(.gz) and train-leaderboard-top4.json(.gz) rebuilt against the fixed holdout
# (full-match/benchmark/holdout-leaderboard-2026-11-26.json, never changed here), counts.json and last-run.json.
set -euo pipefail
cd "$(dirname "$0")/.."
state=${PAC_STATE:?set PAC_STATE}
work=${PAC_WORK:-$HOME/.capy/work/pac-daily}
day=$(date -u +%Y%m%d)
mkdir -p "$work"
[[ -f $state/scraped-latest.json.gz && -f $state/accounts.json ]] || { echo "missing state in $state" >&2; exit 1; }
zcat "$state/scraped-latest.json.gz" > "$work/scraped-prev.json"
ln -sfn scraped-prev.json "$work/scraped-latest.json"
PAC_DATA=$work PAC_ACCOUNTS=$state/accounts.json scripts/pac-daily-scrape.sh > "$work/run-$day.log" 2>&1 || { tail -20 "$work/run-$day.log" >&2; exit 1; }
python3 full-match/build-leaderboard-datasets.py --scraped "$work/scraped-latest.json" --out-dir "$work/data" \
  --fixed-holdout full-match/benchmark/holdout-leaderboard-2026-11-26.json > "$work/build-$day.log"
cmp -s "$work/data/holdout-leaderboard-2026-11-26.json" full-match/benchmark/holdout-leaderboard-2026-11-26.json \
  || { echo "holdout changed during rebuild; refusing to publish" >&2; exit 1; }
python3 - "$work" "$state" "$day" <<'EOF'
import collections, gzip, json, sys
from pathlib import Path
work, state, day = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
rows = json.loads((work / "scraped-latest.json").read_text())
prev = json.loads((work / "scraped-prev.json").read_text())
band = lambda e: "<1100" if e < 1100 else ("1300+" if e >= 1300 else f"{e // 100 * 100}-{e // 100 * 100 + 99}")
assert all(r.get("gameMode") == "RANKED" for r in rows), "non-ranked board in the scrape"
c = collections.Counter((r.get("version"), band(r["elo"])) for r in rows)
counts = {"day": day, "boards": len(rows), "new": len(rows) - len({r["recordId"] for r in prev if r.get("gameMode") == "RANKED"}),
          "byVersion": dict(collections.Counter(r.get("version") for r in rows)),
          "byVersionEloBand": {f"{v} {b}": n for (v, b), n in sorted(c.items())},
          "train": json.loads((work / "data/datasets.summary.json").read_text())["train"]["boards"]}
def put(name, data):
    with gzip.open(state / name, "wt") as f:
        f.write(data)
put("scraped-latest.json.gz", json.dumps(rows))
put("v7-ranked-boards.json.gz", json.dumps([r for r in rows if str(r.get("version")).startswith("v7")]))
(state / "v7-boards.json.gz").unlink(missing_ok=True)
for name in ("train-leaderboard.json", "train-leaderboard-top4.json"):
    put(name + ".gz", (work / "data" / name).read_text())
(state / "counts.json").write_text(json.dumps(counts, indent=1) + "\n")
(state / "last-run.json").write_text(json.dumps({"day": day, "ok": True, "new": counts["new"]}) + "\n")
v = counts["byVersion"]
print(f"PAC daily {day}: +{counts['new']} ranked boards, total {counts['boards']} (v6.11.2 {v.get('v6.11.2', 0)}, v7.0.1 ranked {v.get('v7.0.1', 0)}, v7 beta {v.get('v7', 0)}), training {counts['train']}")
EOF
