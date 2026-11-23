#!/usr/bin/env python3
"""Track the last checkpoint that won a mirrored promotion test."""

import argparse
import fcntl
from hashlib import sha256
import json
from pathlib import Path


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("registry", type=Path)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("--wave", required=True, type=int)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    candidate = args.checkpoint.resolve()
    candidate_hash = digest(candidate)
    args.registry.parent.mkdir(parents=True, exist_ok=True)
    with args.registry.with_suffix(".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        incumbent = json.loads(args.registry.read_text()) if args.registry.is_file() else None
        result = None
        if incumbent:
            if digest(Path(incumbent["checkpoint"])) != incumbent["checkpointSha256"]:
                parser.error("The incumbent checkpoint has changed.")
            if not args.report:
                parser.error("Replacing the incumbent requires a mirrored result.")
            result = json.loads(args.report.read_text())
            valid = (result.get("opponentSha256") == incumbent["checkpointSha256"]
                     and result.get("checkpointSha256") == candidate_hash
                     and result.get("games", 0) >= 128
                     and result.get("seedPairs", 0) * 2 == result["games"]
                     and result.get("bestWithinKind") is True
                     and result.get("controlBestWithinKind") is True)
            if not valid:
                parser.error("The result must cover the exact checkpoints in at least 128 mirrored games with the same target selection.")
            low, high = result["interval95"]
            if not 0 <= low <= result["score"] <= high <= 1:
                parser.error("Invalid mirrored confidence interval.")
            if low <= .5:
                print(json.dumps({"promoted": False, "incumbentWave": incumbent["wave"],
                                  "challengerWave": args.wave, "score": result["score"],
                                  "interval95": [low, high]}))
                return
        elif args.report:
            parser.error("Initialize the incumbent before evaluating a candidate.")

        record = {"wave": args.wave, "checkpoint": str(candidate), "checkpointSha256": candidate_hash,
                  "bestWithinKind": True, "promotion": result}
        pending = args.registry.with_suffix(".tmp")
        pending.write_text(json.dumps(record, indent=2) + "\n")
        pending.replace(args.registry)
        print(json.dumps({"promoted": bool(incumbent), "incumbentWave": args.wave,
                          "initialized": incumbent is None}))


if __name__ == "__main__":
    main()
