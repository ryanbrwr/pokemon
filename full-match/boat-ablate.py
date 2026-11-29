#!/usr/bin/env python3
"""What makes 1400-1449 lineups beat Craft's late boards? One ingredient swapped at a time. Boat only."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("board-profile")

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
from boat_fleet import Fleet

ROOT = ablation.ROOT
OUTPUT = ROOT / ".full-build/experiments/board-profile"
SEED = 2_200_000_001
GAMES = 64
SCRIPT = f"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
export PAC_TRAINING_ANCHORS="$PWD/$inputs/anchors.json"
node "$inputs/self-play.cjs" "--candidate=$inputs/craft.json" "--opponent=$inputs/craft.json" "--seed=$2" \\
  --validation-games={GAMES} --workers=16 --anchor-ablation "--output=$results" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.filter((_, index) => index % 2 === 0).map(({{ seed, anchorBoards, anchorProfiles }}, index) => ({{ seed, anchorBoards, anchorProfiles: index ? undefined : anchorProfiles }}))))' "$results/validation.json"
rm -rf "$results"
"""
STATS = ("level", "field", "stars", "completedItems", "maxItems", "threeItemUnits", "unitsWithItems", "legendary", "tiers")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--boat", type=int, default=45)
    parser.add_argument("--games", type=int, default=2048, help="Mirrored games. Identical policies make half of them distinct.")
    parser.add_argument("--delete-fleet", action="store_true")
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    (OUTPUT / "shards").mkdir(exist_ok=True)
    bundle = OUTPUT / "self-play.cjs"
    ablation.build_bundle(bundle)
    anchors = ROOT / "full-match/benchmark/elite-coach-lineups.json"
    manifest = {"bundleSha256": ablation.digest(bundle), "craftSha256": ablation.digest(ablation.CRAFT),
                "anchorsSha256": ablation.digest(anchors), "seed": SEED, "shardGames": GAMES}
    registration = OUTPUT / "manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != manifest:
        raise ValueError("The registered inputs changed. Use a fresh output folder.")
    ablation.write_json(registration, manifest)
    with TemporaryDirectory(prefix="pac-ablate-inputs-") as temporary:
        inputs = Path(temporary) / "ablate-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(ablation.CRAFT, inputs / "craft.json")
        shutil.copyfile(anchors, inputs / "anchors.json")
        fleet = Fleet(inputs, args.boat, keep=not args.delete_fleet)
        started = monotonic()

        def shard(seed):
            target = OUTPUT / "shards" / f"{seed}.json"
            if not target.is_file():
                text = fleet.run(SCRIPT, "ablate", [seed - 1_000_000], timeout=420)
                pending = target.with_suffix(".pending")
                pending.write_text(text)
                pending.replace(target)

        try:
            with ThreadPoolExecutor(max_workers=args.boat) as pool:
                jobs = [pool.submit(shard, SEED + offset) for offset in range(0, args.games // 2, GAMES // 2)]
                for index, job in enumerate(as_completed(jobs), 1):
                    job.result()
                    if index % 8 == 0 or index == len(jobs):
                        print(f"{round(monotonic() - started)}s {index}/{len(jobs)} shards.", flush=True)
        finally:
            fleet.close()
    games = [game for file in sorted((OUTPUT / "shards").glob("*.json")) for game in json.loads(file.read_text())]
    lineups = [record for record in json.loads(anchors.read_text()) if 1400 <= record["elo"] < 1450]
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started), "distinctGames": len(games),
              "humanLineups": {"count": len(lineups), "units": mean(len(record["units"]) for record in lineups),
                               "items": mean(sum(len(unit["items"]) for unit in record["units"]) for record in lineups),
                               "maxItems": mean(max(len(unit["items"]) for unit in record["units"]) for record in lineups),
                               "threeItemUnits": mean(sum(len(unit["items"]) >= 3 for unit in record["units"]) for record in lineups),
                               "unitsWithItems": mean(sum(len(unit["items"]) > 0 for unit in record["units"]) for record in lineups)},
              "stages": {}}
    PROFILE = ("units", "oneStar", "twoStar", "threeStar", "finished", "tiers", "deepTraits")
    def profile(rows):
        rarities = sorted({name for row in rows for name in row["rarity"]})
        return {**{field: mean(row[field] for row in rows) for field in PROFILE},
                "rarity": {name: mean(row["rarity"].get(name, 0) for row in rows) for name in rarities}}
    report["humanLineups"]["profile"] = profile(next(game["anchorProfiles"] for game in games if game.get("anchorProfiles")))
    for stage in (24, 28):
        rows = [board for game in games for board in game["anchorBoards"] if board["stage"] == stage and board.get("ablation")]
        variants = defaultdict(lambda: [0, 0, 0, 0])
        for row in rows:
            for entry in row["ablation"]:
                if entry["fights"]:
                    total = variants[entry["variant"]]
                    total[0] += entry["score"]
                    total[1] += 1
                    total[2] += entry["wins"]
                    total[3] += entry["fights"]
        report["stages"][str(stage)] = {
            "boards": len(rows), "craftBoard": {field: mean(row[field] for row in rows) for field in STATS},
            "craftProfile": profile([row["profile"] for row in rows]),
            "variants": {name: {"score": total[0] / total[1], "winRate": total[2] / total[3], "fights": total[3]}
                         for name, total in variants.items()}}
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
