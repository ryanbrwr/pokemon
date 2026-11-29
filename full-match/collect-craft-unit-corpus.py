#!/usr/bin/env python3
"""Capture Craft actions with the native board, bench, shop, and legal targets."""

if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("craft-corpus")

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import fcntl
import gzip
import json
from pathlib import Path
import random


ROOT = Path(__file__).resolve().parents[1]
ABLATION = __import__("preparation-ablation")
PHASES = {"teacher": (1_410_101_001, 2_000), "recovery-1": (1_510_101_001, 512),
          "recovery-2": (1_610_101_001, 512), "smoke": (1_710_101_001, 4)}
PAIRS_PER_SHARD = 2


def capture(output, bundle, checkpoint, intervention, stage, prelude, workers, shard):
    first_seed, count, split = shard
    archive = output / split / f"{first_seed}.jsonl.gz"
    receipt = archive.with_suffix(".receipt.json")
    if archive.is_file() and receipt.is_file():
        saved = json.loads(receipt.read_bytes())
        if (saved["seeds"] == list(range(first_seed, first_seed + count)) and
                saved["archiveSha256"] == ABLATION.digest(archive)):
            return saved["labeledMenus"]
    archive.parent.mkdir(parents=True, exist_ok=True)
    directory = archive.parent / f"{first_seed}-native"
    directory.mkdir(exist_ok=True)
    report = directory / "craft-units.jsonl.gz"
    if not report.is_file():
        command = ["sh", "full-match/run-native.sh", "--rl-full-actions", f"--rl-eval={checkpoint}",
                   f"--opponent={ABLATION.CRAFT}", "--rl-eval-best-within-kind", "--capture-craft-trajectory",
                   "--capture-craft-units", f"--capture-craft-trajectory-through-stage={stage}",
                   f"--capture-craft-trajectory-prelude-actions={prelude}", "--rl-eval-start-stage=60",
                   f"--seed={first_seed - 1_000_000}", f"--validation-games={2 * count}",
                   f"--workers={workers}", f"--output={directory}"]
        if intervention:
            command.append(f"--rl-eval-preparation-intervention={intervention}")
        ABLATION.execute_native_shard(command, bundle, directory)
    expected = [seed for seed in range(first_seed, first_seed + count) for _ in range(2)]
    labels = Counter()
    by_game = Counter()
    with gzip.open(report, "rt") as file:
        header = json.loads(next(file))
        games = header["results"]
        if [row["seed"] for row in games] != expected or header["intervention"] != intervention:
            raise ValueError(f"Unexpected corpus schedule or decoder in {report}")
        if prelude and any(not game.get("craftTrajectoryPrelude") for game in games):
            raise ValueError("Recovery corpus is missing learner decisions.")
        for line in file:
            row = json.loads(line)
            decision = row["decision"]
            options, actions, index = decision["options"], decision["actions"], decision["chosen"]
            ctx = decision["unitContext"]
            if (not 0 <= row["game"] < len(games) or len(actions) != len(options) or not 0 <= index < len(options)
                    or any(key not in ctx for key in ("board", "shop", "items", "choices"))):
                raise ValueError("Missing entity observation or inconsistent native action menu.")
            labels[options[index]["kind"]] += 1
            by_game[row["game"]] += 1
    if not labels or any(game["labels"] != by_game[index] for index, game in enumerate(games)):
        raise ValueError("Corpus shard has missing labeled decisions.")
    report.replace(archive)
    ABLATION.write_json(receipt, {"seeds": list(range(first_seed, first_seed + count)),
                                 "labeledMenus": sum(labels.values()), "labelsByKind": labels,
                                 "archiveSha256": ABLATION.digest(archive)})
    return sum(labels.values())


def collect(args, output, checkpoint, stage, prelude):
    bundle = output / "self-play.cjs"
    ABLATION.build_bundle(bundle)
    first, games = PHASES[args.phase]
    pairs_per_shard = 1 if args.phase == "smoke" else PAIRS_PER_SHARD
    offsets = list(range(0, games // 2, pairs_per_shard))
    holdout_count = max(1, round(len(offsets) * .2))
    heldout = set(random.Random(first).sample(offsets, holdout_count))
    schedule = [(first + offset, min(pairs_per_shard, games // 2 - offset),
                 "holdout" if offset in heldout else "train") for offset in offsets]
    intervention = ABLATION.ARMS[args.decoder]
    manifest = {"phase": args.phase, "checkpointSha256": ABLATION.digest(checkpoint),
                 "craftSha256": ABLATION.digest(ABLATION.CRAFT), "bundleSha256": ABLATION.digest(bundle),
                 "lastStage": stage, "learnerActionsPerPreparation": prelude,
                 "intervention": intervention, "schedule": [list(shard) for shard in schedule]}
    path = output / "manifest.json"
    if path.exists() and json.loads(path.read_bytes()) != manifest:
        raise ValueError("Corpus manifest is already registered with different inputs.")
    ABLATION.write_json(path, manifest)
    counts = Counter()
    remaining = args.max_new_shards
    planned = []
    for shard in schedule:
        seed, _, split = shard
        archive = output / split / f"{seed}.jsonl.gz"
        saved = archive.is_file() and archive.with_suffix(".receipt.json").is_file()
        if saved or remaining is None or remaining > 0:
            planned.append(shard)
            if not saved and remaining is not None:
                remaining -= 1
    with ThreadPoolExecutor(max_workers=args.parallel) as executor:
        jobs = [executor.submit(capture, output, bundle, checkpoint, intervention, stage, prelude, args.workers, shard)
                for shard in planned]
        for index, (shard, job) in enumerate(zip(planned, jobs), 1):
            counts[shard[2]] += job.result()
            print(f"{index}/{len(schedule)} corpus shards complete.", flush=True)
    result = {"games": 2 * sum(shard[1] for shard in planned), "labeledMenus": counts,
              "manifestSha256": ABLATION.digest(path)}
    ABLATION.write_json(output / ("report.json" if planned == schedule else "progress.json"), result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--phase", choices=PHASES, required=True)
    parser.add_argument("--checkpoint", type=Path)
    parser.add_argument("--decoder", choices=ABLATION.ARMS, default="A")
    parser.add_argument("--parallel", type=int, default=4)
    parser.add_argument("--max-new-shards", type=int, help="Collect at most this many new shards in this invocation.")
    parser.add_argument("--workers", type=int, default=4)
    args = parser.parse_args()
    recovery = args.phase.startswith("recovery")
    if recovery and args.checkpoint is None:
        parser.error("Recovery requires the fitted learner checkpoint.")
    if args.max_new_shards is not None and args.max_new_shards < 1:
        parser.error("Collect at least one new shard.")
    if args.parallel < 1 or not 1 <= args.workers <= 24:
        parser.error("Use at least one parallel shard and 1–24 native workers per shard.")
    output = args.output.resolve()
    checkpoint = (args.checkpoint or ABLATION.CHECKPOINT).resolve()
    output.mkdir(parents=True, exist_ok=True)
    with (output / "run.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        collect(args, output, checkpoint, 4 if args.phase == "smoke" else 26, 8 if recovery else 0)


if __name__ == "__main__":
    main()
