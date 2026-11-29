#!/usr/bin/env python3
"""Compare two Craft audits with uncertainty clustered by mirrored lobby seed."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("compare-round-audits")

import argparse
import json
from pathlib import Path
from random import Random
from statistics import mean


def counts_by_seed(report, seeds, first_stage, last_stage):
    for seed in seeds:
        wins = draws = total = 0
        for stage, outcomes in report["opponentRoundsByPair"][seed].items():
            if first_stage <= int(stage) and (last_stage is None or int(stage) <= last_stage):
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


def compare(challenger, control, max_stage, decoder_ablation=False, late_stage=21):
    fields = ("opponentSha256", "actionInterfaceSha256", "firstSeed", "games", "controlBestWithinKind",
              "challengerStartStage", "challengerLastStage")
    same_checkpoint = challenger["checkpointSha256"] == control["checkpointSha256"]
    same_targets = challenger["bestWithinKind"] == control["bestWithinKind"]
    same_kind_temperature = challenger.get("challengerKindTemperature", 1) == control.get("challengerKindTemperature", 1)
    same_target_temperature = challenger.get("challengerTargetTemperature", 1) == control.get("challengerTargetTemperature", 1)
    same_mixture = challenger.get("challengerGreedyTargetMix", 0) == control.get("challengerGreedyTargetMix", 0)
    same_reversal = challenger.get("challengerPrepReversalPenalty", 0) == control.get("challengerPrepReversalPenalty", 0)
    same_revisit = challenger.get("challengerPrepStateRevisitPenalty", 0) == control.get("challengerPrepStateRevisitPenalty", 0)
    same_residual = challenger.get("optionResidual") == control.get("optionResidual")
    decoder_changes = sum(not equal for equal in (same_targets, same_kind_temperature, same_target_temperature,
                                                  same_mixture, same_reversal, same_revisit, same_residual))
    valid_change = same_checkpoint and decoder_changes == 1 if decoder_ablation else (
        same_targets and same_target_temperature and same_mixture and same_reversal and same_revisit and same_residual
        and not (same_checkpoint and same_kind_temperature)
    )
    seeds = sorted(challenger["opponentRoundsByPair"], key=int)
    if (any(challenger.get(field) != control.get(field) for field in fields)
        or not (challenger.get("scriptedControl") and control.get("scriptedControl"))
        or challenger.get("scriptedParticipation", 1) != control.get("scriptedParticipation", 1)
        or not valid_change
        or set(seeds) != control["opponentRoundsByPair"].keys()
        or len(seeds) * 2 != challenger["games"] or len(seeds) < 2):
        raise ValueError("Craft audits require matched mirrored seeds and an isolated checkpoint or decoder change.")

    result = {"gamesPerArm": len(seeds) * 2, "opponentSha256": challenger["opponentSha256"]}
    placements = []
    for report in (challenger, control):
        points = report.get("pairScores", {})
        if set(points) != set(seeds) or any(not 0 <= point <= 1 for point in points.values()):
            raise ValueError("Craft audits require complete placement scores on matched seeds.")
        placements.append([points[seed] for seed in seeds])
    first, second = map(mean, placements)
    deltas = [left - right for left, right in zip(*placements)]
    rng = Random(246031)
    placement_samples = sorted(mean(rng.choices(deltas, k=len(deltas))) for _ in range(10000))
    result["placementScore"] = {
        "challenger": first, "control": second, "difference": first - second,
        "interval95": [placement_samples[250], placement_samples[9750]],
        "lobbyWins": [report["challengerPlacements"][0] for report in (challenger, control)],
    }
    for label, start, limit in (("earlyRounds", 1, max_stage), ("lateRounds", late_stage, None),
                                 ("allRounds", 1, None)):
        left, right = (list(counts_by_seed(row, seeds, start, limit)) for row in (challenger, control))
        indices = range(len(seeds))
        first, second = score(left, indices), score(right, indices)
        if first is None or second is None:
            if label == "lateRounds":
                continue
            raise ValueError("Each arm needs direct rounds in the requested stage range.")
        rng = Random(246031)
        replicates = []
        for _ in range(10000):
            sample = rng.choices(indices, k=len(indices))
            a, b = score(left, sample), score(right, sample)
            if a is not None and b is not None:
                replicates.append(a - b)
        replicates.sort()
        result[label] = {"fromStage": start, "throughStage": limit, "challenger": first, "control": second,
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
    parser.add_argument("--late-stage", type=int, default=21)
    parser.add_argument("--decoder-ablation", action="store_true")
    args = parser.parse_args()
    if not 1 <= args.late_stage <= 60:
        parser.error("Choose a late stage between one and 60.")
    result = compare(json.loads(args.challenger.read_text()), json.loads(args.control.read_text()),
                     args.early_stage, args.decoder_ablation, args.late_stage)
    text = json.dumps(result, indent=2) + "\n"
    pending = args.output.with_suffix(".pending")
    pending.write_text(text)
    pending.replace(args.output)
    print(text, end="")


if __name__ == "__main__":
    main()
