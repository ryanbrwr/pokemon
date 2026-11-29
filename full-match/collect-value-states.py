#!/usr/bin/env python3
"""Collect Craft lobbies with occasional random spending intents for the placement value model."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("collect-value")

import argparse
from base64 import b64decode
from concurrent.futures import ThreadPoolExecutor, as_completed
import gzip
import json
import subprocess

swap = __import__("preparation-control-swap")
ablation = swap.ablation
OUTPUT = ablation.ROOT / ".full-build/experiments/value-search"
FIRST_SEED = 1_500_000_001
SHARD_GAMES = 16
REMOTE = r"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
node "$inputs/self-play.cjs" "--candidate=$inputs/craft.json" "--opponent=$inputs/craft.json" --capture-value-states \
  "--explore-spending=$4" "--seed=$2" "--validation-games=$3" --workers=16 "--output=$results" >&2
base64 -w0 "$results/value-states.jsonl.gz"
rm -rf "$results"
"""


def verified(payload, seed):
    lines = gzip.decompress(payload).splitlines()
    games = [json.loads(line) for line in lines[1:]]
    if [game["seed"] for game in games] != [seed + 1_000_000 + index for index in range(SHARD_GAMES)]:
        raise ValueError("Unexpected lobby seeds in the captured shard.")
    return payload


def shard(fleet, corpus, bundle, seed, explore, workers):
    target = corpus / f"{seed}.jsonl.gz"
    if target.is_file():
        return seed
    payload = None
    # Compute runs only on Boat. A failed worker is retired and the shard moves to the next one.
    for _ in range(4):
        machine = fleet.idle.get(timeout=900)
        try:
            response = fleet.call(["exec", "--no-update", "--timeout", "300", "--cwd", fleet.workspace, machine, "--",
                                   "sh", "-c", REMOTE, "value-states", fleet.inputs.name, str(seed), str(SHARD_GAMES),
                                   str(explore)], 340)
            frame = json.loads(response.stdout)
            if response.returncode or frame.get("success") is not True:
                raise ValueError("Remote capture failed: " + frame.get("stderr", "")[-300:])
            payload = verified(b64decode(frame["stdout"]), seed)
            fleet.idle.put(machine)
            break
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            print(f"Boat shard {seed} failed on {machine}: {error}", flush=True)
    if payload is None:
        raise RuntimeError(f"Shard {seed} failed on four Boat workers.")
    pending = target.with_suffix(".pending")
    pending.write_bytes(payload)
    pending.replace(target)
    return seed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--games", type=int, default=8192)
    parser.add_argument("--explore", type=float, default=.3)
    parser.add_argument("--boat", type=int, default=30)
    parser.add_argument("--workers", type=int, default=16)
    args = parser.parse_args()
    if args.games % SHARD_GAMES or not 0 <= args.explore <= 1 or not 1 <= args.boat <= 30:
        parser.error("Use whole 16-game shards, an exploration probability, and at most 30 Boat workers.")
    corpus = OUTPUT / "corpus"
    corpus.mkdir(parents=True, exist_ok=True)
    bundle = OUTPUT / "self-play.cjs"
    ablation.build_bundle(bundle)
    manifest = {"firstSeed": FIRST_SEED, "explore": args.explore, "bundleSha256": ablation.digest(bundle),
                "craftSha256": ablation.digest(ablation.CRAFT), "shardGames": SHARD_GAMES}
    registration = OUTPUT / "corpus-manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != manifest:
        raise ValueError("The registered value corpus inputs changed.")
    ablation.write_json(registration, manifest)
    seeds = [FIRST_SEED + 64 * index for index in range(args.games // SHARD_GAMES)]
    fleet = swap.BoatFleet(OUTPUT, bundle, ablation.CRAFT, args.boat)
    try:
        threads = len(fleet.machines)
        with ThreadPoolExecutor(max_workers=threads) as pool:
            jobs = [pool.submit(shard, fleet, corpus, bundle, seed, args.explore, args.workers) for seed in seeds]
            for index, job in enumerate(as_completed(jobs), 1):
                job.result()
                if index % 16 == 0 or index == len(jobs):
                    print(f"{index}/{len(jobs)} shards captured.", flush=True)
    finally:
        if fleet:
            fleet.close()


if __name__ == "__main__":
    main()
