#!/usr/bin/env python3
"""Stage for stage: the baseline's and old Craft's boards against real ranked boards from replay files at the same stage. Boat only."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("unit-effects-v5")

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
OUTPUT = ROOT / ".full-build/experiments/unit-effects-v5"
SEED = 3_800_000_001
GAMES = 16
BANDS = {"replays": ("replay-boards.json", "unused")}
SCRIPT = f"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
export PAC_STAGE_LINEUPS="$PWD/$inputs/$2"
node "$inputs/self-play.cjs" "--candidate=$inputs/baseline.json" "--opponent=$inputs/old-craft.json" "--seed=$4" \\
  --validation-games={GAMES} --workers=16 --stage-matched --unit-effects "--output=$results" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(require("node:zlib").gzipSync(JSON.stringify(trial.results.flatMap(({{ stageMatched }}) => stageMatched.filter(row => row.unitEffects).map(row => ({{ policy: row.policy, stage: row.stage, ...row.unitEffects }}))))).toString("base64"))' "$results/validation.json"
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
                import base64, gzip
                text = gzip.decompress(base64.b64decode(fleet.run(SCRIPT, "effects", [lineups, limits, seed - 1_000_000], timeout=560))).decode()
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
    boards = [board for file in sorted((OUTPUT / "replays").glob("*.json")) for board in json.loads(file.read_text())]
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started),
              "boards": len(boards), "measurements": sum(len(board["rows"]) for board in boards)}
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
