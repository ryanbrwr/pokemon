#!/usr/bin/env python3
"""One-time confirmation of the item-table variant against Craft v3 on a freshly reserved seed block. Boat only."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("craft-confirm-v4")

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
from random import Random
import shutil
from statistics import mean
from tempfile import TemporaryDirectory

ablation = __import__("preparation-ablation")
import boat_fleet

ROOT = ablation.ROOT
OUTPUT = ROOT / ".full-build/experiments/confirmation-craft-v4"
GAMES = 64
SCRIPT = f"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
node "$inputs/self-play.cjs" "--candidate=$inputs/candidate.json" "--opponent=$inputs/craft.json" "--seed=$2" \\
  --validation-games={GAMES} --workers=16 "--output=$results" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({{ seed, order }}) => ({{ seed, order }}))))' "$results/validation.json"
rm -rf "$results"
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    # Reserved here and used once. No earlier run has played these seeds.
    first, games = 3_333_000_001, 1024
    if OUTPUT.exists():
        raise SystemExit("The selection seeds were already spent on this confirmation.")
    OUTPUT.mkdir(parents=True)
    craft = json.loads(ablation.CRAFT.read_text())
    from baseline import baseline
    craft = json.loads(baseline().read_text())
    candidate = {**craft, "itemTable": 1, "carouselPreference": 3}
    bundle = OUTPUT / "self-play.cjs"
    ablation.build_bundle(bundle)
    ablation.write_json(OUTPUT / "craft-v4.json", candidate)
    # Written before any game is played.
    ablation.write_json(OUTPUT / "registration.json", {
        "candidate": "Craft v3 with the measured item table and carousel preference 3", "opponent": "Craft v3", "changes": {key: [craft.get(key, 0), value] for key, value in candidate.items()
                                                                 if craft.get(key, 0) != value},
        "bundleSha256": ablation.digest(bundle), "opponentSha256": ablation.digest(baseline()),
        "firstSeed": first, "games": games, "developmentScore": 0.5633,
        "passCriterion": "Lower end of the 95% paired bootstrap interval above 0.50.",
        "milestoneCriterion": "Point estimate at or above 0.55."})
    with TemporaryDirectory(prefix="pac-confirm-inputs-") as temporary:
        inputs = Path(temporary) / "confirm-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(baseline(), inputs / "craft.json")
        (inputs / "candidate.json").write_text(json.dumps(candidate))
        fleet = boat_fleet.Fleet(inputs, games // GAMES, keep=True)
        try:
            seeds = [first + offset for offset in range(0, games // 2, GAMES // 2)]
            with ThreadPoolExecutor(max_workers=len(seeds)) as pool:
                shards = list(pool.map(lambda seed: json.loads(fleet.run(SCRIPT, "confirm", [seed - 1_000_000], timeout=420)), seeds))
        finally:
            fleet.close()
    played = [game for shard in shards for game in shard]
    if sorted({game["seed"] for game in played}) != list(range(first, first + games // 2)) or len(played) != games:
        raise ValueError("The confirmation did not play exactly the sealed seeds.")
    by_seed = defaultdict(list)
    for game in played:
        order = game["order"]
        by_seed[game["seed"]].append(sum(order[index + 1:].count("incumbent")
                                         for index, seat in enumerate(order) if seat == "challenger") / 16)
    scores = [mean(values) for _, values in sorted(by_seed.items())]
    rng = Random(246031)
    draws = sorted(mean(rng.choices(scores, k=len(scores))) for _ in range(10_000))
    report = {"games": len(played), "seedPairs": len(scores), "score": mean(scores), "interval95": [draws[250], draws[9749]],
              "passed": draws[250] > .5, "milestone": mean(scores) >= .55,
              "challengerPlacements": [sum(game["order"][place] == "challenger" for game in played) for place in range(8)]}
    ablation.write_json(OUTPUT / "report.json", report)
    ablation.write_json(OUTPUT / "games.json", played)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
