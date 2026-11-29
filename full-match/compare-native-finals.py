#!/usr/bin/env python3
"""Compare two native evaluations on the same mirrored lobby seeds."""

from argparse import ArgumentParser
from collections import defaultdict
import json
from pathlib import Path
import random
from statistics import mean


def load(group):
    seeded = defaultdict(list)
    for capture in sorted(group.glob("validation-*.json")):
        artifact = json.loads(capture.read_text())
        for game in artifact["validation"][0]["results"]:
            boards = game["finalBoards"]
            learner = [board for board in boards if board["policy"] == "challenger"]
            craft = [board for board in boards if board["policy"] == "incumbent"]
            if len(learner) != 4 or len(craft) != 4 or sorted(board["place"] for board in boards) != list(range(1, 9)):
                raise ValueError(f"Invalid final placements in {capture}")
            score = mean(ours["place"] < theirs["place"] for ours in learner for theirs in craft)
            level_nine = mean(board["side"]["level"] >= 9 for board in learner)
            seeded[game["seed"]].append((score, level_nine))
    if len(seeded) < 4 or any(len(games) != 2 for games in seeded.values()):
        raise ValueError(f"Expected at least four complete seed pairs in {group}")
    return {seed: [mean(column) for column in zip(*matches)] for seed, matches in seeded.items()}


def compare(base, candidate):
    if base.keys() != candidate.keys():
        raise ValueError("Evaluation seed pairs differ.")
    result = {}
    seeds = sorted(base)
    for column, name in enumerate(("placementScore", "levelNineRate")):
        before = [base[seed][column] for seed in seeds]
        after = [candidate[seed][column] for seed in seeds]
        differences = [b - a for a, b in zip(before, after)]
        rng = random.Random(45671)
        draws = sorted(mean(rng.choices(differences, k=len(differences))) for _ in range(12000))
        result[name] = {
            "base": mean(before),
            "candidate": mean(after),
            "gain": mean(differences),
            "interval95": [draws[300], draws[11700]],
        }
    return {"seedPairs": len(seeds), **result}


if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("compare-native-finals")
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path, help="Folder containing the baseline validation files")
    parser.add_argument("candidate", type=Path, help="Folder containing the candidate validation files")
    args = parser.parse_args()
    print(json.dumps(compare(load(args.base), load(args.candidate)), indent=2))
