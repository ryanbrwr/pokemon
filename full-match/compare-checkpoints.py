#!/usr/bin/env python3
"""Score two native policies over mirrored lobbies on distinct seeds."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from hashlib import sha256
import json
from math import sqrt
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Lock, Semaphore
from time import perf_counter

from benchmark_data import _mirror_interval, _mirror_points
from boat_scheduler import collect_boat_dynamic
from evaluation_receipts import load_receipt, save_receipt
from native_bundle_overlay import NATIVE_OVERLAY, copy_overlay_sources


ROOT = Path(__file__).resolve().parents[1]
BOAT = ROOT / ".full-build/boat/boat"
CHECK_VALIDATION_INPUTS = r"""
pac_check_validation_inputs() {
  (cd "$1" && sha256sum -c checksums >/dev/null)
  if [ -f "$1/native-runtime-lock.sha256" ]; then
    printf '%s  .upstream/package-lock.json\n' "$(cat "$1/native-runtime-lock.sha256")" | sha256sum -c - >/dev/null
  fi
}
"""
VALIDATION_START = NATIVE_OVERLAY + CHECK_VALIDATION_INPUTS + r"""set -eu
weights=$1
socket=$2
workers=$3
pac_check_validation_inputs "$weights"
if [ -s "$weights/native-overlay.cjs" ]; then
  export PAC_NATIVE_BUNDLE="$PWD/$weights/native-overlay.cjs"
else
  pac_compile_overlay "$weights"
fi
export NODE_PATH="$PWD/.upstream/node_modules"
exec node "$PAC_NATIVE_BUNDLE" --validation-daemon --shard-socket="$socket" --workers="$workers"
"""
REMOTE = NATIVE_OVERLAY + CHECK_VALIDATION_INPUTS + r"""set -eu
weights=$1
control=$2
shift 2
pac_check_validation_inputs "$weights"
if [ -n "${PAC_VALIDATION_SOCKET:-}" ]; then
  :
elif [ -s "$weights/native-overlay.cjs" ]; then
  export PAC_NATIVE_BUNDLE="$PWD/$weights/native-overlay.cjs"
elif [ -s "$weights/self-play.ts" ]; then
  pac_compile_overlay "$weights"
elif [ -s .native-bundle.cjs ]; then
  export PAC_NATIVE_BUNDLE="$PWD/.native-bundle.cjs"
fi
challenger="--rl-eval=$weights/challenger.json"
if [ -f "$weights/scripted-challenger" ]; then
  challenger="--candidate=$weights/challenger.json"
  if [ -f "$weights/spending-book.json" ]; then
    set -- "--spending-book=$weights/spending-book.json" "$@"
  fi
elif [ -f "$weights/foundation.json" ]; then
  if [ -f "$weights/lineup-policy" ]; then
    set -- "--rl-foundation=$weights/foundation.json" --rl-foundation-lineup \
      "--rl-lineup-bias=$(cat "$weights/lineup-policy")" "$@"
    if [ -f "$weights/lineup-selector" ]; then
      set -- --rl-lineup-selector "$@"
    fi
  else
    if [ -f "$weights/strategy-stage" ]; then
      set -- "--rl-foundation-strategy-stage=$(cat "$weights/strategy-stage")" "$@"
    else
      set -- --rl-draft-policy "$@"
    fi
    set -- "--rl-foundation=$weights/foundation.json" --rl-spending-macros "$@"
  fi
else
  set -- --rl-full-actions "$@"
fi
if [ -s "$weights/option-residual-mode" ]; then
  set -- "--rl-eval-option-residual-mode=$(cat "$weights/option-residual-mode")" \
    "--rl-eval-option-residual-early=$weights/option-residual-early.json" \
    "--rl-eval-option-residual-late=$weights/option-residual-late.json" "$@"
fi
set -- "$challenger" "$control=$weights/incumbent.json" --output="$weights/results" "$@"
if [ -n "${PAC_VALIDATION_SOCKET:-}" ]; then
  remaining=150
  until [ -S "$PAC_VALIDATION_SOCKET" ] || [ "$remaining" -eq 0 ]; do
    remaining=$((remaining - 1))
    sleep 0.1
  done
  node -e '
const net = require("node:net");
const [socket, ...args] = process.argv.slice(1);
const client = net.createConnection(socket);
let data = "";
client.setEncoding("utf8");
client.on("connect", () => client.end(JSON.stringify(args)));
client.on("data", chunk => data += chunk);
client.on("end", () => {
  const reply = JSON.parse(data);
  if (!reply.success) throw new Error(reply.error);
  console.error("PAC_BOAT_VALIDATION_NATIVE_MS=" + reply.elapsedMs);
});
client.on("error", error => {
  console.error(error.message);
  process.exitCode = 1;
});
' -- "$PAC_VALIDATION_SOCKET" "$@"
else
  if [ "${PAC_BOAT_VALIDATION_TIMING:-}" = 1 ]; then
    start=$(date +%s%3N)
  fi
  sh full-match/run-native.sh "$@" >&2
  if [ "${PAC_BOAT_VALIDATION_TIMING:-}" = 1 ]; then
    printf 'PAC_BOAT_VALIDATION_NATIVE_MS=%s\n' "$(( $(date +%s%3N) - start ))" >&2
  fi
fi
node -e '
const game = require("./" + process.argv[1]).validation[0];
console.log(JSON.stringify({
  contender: { bestWithinKind: game.contender.bestWithinKind, kindTemperature: game.contender.kindTemperature,
               targetTemperature: game.contender.targetTemperature, greedyTargetMix: game.contender.greedyTargetMix,
               actorStartStage: game.contender.actorStartStage, actorLastStage: game.contender.actorLastStage,
               foundation: game.contender.foundation, spendingMacros: game.contender.spendingMacros,
               draftPolicy: game.contender.draftPolicy, strategyStage: game.contender.strategyStage,
               lineupPolicy: game.contender.lineupPolicy, lineupBias: game.contender.lineupBias,
               lineupSelector: game.contender.lineupSelector, prepReversalPenalty: game.contender.prepReversalPenalty,
               prepStateRevisitPenalty: game.contender.prepStateRevisitPenalty, optionResidual: game.contender.optionResidual,
               spendingBook: Boolean(game.contender.spendingBook), learner: Boolean(game.contender.learner) },
  controlBestWithinKind: game.summary.find(seat => seat.id === "incumbent").bestWithinKind,
  scriptedParticipation: game.summary.find(seat => seat.id === "incumbent").scriptedParticipation,
  pairPoints: game.pairPoints,
  results: game.results.map(({seed, order, opponentRounds, criticForecasts, actionAudit, prefixHashes, preFightBoards, craftParity, lineupDecisions, nativeRL, prepStateVisits}) => ({seed, order, opponentRounds, criticForecasts, actionAudit, prefixHashes, preFightBoards, craftParity, lineupDecisions, nativeRL, prepStateVisits})),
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
    parser.add_argument("--scripted-challenger", action="store_true", help="Evaluate a fixed native search policy.")
    parser.add_argument("--foundation", type=Path, help="Evaluate a Craft-backed policy with spending and draft interventions.")
    parser.add_argument("--spending-book", type=Path,
                        help="Evaluate the provided spending policy on top of the scripted challenger.")
    parser.add_argument("--foundation-strategy-stage", type=int, default=0,
                        help="Limit the Craft-backed policy to a single preparation intervention and disable draft overrides.")
    parser.add_argument("--foundation-lineup", action="store_true",
                        help="Evaluate a learned gate for native lineup proposals.")
    parser.add_argument("--foundation-lineup-bias", type=float, default=.7)
    parser.add_argument("--foundation-lineup-selector", action="store_true",
                        help="Evaluate selection among several confirmed native lineup proposals.")
    parser.add_argument("--challenger-start-stage", type=int, default=0)
    parser.add_argument("--challenger-last-stage", type=int, default=0,
                        help="Return the challenger to the scripted policy after this stage.")
    parser.add_argument("--board-audit", action="store_true")
    parser.add_argument("--action-audit", action="store_true", help="Count native actions and repeated shop locks by stage.")
    parser.add_argument("--prep-reversal-audit", action="store_true", help="Count immediate preparation reversals without applying an exploration penalty.")
    parser.add_argument("--capture-prep-state-visits", action="store_true")
    parser.add_argument("--challenger-prep-state-revisit-penalty", type=float, default=0)
    parser.add_argument("--challenger-prep-reversal-penalty", type=float, default=0,
                        help="Explicitly apply a preparation reversal penalty to the challenger for a decoder ablation.")
    parser.add_argument("--craft-parity", action="store_true", help="Check Craft preparation actions against the learner's legal menu.")
    parser.add_argument("--scripted-participation", type=float, default=1,
                        help="Fraction of stages in which the scripted opponent prepares.")
    parser.add_argument("--critic-audit", action="store_true", help="Measure pre-action placement forecasts against actual finishes.")
    parser.add_argument("--critic-features", action="store_true", help="Export the frozen critic inputs for offline fitting.")
    parser.add_argument("--challenger-kind-temperature", type=float, default=1,
                        help="Adjust the neural policy's choice of action kind in the scripted benchmark.")
    parser.add_argument("--challenger-target-temperature", type=float, default=1,
                        help="Adjust sampling within each legal action kind in the scripted benchmark.")
    parser.add_argument("--challenger-greedy-target-mix", type=float, default=0)
    parser.add_argument("--boat-pool", type=Path, action="append", default=[],
                        help="Reuse warm VMs from a training wave's active-boat.json. Repeat to combine pools.")
    parser.add_argument("--boat-only", action="store_true")
    parser.add_argument("--boat-dynamic-shards", action="store_true",
                        help="Queue smaller mirrored shards on the available Boat workers.")
    parser.add_argument("--native-bundle", type=Path,
                        help="Use this prebuilt native validator for every local and Boat shard.")
    parser.add_argument("--option-residual-mode", choices=("target", "joint"))
    parser.add_argument("--option-residual-early", type=Path)
    parser.add_argument("--option-residual-late", type=Path)
    parser.add_argument("--boat-retained-validation", action="store_true",
                        help="Reuse native validation worker pools for direct checkpoint comparisons.")
    parser.add_argument("--boat-shards-per-vm", type=int, choices=(1, 2), default=1,
                        help="Run two concurrent eight-game shards on each 16-vCPU Boat worker.")
    parser.add_argument("--boat-validation-timing", action="store_true",
                        help="Record Boat setup, transport, native time, and response hashes by mirrored shard.")
    parser.add_argument("--shard-receipts", type=Path,
                        help="Reuse verified complete mirrored shards from this receipt directory.")
    parser.add_argument("--local-worker-budget", type=int,
                        help="Cap the number of native workers across this comparison's local shards.")
    parser.add_argument("--pair-details", action="store_true", help="Record scores by seed for comparisons on the same lobbies.")
    args = parser.parse_args()
    if args.native_bundle is not None and (
            not args.native_bundle.is_file() or not args.native_bundle.stat().st_size):
        parser.error("The native bundle must be a nonempty file.")
    bundle_hash = sha256(args.native_bundle.read_bytes()).hexdigest() if args.native_bundle else None
    residual_files = {"early": args.option_residual_early, "late": args.option_residual_late}
    residual = None
    if args.option_residual_mode or any(residual_files.values()):
        if (not args.native_bundle or not args.best_within_kind or not args.option_residual_mode or
                args.scripted_challenger or args.foundation or
                not all(path and path.is_file() for path in residual_files.values())):
            parser.error("Option residuals require a prebuilt ranked direct-action validator, a mode, and both weights files.")
        residual = {"mode": args.option_residual_mode,
                    **{name: sha256(path.read_bytes()).hexdigest() for name, path in residual_files.items()}}
    if (args.shards < 1 or args.games < 2 or args.games % (2 * args.shards)
            or not 1 <= args.workers_per_shard <= 24):
        parser.error("Each shard needs a positive number of mirrored pairs and one to 24 workers.")
    if args.local_worker_budget is not None and args.local_worker_budget < args.workers_per_shard:
        parser.error("The local worker budget must fit at least one shard.")
    if args.critic_features and not (args.critic_audit and args.pair_details):
        parser.error("Critic features require --critic-audit and --pair-details.")
    if args.craft_parity and (not args.scripted_control or args.challenger_start_stage != 60):
        parser.error("Craft parity requires a scripted benchmark with the learner dormant.")
    games = args.games // args.shards
    if 16 % games:
        parser.error("Use 2, 4, 8, or 16 games per shard to preserve the common seed blocks.")
    if not 0 <= args.scripted_participation <= 1 or args.scripted_participation != 1 and not args.scripted_control:
        parser.error("Participation requires a scripted opponent and a fraction between zero and one.")
    if not 0 <= args.challenger_start_stage <= 60 or args.challenger_start_stage and (
            not args.scripted_control or args.scripted_participation != 1):
        parser.error("A takeover start stage must be between zero and 60, with full-strength scripted control.")
    if args.challenger_last_stage and (not args.challenger_start_stage
                                      or not args.challenger_start_stage <= args.challenger_last_stage <= 60):
        parser.error("The takeover end stage must be at or after its start stage.")
    if args.scripted_control and args.control_best_within_kind:
        parser.error("A scripted opponent has no neural target decoder.")
    if args.foundation and (args.best_within_kind or args.challenger_start_stage
                            or args.scripted_participation != 1 or args.challenger_kind_temperature != 1
                            or args.challenger_target_temperature != 1 or args.challenger_greedy_target_mix):
        parser.error("A foundation benchmark requires full games and the foundation's native action decoder.")
    if not 0 <= args.foundation_strategy_stage <= 60 or args.foundation_strategy_stage and not args.foundation:
        parser.error("A single strategy intervention requires a foundation and a stage from 1 to 60.")
    if args.foundation_lineup and (not args.foundation or args.foundation_strategy_stage):
        parser.error("A learned lineup gate requires a foundation without other interventions.")
    if not -2 <= args.foundation_lineup_bias <= 2 or args.foundation_lineup_bias != .7 and not args.foundation_lineup:
        parser.error("An optional lineup bias from -2 to 2 requires the learned lineup mode.")
    if args.foundation_lineup_selector and not args.foundation_lineup:
        parser.error("Selecting among several proposals requires the learned lineup mode.")
    scripted_challenger = bool(args.scripted_challenger or args.spending_book)
    if args.boat_retained_validation and (not args.boat_only or not args.boat_pool or scripted_challenger or args.foundation):
        parser.error("Retained validation requires a Boat-only direct checkpoint comparison and a worker pool.")
    if args.boat_shards_per_vm == 2 and (
            not args.boat_dynamic_shards or not args.boat_retained_validation or games != 8):
        parser.error("Two validation shards per VM require dynamic retained Boat workers and eight games per shard.")
    if args.boat_validation_timing and not (args.boat_only and args.boat_pool):
        parser.error("Boat validation timing requires a Boat-only comparison and a worker pool.")
    if args.prep_reversal_audit and (scripted_challenger or args.foundation):
        parser.error("Preparation reversal audit requires direct native learner actions.")
    if not 0 <= args.challenger_prep_reversal_penalty <= 2 or args.challenger_prep_reversal_penalty and (
            not args.prep_reversal_audit or not args.scripted_control):
        parser.error("A decoder reversal penalty from zero to two requires a direct Craft audit.")
    if (args.capture_prep_state_visits and (scripted_challenger or args.foundation or not args.scripted_control)
            or not 0 <= args.challenger_prep_state_revisit_penalty <= 2
            or args.challenger_prep_state_revisit_penalty and not args.capture_prep_state_visits):
        parser.error("A preparation state revisit penalty from zero to two requires a direct Craft state audit.")
    if scripted_challenger and (args.foundation or args.best_within_kind or args.challenger_start_stage
                                or args.scripted_participation != 1 or args.challenger_kind_temperature != 1
                                or args.challenger_target_temperature != 1 or args.challenger_greedy_target_mix):
        parser.error("A fixed scripted challenger must control the full game.")
    if (not .25 <= args.challenger_kind_temperature <= 2 or
        args.challenger_kind_temperature != 1 and not args.scripted_control):
        parser.error("Adjusting the action-kind temperature requires a scripted benchmark.")

    if (not .1 <= args.challenger_target_temperature <= 1 or
            args.challenger_target_temperature != 1 and (not args.scripted_control or args.best_within_kind)):
        parser.error("Target temperature requires a scripted benchmark with sampled targets.")

    if (not 0 <= args.challenger_greedy_target_mix < 1 or args.challenger_greedy_target_mix and
            (not args.scripted_control or args.best_within_kind or args.challenger_target_temperature != 1)):
        parser.error("Greedy target mixing requires a scripted benchmark with ordinary sampled targets.")

    challenger = args.challenger.resolve()
    incumbent = args.incumbent.resolve()
    foundation = args.foundation.resolve() if args.foundation else None
    spending_book = args.spending_book.resolve() if args.spending_book else None
    challenger_flag = f"--rl-eval={challenger}"
    action_mode = [] if scripted_challenger else ["--rl-full-actions"]
    if scripted_challenger:
        challenger_flag = f"--candidate={challenger}"
    if spending_book:
        action_mode.append(f"--spending-book={spending_book}")
    if foundation:
        action_mode = [f"--rl-foundation={foundation}"]
        if args.foundation_lineup:
            action_mode.extend(["--rl-foundation-lineup", f"--rl-lineup-bias={args.foundation_lineup_bias}"])
            if args.foundation_lineup_selector:
                action_mode.append("--rl-lineup-selector")
        else:
            intervention = (f"--rl-foundation-strategy-stage={args.foundation_strategy_stage}"
                            if args.foundation_strategy_stage else "--rl-draft-policy")
            action_mode.extend(["--rl-spending-macros", intervention])
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    receipts = args.shard_receipts.resolve() if args.shard_receipts else None
    if receipts:
        receipts.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, PATH=str(Path.home() / ".local/node/bin") + ":" + os.environ["PATH"])
    metadata = {
        "label": args.label,
        "opponent": incumbent.name,
        "opponentSha256": sha256(incumbent.read_bytes()).hexdigest(),
        "checkpointSha256": sha256(challenger.read_bytes()).hexdigest(),
        "actionInterfaceSha256": sha256((ROOT / "full-match/room.ts").read_bytes()).hexdigest(),
        **({"challengerTargetTemperature": args.challenger_target_temperature}
           if args.challenger_target_temperature != 1 else {}),
        **({"challengerGreedyTargetMix": args.challenger_greedy_target_mix}
           if args.challenger_greedy_target_mix else {}),
        **({"challengerPrepReversalPenalty": args.challenger_prep_reversal_penalty}
           if args.challenger_prep_reversal_penalty else {}),
        **({"challengerPrepStateRevisitPenalty": args.challenger_prep_state_revisit_penalty}
           if args.challenger_prep_state_revisit_penalty else {}),
        "bestWithinKind": args.best_within_kind,
        "controlBestWithinKind": args.control_best_within_kind,
        "plannedGames": args.games,
        "firstSeed": args.first_seed,
        **({"scriptedControl": True} if args.scripted_control else {}),
        **({"foundationSha256": sha256(foundation.read_bytes()).hexdigest()} if foundation else {}),
        **({"foundationStrategyStage": args.foundation_strategy_stage} if args.foundation_strategy_stage else {}),
        **({"foundationLineup": True, "lineupBias": args.foundation_lineup_bias} if args.foundation_lineup else {}),
        **({"lineupSelector": True} if args.foundation_lineup_selector else {}),
        **({"spendingBookSha256": sha256(spending_book.read_bytes()).hexdigest()} if spending_book else {}),
        **({"scriptedChallenger": True} if scripted_challenger else {}),
        **({"challengerStartStage": args.challenger_start_stage} if args.challenger_start_stage else {}),
        **({"challengerLastStage": args.challenger_last_stage} if args.challenger_last_stage else {}),
        **({"scriptedParticipation": args.scripted_participation} if args.scripted_participation != 1 else {}),
        **({"challengerKindTemperature": args.challenger_kind_temperature} if args.challenger_kind_temperature != 1 else {}),
    }
    receipt_context = {key: value for key, value in metadata.items() if key not in ("plannedGames", "firstSeed")}
    receipt_context.update({"version": 1, "pairDetails": args.pair_details, "optionResidual": residual})
    staged_inputs = {}
    control_option = "--opponent" if args.scripted_control else "--rl-control"
    local_slots = Semaphore(max(1, (args.local_worker_budget or 16) // args.workers_per_shard))
    worker_directories = {}
    for registry in args.boat_pool:
        if registry.is_file():
            boat_pool = json.loads(registry.read_text())
            for _, vm in sorted(boat_pool["workers"].items(), key=lambda pair: int(pair[0])):
                worker_directories.setdefault(vm, boat_pool["directory"])
    boat_workers = list(worker_directories.items())
    if args.boat_dynamic_shards and (not args.boat_only or not boat_workers):
        parser.error("Dynamic comparison shards require a nonempty Boat-only pool.")
    if args.boat_only and not args.boat_dynamic_shards and len(boat_workers) < args.shards:
        parser.error("A Boat-only comparison needs a VM for every shard.")
    staged_slots = set()
    stage_locks = [Lock() for _ in boat_workers]
    validation_workers = {}

    def close_validation_workers():
        def stop(worker):
            vm, pid = worker
            try:
                stopped = subprocess.run([str(BOAT), "exec", "--kill", str(pid), "--no-update", vm],
                                         cwd=ROOT, env=env, capture_output=True, text=True, timeout=12)
                if stopped.returncode:
                    print(f"Could not stop retained validation worker {pid} on {vm}.", file=sys.stderr)
            except (OSError, subprocess.SubprocessError) as error:
                print(f"Could not stop retained validation worker {pid} on {vm}: {error}", file=sys.stderr)
        if validation_workers:
            with ThreadPoolExecutor(max_workers=min(8, len(validation_workers))) as pool:
                list(pool.map(stop, validation_workers.values()))

    def staged_argument(argument):
        flag, separator, value = argument.partition("=")
        if separator and value in staged_inputs:
            return flag + "=" + str(staged_inputs[value])
        return argument

    def compare(index, weights, boat_slot=None):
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
            if args.scripted_participation != 1:
                options.append(f"--scripted-participation={args.scripted_participation}")
        if args.challenger_start_stage:
            options.append(f"--rl-eval-start-stage={args.challenger_start_stage}")
        if args.challenger_last_stage:
            options.append(f"--rl-eval-last-stage={args.challenger_last_stage}")
        if args.action_audit:
            options.append("--capture-action-audit")
        if args.prep_reversal_audit:
            options.append("--capture-prep-reversals")
        if args.challenger_prep_reversal_penalty:
            options.append(f"--rl-prep-reversal-penalty={args.challenger_prep_reversal_penalty}")
        if args.capture_prep_state_visits:
            options.append("--capture-prep-state-visits")
        if args.challenger_prep_state_revisit_penalty:
            options.append(f"--rl-eval-prep-state-revisit-penalty={args.challenger_prep_state_revisit_penalty}")
        if args.board_audit:
            options.append("--capture-board-audit")
        if args.craft_parity:
            options.append("--capture-craft-parity")
        if args.critic_audit:
            options.append("--capture-critic-features" if args.critic_features else "--capture-critic")
        if args.challenger_kind_temperature != 1:
            options.append(f"--rl-eval-kind-temperature={args.challenger_kind_temperature}")
        if args.challenger_target_temperature != 1:
            options.append(f"--rl-eval-target-temperature={args.challenger_target_temperature}")
        if args.challenger_greedy_target_mix:
            options.append(f"--rl-eval-greedy-target-mix={args.challenger_greedy_target_mix}")
        command = [
            "sh", "full-match/run-native.sh", *action_mode, challenger_flag,
            f"{control_option}={incumbent}", f"--workers={args.workers_per_shard}", f"--output={directory}", *options,
        ]
        if residual:
            command.append(f"--rl-eval-option-residual-mode={residual['mode']}")
            command.extend(f"--rl-eval-option-residual-{name}={path.resolve()}" for name, path in residual_files.items())
        slot = index if boat_slot is None else boat_slot
        physical = slot // args.boat_shards_per_vm
        receipt_identity = None
        if receipts:
            command = [staged_argument(argument) for argument in command]
            receipt_identity = {**receipt_context, "seed": seed, "games": games, "options": options}
        local_identity = {**receipt_identity, "backend": "local", "workers": args.workers_per_shard} if receipt_identity else None
        boat_identity = {**receipt_identity, "backend": "boat", "workers": min(games, 16),
                         "retainedValidation": args.boat_retained_validation} if receipt_identity else None
        identity = boat_identity if physical < len(boat_workers) else local_identity
        result = load_receipt(receipts, identity) if identity else None
        reused = result is not None
        remote = reused and identity is boat_identity
        timing = None
        log_path = output / f"{seed}.log"
        if result is None:
            with log_path.open("a" if args.boat_dynamic_shards else "w") as log:
                if physical < len(boat_workers):
                    vm, workspace = boat_workers[physical]
                    try:
                        started = perf_counter()
                        with stage_locks[physical]:
                            if physical not in staged_slots:
                                subprocess.run([str(BOAT), "push", "--no-update", "--to",
                                                f"/home/user/{workspace}/{weights.name}", vm, str(weights)],
                                               cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=45, check=True)
                                staged_slots.add(physical)
                        workers = str(min(games, 16))
                        transport_env = []
                        if args.boat_retained_validation:
                            lane = slot % args.boat_shards_per_vm
                            socket = f"/tmp/{weights.name}-validation-{lane}.sock"
                            if slot not in validation_workers:
                                receipt = subprocess.run([
                                    str(BOAT), "exec", "--detach", "--no-update", "--cwd", workspace, vm,
                                    "--", "sh", "-c", VALIDATION_START, "validation", weights.name, socket, workers,
                                ], cwd=ROOT, env=env, capture_output=True, text=True, timeout=20, check=True)
                                validation_workers[slot] = (vm, int(json.loads(receipt.stdout)["pid"]))
                            transport_env.append(f"PAC_VALIDATION_SOCKET={socket}")
                        if args.boat_validation_timing:
                            transport_env.append("PAC_BOAT_VALIDATION_TIMING=1")
                        sent = perf_counter()
                        response = subprocess.run([
                            str(BOAT), "exec", "--no-update", "--timeout", "240", "--cwd", workspace, vm,
                            "--", *(["env", *transport_env] if transport_env else []),
                            "sh", "-c", REMOTE, "compare", weights.name, control_option,
                            f"--workers={workers}", *options,
                        ], cwd=ROOT, env=env, capture_output=True, text=True, timeout=260)
                        received = perf_counter()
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
                        if args.boat_validation_timing:
                            native_times = [int(line.partition("=")[2]) for line in frame.get("stderr", "").splitlines()
                                            if line.startswith("PAC_BOAT_VALIDATION_NATIVE_MS=")]
                            if len(native_times) != 1 or native_times[0] < 0:
                                raise ValueError("Remote comparison returned invalid native timing.")
                            timing = {
                                "slot": slot, "setupMs": round((sent - started) * 1_000),
                                "transportMs": round((received - sent) * 1_000), "nativeMs": native_times[0],
                                "responseSha256": sha256(json.dumps(decoded, sort_keys=True, separators=(",", ":")).encode()).hexdigest(),
                            }
                        result = decoded
                        remote = True
                    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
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
                    result["scriptedParticipation"] = incumbent_result.get("scriptedParticipation", 1)
        played = result["results"]
        if (len(played) != games
                or bool(result["contender"].get("learner")) == scripted_challenger
                or bool(result["contender"].get("foundation")) != bool(foundation)
                or bool(result["contender"].get("spendingBook")) != bool(spending_book)
                or bool(result["contender"].get("lineupPolicy")) != args.foundation_lineup
                or args.foundation_lineup and result["contender"].get("lineupBias", .7) != args.foundation_lineup_bias
                or bool(result["contender"].get("lineupSelector")) != args.foundation_lineup_selector
                or result["contender"].get("prepReversalPenalty", 0) != args.challenger_prep_reversal_penalty
                or result["contender"].get("prepStateRevisitPenalty", 0) != args.challenger_prep_state_revisit_penalty
                or foundation and (bool(result["contender"].get("spendingMacros")) == args.foundation_lineup
                                   or bool(result["contender"].get("draftPolicy")) !=
                                   (not args.foundation_strategy_stage and not args.foundation_lineup)
                                   or result["contender"].get("strategyStage", 0) != args.foundation_strategy_stage)
                or bool(result["contender"].get("bestWithinKind")) != args.best_within_kind
                or result["contender"].get("kindTemperature", 1) != args.challenger_kind_temperature
                or result["contender"].get("targetTemperature", 1) != args.challenger_target_temperature
                or result["contender"].get("greedyTargetMix", 0) != args.challenger_greedy_target_mix
                or result["contender"].get("actorStartStage", 0) != args.challenger_start_stage
                or result["contender"].get("actorLastStage", 0) != args.challenger_last_stage
                or bool(result.get("controlBestWithinKind")) != args.control_best_within_kind
                or result.get("scriptedParticipation", 1) != args.scripted_participation):
            raise ValueError(f"Unexpected evaluation settings in shard {seed}")
        selected_residual = result["contender"].get("optionResidual")
        if (residual is None and selected_residual is not None or residual is not None and (
                not isinstance(selected_residual, dict) or selected_residual.get("mode") != residual["mode"] or
                any(selected_residual.get(name, {}).get("hash") != residual[name] for name in residual_files))):
            raise ValueError(f"Unexpected option residual in shard {seed}")
        for a, b in zip(played[::2], played[1::2]):
            if a["seed"] != b["seed"]:
                raise ValueError(f"Mismatched mirror seeds in shard {seed}")
        points = _mirror_points({"games": games, "pairPoints": result["pairPoints"],
                                 "seeds": [entry["seed"] for entry in played[::2]]}, seed)
        if len(points) * 2 != games:
            raise ValueError(f"Incomplete mirrored seed pairs in shard {seed}")
        if receipts and list(points) != list(range(seed + 1_000_000, seed + 1_000_000 + games // 2)):
            raise ValueError(f"Native evaluation returned the wrong seed range for shard {seed}")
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
        if args.action_audit and any(not isinstance(game.get("actionAudit"), dict) for game in played):
            raise ValueError(f"Missing native action audit for shard {seed}.")
        action_audits = [game["actionAudit"] for game in played] if args.action_audit else []
        if args.craft_parity and any(not game.get("craftParity") for game in played):
            raise ValueError(f"Missing Craft parity audit for shard {seed}.")
        craft_audits = [game["craftParity"] for game in played] if args.craft_parity else []
        prefixes = {played[i]["seed"]: [played[i].get("prefixHashes"), played[i + 1].get("prefixHashes")]
                    for i in range(0, len(played), 2)} if args.challenger_start_stage else {}
        boards = {played[i]["seed"]: [played[i]["preFightBoards"], played[i + 1]["preFightBoards"]]
                  for i in range(0, len(played), 2)} if args.board_audit else {}
        lineup = Counter()
        if args.foundation_lineup:
            for game in played:
                decisions = game["lineupDecisions"]
                if not 0 <= decisions["accepted"] <= decisions["proposed"]:
                    raise ValueError(f"Invalid lineup decisions in shard {seed}.")
                if args.foundation_lineup_selector and not (
                    0 <= decisions["selectedAlternate"] <= min(decisions["accepted"], decisions["multiChoice"])
                    and 0 <= decisions["multiChoice"] <= decisions["proposed"]
                    and decisions["alternatives"] == decisions["proposed"] + decisions["multiChoice"]
                ):
                    raise ValueError(f"Invalid lineup options in shard {seed}.")
                lineup.update(decisions)
        reversals = Counter()
        if args.prep_reversal_audit:
            for game in played:
                counts = game.get("nativeRL", {}).get("prepReversals", {})
                if any(not isinstance(counts.get(field), int) for field in (
                        "lockOffered", "lockSelected", "moveOffered", "moveSelected")) or any(
                        not 0 <= counts[kind + "Selected"] <= counts[kind + "Offered"] for kind in ("lock", "move")):
                    raise ValueError(f"Missing or invalid preparation reversal counts in shard {seed}.")
                reversals.update(counts)
        visits = {}
        if args.capture_prep_state_visits:
            for game in played:
                for stage, row in game["prepStateVisits"].items():
                    if (not all(type(row.get(field)) is int and row[field] >= 0
                                for field in ("moves", "unchanged", "revisits"))
                            or row["unchanged"] + row["revisits"] > row["moves"]):
                        raise ValueError(f"Invalid preparation state counts in shard {seed}.")
                    visits.setdefault(stage, Counter()).update(row)
        if receipts and not reused:
            receipt_result = {"pairPoints": result["pairPoints"], "results": result["results"],
                              "controlBestWithinKind": result.get("controlBestWithinKind", False),
                              "scriptedParticipation": result.get("scriptedParticipation", 1)}
            # The contender's embedded checkpoint is already bound to the receipt identity by its digest.
            receipt_result["contender"] = {**result["contender"], "learner": bool(result["contender"].get("learner")),
                                           "spendingBook": bool(result["contender"].get("spendingBook"))}
            save_receipt(receipts, boat_identity if remote else local_identity, receipt_result)
        return points, placements, round_pairs, critic_pairs, action_audits, prefixes, boards, craft_audits, lineup, reversals, visits, remote, seed, timing, reused

    pairs = {}
    remote_count = 0
    all_placements = []
    stage_outcomes = {}
    round_outcomes_by_pair = {}
    all_critic_pairs = {}
    action_summary = {}
    all_prefixes = {}
    all_boards = {}
    craft_summary = {}
    lineup_summary = Counter()
    reversal_summary = Counter()
    visit_summary = {}
    validation_timings = {}
    reused_count = 0
    reused_remote_count = 0
    checkpoints = (json.loads(path.read_text()) for path in (challenger, incumbent))
    overlay_fields = {"preparationActionPrior", "kindOptions", "fightActionPrior", "moveIntents",
                      "lateBoardEffects", "optionResidual", "optionReadout", "moveVisitReadout", "stage20TownEconomy", "stage20PaidBias", "earlyMarket"}
    new_policy_inputs = any(overlay_fields.intersection(model) for model in checkpoints)
    overlay_required = (args.scripted_control or args.critic_audit or args.action_audit or args.prep_reversal_audit or args.board_audit
                        or args.craft_parity or new_policy_inputs or foundation is not None or scripted_challenger
                        or args.boat_retained_validation)
    concurrency = min(args.shards, len(boat_workers) * args.boat_shards_per_vm) if args.boat_dynamic_shards else args.shards
    with TemporaryDirectory(prefix="pac-mirrors-") as scratch, ExitStack() as cleanup, ThreadPoolExecutor(max_workers=concurrency) as pool:
        cleanup.callback(close_validation_workers)
        weights = Path(scratch) / Path(scratch).name
        weights.mkdir()
        packaged_bundle = None
        if args.native_bundle:
            packaged_bundle = Path(scratch) / "provided-native.cjs"
            shutil.copyfile(args.native_bundle, packaged_bundle)
            if sha256(packaged_bundle.read_bytes()).hexdigest() != bundle_hash:
                raise ValueError("The provided native bundle changed while being staged.")
            env["PAC_NATIVE_BUNDLE"] = str(packaged_bundle)
        elif receipts or overlay_required and not args.boat_only:
            audit = Path(scratch) / "round-audit.cjs"
            subprocess.run([
                str(ROOT / ".upstream/node_modules/.bin/esbuild"), "full-match/self-play.ts",
                "--bundle", "--platform=node", "--format=cjs", "--packages=external", "--tsconfig=tsconfig.full.json",
                f"--outfile={audit}", "--log-level=warning",
            ], cwd=ROOT, env=env, check=True)
            env["PAC_NATIVE_BUNDLE"] = str(audit)
            if receipts:
                packaged_bundle = audit
        if receipts:
            runtime_hash = sha256((ROOT / ".upstream/package-lock.json").read_bytes()).hexdigest()
            receipt_context.update({"nativeBundleSha256": sha256(packaged_bundle.read_bytes()).hexdigest(),
                                    "nativeRuntimeLockSha256": runtime_hash})
            (weights / "native-runtime-lock.sha256").write_text(runtime_hash + "\n")
        if boat_workers or receipts:
            shutil.copyfile(challenger, weights / "challenger.json")
            shutil.copyfile(incumbent, weights / "incumbent.json")
            if scripted_challenger:
                (weights / "scripted-challenger").touch()
            if spending_book:
                shutil.copyfile(spending_book, weights / "spending-book.json")
            if foundation:
                shutil.copyfile(foundation, weights / "foundation.json")
                if args.foundation_lineup:
                    (weights / "lineup-policy").write_text(str(args.foundation_lineup_bias) + "\n")
                if args.foundation_lineup_selector:
                    (weights / "lineup-selector").touch()
                if args.foundation_strategy_stage:
                    (weights / "strategy-stage").write_text(str(args.foundation_strategy_stage) + "\n")
            if packaged_bundle:
                shutil.copyfile(packaged_bundle, weights / "native-overlay.cjs")
            elif overlay_required:
                copy_overlay_sources(ROOT, weights, include_lineup=args.foundation_lineup)
            if residual:
                (weights / "option-residual-mode").write_text(residual["mode"] + "\n")
                for name, path in residual_files.items():
                    shutil.copyfile(path, weights / f"option-residual-{name}.json")
            if receipts:
                verified_inputs = [
                    (challenger, "challenger.json", metadata["checkpointSha256"]),
                    (incumbent, "incumbent.json", metadata["opponentSha256"]),
                ]
                if foundation:
                    verified_inputs.append((foundation, "foundation.json", metadata["foundationSha256"]))
                if spending_book:
                    verified_inputs.append((spending_book, "spending-book.json", metadata["spendingBookSha256"]))
                if residual:
                    verified_inputs.extend((path, f"option-residual-{name}.json", residual[name])
                                           for name, path in residual_files.items())
                for source, filename, expected in verified_inputs:
                    staged = weights / filename
                    if sha256(staged.read_bytes()).hexdigest() != expected:
                        raise ValueError(f"Evaluation input {filename} changed during staging.")
                    staged_inputs[str(source.resolve())] = staged
            (weights / "checksums").write_text("".join(
                f"{sha256(file.read_bytes()).hexdigest()}  {file.name}\n" for file in sorted(weights.iterdir())))
        if args.boat_dynamic_shards:
            results = collect_boat_dynamic(pool, args.shards, range(concurrency),
                                           lambda index, slot: compare(index, weights, slot), set(),
                                           physical_slot=lambda slot: slot // args.boat_shards_per_vm)
        else:
            results = pool.map(lambda index: compare(index, weights), range(args.shards))
        for points, placements, round_pairs, critic_pairs, action_audits, prefixes, boards, craft_audits, lineup, reversals, visits, remote, seed, timing, reused in results:
            if pairs.keys() & points.keys():
                raise ValueError("The mirrored shards contain overlapping seeds.")
            pairs.update(points)
            all_placements.extend(placements)
            all_critic_pairs.update(critic_pairs)
            all_prefixes.update(prefixes)
            all_boards.update(boards)
            lineup_summary.update(lineup)
            reversal_summary.update(reversals)
            for stage, visit in visits.items():
                visit_summary.setdefault(stage, Counter()).update(visit)
            for game in craft_audits:
                for kind, row in game.items():
                    total = craft_summary.setdefault(kind, {"missing": Counter(), "predictedKinds": Counter(), "missingDetails": []})
                    for field in ("attempts", "offered", "compared", "topKind", "topTargetAmongKind"):
                        total[field] = total.get(field, 0) + row[field]
                    for field in ("missing", "predictedKinds"):
                        total[field].update(row.get(field, {}))
                    total["missingDetails"].extend(row.get("missingDetails", []))
            for game in action_audits:
                for stage, row in game.items():
                    total = action_summary.setdefault(stage, {"actions": {}, "consecutiveShopUnlocks": 0,
                                                      "shopAdvanceWhileFillable": 0})
                    for kind, count in row["actions"].items():
                        total["actions"][kind] = total["actions"].get(kind, 0) + count
                    for counter in ("consecutiveShopUnlocks", "shopAdvanceWhileFillable"):
                        total[counter] += row[counter]
            for seed, rounds in round_pairs.items():
                counts_by_stage = {}
                for round_ in rounds:
                    stage, outcome = round_["stage"], round_["result"]
                    stage_outcomes.setdefault(stage, Counter())[outcome] += 1
                    counts_by_stage.setdefault(stage, Counter())[outcome] += 1
                round_outcomes_by_pair[seed] = counts_by_stage
            remote_count += remote
            reused_count += reused
            reused_remote_count += reused and remote
            if timing is not None:
                validation_timings[seed] = timing
    score, low, high = _mirror_interval(tuple(pairs.values()))
    result = {**metadata, "score": score, "interval95": [low, high],
              "games": len(pairs) * 2, "seedPairs": len(pairs), "shards": args.shards,
              "boatShards": remote_count,
              **({"reusedShards": reused_count, "newGames": (args.shards - reused_count) * games,
                  "reusedBoatShards": reused_remote_count,
                  "receiptNativeBundleSha256": receipt_context["nativeBundleSha256"]} if receipts else {}),
              **({"nativeBundleSha256": bundle_hash} if bundle_hash else {}),
              **({"optionResidual": residual} if residual else {}),
              **({"boatWorkers": (concurrency + args.boat_shards_per_vm - 1) // args.boat_shards_per_vm}
                 if args.boat_dynamic_shards else {}),
              **({"boatValidationLanes": concurrency} if args.boat_shards_per_vm > 1 else {}),
              **({"boatRetainedValidation": True} if args.boat_retained_validation else {}),
              **({"boatValidationTimingByShard": validation_timings} if args.boat_validation_timing else {}),
              "challengerPlacements": [all_placements.count(place) for place in range(1, 9)]}
    if args.pair_details:
        result["pairScores"] = {seed: score / 32 for seed, score in sorted(pairs.items())}
    if stage_outcomes:
        result["opponentRoundsByStage"] = {stage: dict(counts) for stage, counts in sorted(stage_outcomes.items())}
        if args.pair_details:
            result["opponentRoundsByPair"] = round_outcomes_by_pair
    if all_boards:
        result["preFightBoardsByPair"] = all_boards
    if all_prefixes:
        result["prefixHashesByPair"] = all_prefixes
    if action_summary:
        result["actionAudit"] = action_summary
    if args.foundation_lineup:
        result["lineupDecisions"] = dict(lineup_summary)
    if args.prep_reversal_audit:
        result["prepReversals"] = dict(reversal_summary)
    if args.capture_prep_state_visits:
        result["prepStateVisits"] = visit_summary
    if craft_summary:
        result["craftParity"] = craft_summary
    if all_critic_pairs:
        result["criticByStage"] = summarize_critic(all_critic_pairs)
        if args.pair_details:
            result["criticForecastsByPair"] = all_critic_pairs
    pending = output / "report.pending"
    pending.write_text(json.dumps(result, indent=2) + "\n")
    pending.replace(output / "report.json")
    print(json.dumps(result))


if __name__ == "__main__":
    from native_fleet import dispatch_supported
    dispatch_supported("compare-checkpoints", "supports-compare", sys.argv[1:])
    main()
