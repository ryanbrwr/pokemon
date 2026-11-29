"""Fit expected placement gains over Craft from matched native game branches."""
import argparse
import json
import math
from collections import defaultdict
from pathlib import Path

INTENTS = ("bank", "level", "roll")
WIDTH = 12
RIDGE = 1.0


def fit(rows):
    # Ridge keeps the estimate close to a global mean on small or collinear batches.
    matrix = [[float(i == j) * RIDGE for j in range(WIDTH)] + [0.0] for i in range(WIDTH)]
    for features, gain in rows:
        for i, first in enumerate(features):
            for j, second in enumerate(features):
                matrix[i][j] += first * second
            matrix[i][-1] += first * gain
    for i in range(WIDTH):
        pivot = max(range(i, WIDTH), key=lambda j: abs(matrix[j][i]))
        matrix[i], matrix[pivot] = matrix[pivot], matrix[i]
        scale = matrix[i][i]
        matrix[i] = [value / scale for value in matrix[i]]
        for j in range(WIDTH):
            if i == j:
                continue
            factor = matrix[j][i]
            matrix[j] = [value - factor * term for value, term in zip(matrix[j], matrix[i])]
    return [row[-1] for row in matrix]


def evaluate(weights, features):
    return sum(weight * feature for weight, feature in zip(weights, features))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("files", nargs="+", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--margin", type=float, default=0.15)
    args = parser.parse_args()
    if not math.isfinite(args.margin) or args.margin < 0:
        parser.error("Margin must be nonnegative.")

    examples = {}
    games = 0
    for file in args.files:
        report = json.loads(file.read_text())
        if report["version"] != 1:
            raise ValueError(f"Unsupported search dataset in {file}")
        games += report["games"]
        for root in report["roots"]:
            key = (root["seed"], root["stage"], root["seat"])
            features = root["features"]
            if key in examples or len(features) != WIDTH or not all(map(math.isfinite, features)):
                raise ValueError(f"Duplicate or malformed search root {key}")
            ranks = root["ranks"]
            baseline = ranks["craft"]
            outcomes = {}
            for action in INTENTS:
                if action not in ranks:
                    continue
                branch = ranks[action]
                if len(branch) != report["requestedFutures"] or len(branch) != len(baseline) or \
                        not all(type(place) is int and 1 <= place <= 8 for place in [*baseline, *branch]):
                    raise ValueError(f"Incomplete matched futures at {key}")
                outcomes[action] = sum(a - b for a, b in zip(baseline, branch)) / len(branch)
            examples[key] = (features, outcomes)
    if not examples:
        raise ValueError("No eligible decisions in these rollouts.")

    def fit_subset(omit=None):
        rows = defaultdict(list)
        for key, (features, outcomes) in examples.items():
            if key == omit:
                continue
            for action, gain in outcomes.items():
                rows[action].append((features, gain))
        return {action: fit(rows[action]) if len(rows[action]) >= 8 else [0] * WIDTH for action in INTENTS}

    choices = defaultdict(int)
    predicted_gain = 0.0
    realized_gain = 0.0
    for key, (features, outcomes) in examples.items():
        weights = fit_subset(omit=key)
        ranked = [(evaluate(weights[action], features), action) for action in outcomes]
        score, action = max(ranked, default=(0, "craft"))
        if score <= args.margin:
            choices["craft"] += 1
            continue
        choices[action] += 1
        predicted_gain += score
        realized_gain += outcomes[action]

    book = {"version": 1, "margin": args.margin, "coefficients": fit_subset()}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(book, indent=2) + "\n")
    print(json.dumps({
        "games": games, "roots": len(examples),
        "samples": {action: sum(action in outcomes for _, outcomes in examples.values()) for action in INTENTS},
        "leaveOneRootOut": {"choices": dict(choices), "predictedGainPerRoot": predicted_gain / len(examples),
                           "observedGainPerRoot": realized_gain / len(examples)}
    }))


if __name__ == "__main__":
    from native_train import launch
    launch("--fit-spending-search")
    main()
