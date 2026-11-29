#!/usr/bin/env python3
"""Sweep Craft's dormant switches against the adopted baseline, scored on placement and a graded human-lineup ruler. Boat only."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("craft-scoreboard")

import argparse
from base64 import b64encode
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
from baseline import baseline
from boat_fleet import Fleet

ROOT = ablation.ROOT
OUTPUT = ROOT / ".full-build/experiments/scoreboard"
SEED = 3_900_000_001
GAMES = 32
SHARES = (0, 1 / 3, 2 / 3, 1)
# One switch at a time on top of the baseline. Switches built from human lineup data are left out.
SWITCHES = {
    "carryItems-3": {"carryItems": 3}, "carryItems-6": {"carryItems": 6}, "combatCraft": {"combatCraft": 1},
    "lateCraft-1": {"lateCraft": 1}, "lateCraft-2": {"lateCraft": 2}, "traitRewardFit": {"traitRewardFit": 1},
    "draftRoles": {"draftRoles": 1}, "lateDraft": {"lateDraft": 1}, "saveForNine": {"saveForNine": 1},
    "lateBank-2": {"lateBank": 2}, "lateMarket": {"lateMarket": 1}, "marketDiscipline": {"marketDiscipline": 1},
    "tempoRepair": {"tempoRepair": 1}, "roleLineup": {"roleLineup": 1}, "lineupProgression": {"lineupProgression": 1},
    "pveTactics": {"pveTactics": 1}, "carryTransition": {"carryTransition": 1}, "lateLineup": {"lateLineup": 1},
    "lateCombat": {"lateCombat": 1}, "legalFormation": {"legalFormation": 1}, "carouselPreference-3": {"carouselPreference": 3},
    "lateCarousel-3": {"lateCarousel": 3}, "lateHorizon": {"lateHorizon": 1}, "inspectShop": {"inspectShopBeforeRolling": 1},
    "searchDepth-2": {"searchDepth": 2}, "economySearch": {"economySearch": 1},
}
SCRIPT = f"""set -eu
inputs=$1
results=$(mktemp -d)
printf '%s' "$2" | base64 -d > "$results/candidate.json"
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
export PAC_TRAINING_ANCHORS="$PWD/$inputs/$4"
export PAC_ANCHOR_BAND="$5"
export PAC_STAGE_LINEUPS="$PWD/$inputs/replay-boards.json"
node "$inputs/self-play.cjs" "--candidate=$results/candidate.json" "--opponent=$inputs/$3" "--seed=$6" \\
  --validation-games={GAMES} --workers=16 --anchor-graded --stage-matched "--output=$results/out" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({{ seed, order, anchorBoards, stageMatched }}) => ({{ seed, order, stageMatched: stageMatched.map(({{ policy, stage, wins, fights }}) => ({{ policy, stage, wins, fights }})),
  anchorBoards: anchorBoards.filter(board => board.graded).map(({{ policy, stage, level, deepTraits, threeItemUnits, completedItems, graded, profile }}) =>
    ({{ policy, stage, level, deepTraits, threeItemUnits, completedItems, graded, ultra: profile.rarity.ULTRA || 0 }})) }}))))' "$results/out/validation.json"
rm -rf "$results"
"""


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


def ruler(games, policy):
    report = {}
    for stage in (24, 28):
        rows = [board for game in games for board in game["anchorBoards"] if board["policy"] == policy and board["stage"] == stage]
        if not rows:
            continue
        wins = [sum(row["graded"][index]["wins"] for row in rows) / max(1, sum(row["graded"][index]["fights"] for row in rows))
                for index in range(len(SHARES))]
        # The item share at which this policy's boards break even, by linear interpolation.
        level = 0.0 if wins[0] < .5 else 1.0
        for index in range(len(SHARES) - 1):
            if wins[index] >= .5 > wins[index + 1]:
                level = SHARES[index] + (SHARES[index + 1] - SHARES[index]) * (wins[index] - .5) / (wins[index] - wins[index + 1])
        report[str(stage)] = {"boards": len(rows), "aliveShare": len(rows) / (4 * len(games)), "winsByItemShare": wins,
                              "breakEvenItemShare": level,
                              **{field: mean(row[field] for row in rows) for field in ("level", "deepTraits", "threeItemUnits", "completedItems", "ultra")}}
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--boat", type=int, default=45)
    parser.add_argument("--games", type=int, default=512)
    parser.add_argument("--delete-fleet", action="store_true")
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    bundle = OUTPUT / "self-play.cjs"
    ablation.build_bundle(bundle)
    adopted = json.loads(baseline().read_text())
    training, low_band = ROOT / "full-match/benchmark/elite-coach-lineups.json", ROOT / "full-match/benchmark/ranked-finish-lineups.json"
    # name -> (candidate policy, opponent file, lineup file, Elo band, games)
    versions = {"old-craft": ablation.CRAFT, "craft-v3": ROOT / "full-match/benchmark/craft-v3.json",
                "craft-v4": ROOT / "full-match/benchmark/craft-v4.json", "craft-v5": ROOT / "full-match/benchmark/craft-v5.json"}
    # Every version plays the same seeds against old Craft and is scored against both human lineup bands and the replay boards.
    arms = {}
    for name, path in versions.items():
        arms[name + "-1400"] = (json.loads(path.read_text()), "old-craft.json", "training.json", "1400,1450", args.games)
        arms[name + "-1100"] = (json.loads(path.read_text()), "old-craft.json", "low-band.json", "1100,1200", args.games)
    manifest = {"bundleSha256": ablation.digest(bundle), "baselineSha256": ablation.digest(baseline()), "seed": SEED, "shardGames": GAMES,
                "gamesPerArm": args.games,
                "note": "Switch choice uses placement against the baseline and the 1400-1449 training lineups only."}
    registration = OUTPUT / "manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != json.loads(ablation.json_bytes(manifest)):
        raise ValueError("The registered inputs changed. Use a fresh output folder.")
    ablation.write_json(registration, manifest)
    incomplete = set()
    with TemporaryDirectory(prefix="pac-sweep-inputs-") as temporary:
        inputs = Path(temporary) / "sweep-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(baseline(), inputs / "baseline.json")
        shutil.copyfile(ablation.CRAFT, inputs / "old-craft.json")
        shutil.copyfile(training, inputs / "training.json")
        shutil.copyfile(low_band, inputs / "low-band.json")
        shutil.copyfile(ROOT / ".full-build/experiments/replay-boards.json", inputs / "replay-boards.json")
        fleet = Fleet(inputs, args.boat, keep=not args.delete_fleet)
        started = monotonic()

        def shard(name, seed):
            policy, opponent, lineups, band, _ = arms[name]
            target = OUTPUT / name / f"{seed}.json"
            if target.is_file():
                return
            text = b64encode(json.dumps(policy, separators=(",", ":")).encode()).decode()
            try:
                result = fleet.run(SCRIPT, "sweep", [text, opponent, lineups, band, seed - 1_000_000], timeout=560)
            except Exception as error:  # A slow search switch must not stop the other arms.
                incomplete.add(name)
                print(f"{name} shard {seed} abandoned: {str(error)[-160:]}", flush=True)
                return
            pending = target.with_suffix(".pending")
            pending.write_text(result)
            pending.replace(target)

        try:
            with ThreadPoolExecutor(max_workers=args.boat) as pool:
                jobs = []
                for name, (_, _, _, _, games) in arms.items():
                    (OUTPUT / name).mkdir(exist_ok=True)
                    jobs.extend(pool.submit(shard, name, SEED + offset) for offset in range(0, games // 2, GAMES // 2))
                for index, job in enumerate(as_completed(jobs), 1):
                    job.result()
                    if index % 40 == 0 or index == len(jobs):
                        print(f"{round(monotonic() - started)}s {index}/{len(jobs)} shards.", flush=True)
        finally:
            fleet.close()
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started),
              "incomplete": sorted(incomplete), "arms": {}}
    reference = []
    for name in arms:
        games = [game for file in sorted((OUTPUT / name).glob("*.json")) for game in json.loads(file.read_text())]
        if not games:
            continue
        curve = defaultdict(lambda: [0, 0])
        for game in games:
            for row in game["stageMatched"]:
                if row["policy"] == "challenger":
                    curve[row["stage"]][0] += row["wins"]
                    curve[row["stage"]][1] += row["fights"]
        report["arms"][name] = {"placement": placement(games), "ruler": ruler(games, "challenger"),
                                "winRateVsReplayBoards": {str(stage): total[0] / max(1, total[1]) for stage, total in sorted(curve.items())}}
        if name.startswith("milestone"):
            report["arms"][name]["opponentRuler"] = ruler(games, "incumbent")
        else:
            reference.extend(games)
    report["baselineRuler"] = ruler(reference, "incumbent")
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
