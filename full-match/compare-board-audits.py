"""Compare pre-fight boards on mirrored seats with identical opening states."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("compare-board-audits")

import argparse
import json
from pathlib import Path
from statistics import fmean


METRICS = (
    "life", "gold", "level", "stars", "tiers", "completedItems", "legendary",
    "bench", "countedField", "emptySlots",
)


def read(path):
    return json.loads(path.read_text())


def seat_metrics(boards):
    return {
        board["seat"]: {
            **board,
            "emptySlots": max(0, board["capacity"] - board["countedField"]),
        }
        for board in boards
    }


def compare(takeover, control, opening_stage):
    if takeover["opponentSha256"] != control["opponentSha256"]:
        raise ValueError("Audits used different scripted opponents.")
    left = takeover["preFightBoardsByPair"]
    right = control["preFightBoardsByPair"]
    if left.keys() != right.keys():
        raise ValueError("Audits contain different mirrored seeds.")
    stage_key = str(opening_stage)
    paired = {}
    alive = {}
    for seed, mirrors in left.items():
        opening_a = takeover["prefixHashesByPair"][seed]
        opening_b = control["prefixHashesByPair"][seed]
        if any(len(games) != 2 for games in (mirrors, right[seed], opening_a, opening_b)):
            raise ValueError(f"Incomplete mirror pair at seed {seed}.")
        for index, (game_a, game_b) in enumerate(zip(mirrors, right[seed])):
            if not opening_a[index].get(stage_key) or opening_a[index][stage_key] != opening_b[index].get(stage_key):
                raise ValueError(f"Opening state differs at seed {seed}, mirror {index}.")
            for stage in set(game_a) | set(game_b):
                a = seat_metrics(game_a.get(stage, []))
                b = seat_metrics(game_b.get(stage, []))
                counts = alive.setdefault(stage, [0, 0])
                counts[0] += len(a)
                counts[1] += len(b)
                paired.setdefault(stage, []).extend((a[seat], b[seat]) for seat in a.keys() & b.keys())
    stages = {}
    for stage, pairs in sorted(paired.items(), key=lambda entry: int(entry[0])):
        stages[stage] = {
            "takeoverSeatsAlive": alive[stage][0],
            "controlSeatsAlive": alive[stage][1],
            "bothAliveSeats": len(pairs),
            "metrics": {
                key: {
                    "takeover": fmean(a[key] for a, _ in pairs),
                    "control": fmean(b[key] for _, b in pairs),
                    "difference": fmean(a[key] - b[key] for a, b in pairs),
                }
                for key in METRICS
            } if pairs else {},
        }
    return {"games": takeover["games"], "openingStage": opening_stage, "stages": stages}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("takeover", type=Path)
    parser.add_argument("control", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--opening-stage", type=int, required=True)
    args = parser.parse_args()
    result = compare(read(args.takeover), read(args.control), args.opening_stage)
    args.output.write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
