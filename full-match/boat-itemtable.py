#!/usr/bin/env python3
"""Stage for stage: the baseline's and old Craft's boards against real ranked boards from replay files at the same stage. Boat only."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("stage-itemtable")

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
OUTPUT = ROOT / ".full-build/experiments/item-table-full"
SEED = 3_100_000_001
GAMES = 64
BANDS = {"table-everywhere": ("replay-boards.json", "itemTable,carouselPreference3"), "table-planner-and-equips": ("replay-boards.json", "itemTable")}
SCRIPT = f"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
export PAC_STAGE_LINEUPS="$PWD/$inputs/$2"
node -e 'const fs = require("node:fs"); const policy = JSON.parse(fs.readFileSync(process.argv[1], "utf8")); for (const key of process.argv[3].split(",")) {{ const match = /^(.*?)(\d+)$/.exec(key); if (match) policy[match[1]] = Number(match[2]); else policy[key] = 1 }} fs.writeFileSync(process.argv[2], JSON.stringify(policy))' "$inputs/baseline.json" "$results/candidate.json" "$3"
node "$inputs/self-play.cjs" "--candidate=$results/candidate.json" "--opponent=$inputs/baseline.json" "--seed=$4" \\
  --validation-games={GAMES} --workers=16 --stage-matched --item-study "--output=$results/out" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({{ seed, order, stageMatched }}) => ({{ seed, order, stageMatched }}))))' "$results/out/validation.json"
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
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started), "arms": {}}
    from random import Random
    for arm in BANDS:
        games = [game for file in sorted((OUTPUT / arm).glob("*.json")) for game in json.loads(file.read_text())]
        by_seed = defaultdict(list)
        for game in games:
            order = game["order"]
            by_seed[game["seed"]].append(sum(order[index + 1:].count("incumbent") for index, seat in enumerate(order) if seat == "challenger") / 16)
        scores = [mean(values) for _, values in sorted(by_seed.items())]
        rng = Random(246031)
        draws = sorted(mean(rng.choices(scores, k=len(scores))) for _ in range(4000))
        curves = {}
        for policy, label in (("challenger", "variant"), ("incumbent", "baseline")):
            stages = defaultdict(lambda: [0, 0])
            for game in games:
                for row in game["stageMatched"]:
                    if row["policy"] == policy:
                        stages[row["stage"]][0] += row["wins"]
                        stages[row["stage"]][1] += row["fights"]
            curves[label] = {str(stage): total[0] / max(1, total[1]) for stage, total in sorted(stages.items())}
        census = {}
        for policy, label in (("challenger", "variant"), ("incumbent", "baseline")):
            studies = [row["items"] for game in games for row in game["stageMatched"] if row["policy"] == policy and row["stage"] == 22 and row.get("items")]
            counts, holders = defaultdict(int), defaultdict(int)
            for study in studies:
                for _, items in study["census"]:
                    holders[len(items)] += 1
                    for item in items:
                        counts[item] += 1
            census[label] = {"boards": len(studies), "itemsPerBoard": sum(counts.values()) / max(1, len(studies)),
                             "unitsByItemCount": {str(count): holders[count] / max(1, len(studies)) for count in sorted(holders)},
                             "topItems": {item: round(count / max(1, len(studies)), 2) for item, count in sorted(counts.items(), key=lambda pair: -pair[1])[:14]},
                             "studyWinRates": {name: sum(study[name]["wins"] for study in studies) / max(1, sum(study[name]["fights"] for study in studies))
                                               for name in ("asPlayed", "bothWithoutItems", "stackedOnTank")}}
        report["arms"][arm] = {"stage22": census, "games": len(games), "placement": mean(scores), "interval95": [draws[100], draws[3899]], "winRateVsReplayBoards": curves}
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
