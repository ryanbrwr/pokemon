#!/usr/bin/env python3
"""Track the last checkpoint that won a mirrored promotion test."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("checkpoint-incumbent")

import argparse
import fcntl
from hashlib import sha256
import json
from pathlib import Path

from benchmark_data import _mirror_interval


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def combine_reports(reports):
    if len(reports) == 1:
        return reports[0]
    settings = (
        "opponentSha256", "checkpointSha256", "actionInterfaceSha256",
        "bestWithinKind", "controlBestWithinKind", "scriptedControl", "challengerStartStage", "challengerLastStage",
        "challengerKindTemperature", "challengerTargetTemperature", "challengerGreedyTargetMix", "challengerPrepReversalPenalty",
        "challengerPrepStateRevisitPenalty", "optionResidual", "nativeBundleSha256",
        "scriptedChallenger", "foundationSha256", "foundationStrategyStage", "foundationLineup", "lineupBias",
        "lineupSelector", "spendingBookSha256",
    )
    first = reports[0]
    pair_totals = {}
    for report in reports:
        if any(report.get(key) != first.get(key) for key in settings):
            raise ValueError("Mirrored reports must use the same checkpoints, actions, and decoding.")
        pairs = report.get("pairScores", {})
        if (not pairs or len(pairs) * 2 != report.get("games")
                or any(not 0 <= score <= 1 or score * 32 != round(score * 32) for score in pairs.values())
                or pair_totals.keys() & pairs.keys()
                or sum(pairs.values()) / len(pairs) != report.get("score")):
            raise ValueError("Mirrored reports must provide distinct seeds and verified pair scores.")
        pair_totals.update((seed, round(score * 32)) for seed, score in pairs.items())
    score, low, high = _mirror_interval(tuple(pair_totals.values()))
    return {
        **{key: first[key] for key in (*settings, "label") if key in first},
        "games": len(pair_totals) * 2, "seedPairs": len(pair_totals),
        "score": score, "interval95": [low, high],
        "firstSeeds": [report["firstSeed"] for report in reports],
        "boatShards": sum(report["boatShards"] for report in reports),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("registry", type=Path)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("--wave", required=True, type=int)
    parser.add_argument("--report", type=Path, action="append",
                        help="Supply every block from a fixed-size mirrored confirmation.")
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
            try:
                result = combine_reports([json.loads(path.read_text()) for path in args.report])
            except ValueError as error:
                parser.error(str(error))
            valid = (result.get("opponentSha256") == incumbent["checkpointSha256"]
                     and result.get("checkpointSha256") == candidate_hash
                     and result.get("games", 0) >= 128
                     and result.get("seedPairs", 0) * 2 == result["games"]
                     and result.get("bestWithinKind") is True
                     and result.get("controlBestWithinKind") is True
                     and not result.get("challengerStartStage")
                     and not result.get("challengerLastStage")
                     and not result.get("challengerPrepReversalPenalty")
                     and not result.get("challengerPrepStateRevisitPenalty")
                     and not result.get("optionResidual")
                     and not result.get("nativeBundleSha256")
                     and not result.get("scriptedControl")
                     and not result.get("scriptedChallenger")
                     and not result.get("foundationSha256")
                     and not result.get("spendingBookSha256"))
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
