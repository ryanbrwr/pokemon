#!/usr/bin/env python3
"""Stage for stage: the baseline's and old Craft's boards against real ranked boards from replay files at the same stage. Boat only."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("stage-stage")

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
OUTPUT = ROOT / ".full-build/experiments/stage-matched"
SEED = 2_600_000_001
GAMES = 64
BANDS = {"replays": ("replay-boards.json", "unused")}
SCRIPT = f"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
export PAC_STAGE_LINEUPS="$PWD/$inputs/$2"
node "$inputs/self-play.cjs" "--candidate=$inputs/baseline.json" "--opponent=$inputs/old-craft.json" "--seed=$4" \\
  --validation-games={GAMES} --workers=16 --stage-matched "--output=$results" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({{ seed, stageMatched }}) => ({{ seed, stageMatched }}))))' "$results/validation.json"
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
        shutil.copyfile(ablation.CRAFT, inputs / "old-craft.json")
        shutil.copyfile(ROOT / ".full-build/experiments/replay-boards.json", inputs / "replay-boards.json")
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
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started), "policies": {}}
    rows = [row for file in sorted((OUTPUT / "replays").glob("*.json")) for game in json.loads(file.read_text()) for row in game["stageMatched"]]
    for policy, label in (("challenger", "craft-v3"), ("incumbent", "old-craft")):
        stages = defaultdict(lambda: [0, 0, 0, 0.0])
        for row in rows:
            if row["policy"] == policy:
                total = stages[row["stage"]]
                total[0] += row["wins"]
                total[1] += row["fights"]
                total[2] += 1
                total[3] += row["life"]
        report["policies"][label] = {str(stage): {"boards": total[2], "winRate": total[0] / max(1, total[1]), "life": total[3] / total[2]}
                                     for stage, total in sorted(stages.items())}
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
