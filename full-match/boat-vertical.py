#!/usr/bin/env python3
"""How far is Craft from 1400-1449 boards, in gold per round? Also tests the stacked Craft v2. Boat only."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("vertical")

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
from pathlib import Path
from random import Random
import shutil
from statistics import mean
from tempfile import TemporaryDirectory
from time import monotonic

ablation = __import__("preparation-ablation")
from boat_fleet import Fleet

ROOT = ablation.ROOT
OUTPUT = ROOT / ".full-build/experiments/vertical"
SEED = 2_300_000_001
GAMES = 64
ARMS = {  # candidate file, extra options, games
    "vertical": ("vertical.json", [], 1024),
    "vertical-traits15": ("vertical-traits.json", [], 1024),
    "v2-vertical": ("v2-vertical.json", [], 1024),
}
SCRIPT = f"""set -eu
inputs=$1
candidate=$2
seed=$3
shift 3
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
export PAC_TRAINING_ANCHORS="$PWD/$inputs/anchors.json"
node "$inputs/self-play.cjs" "--candidate=$inputs/$candidate" "--opponent=$inputs/craft.json" "--seed=$seed" \\
  --validation-games={GAMES} --workers=16 --capture-anchor-boards "--output=$results" "$@" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({{ seed, order, anchorBoards }}) => ({{ seed, order, anchorBoards }}))))' "$results/validation.json"
rm -rf "$results"
"""
FIELDS = ("score", "level", "stars", "completedItems", "field", "legendary", "tiers", "deepTraits", "life")


def placement(games):
    by_seed = defaultdict(list)
    for game in games:
        order = game["order"]
        by_seed[game["seed"]].append(sum(order[index + 1:].count("incumbent")
                                         for index, seat in enumerate(order) if seat == "challenger") / 16)
    scores = [mean(values) for _, values in sorted(by_seed.items())]
    rng = Random(246031)
    draws = sorted(mean(rng.choices(scores, k=len(scores))) for _ in range(4000))
    return {"games": len(games), "score": mean(scores), "interval95": [draws[100], draws[3899]]}


def boards(games, policy):
    report = {}
    for stage in (20, 24, 28):
        rows = [board for game in games for board in game["anchorBoards"] if board["policy"] == policy and board["stage"] == stage]
        seats = 4 * len(games)
        if rows:
            report[str(stage)] = {"aliveShare": len(rows) / seats, **{field: mean(row[field] for row in rows) for field in FIELDS},
                                  "scoreCountingEliminatedAsZero": sum(row["score"] for row in rows) / seats}
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--boat", type=int, default=60)
    parser.add_argument("--delete-fleet", action="store_true")
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    bundle = OUTPUT / "self-play.cjs"
    ablation.build_bundle(bundle)
    craft = json.loads(ablation.CRAFT.read_text())
    finalist = json.loads((ROOT / ".full-build/experiments/ladder/finalist-g0-29.json").read_text())
    version_two = {**finalist, "combatLineup": 2}
    anchors = ROOT / "full-match/benchmark/elite-coach-lineups.json"
    manifest = {"bundleSha256": ablation.digest(bundle), "craftSha256": ablation.digest(ablation.CRAFT),
                "anchorsSha256": ablation.digest(anchors), "seed": SEED, "shardGames": GAMES,
                "arms": {arm: [candidate, options, games] for arm, (candidate, options, games) in ARMS.items()},
                "craftV2Changes": {key: [craft.get(key, 0), value] for key, value in version_two.items() if craft.get(key, 0) != value}}
    registration = OUTPUT / "manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != json.loads(ablation.json_bytes(manifest)):
        raise ValueError("The registered inputs changed. Use a fresh output folder.")
    ablation.write_json(registration, manifest)
    ablation.write_json(OUTPUT / "craft-v2.json", version_two)
    with TemporaryDirectory(prefix="pac-gap-inputs-") as temporary:
        inputs = Path(temporary) / "gap-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(ablation.CRAFT, inputs / "craft.json")
        shutil.copyfile(anchors, inputs / "anchors.json")
        (inputs / "craft-v2.json").write_text(json.dumps(version_two))
        (inputs / "vertical.json").write_text(json.dumps({**craft, "verticalPlan": 1}))
        (inputs / "vertical-traits.json").write_text(json.dumps({**craft, "verticalPlan": 1, "traitValue": 15}))
        (inputs / "v2-vertical.json").write_text(json.dumps({**version_two, "verticalPlan": 1}))
        fleet = Fleet(inputs, args.boat, keep=not args.delete_fleet)
        started = monotonic()

        def shard(arm, candidate, options, seed):
            target = OUTPUT / arm / f"{seed}.json"
            if not target.is_file():
                text = fleet.run(SCRIPT, "gap", [candidate, seed - 1_000_000, *options], timeout=420)
                pending = target.with_suffix(".pending")
                pending.write_text(text)
                pending.replace(target)

        try:
            jobs = {}
            with ThreadPoolExecutor(max_workers=args.boat) as pool:
                for arm, (candidate, options, games) in ARMS.items():
                    (OUTPUT / arm).mkdir(exist_ok=True)
                    for offset in range(0, games // 2, GAMES // 2):
                        jobs[pool.submit(shard, arm, candidate, options, SEED + offset)] = arm
                done = 0
                for job in as_completed(jobs):
                    job.result()
                    done += 1
                    if done % 8 == 0 or done == len(jobs):
                        print(f"{round(monotonic() - started)}s {done}/{len(jobs)} shards.", flush=True)
        finally:
            fleet.close()
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started), "arms": {}}
    everything = []
    for arm in ARMS:
        games = [game for file in sorted((OUTPUT / arm).glob("*.json")) for game in json.loads(file.read_text())]
        everything.extend(games)
        report["arms"][arm] = {"placement": placement(games), "boards": boards(games, "challenger")}
    report["plainCraft"] = {"boards": boards(everything, "incumbent")}
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
