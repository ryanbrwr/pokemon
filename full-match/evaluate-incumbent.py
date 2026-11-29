"""Run or publish an exact-checkpoint comparison against the current incumbent."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("evaluate-incumbent")

import argparse
import fcntl
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys

from benchmark_data import matches_incumbent


ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / ".full-build/distributed-rl"


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def read(path):
    try:
        return json.loads(path.read_text())
    except FileNotFoundError:
        return {}


def reverse_comparison(report, opponent):
    low, high = report["interval95"]
    return {**report, "checkpointSha256": report["opponentSha256"],
            "opponentSha256": report["checkpointSha256"], "opponent": opponent.name,
            "score": 1 - report["score"], "interval95": [1 - high, 1 - low],
            "challengerPlacements": [report["games"] - count for count in report["challengerPlacements"]],
            "pairScores": {seed: 1 - score for seed, score in report["pairScores"].items()},
            "reversedFromCheckpoint": opponent.name}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wave", type=int)
    parser.add_argument("--boat-pool", type=Path)
    parser.add_argument("--local-worker-budget", type=int)
    parser.add_argument("--boat-only", action="store_true")
    parser.add_argument("--boat-dynamic-shards", action="store_true")
    parser.add_argument("--boat-games-per-shard", type=int, choices=(8, 16),
                        help="Use larger mirrored shards on workers that have enough CPU capacity.")
    parser.add_argument("--boat-retained-validation", action="store_true",
                        help="Reuse native evaluation workers and record per-shard timings.")
    parser.add_argument("--boat-shards-per-vm", type=int, choices=(1, 2), default=1)
    args = parser.parse_args()
    if args.boat_games_per_shard and not args.boat_dynamic_shards:
        parser.error("Explicit Boat shard size requires dynamic Boat shards.")
    if args.boat_shards_per_vm == 2 and (not args.boat_retained_validation or
                                        not args.boat_dynamic_shards or args.boat_games_per_shard == 16):
        parser.error("Two validation shards per VM require dynamic retained Boat workers and eight games per shard.")
    if args.boat_retained_validation and not (args.boat_only and args.boat_pool):
        parser.error("Retained validation requires a Boat-only worker pool.")
    if args.boat_dynamic_shards and not (args.boat_only and args.boat_pool):
        parser.error("Dynamic benchmark shards require a Boat-only pool.")
    folder = DIST / f"wave-{args.wave}"
    checkpoint = DIST / f"checkpoint-{args.wave}.json"
    registry = DIST / "incumbent.json"
    published = folder / "versus-incumbent.json"
    with (folder / "incumbent-benchmark.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        for _ in range(3):
            incumbent = read(registry)
            challenger_hash = digest(checkpoint)
            incumbent_checkpoint = Path(incumbent["checkpoint"])
            incumbent_hash = incumbent["checkpointSha256"]
            incumbent_wave = incumbent["wave"]
            if digest(incumbent_checkpoint) != incumbent_hash:
                raise ValueError("The incumbent checkpoint hash changed.")
            if incumbent_hash == challenger_hash:
                print(f"Wave {args.wave} is the incumbent.")
                return
            existing = next((report for name in ("versus-incumbent.json", "previous.json")
                             if matches_incumbent(report := read(folder / name), challenger_hash, incumbent_hash)), None)
            if existing is None:
                reverse = read(DIST / f"wave-{incumbent_wave}" / "versus-incumbent.json")
                if (matches_incumbent(reverse, incumbent_hash, challenger_hash)
                        and len(reverse.get("challengerPlacements", [])) == 8
                        and len(reverse.get("pairScores", {})) == reverse["seedPairs"]):
                    existing = reverse_comparison(reverse, incumbent_checkpoint)
            if existing is None:
                output = folder / f"incumbent-{incumbent_wave}-{challenger_hash[:12]}-{incumbent_hash[:12]}"
                seed = 200_000_001 + int(sha256(f"{args.wave}:{challenger_hash}:{incumbent_hash}".encode()).hexdigest()[:8], 16) % 1_800_000_000
                compare = [
                    sys.executable, "full-match/compare-checkpoints.py", str(checkpoint), str(incumbent_checkpoint), str(output),
                    "--label", f"Wave {incumbent_wave}", "--first-seed", str(seed), "--games", "128",
                    "--shards", str(128 // (args.boat_games_per_shard or 8)) if args.boat_dynamic_shards else "8",
                    "--workers-per-shard", "16" if args.boat_pool else "2",
                    "--best-within-kind", "--control-best-within-kind", "--pair-details",
                ]
                if args.boat_pool:
                    compare.extend(("--boat-pool", str(args.boat_pool.resolve())))
                if args.local_worker_budget is not None:
                    compare.extend(("--local-worker-budget", str(args.local_worker_budget)))
                if args.boat_only:
                    compare.append("--boat-only")
                if args.boat_dynamic_shards:
                    compare.append("--boat-dynamic-shards")
                if args.boat_retained_validation:
                    compare.extend(("--boat-retained-validation", "--boat-validation-timing"))
                if args.boat_shards_per_vm > 1:
                    compare.extend(("--boat-shards-per-vm", str(args.boat_shards_per_vm)))
                subprocess.run(compare, cwd=ROOT, check=True)
                existing = read(output / "report.json")
            if not matches_incumbent(existing, challenger_hash, incumbent_hash):
                raise ValueError("The incumbent benchmark returned different checkpoints or settings.")
            if digest(checkpoint) != challenger_hash or read(registry).get("checkpointSha256") != incumbent_hash:
                continue
            pending = published.with_suffix(".pending")
            pending.write_text(json.dumps({**existing, "incumbentWave": incumbent_wave,
                                          "label": f"Wave {incumbent_wave}"}) + "\n")
            os.replace(pending, published)
            return
    raise RuntimeError("Checkpoint changed repeatedly during incumbent evaluation.")


if __name__ == "__main__":
    main()
