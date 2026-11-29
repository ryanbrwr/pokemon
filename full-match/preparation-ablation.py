#!/usr/bin/env python3
"""Evaluate frozen Wave 122 in four matched preparation arms against Craft."""

if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("prep-ablation")

import argparse
import fcntl
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
from hashlib import sha256
import json
import os
import re
from pathlib import Path
from random import Random, SystemRandom
from statistics import mean
import subprocess


ROOT = Path(__file__).resolve().parents[1]
CHECKPOINT = ROOT / ".full-build/distributed-rl/checkpoint-122.json"
RESIDUAL = ROOT / ".full-build/distributed-rl/checkpoint-option-residual-w82.json"
CRAFT = ROOT / "full-match/benchmark/practice-policy.json"
ARMS = {"A": None, "B": "budget", "C": "formation", "D": "both"}
STAGES = (4, 13)
SHARD_PAIRS = 8


def json_bytes(value):
    return (json.dumps(value, indent=2, sort_keys=True) + "\n").encode()


def write_json(path, value):
    pending = path.with_suffix(".pending")
    pending.write_bytes(json_bytes(value))
    pending.replace(path)


def digest(path):
    checksum = sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            checksum.update(chunk)
    return checksum.hexdigest()


def prepare(output):
    if (output / "manifest.json").exists():
        return
    blocks = {}
    rng = SystemRandom()
    for index, (name, games) in enumerate((("development", 256), ("selection", 512), ("confirmation", 512))):
        start = rng.randrange(1_100_000_000 + index * 100_000_000,
                              1_190_000_000 + index * 100_000_000)
        blocks[name] = {"firstNativeSeed": start, "games": games}
    reserve = output / "reserved-seeds.json"
    write_json(reserve, {name: blocks[name] for name in ("selection", "confirmation")})
    write_json(output / "manifest.json", {
        "checkpointSha256": digest(CHECKPOINT), "craftSha256": digest(CRAFT),
        "bundleSha256": digest(output / "self-play.cjs"),
        "development": blocks["development"], "reservedSeedsSha256": digest(reserve),
        "arms": ARMS, "primaryStages": STAGES, "earlyWinRateTarget": .25,
        "estimator": "direct non-ghost PvP wins / all direct non-ghost PvP rounds",
        "interval": "95% paired percentile bootstrap, resampling mirrored lobby seeds",
    })


def recover_astral_barrage(bundle, directory, log):
    if not log.is_file():
        return None
    error = log.read_text()
    if "Cannot read properties of undefined (reading 'positionX')" not in error:
        return None
    frame = re.search(r"DelayedCommand\d*\.delayedFunction \(.*?:(\d+):\d+\)", error)
    if not frame:
        return None
    source = bundle.read_text()
    location = int(frame[1]) - 1
    lines = source.splitlines()
    if location < 0 or location >= len(lines) or lines[location].strip() != "targetX: randomTarget.positionX,":
        return None
    pattern = r"( +)([\w$]+\.broadcastAbility\(\{\n +targetX: randomTarget\.positionX,\n +targetY: randomTarget\.positionY\n +\}\);\n +if \(randomTarget\?\.hp > 0\) \{)"
    repaired, copies = re.subn(pattern, r"\1if (!randomTarget) return;\n\1\2", source)
    if copies != 2:
        raise ValueError("Expected two native copies of Astral Barrage.")
    recovery = directory / "astral-barrage-recovery.cjs"
    recovery.write_text(repaired)
    write_json(directory / "simulator-retry.json", {
        "reason": "An Astral Barrage cast without a target attempted to broadcast its target's coordinates.",
        "originalBundleSha256": digest(bundle), "retryBundleSha256": digest(recovery),
    })
    return recovery


def recover_worker_timeout(bundle, directory, log):
    if not log.is_file() or "Self-play match timed out at seed" not in log.read_text():
        return None
    source = bundle.read_text()
    pattern = r'(reject\(new Error\("Self-play match timed out at seed "[^\n]*\n\s*\}, )24e4(\);)'
    extended, count = re.subn(pattern, r"\g<1>72e4\2", source)
    if count != 1:
        return None
    retry = directory / "extended-worker-deadline.cjs"
    retry.write_text(extended)
    write_json(directory / "worker-timeout-retry.json", {
        "originalBundleSha256": digest(bundle), "retryBundleSha256": digest(retry),
        "originalTimeoutSeconds": 240, "retryTimeoutSeconds": 720,
    })
    return retry


def execute_native_shard(command, bundle, directory):
    ordinary = directory / "run.log"
    current, log = bundle, ordinary
    recoveries = (
        (recover_worker_timeout, directory / "timeout-retry.log"),
        (recover_astral_barrage, directory / "retry.log"),
    )

    def recovery():
        for recover, retry_log in recoveries:
            if retry_log == log:
                continue
            revised = recover(current, directory, log)
            if revised:
                return revised, retry_log
        return None

    # Most shards run once. Known deterministic simulator failures and host
    # timeouts can be retried on exactly the same registered lobby seeds.
    for _ in range(3):
        revised = recovery()
        if revised:
            current, log = revised
        try:
            env = dict(os.environ, PAC_NATIVE_BUNDLE=str(current))
            with log.open("w") as output:
                subprocess.run(command, cwd=ROOT, env=env, stdout=output, stderr=subprocess.STDOUT, check=True)
            return
        except subprocess.CalledProcessError:
            if not recovery():
                raise
    raise RuntimeError(f"Native shard exhausted its retry budget at {directory}.")

def run_shard(output, bundle, arm, checkpoint, intervention, first_seed, pairs, workers):
    directory = output / arm / str(first_seed)
    directory.mkdir(parents=True, exist_ok=True)
    report = directory / "validation.json"
    if not report.is_file():
        command = ["sh", "full-match/run-native.sh", "--rl-full-actions", f"--rl-eval={checkpoint}",
                   f"--opponent={CRAFT}", "--rl-eval-best-within-kind", "--capture-opponent-rounds",
                   "--capture-action-audit", f"--seed={first_seed - 1_000_000}",
                   f"--validation-games={2 * pairs}", f"--workers={workers}", f"--output={directory}"]
        if intervention:
            command.append(f"--rl-eval-preparation-intervention={intervention}")
        execute_native_shard(command, bundle, directory)
    trial, = json.loads(report.read_bytes())["validation"]
    contender = trial["contender"]
    if contender.get("preparationIntervention") != intervention or not contender["bestWithinKind"]:
        raise ValueError(f"Unexpected decoder settings in {report}")
    results = trial["results"]
    expected = [seed for seed in range(first_seed, first_seed + pairs) for _ in range(2)]
    if [game["seed"] for game in results] != expected:
        raise ValueError(f"Unexpected mirrored seeds in {report}")
    return arm, results


def arm_stats(games):
    rounds = defaultdict(Counter)
    early_by_pair = defaultdict(Counter)
    actions = Counter()
    prep_cutoffs = prep_actions = score = lobby_wins = 0
    for game in games:
        order = game["order"]
        if Counter(order) != {"challenger": 4, "incumbent": 4}:
            raise ValueError("Expected four Wave 122 seats and four Craft seats.")
        early = early_by_pair[game["seed"]]
        for result in game["opponentRounds"]:
            stage, outcome = result["stage"], result["result"]
            rounds[stage][outcome] += 1
            if STAGES[0] <= stage <= STAGES[1]:
                early[outcome] += 1
        for key, row in game.get("actionAudit", {}).items():
            if key.endswith("/PICK"):
                actions.update(row["actions"])
        prep_cutoffs += game["nativeRL"]["prepCutoffs"]
        prep_actions += game["nativeRL"]["prepActions"]
        score += sum(order[i + 1:].count("incumbent") for i, seat in enumerate(order) if seat == "challenger")
        lobby_wins += order[0] == "challenger"
    wins = sum(row["WIN"] for row in early_by_pair.values())
    total = sum(sum(row.values()) for row in early_by_pair.values())
    if not total:
        raise ValueError("No direct Craft rounds in the primary window.")
    count = len(games)
    return {
        "games": count, "earlyWins": wins, "earlyRounds": total, "earlyWinRate": wins / total,
        "roundsByStage": rounds, "prepActionsPerGame": prep_actions / count,
        "prepCutoffsPerGame": prep_cutoffs / count, "pickXpPerGame": actions["xp"] / count,
        "pickRepositionsPerGame": actions["reposition"] / count, "pickActions": actions,
        "craftScore": score / (16 * count), "lobbyWins": lobby_wins,
    }, early_by_pair


def paired_delta(left, right):
    seeds = sorted(left)
    if set(seeds) != set(right):
        raise ValueError("The arms must have identical mirrored seeds.")
    rows = [(left[seed]["WIN"], sum(left[seed].values()), right[seed]["WIN"], sum(right[seed].values())) for seed in seeds]
    def delta(sample):
        wins, total, control_wins, control_total = map(sum, zip(*sample))
        return wins / total - control_wins / control_total
    rng = Random(246031)
    draws = sorted(delta(rng.choices(rows, k=len(rows))) for _ in range(10_000))
    return {"difference": delta(rows), "interval95": [draws[250], draws[9749]]}


def simulator_retries(run):
    return [{"arm": file.parent.parent.name, "firstNativeSeed": int(file.parent.name), **json.loads(file.read_bytes())}
            for file in sorted(run.glob("*/*/simulator-retry.json"))]


def evaluate(run, bundle, arms, seed, pairs, parallel, workers):
    games = defaultdict(list)
    with ThreadPoolExecutor(max_workers=parallel) as pool:
        tasks = [pool.submit(run_shard, run, bundle, arm, checkpoint, intervention,
                             seed + offset, min(SHARD_PAIRS, pairs - offset), workers)
                 for offset in range(0, pairs, SHARD_PAIRS)
                 for arm, (checkpoint, intervention) in arms.items()]
        for index, task in enumerate(as_completed(tasks), 1):
            arm, results = task.result()
            games[arm].extend(results)
            print(f"{index}/{len(tasks)} shards complete. Arm {arm} has {len(games[arm])} games.", flush=True)
    stats, rounds = {}, {}
    for arm in arms:
        stats[arm], rounds[arm] = arm_stats(games[arm])
    return stats, rounds


def registered_candidate(output, args, bundle, registration, manifest):
    candidate = args.candidate.resolve()
    candidate_hash = digest(candidate)
    header = json.loads(candidate.read_bytes())
    fit_hash = None
    if "unitImitation" in header:
        fit_path = args.fit_report or candidate.with_name("fit.json")
        fit = json.loads(fit_path.read_bytes())
        if (fit["checkpointSha256"] != candidate_hash or fit["intervention"] != ARMS[args.decoder]
                or not fit["fullTeacherCorpus"] or not fit["heldOutGatePassed"]
                or set(fit["trainingSeeds"]) & set(fit["holdoutSeeds"])):
            raise ValueError("This exact unit policy must pass its seed-disjoint held-out agreement gate.")
        fit_hash = digest(fit_path)
    identity = {
        "candidateSha256": candidate_hash, "intervention": ARMS[args.decoder], "fitReportSha256": fit_hash,
        "wave122Sha256": digest(CHECKPOINT), "existingResidualSha256": digest(RESIDUAL),
        "bundleSha256": digest(bundle), "manifestSha256": digest(output / "manifest.json"),
        "minimumEarlyWinRate": manifest["earlyWinRateTarget"],
        "minimumCraftGainOverWave122": args.minimum_craft_gain,
    }
    candidate_key = sha256(json_bytes({k: identity[k] for k in ("candidateSha256", "intervention")})).hexdigest()
    selection = output / "selection" / candidate_key
    run = selection if args.block == "selection" else output / "confirmation"
    if args.block == "confirmation":
        selected = json.loads((selection / "report.json").read_bytes())
        if selected["registration"] != identity or not selected["gatesPassed"]:
            raise ValueError("Confirmation requires passing selection under the same registered policy and thresholds.")
    run.mkdir(parents=True, exist_ok=True)
    lock_path = run / "registration.json"
    if lock_path.exists():
        if json.loads(lock_path.read_bytes()) != identity:
            raise ValueError("This evaluation is already registered with different inputs.")
    else:
        write_json(lock_path, identity)
    result = run / "report.json"
    if result.exists():
        print(f"Already evaluated. Report at {result}")
        return
    # The registration fixes the identity and thresholds before loading the reserved seed block.
    if digest(registration) != manifest["reservedSeedsSha256"]:
        raise ValueError("Reserved seed commitment changed.")
    schedule = json.loads(registration.read_bytes())[args.block]
    arms = {"candidate": (candidate, identity["intervention"]),
            "Wave122": (CHECKPOINT, None), "existingResidual": (RESIDUAL, None)}
    stats, rounds = evaluate(run, bundle, arms, schedule["firstNativeSeed"], schedule["games"] // 2,
                             args.parallel, args.workers)
    comparisons = {control: paired_delta(rounds["candidate"], rounds[control])
                   for control in ("Wave122", "existingResidual")}
    craft_gain = stats["candidate"]["craftScore"] - stats["Wave122"]["craftScore"]
    passed = (stats["candidate"]["earlyWinRate"] >= identity["minimumEarlyWinRate"]
              and comparisons["Wave122"]["interval95"][0] > 0
              and craft_gain >= identity["minimumCraftGainOverWave122"])
    if any(digest(path) != identity[key] for path, key in (
            (candidate, "candidateSha256"), (CHECKPOINT, "wave122Sha256"),
            (RESIDUAL, "existingResidualSha256"), (bundle, "bundleSha256"))):
        raise ValueError("A registered evaluation input changed during execution.")
    write_json(result, {"registration": identity, "arms": stats, "pairedEarlyWinRateDeltas": comparisons,
                        "craftGainOverWave122": craft_gain, "gatesPassed": passed,
                        "simulatorRetries": simulator_retries(run)})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--parallel", type=int, default=4)
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--smoke", action="store_true", help="Exercise all four arms on a disposable mirrored pair.")
    parser.add_argument("--block", choices=("development", "selection", "confirmation"), default="development")
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--fit-report", type=Path, help="Unit imitation fit report. Defaults to fit.json beside the checkpoint.")
    parser.add_argument("--decoder", choices=ARMS, default="A")
    parser.add_argument("--minimum-craft-gain", type=float, help="Preregister the required absolute Craft-score gain.")
    args = parser.parse_args()
    if args.parallel < 1 or not 1 <= args.workers <= 24:
        parser.error("Use at least one parallel shard and 1–24 workers per shard.")
    if args.block != "development":
        if args.smoke or not args.candidate or args.minimum_craft_gain is None or not 0 <= args.minimum_craft_gain <= 1:
            parser.error("Selection and confirmation require a candidate and a Craft-score gain from 0 to 1.")
    elif args.candidate or args.fit_report or args.minimum_craft_gain is not None or args.decoder != "A":
        parser.error("Candidate options are for selection and confirmation.")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with (output / "run.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        run_experiment(output, args)


def build_bundle(bundle):
    if bundle.exists():
        return
    pending = bundle.with_suffix(".pending")
    # The cached build plays identical games about 15% faster (see .full-build/experiments/speed*.log).
    subprocess.run(["node", "full-match/build-native-cached.cjs", str(pending)], cwd=ROOT, check=True,
                   env=dict(os.environ, NODE_PATH=str(ROOT / ".upstream/node_modules")))
    pending.replace(bundle)


def run_experiment(output, args):
    bundle = output / "self-play.cjs"
    build_bundle(bundle)
    prepare(output)
    manifest = json.loads((output / "manifest.json").read_bytes())
    if (manifest["checkpointSha256"] != digest(CHECKPOINT) or manifest["craftSha256"] != digest(CRAFT) or
        manifest["bundleSha256"] != digest(bundle) or manifest["arms"] != ARMS):
        raise ValueError("A frozen input changed after registering the ablation.")
    if args.block != "development":
        candidate_bundle = output / "candidate-self-play.cjs"
        build_bundle(candidate_bundle)
        return registered_candidate(output, args, candidate_bundle, output / "reserved-seeds.json", manifest)
    run = output / ("smoke" if args.smoke else "development")
    run.mkdir(exist_ok=True)
    block = manifest["development"]
    seed = 1_000_237_381 if args.smoke else block["firstNativeSeed"]
    pairs = 1 if args.smoke else block["games"] // 2
    workers = min(args.workers, 2) if args.smoke else args.workers
    arms = {arm: (CHECKPOINT, intervention) for arm, intervention in ARMS.items()}
    stats, rounds = evaluate(run, bundle, arms, seed, pairs, args.parallel, workers)
    contrasts = {"budgetWithoutFormation": ("B", "A"), "formationWithoutBudget": ("C", "A"),
                 "both": ("D", "A"), "budgetWithFormation": ("D", "C"), "formationWithBudget": ("D", "B")}
    write_json(run / "report.json", {"manifestSha256": digest(output / "manifest.json"),
                                   "arms": stats, "simulatorRetries": simulator_retries(run), "pairedEarlyWinRateDeltas": {
                                       name: paired_delta(rounds[left], rounds[right])
                                       for name, (left, right) in contrasts.items()}})


if __name__ == "__main__":
    main()
