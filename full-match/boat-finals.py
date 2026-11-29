#!/usr/bin/env python3
"""Like for like: the baseline's own final boards against human final boards from the same finishing bracket. Boat only."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("final-brackets")

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
from pathlib import Path
import shutil
from statistics import mean
from tempfile import TemporaryDirectory
from time import monotonic

ablation = __import__("preparation-ablation")
from baseline import baseline
from boat_fleet import Fleet

ROOT = ablation.ROOT
OUTPUT = ROOT / ".full-build/experiments/final-brackets"
SEED = 2_500_000_001
GAMES = 64
BANDS = {"1400-1449": ("training.json", "1400,1450"), "1100-1195": ("low-band.json", "1100,1200")}
SCRIPT = f"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
export PAC_TRAINING_ANCHORS="$PWD/$inputs/$2"
export PAC_ANCHOR_BAND="$3"
node "$inputs/self-play.cjs" "--candidate=$inputs/baseline.json" "--opponent=$inputs/baseline.json" "--seed=$4" \\
  --validation-games={GAMES} --workers=16 --final-brackets "--output=$results" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.filter((_, index) => index % 2 === 0).map(({{ seed, finalBracket }}) => ({{ seed, finalBracket }}))))' "$results/validation.json"
rm -rf "$results"
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--boat", type=int, default=45)
    parser.add_argument("--games", type=int, default=2048)
    parser.add_argument("--delete-fleet", action="store_true")
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    bundle = OUTPUT / "self-play.cjs"
    ablation.build_bundle(bundle)
    manifest = {"bundleSha256": ablation.digest(bundle), "baselineSha256": ablation.digest(baseline()), "seed": SEED, "bands": BANDS}
    registration = OUTPUT / "manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != json.loads(ablation.json_bytes(manifest)):
        raise ValueError("The registered inputs changed. Use a fresh output folder.")
    ablation.write_json(registration, manifest)
    with TemporaryDirectory(prefix="pac-finals-inputs-") as temporary:
        inputs = Path(temporary) / "finals-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(baseline(), inputs / "baseline.json")
        shutil.copyfile(ROOT / "full-match/benchmark/elite-coach-lineups.json", inputs / "training.json")
        shutil.copyfile(ROOT / "full-match/benchmark/ranked-finish-lineups.json", inputs / "low-band.json")
        fleet = Fleet(inputs, args.boat, keep=not args.delete_fleet)
        started = monotonic()

        def shard(band, seed):
            target = OUTPUT / band / f"{seed}.json"
            if not target.is_file():
                lineups, limits = BANDS[band]
                text = fleet.run(SCRIPT, "finals", [lineups, limits, seed - 1_000_000], timeout=560)
                pending = target.with_suffix(".pending")
                pending.write_text(text)
                pending.replace(target)

        try:
            with ThreadPoolExecutor(max_workers=args.boat) as pool:
                jobs = []
                for band in BANDS:
                    (OUTPUT / band).mkdir(exist_ok=True)
                    jobs.extend(pool.submit(shard, band, SEED + offset) for offset in range(0, args.games // 2, GAMES // 2))
                for index, job in enumerate(as_completed(jobs), 1):
                    job.result()
                    if index % 8 == 0 or index == len(jobs):
                        print(f"{round(monotonic() - started)}s {index}/{len(jobs)} shards.", flush=True)
        finally:
            fleet.close()
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started), "bands": {}}
    for band in BANDS:
        boards = [board for file in sorted((OUTPUT / band).glob("*.json")) for game in json.loads(file.read_text())
                  for board in game["finalBracket"]]
        groups = defaultdict(list)
        for board in boards:
            groups[board["bracket"]].append(board)
        report["bands"][band] = {bracket: {
            "boards": len(rows), "fights": sum(row["fights"] for row in rows),
            "winRate": sum(row["wins"] for row in rows) / max(1, sum(row["fights"] for row in rows)),
            "winRateWithoutItems": sum(row["winsWithoutItems"] for row in rows) / max(1, sum(row["fights"] for row in rows)),
            "finalStage": mean(row["stage"] for row in rows), "items": mean(row["items"] for row in rows),
            **{field: mean(row["profile"][field] for row in rows) for field in ("units", "threeStar", "deepTraits", "tiers")},
            "ultra": mean(row["profile"]["rarity"].get("ULTRA", 0) for row in rows)} for bracket, rows in groups.items()}
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
