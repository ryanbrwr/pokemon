"""Refit a frozen policy's placement head on simulated games, with mirrored seed holdouts."""

import argparse
from hashlib import sha256
import json
from math import isclose, isfinite, sqrt, tanh
from pathlib import Path
from random import Random
from statistics import fmean


def prediction(weights, features):
    return 4.5 - 3.5 * tanh(sum(weight * feature for weight, feature in zip(weights, features)))


def fit_head(initial, rows):
    # Use the incumbent head as the regularization prior. The actor and encoder are frozen.
    weights = initial[:]
    decay = .001
    step = 1 / (2 * fmean(sum(feature * feature for feature in row["features"]) for row in rows) + decay)
    for _ in range(240):
        gradient = [0.0] * len(weights)
        for row in rows:
            features = row["features"]
            value = (4.5 - prediction(weights, features)) / 3.5
            target = (4.5 - row["place"]) / 3.5
            error = (value - target) * (1 - value * value)
            for index, feature in enumerate(features):
                gradient[index] += error * feature
        weights = [weight - step * (delta / len(rows) + decay * (weight - origin))
                   for weight, delta, origin in zip(weights, gradient, initial)]
    return weights


def score_pairs(pairs, means, weights, reference=None):
    summary = {}
    for stage in sorted(means):
        pair_errors = [
            [
                (
                    ((row["expectedPlace"] if reference is None else prediction(reference, row["features"])) -
                     row["place"]) ** 2,
                    (prediction(weights, row["features"]) - row["place"]) ** 2,
                    (means[stage] - row["place"]) ** 2,
                )
                for row in rows if row["stage"] == stage
            ]
            for rows in pairs
        ]
        pair_errors = [list(zip(*errors)) for errors in pair_errors if errors]
        rs = Random(14409 + stage)
        stage_count = sum(len(errors[0]) for errors in pair_errors)
        if not stage_count:
            continue
        totals = [(sum(old), sum(new), sum(baseline), len(old)) for old, new, baseline in pair_errors]
        bootstrapped = []
        for _ in range(2000):
            selected = rs.choices(totals, k=len(totals))
            bootstrapped.append(sum(old - new for old, new, _, _ in selected) /
                                sum(count for _, _, _, count in selected))
        bootstrapped.sort()
        summary[stage] = {
            "observations": stage_count, "seedPairs": len(totals),
            "referenceRmse": sqrt(sum(row[0] for row in totals) / stage_count),
            "fittedRmse": sqrt(sum(row[1] for row in totals) / stage_count),
            "stageOnlyRmse": sqrt(sum(row[2] for row in totals) / stage_count),
            "mseImprovement95": [bootstrapped[50], bootstrapped[1949]],
        }
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("reports", type=Path, nargs="+")
    parser.add_argument("--lobby-ablation", action="store_true")
    parser.add_argument("--held-out-opponent", help="Reserve all games against this opponent for testing.")
    args = parser.parse_args()
    raw = args.checkpoint.read_bytes()
    source = json.loads(raw)
    checksum = sha256(raw).hexdigest()
    training = {}
    test = {}
    used_seeds = set()
    extra_width = None
    for report_file in args.reports:
        report = json.loads(report_file.read_text())
        if report["checkpointSha256"] != checksum:
            raise ValueError(f"{report_file} uses a different frozen checkpoint.")
        by_seed = report["criticForecastsByPair"]
        label = report["label"]
        if used_seeds.intersection(by_seed) or label in test or len(by_seed) < 16:
            raise ValueError(f"{report_file} needs at least 16 exclusive seed pairs and a unique label.")
        used_seeds.update(by_seed)
        training[label], test[label] = [], []
        for index, (_, rows) in enumerate(sorted(by_seed.items(), key=lambda item: int(item[0]))):
            for row in rows:
                features = row["features"]
                if (len(features) != len(source["critic"]) or not all(map(isfinite, features)) or
                    not isclose(prediction(source["critic"], features), row["expectedPlace"], abs_tol=1e-9)):
                    raise ValueError(f"{report_file} has mismatched native critic features.")
                if args.lobby_ablation:
                    extra = row["lobbyFeatures"]
                    if not extra or not all(map(isfinite, extra)) or extra_width not in (None, len(extra)):
                        raise ValueError(f"{report_file} has mismatched public lobby features.")
                    extra_width = len(extra)
            if label == args.held_out_opponent or index % 4 == 0:
                test[label].append(rows)
            else:
                training[label].extend(rows)
    fit_rows = [row for rows in training.values() for row in rows]
    if not fit_rows or (args.held_out_opponent is not None and args.held_out_opponent not in test):
        raise ValueError("The fit requires training games and the named held-out opponent.")
    fitted = fit_head(source["critic"], fit_rows)
    evaluation = {}
    ablation = {}
    if args.lobby_ablation:
        def expand(row):
            return {**row, "features": row["features"] + row["lobbyFeatures"]}

        expanded = fit_head(source["critic"] + [0.0] * extra_width, [expand(row) for row in fit_rows])
    for label, pairs in test.items():
        rows = training[label] or fit_rows
        means = {stage: fmean(row["place"] for row in rows if row["stage"] == stage)
                 for stage in {row["stage"] for row in rows}}
        evaluation[label] = score_pairs(pairs, means, fitted)
        if args.lobby_ablation:
            ablation[label] = score_pairs([[expand(row) for row in pair] for pair in pairs], means, expanded, fitted)
    result = {"checkpointSha256": checksum, "fitObservations": len(fit_rows), "holdoutFraction": .25,
              "criticWeights": fitted, "heldOut": evaluation}
    if args.lobby_ablation:
        result.update({"publicLobbyWeights": expanded, "lobbyAblation": ablation,
                       "heldOutOpponent": args.held_out_opponent})
    args.output.write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps({key: value for key, value in result.items() if key not in {"criticWeights", "publicLobbyWeights"}}))


if __name__ == "__main__":
    from native_train import launch
    launch("--fit-placement-critic")
    main()
