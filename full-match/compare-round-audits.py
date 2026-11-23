#!/usr/bin/env python3
"""Compare two Craft audits with uncertainty clustered by mirrored lobby seed."""

import argparse
import json
from pathlib import Path
from random import Random


def counts_by_seed(report, seeds, stage_limit):
    for seed in seeds:
        wins = draws = total = 0
        for stage, outcomes in report["opponentRoundsByPair"][seed].items():
            if stage_limit is None or int(stage) <= stage_limit:
                wins += outcomes.get("WIN", 0)
                draws += outcomes.get("DRAW", 0)
                total += sum(outcomes.values())
        yield wins, draws, total


def score(counts, indices):
    wins = draws = total = 0
    for index in indices:
        row_wins, row_draws, row_total = counts[index]
        wins += row_wins
        draws += row_draws
        total += row_total
    return (wins + draws * .5) / total if total else None


def compare(challenger, control, max_stage):
    fields = ("opponentSha256", "actionInterfaceSha256", "firstSeed", "games",
              "bestWithinKind", "controlBestWithinKind")
    seeds = sorted(challenger["opponentRoundsByPair"], key=int)
    if (any(challenger[field] != control[field] for field in fields)
        or not (challenger.get("scriptedControl") and control.get("scriptedControl"))
        or (challenger["checkpointSha256"], challenger.get("challengerKindTemperature", 1)) ==
           (control["checkpointSha256"], control.get("challengerKindTemperature", 1))
        or set(seeds) != control["opponentRoundsByPair"].keys()
        or len(seeds) * 2 != challenger["games"] or len(seeds) < 2):
        raise ValueError("Craft audits must compare distinct checkpoints on the same mirrored seeds.")

    result = {"gamesPerArm": len(seeds) * 2, "opponentSha256": challenger["opponentSha256"]}
    for label, limit in (("earlyRounds", max_stage), ("allRounds", None)):
        left, right = (list(counts_by_seed(row, seeds, limit)) for row in (challenger, control))
        indices = range(len(seeds))
        first, second = score(left, indices), score(right, indices)
        if first is None or second is None:
            raise ValueError("Each arm needs direct rounds in the requested stage range.")
        rng = Random(246031)
        replicates = []
        for _ in range(10000):
            sample = rng.choices(indices, k=len(indices))
            a, b = score(left, sample), score(right, sample)
            if a is not None and b is not None:
                replicates.append(a - b)
        replicates.sort()
        result[label] = {"throughStage": limit, "challenger": first, "control": second,
                         "difference": first - second,
                         "directRounds": [sum(row[2] for row in side) for side in (left, right)],
                         "interval95": [replicates[len(replicates) // 40], replicates[len(replicates) * 39 // 40]]}
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("challenger", type=Path)
    parser.add_argument("control", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--early-stage", type=int, default=13)
    args = parser.parse_args()
    result = compare(json.loads(args.challenger.read_text()), json.loads(args.control.read_text()), args.early_stage)
    text = json.dumps(result, indent=2) + "\n"
    pending = args.output.with_suffix(".pending")
    pending.write_text(text)
    pending.replace(args.output)
    print(text, end="")


if __name__ == "__main__":
    main()
