#!/usr/bin/env python3
"""Audit Wave 122 and run matched preparation controls on the registered development seeds."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("control-swap")

import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
import fcntl
import json
import os
from random import Random
from statistics import mean, median
from math import floor
from base64 import b64decode
from gzip import decompress
from pathlib import Path
from queue import Queue
import re
import runpy
import shutil
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic, sleep

ablation = __import__("preparation-ablation")
EXPERIMENTS = ablation.ROOT / ".full-build/experiments"
SOURCE = EXPERIMENTS / "preparation-ablation"
OUTPUT = EXPERIMENTS / "preparation-control-swap"
SWAPS = ("learner", "economy", "roster", "both")
LEAVE_ONE_OUT = ("anchor-unmasked", "anchor-loo-rerolls", "anchor-loo-roster", "anchor-loo-items", "anchor-loo-choices")
BOAT_SHARD = r"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
node "$inputs/self-play.cjs" --rl-full-actions "--rl-eval=$inputs/checkpoint.json" "--opponent=$inputs/craft.json" \
  --rl-eval-best-within-kind --capture-opponent-rounds --capture-action-audit --capture-both-board-audits \
  "--seed=$2" "--validation-games=$3" "--workers=$4" "--output=$results" \
  "--rl-eval-preparation-control=$5" "--rl-eval-craft-level-curve=$inputs/curve.json" >&2
node -e '
const trial = require(process.argv[1]).validation[0];
const compact = { validation: [{ contender: { controlSwap: { ...trial.contender.controlSwap, craft: undefined, levels: undefined } },
  results: trial.results.map(({ seed, order, nativeRL, opponentRounds, actionAudit, preFightBoards, controlActions }) =>
    ({ seed, order, nativeRL, opponentRounds, actionAudit, preFightBoards, controlActions })) }] };
process.stdout.write(require("node:zlib").gzipSync(JSON.stringify(compact)).toString("base64"));
' "$results/validation.json"
rm -rf "$results"
"""
FLEET = None


class BoatFleet:
    """Retained Boat workers that play control-swap shards with the registered local bundle."""

    def __init__(self, output, bundle, curve, count):
        self.wave = runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
        self.boat, self.env, self.root = str(self.wave["BOAT"]), self.wave["ENV"], self.wave["ROOT"]
        self.folder = output / "boat"
        self.folder.mkdir(exist_ok=True)
        self.temporary = TemporaryDirectory(prefix="pac-control-swap-")
        source = Path(self.temporary.name) / f"pac-control-swap-{ablation.digest(bundle)[:10]}"
        self.wave["remote_bundle"](source)
        self.inputs = Path(self.temporary.name) / "control-inputs"
        self.inputs.mkdir()
        for name, file in (("self-play.cjs", bundle), ("checkpoint.json", ablation.CHECKPOINT),
                           ("craft.json", ablation.CRAFT), ("curve.json", curve)):
            shutil.copyfile(file, self.inputs / name)
        self.workspace = source.name
        self.pool = self.wave["WarmBoatPool"](source, self.folder)
        granted, _ = self.wave["available_boat_slots"](self.wave["boat_quota"](), count)
        if granted < count:
            raise RuntimeError(f"Boat can start only {granted} of {count} included workers. No workers were started.")
        self.idle = Queue()
        self.machines = []
        print(f"Starting {count} xlarge Boat workers.", flush=True)
        try:
            for index in range(count):
                self.pool.ensure(index, keep=True)
            deadline = monotonic() + 900
            pending = dict(self.pool.vms)
            while pending and monotonic() < deadline:
                for index, vm in list(pending.items()):
                    if self.pool.locate(vm):
                        self.install(vm["id"])
                        del pending[index]
                    elif vm["process"].poll() not in (None, 0):
                        del pending[index]
                sleep(2)
            if not self.machines:
                raise RuntimeError("No Boat worker finished its installation.")
            print(f"{len(self.machines)} Boat workers are ready.", flush=True)
        except BaseException:
            self.close()
            raise

    def call(self, arguments, timeout, **options):
        return subprocess.run([self.boat, *arguments], cwd=self.root, env=self.env, capture_output=True, text=True,
                              timeout=timeout, **options)

    def install(self, machine):
        try:
            self.call(["extend", "--ttl", "5400", "--no-update", machine], 20, check=True)
            self.call(["push", "--no-update", "--to", f"/home/user/{self.workspace}/{self.inputs.name}", machine,
                       str(self.inputs)], 120, check=True)
        except (OSError, subprocess.SubprocessError) as error:
            print(f"Boat worker {machine} could not be installed: {error}", flush=True)
            return
        self.machines.append(machine)
        self.idle.put(machine)

    def play(self, label, seed, games, directory):
        machine = self.idle.get()
        healthy = False
        try:
            response = self.call(["exec", "--no-update", "--timeout", "560", "--cwd", self.workspace, machine, "--",
                                  "sh", "-c", BOAT_SHARD, "control-swap", self.inputs.name, str(seed - 1_000_000),
                                  str(games), str(min(games, 16)), label], 600)
            frame = json.loads(response.stdout)
            (directory / "boat.log").write_text(f"{machine}\n{response.stderr}{frame.get('stderr', '')}")
            if response.returncode or frame.get("success") is not True:
                raise ValueError("Remote control-swap shard failed.")
            report = json.loads(decompress(b64decode(frame["stdout"])))
            healthy = True
            return report
        finally:
            # A failed call can leave a remote game running. That worker takes no further shards.
            if healthy:
                self.idle.put(machine)

    def close(self):
        for vm in self.pool.vms.values():
            identifier = vm.get("id")
            if not identifier and vm.get("log"):
                found = re.search(r"\b(bx_[a-z0-9]+)\b", vm["log"].read_text(errors="replace"))
                identifier = found and found[1]
            if identifier:
                try:
                    self.call(["delete", "--yes", "--no-update", identifier], 30)
                except (OSError, subprocess.SubprocessError):
                    print(f"Delete Boat worker {identifier} by hand.", flush=True)
            if vm.get("process") and vm["process"].poll() is None:
                vm["process"].terminate()
        self.temporary.cleanup()


FIELDS = ("level", "gold", "xp", "field", "countedField", "capacity", "stars", "bench", "completedItems")


def shard(output, bundle, label, seed, pairs, workers, options):
    directory = output / label / str(seed)
    directory.mkdir(parents=True, exist_ok=True)
    report = directory / "validation.json"
    if not report.is_file() and FLEET and not FLEET.idle.empty():
        try:
            ablation.write_json(report, FLEET.play(label, seed, 2 * pairs, directory))
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            raise RuntimeError(f"Boat shard {label}/{seed} failed: {error}. Compute runs only on Boat; rerun to retry.")
    if not report.is_file():
        if not FLEET and not os.environ.get("PAC_ALLOW_LOCAL"):
            raise RuntimeError("Compute runs only on Boat. Use the tracked evaluator: python -m rl.arena (see full-match/rl/arena.py).")
        command = ["sh", "full-match/run-native.sh", "--rl-full-actions", f"--rl-eval={ablation.CHECKPOINT}",
                   f"--opponent={ablation.CRAFT}", "--rl-eval-best-within-kind", "--capture-opponent-rounds",
                   "--capture-action-audit", "--capture-both-board-audits", f"--seed={seed - 1_000_000}",
                   f"--validation-games={2 * pairs}", f"--workers={workers}", f"--output={directory}", *options]
        ablation.execute_native_shard(command, bundle, directory)
    trial, = json.loads(report.read_bytes())["validation"]
    results = trial["results"]
    if label != "original":
        control = trial["contender"]["controlSwap"]
        expected = (label.startswith("anchor"), label in ("economy", "both"), label in ("roster", "both"))
        owned = {"anchor-loo-rerolls": ["reroll"], "anchor-loo-roster": ["buy", "sell"],
                 "anchor-loo-items": ["equip", "combine"], "anchor-loo-choices": ["choice", "town"]}.get(label)
        if control.get("learnerKinds") != owned:
            raise ValueError(f"Unexpected learner-owned decisions in {report}")
        if tuple(control[key] for key in ("anchor", "economy", "roster")) != expected:
            raise ValueError(f"Unexpected preparation controller in {report}")
    if [game["seed"] for game in results] != [i for i in range(seed, seed + pairs) for _ in range(2)]:
        raise ValueError(f"Unexpected mirror schedule in {report}")
    return label, results


def audit(boards):
    by_stage = defaultdict(lambda: defaultdict(list))
    for game in boards:
        for stage, rows in game["preFightBoards"].items():
            for row in rows:
                by_stage[stage][row["policy"]].append(row)
    if set(by_stage["8"]) != {"challenger", "incumbent"}:
        raise ValueError("The pre-combat audit requires both policies at stage 8.")
    return {stage: {policy: {"seats": len(rows), "mean": {field: mean(row[field] for row in rows) for field in FIELDS},
                              "median": {field: median(row[field] for row in rows) for field in FIELDS},
                              "filledCapacity": mean(row["countedField"] >= row["capacity"] for row in rows),
                              "starsPerFieldedUnit": sum(row["stars"] for row in rows) / max(1, sum(row["field"] for row in rows))}
                     for policy, rows in groups.items()} for stage, groups in by_stage.items()}


def schedule(output, bundle, arms, first, pairs, parallel, workers):
    outcomes = defaultdict(list)
    with ThreadPoolExecutor(max_workers=parallel) as pool:
        futures = [pool.submit(shard, output, bundle, label, first + offset,
                               min(ablation.SHARD_PAIRS, pairs - offset), workers, options)
                   for offset in range(0, pairs, ablation.SHARD_PAIRS) for label, options in arms.items()]
        for index, result in enumerate(as_completed(futures), 1):
            label, games = result.result()
            outcomes[label].extend(games)
            print(f"{index}/{len(futures)} shards complete. {label} has {len(outcomes[label])} games.", flush=True)
    return outcomes


def make_curve(board_audit):
    levels = [None] * 24
    level = None
    for stage in range(4, len(levels)):
        observed = board_audit.get(str(stage))
        if observed and "incumbent" in observed:
            level = floor(observed["incumbent"]["median"]["level"] + .5)
        levels[stage] = level
    return levels


def contrasts(rounds):
    seeds = sorted(rounds["learner"])
    if any(set(values) != set(seeds) for values in rounds.values()):
        raise ValueError("All factorial arms must play the same mirrored seeds.")
    rows = [tuple((rounds[arm][seed]["WIN"], sum(rounds[arm][seed].values())) for arm in SWAPS) for seed in seeds]

    def effects(sample):
        rates = [sum(pair[0] for pair in group) / sum(pair[1] for pair in group) for group in zip(*sample)]
        base, economy, roster, combined = rates
        return economy - base, roster - base, combined - base, combined - roster - economy + base

    rng = Random(246031)
    samples = [effects(rng.choices(rows, k=len(rows))) for _ in range(10_000)]
    report = {}
    for label, estimate, values in zip(("economy", "roster", "both", "interaction"), effects(rows), zip(*samples)):
        values = sorted(values)
        report[label] = {"difference": estimate, "interval95": [values[250], values[9749]]}
    return report


def summarize_control(games):
    stats, rounds = ablation.arm_stats(games)
    invalid = {"reposition", "replace", "bench", "move", "switch"}
    movement = Counter()
    for game in games:
        for audited in game["actionAudit"].values():
            movement.update({kind: count for kind, count in audited["actions"].items() if kind in invalid})
    escaped = {kind: count for kind, count in movement.items() if count}
    if escaped:
        raise ValueError(f"Moves escaped the common preparation mask: {escaped}")
    counts = defaultdict(Counter)
    for game in games:
        for stage, actions in game["controlActions"].items():
            counts[stage].update(actions)
    stats["injectedActionsByStage"] = counts
    return stats, rounds


def control_swap(output, bundle, source, first, pairs, args, lineup=False):
    audit_report = OUTPUT / "audit/report.json"
    audited = json.loads(audit_report.read_bytes()) if not args.smoke else None
    if audited and (not audited.get("matchesOriginal") or audited["developmentManifestSha256"] != ablation.digest(source)):
        raise ValueError("The level curve requires a replay-verified audit on the registered development seeds.")
    levels = make_curve(audited["byStage"]) if audited else [None] * 4 + [5] * 20
    curve = output / "craft-level-curve.json"
    ablation.write_json(curve, levels)
    identity = {"developmentManifestSha256": ablation.digest(source), "auditSha256": ablation.digest(audit_report) if audited else None,
                "bundleSha256": ablation.digest(bundle), "levelCurveSha256": ablation.digest(curve),
                "gamesPerArm": 2 * pairs, "cappedCraftCalibrationGames": 2 * min(pairs, 32),
                "minimumActionableGain": .10, "primaryStages": ablation.STAGES,
                **({"design": "lineup-pass", "placement": "No arm may move or switch units. Every arm ends each preparation with Craft's team choice and placement, then Craft's formation step. Items stay with the learner.",
                    "anchor": "Unmasked Craft preparation through the native cap."} if lineup else {}),
                "economy": "Force legal XP in PICK whenever below the audit median at stages 4–23. Block learner XP across all action windows on those stages. Learner controls rerolls and advance.",
                "roster": "Craft buy and sell choices in every live shop window plus team ranking for empty slots. All arms mask bench movement and moves on full boards.",
                "cappedCraft": "Full Craft preparation through the legal move mask and native cap. Challenger Craft prepares sequentially after normal Craft, with Craft control outside preparation."}
    registration = output / "manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != json.loads(ablation.json_bytes(identity)):
        raise ValueError("The registered control-swap inputs changed.")
    ablation.write_json(registration, identity)
    options = {arm: [f"--rl-eval-preparation-control={arm}", f"--rl-eval-craft-level-curve={curve}"]
               for arm in (*SWAPS, "anchor", "anchor-unmasked")}
    anchor = "anchor-unmasked" if lineup else "anchor"
    options.pop("anchor" if lineup else "anchor-unmasked")
    calibration = schedule(output, bundle, {anchor: options.pop(anchor)}, first, min(pairs, 32), args.parallel, args.workers)[anchor]
    calibration_stats, _ = ablation.arm_stats(calibration) if lineup else summarize_control(calibration)
    ablation.write_json(output / "calibration.json", {
        "manifestSha256": ablation.digest(registration), "cappedCraft": calibration_stats,
        "simulatorRetries": ablation.simulator_retries(output)})
    outcomes = schedule(output, bundle, options, first, pairs, args.parallel, args.workers)
    stats, rounds = {}, {}
    for arm in SWAPS:
        stats[arm], rounds[arm] = summarize_control(outcomes[arm])
    ablation.write_json(output / "report.json", {"manifestSha256": ablation.digest(registration),
                          "arms": stats, "cappedCraft": calibration_stats, "pairedEarlyDeltas": contrasts(rounds),
                          "boardAudit": {arm: audit(outcomes[arm]) for arm in SWAPS},
                          "simulatorRetries": ablation.simulator_retries(output)})


def placement_delta(left, right):
    def by_seed(games):
        scores = defaultdict(list)
        for game in games:
            order = game["order"]
            scores[game["seed"]].append(sum(order[index + 1:].count("incumbent")
                                            for index, seat in enumerate(order) if seat == "challenger") / 16)
        return {seed: mean(values) for seed, values in scores.items()}
    first, second = by_seed(left), by_seed(right)
    if set(first) != set(second):
        raise ValueError("The arms must have identical mirrored seeds.")
    deltas = [first[seed] - second[seed] for seed in sorted(first)]
    rng = Random(246031)
    draws = sorted(mean(rng.choices(deltas, k=len(deltas))) for _ in range(10_000))
    return {"difference": mean(deltas), "interval95": [draws[250], draws[9749]]}


def leave_one_out(output, bundle, source, first, pairs, args):
    curve = OUTPUT / "lineup/craft-level-curve.json"
    identity = {"developmentManifestSha256": ablation.digest(source), "bundleSha256": ablation.digest(bundle),
                "levelCurveSha256": ablation.digest(curve), "gamesPerArm": 2 * pairs, "primaryStages": ablation.STAGES,
                "design": "Unmasked Craft preparation through the native cap, with one decision set handed to the learner.",
                "arms": {"anchor-loo-rerolls": "Learner owns shop refreshes. Craft shops again after each one.",
                         "anchor-loo-roster": "Learner owns buys and sells and sees every shop before Craft refreshes it. Craft fields the result.",
                         "anchor-loo-items": "Learner owns item crafting and equipping.",
                         "anchor-loo-choices": "Learner owns draft prompts and carousel movement."}}
    registration = output / "manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != json.loads(ablation.json_bytes(identity)):
        raise ValueError("The registered leave-one-out inputs changed.")
    ablation.write_json(registration, identity)
    global FLEET
    if args.boat and not args.smoke:
        FLEET = BoatFleet(output, bundle, curve, args.boat)
    try:
        options = {arm: [f"--rl-eval-preparation-control={arm}", f"--rl-eval-craft-level-curve={curve}"] for arm in LEAVE_ONE_OUT}
        parallel = max(args.parallel, len(FLEET.machines) + 1) if FLEET else args.parallel
        outcomes = schedule(output, bundle, options, first, pairs, parallel, args.workers)
    finally:
        if FLEET:
            FLEET.close()
            FLEET = None
    stats, rounds = {}, {}
    for arm in LEAVE_ONE_OUT:
        stats[arm], rounds[arm] = ablation.arm_stats(outcomes[arm])
    anchor = LEAVE_ONE_OUT[0]
    ablation.write_json(output / "report.json", {
        "manifestSha256": ablation.digest(registration), "arms": stats,
        "pairedEarlyDeltas": {arm: ablation.paired_delta(rounds[arm], rounds[anchor]) for arm in LEAVE_ONE_OUT[1:]},
        "pairedPlacementDeltas": {arm: placement_delta(outcomes[arm], outcomes[anchor]) for arm in LEAVE_ONE_OUT[1:]},
        "boardAudit": {arm: audit(outcomes[arm]) for arm in LEAVE_ONE_OUT},
        "simulatorRetries": ablation.simulator_retries(output)})


def interface_calibration(output, bundle, source, first, args):
    swap = OUTPUT / "swap"
    calibration = swap / "calibration.json"
    registration = json.loads((swap / "manifest.json").read_bytes())
    if registration["developmentManifestSha256"] != ablation.digest(source):
        raise ValueError("The interface calibration requires matched development seeds.")
    pairs = registration["cappedCraftCalibrationGames"] // 2
    curve = swap / "craft-level-curve.json"
    label = "anchor-unmasked"
    metadata = {"calibrationSha256": ablation.digest(calibration), "bundleSha256": ablation.digest(bundle),
                "gamesPerArm": 2 * pairs, "unchanged": ["action cap", "preparation order", "formation pass", "Craft policy"]}
    identity = output / "manifest.json"
    if identity.exists() and json.loads(identity.read_bytes()) != metadata:
        raise ValueError("The registered interface calibration changed.")
    ablation.write_json(identity, metadata)
    options = [f"--rl-eval-preparation-control={label}", f"--rl-eval-craft-level-curve={curve}"]
    unmasked = schedule(output, bundle, {label: options}, first, pairs, args.parallel, args.workers)[label]
    masked = [game for path in (swap / "anchor").glob("*/validation.json")
              for game in json.loads(path.read_bytes())["validation"][0]["results"]]
    stats_unmasked, rounds_unmasked = ablation.arm_stats(unmasked)
    stats_masked, rounds_masked = ablation.arm_stats(masked)
    ablation.write_json(output / "report.json", {"manifestSha256": ablation.digest(identity),
        "masked": stats_masked, "unmasked": stats_unmasked,
        "pairedEarlyDelta": ablation.paired_delta(rounds_unmasked, rounds_masked),
        "stageBoards": {"masked": audit(masked), "unmasked": audit(unmasked)},
        "simulatorRetries": ablation.simulator_retries(output)})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--phase", choices=("audit", "swap", "interface", "lineup", "loo"), default="audit")
    parser.add_argument("--smoke", action="store_true")
    parser.add_argument("--parallel", type=int, default=3)
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--boat", type=int, default=0, help="Start this many xlarge Boat workers for the leave-one-out phase.")
    parser.add_argument("--pairs", type=int, help="Use only the first mirrored development pairs.")
    args = parser.parse_args()
    source = SOURCE / "manifest.json"
    manifest = json.loads(source.read_bytes())
    if args.parallel < 1 or not 1 <= args.workers <= 24:
        parser.error("Use positive shard and worker counts, with at most 24 workers per shard.")
    if args.boat and (args.phase != "loo" or not 1 <= args.boat <= 30):
        parser.error("Boat workers serve the leave-one-out phase, with at most 30 workers.")
    if args.smoke and args.phase not in ("swap", "lineup", "loo"):
        parser.error("Smoke mode exercises the control swap.")
    for key, file in (("checkpointSha256", ablation.CHECKPOINT), ("craftSha256", ablation.CRAFT)):
        if ablation.digest(file) != manifest[key]:
            raise ValueError("The frozen development policy changed.")
    output = OUTPUT / ({"lineup": "lineup-smoke", "loo": "loo-smoke"}.get(args.phase, "smoke") if args.smoke else args.phase)
    output.mkdir(parents=True, exist_ok=True)
    with (output / "run.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        bundle = output / "self-play.cjs"
        ablation.build_bundle(bundle)
        first = manifest["development"]["firstNativeSeed"]
        pairs = manifest["development"]["games"] // 2
        if args.pairs:
            pairs = min(pairs, args.pairs)
        if args.phase == "loo":
            return leave_one_out(output, bundle, source, first, 1 if args.smoke else pairs, args)
        if args.phase == "interface":
            return interface_calibration(output, bundle, source, first, args)
        if args.phase in ("swap", "lineup"):
            return control_swap(output, bundle, source, first, 1 if args.smoke else pairs, args, args.phase == "lineup")
        outcomes = schedule(output, bundle, {"original": []}, first, pairs,
                            args.parallel, args.workers)
        games = outcomes["original"]
        reference = {}
        for path in (SOURCE / "development/A").glob("*/validation.json"):
            trial, = json.loads(path.read_bytes())["validation"]
            for game in trial["results"]:
                reference.setdefault(game["seed"], []).append((game["order"], game["opponentRounds"]))
        audited = defaultdict(list)
        for game in games:
            audited[game["seed"]].append((game["order"], game["opponentRounds"]))
        if dict(audited) != reference:
            raise ValueError("Board audit changed a frozen original-arm outcome.")
        ablation.write_json(output / "report.json", {
            "developmentManifestSha256": ablation.digest(SOURCE / "manifest.json"),
            "bundleSha256": ablation.digest(bundle), "games": len(games), "matchesOriginal": True,
            "byStage": audit(games), "simulatorRetries": ablation.simulator_retries(output),
        })


if __name__ == "__main__":
    main()
