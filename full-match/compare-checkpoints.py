#!/usr/bin/env python3
"""Score two native policies over mirrored lobbies on distinct seeds."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from math import sqrt
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from threading import Semaphore

from benchmark_data import _mirror_interval, _mirror_points
from native_bundle_overlay import NATIVE_OVERLAY, copy_overlay_sources


ROOT = Path(__file__).resolve().parents[1]
BOAT = ROOT / ".full-build/boat/boat"
REMOTE = NATIVE_OVERLAY + r"""set -eu
weights=$1
control=$2
shift 2
(cd "$weights" && sha256sum -c checksums >/dev/null)
if [ -s "$weights/self-play.ts" ]; then
  pac_compile_overlay "$weights"
elif [ -s .native-bundle.cjs ]; then
  export PAC_NATIVE_BUNDLE="$PWD/.native-bundle.cjs"
fi
sh full-match/run-native.sh --rl-full-actions --rl-eval="$weights/challenger.json" \
  "$control=$weights/incumbent.json" --output="$weights/results" "$@" >&2
node -e '
const game = require("./" + process.argv[1]).validation[0];
console.log(JSON.stringify({
  contender: { bestWithinKind: game.contender.bestWithinKind, kindTemperature: game.contender.kindTemperature },
  controlBestWithinKind: game.summary.find(seat => seat.id === "incumbent").bestWithinKind,
  pairPoints: game.pairPoints,
  results: game.results.map(({seed, order, opponentRounds, criticForecasts}) => ({seed, order, opponentRounds, criticForecasts})),
}));
' "$weights/results/validation.json"
"""


def summarize_critic(pairs):
    stages = {}
    for observations in pairs.values():
        for forecast in observations:
            stages.setdefault(forecast["stage"], []).append(forecast)
    summary = {}
    for stage, forecasts in sorted(stages.items()):
        count = len(forecasts)
        predictions = [row["expectedPlace"] for row in forecasts]
        places = [row["place"] for row in forecasts]
        expected_mean, actual_mean = sum(predictions) / count, sum(places) / count
        centered = list(zip((p - expected_mean for p in predictions), (p - actual_mean for p in places)))
        denominator = sqrt(sum(a * a for a, _ in centered) * sum(b * b for _, b in centered))
        baseline_errors = []
        training_total = sum(places)
        for observations in pairs.values():
            held_out = [row["place"] for row in observations if row["stage"] == stage]
            if len(held_out) < count:
                baseline = (training_total - sum(held_out)) / (count - len(held_out))
                baseline_errors.extend((baseline - place) ** 2 for place in held_out)
        summary[stage] = {
            "observations": count, "predictedPlace": expected_mean, "meanPlace": actual_mean,
            "rmse": sqrt(sum((forecast - place) ** 2 for forecast, place in zip(predictions, places)) / count),
            "stageOnlyRmse": sqrt(sum(baseline_errors) / len(baseline_errors)) if baseline_errors else None,
            "correlation": sum(a * b for a, b in centered) / denominator if denominator else None,
        }
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("challenger", type=Path)
    parser.add_argument("incumbent", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--label", required=True)
    parser.add_argument("--first-seed", type=int, required=True)
    parser.add_argument("--games", type=int, default=128)
    parser.add_argument("--shards", type=int, default=8)
    parser.add_argument("--workers-per-shard", type=int, default=2)
    parser.add_argument("--best-within-kind", action="store_true")
    parser.add_argument("--control-best-within-kind", action="store_true")
    parser.add_argument("--scripted-control", action="store_true", help="Evaluate against a fixed scripted policy.")
    parser.add_argument("--critic-audit", action="store_true", help="Measure pre-action placement forecasts against actual finishes.")
    parser.add_argument("--critic-features", action="store_true", help="Export the frozen critic inputs for offline fitting.")
    parser.add_argument("--challenger-kind-temperature", type=float, default=1,
                        help="Adjust the neural policy's choice of action kind in the scripted benchmark.")
    parser.add_argument("--boat-pool", type=Path, help="Reuse warm VMs from a training wave's active-boat.json.")
    parser.add_argument("--boat-only", action="store_true")
    parser.add_argument("--pair-details", action="store_true", help="Record scores by seed for comparisons on the same lobbies.")
    args = parser.parse_args()
    if (args.shards < 1 or args.games < 2 or args.games % (2 * args.shards)
            or not 1 <= args.workers_per_shard <= 24):
        parser.error("Each shard needs a positive number of mirrored pairs and one to 24 workers.")
    if args.critic_features and not (args.critic_audit and args.pair_details):
        parser.error("Critic features require --critic-audit and --pair-details.")
    games = args.games // args.shards
    if 16 % games:
        parser.error("Use 2, 4, 8, or 16 games per shard to preserve the common seed blocks.")
    if args.scripted_control and args.control_best_within_kind:
        parser.error("A scripted opponent has no neural target decoder.")
    if (not .25 <= args.challenger_kind_temperature <= 2 or
        args.challenger_kind_temperature != 1 and not args.scripted_control):
        parser.error("Adjusting the action-kind temperature requires a scripted benchmark.")

    challenger = args.challenger.resolve()
    incumbent = args.incumbent.resolve()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, PATH=str(Path.home() / ".local/node/bin") + ":" + os.environ["PATH"])
    metadata = {
        "label": args.label,
        "opponent": incumbent.name,
        "opponentSha256": sha256(incumbent.read_bytes()).hexdigest(),
        "checkpointSha256": sha256(challenger.read_bytes()).hexdigest(),
        "actionInterfaceSha256": sha256((ROOT / "full-match/room.ts").read_bytes()).hexdigest(),
        "bestWithinKind": args.best_within_kind,
        "controlBestWithinKind": args.control_best_within_kind,
        "plannedGames": args.games,
        "firstSeed": args.first_seed,
        **({"scriptedControl": True} if args.scripted_control else {}),
        **({"challengerKindTemperature": args.challenger_kind_temperature} if args.challenger_kind_temperature != 1 else {}),
    }
    control_option = "--opponent" if args.scripted_control else "--rl-control"
    local_slots = Semaphore(max(1, 16 // args.workers_per_shard))
    if args.boat_pool and args.boat_pool.is_file():
        boat_pool = json.loads(args.boat_pool.read_text())
        vm_ids = [vm for _, vm in sorted(boat_pool["workers"].items(), key=lambda pair: int(pair[0]))]
    else:
        boat_pool, vm_ids = None, []
    if args.boat_only and len(vm_ids) < args.shards:
        parser.error("A Boat-only comparison needs a VM for every shard.")

    def compare(index, weights):
        block, pair_offset = divmod(index * (games // 2), 8)
        seed = args.first_seed + block * 20000 + pair_offset
        directory = output / str(seed)
        options = [f"--seed={seed}", f"--validation-games={games}"]
        if args.best_within_kind:
            options.append("--rl-eval-best-within-kind")
        if args.control_best_within_kind:
            options.append("--rl-control-best-within-kind")
        if args.scripted_control:
            options.append("--capture-opponent-rounds")
        if args.critic_audit:
            options.append("--capture-critic-features" if args.critic_features else "--capture-critic")
        if args.challenger_kind_temperature != 1:
            options.append(f"--rl-eval-kind-temperature={args.challenger_kind_temperature}")
        command = [
            "sh", "full-match/run-native.sh", "--rl-full-actions", f"--rl-eval={challenger}",
            f"{control_option}={incumbent}", f"--workers={args.workers_per_shard}", f"--output={directory}", *options,
        ]
        result = None
        remote = False
        log_path = output / f"{seed}.log"
        with log_path.open("w") as log:
            if index < len(vm_ids):
                vm, workspace = vm_ids[index], boat_pool["directory"]
                try:
                    subprocess.run([str(BOAT), "push", "--no-update", "--to",
                                    f"/home/user/{workspace}/{weights.name}", vm, str(weights)],
                                   cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=45, check=True)
                    response = subprocess.run([
                        str(BOAT), "exec", "--no-update", "--timeout", "240", "--cwd", workspace, vm,
                        "--", "sh", "-c", REMOTE, "compare", weights.name, control_option,
                        f"--workers={min(games, 16)}", *options,
                    ], cwd=ROOT, env=env, capture_output=True, text=True, timeout=260)
                    if response.stderr:
                        log.write(response.stderr)
                    try:
                        frame = json.loads(response.stdout)
                    except ValueError:
                        log.write(response.stdout)
                        raise ValueError(f"Boat evaluation returned invalid output (exit {response.returncode}).")
                    log.write(frame.get("stderr", ""))
                    if response.returncode or frame.get("success") is not True:
                        raise ValueError("Remote comparison failed.")
                    decoded = json.loads(frame["stdout"])
                    if (bool(decoded["contender"].get("bestWithinKind")) != args.best_within_kind
                            or bool(decoded.get("controlBestWithinKind")) != args.control_best_within_kind):
                        raise ValueError("Remote comparison used different decoding settings.")
                    result = decoded
                    remote = True
                except (OSError, ValueError, subprocess.SubprocessError) as error:
                    log.write(f"Boat shard failed: {error}\n")
                    log.flush()
            if result is None:
                if args.boat_only:
                    raise RuntimeError(f"Boat comparison could not complete seed {seed}. Check {log_path}.")
                with local_slots:
                    subprocess.run(command, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
                result = json.loads((directory / "validation.json").read_text())["validation"][0]
                incumbent_result = next(seat for seat in result["summary"] if seat["id"] == "incumbent")
                result["controlBestWithinKind"] = incumbent_result.get("bestWithinKind", False)
        played = result["results"]
        if (len(played) != games
                or bool(result["contender"].get("bestWithinKind")) != args.best_within_kind
                or result["contender"].get("kindTemperature", 1) != args.challenger_kind_temperature
                or bool(result.get("controlBestWithinKind")) != args.control_best_within_kind):
            raise ValueError(f"Unexpected evaluation settings in shard {seed}")
        for a, b in zip(played[::2], played[1::2]):
            if a["seed"] != b["seed"]:
                raise ValueError(f"Mismatched mirror seeds in shard {seed}")
        points = _mirror_points({"games": games, "pairPoints": result["pairPoints"],
                                 "seeds": [entry["seed"] for entry in played[::2]]}, seed)
        if len(points) * 2 != games:
            raise ValueError(f"Incomplete mirrored seed pairs in shard {seed}")
        placements = [index + 1 for game in played for index, policy in enumerate(game["order"]) if policy == "challenger"]
        if len(placements) != games * 4:
            raise ValueError(f"Expected four challenger placements in each game for shard {seed}.")
        round_pairs = {a["seed"]: [*a.get("opponentRounds", ()), *b.get("opponentRounds", ())]
                       for a, b in zip(played[::2], played[1::2])} if args.scripted_control else {}
        if args.scripted_control and (
            not all("opponentRounds" in game for game in played) or not all(round_pairs.values())
        ):
            raise ValueError(f"Missing direct PvP rounds for scripted benchmark shard {seed}.")
        critic_pairs = {a["seed"]: [*a.get("criticForecasts", ()), *b.get("criticForecasts", ())]
                        for a, b in zip(played[::2], played[1::2])} if args.critic_audit else {}
        if args.critic_audit and (
            not all("criticForecasts" in game for game in played) or not all(critic_pairs.values())
        ):
            raise ValueError(f"Missing value predictions for shard {seed}.")
        return points, placements, round_pairs, critic_pairs, remote

    pairs = {}
    remote_count = 0
    all_placements = []
    stage_outcomes = {}
    round_outcomes_by_pair = {}
    all_critic_pairs = {}
    overlay_required = args.scripted_control or args.critic_audit
    with TemporaryDirectory(prefix="pac-mirrors-") as scratch, ThreadPoolExecutor(max_workers=args.shards) as pool:
        weights = Path(scratch) / Path(scratch).name
        weights.mkdir()
        if overlay_required and not args.boat_only:
            audit = Path(scratch) / "round-audit.cjs"
            subprocess.run([
                str(ROOT / ".upstream/node_modules/.bin/esbuild"), "full-match/self-play.ts",
                "--bundle", "--platform=node", "--format=cjs", "--packages=external", "--tsconfig=tsconfig.full.json",
                f"--outfile={audit}", "--log-level=warning",
            ], cwd=ROOT, env=env, check=True)
            env["PAC_NATIVE_BUNDLE"] = str(audit)
        if vm_ids:
            shutil.copyfile(challenger, weights / "challenger.json")
            shutil.copyfile(incumbent, weights / "incumbent.json")
            if overlay_required:
                copy_overlay_sources(ROOT, weights)
            (weights / "checksums").write_text("".join(
                f"{sha256(file.read_bytes()).hexdigest()}  {file.name}\n" for file in sorted(weights.iterdir())))
        for points, placements, round_pairs, critic_pairs, remote in pool.map(
            lambda index: compare(index, weights), range(args.shards)
        ):
            if pairs.keys() & points.keys():
                raise ValueError("The mirrored shards contain overlapping seeds.")
            pairs.update(points)
            all_placements.extend(placements)
            all_critic_pairs.update(critic_pairs)
            for seed, rounds in round_pairs.items():
                counts_by_stage = {}
                for round_ in rounds:
                    stage, outcome = round_["stage"], round_["result"]
                    stage_outcomes.setdefault(stage, Counter())[outcome] += 1
                    counts_by_stage.setdefault(stage, Counter())[outcome] += 1
                round_outcomes_by_pair[seed] = counts_by_stage
            remote_count += remote
    score, low, high = _mirror_interval(tuple(pairs.values()))
    result = {**metadata, "score": score, "interval95": [low, high],
              "games": len(pairs) * 2, "seedPairs": len(pairs), "shards": args.shards,
              "boatShards": remote_count,
              "challengerPlacements": [all_placements.count(place) for place in range(1, 9)]}
    if args.pair_details:
        result["pairScores"] = {seed: score / 32 for seed, score in sorted(pairs.items())}
    if stage_outcomes:
        result["opponentRoundsByStage"] = {stage: dict(counts) for stage, counts in sorted(stage_outcomes.items())}
        if args.pair_details:
            result["opponentRoundsByPair"] = round_outcomes_by_pair
    if all_critic_pairs:
        result["criticByStage"] = summarize_critic(all_critic_pairs)
        if args.pair_details:
            result["criticForecastsByPair"] = all_critic_pairs
    pending = output / "report.pending"
    pending.write_text(json.dumps(result, indent=2) + "\n")
    pending.replace(output / "report.json")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
