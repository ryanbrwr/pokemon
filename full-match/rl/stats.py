"""Evaluation statistics. Intervals use rliable's stratified bootstrap with the mirrored seed as the unit."""
from collections import defaultdict

import numpy as np
from rliable import library as rly


def pair_scores(games, challenger="challenger", rival="incumbent"):
    """Fraction of (challenger seat, rival seat) pairs the challenger wins, averaged over the games on each seed."""
    by_seed = defaultdict(list)
    for game in games:
        order = game["order"]
        rivals = order.count(rival)
        wins = sum(order[index + 1:].count(rival) for index, seat in enumerate(order) if seat == challenger)
        by_seed[game["seed"]].append(wins / max(1, order.count(challenger) * rivals))
    return {seed: float(np.mean(values)) for seed, values in sorted(by_seed.items())}


def interval(values, reps=5000, confidence=.95):
    """Mean with a bootstrap interval (95% unless stated) over independent units (rows)."""
    scores = np.asarray(list(values), dtype=float)[:, None]
    point, bounds = rly.get_interval_estimates({"arm": scores}, lambda x: np.array([x.mean()]), reps=reps,
                                               confidence_interval_size=confidence)
    return {"mean": float(point["arm"][0]), "low": float(bounds["arm"][0][0]), "high": float(bounds["arm"][1][0]), "n": len(scores)}


def paired_interval(left, right, reps=5000):
    """Difference of two arms on the same seeds."""
    seeds = sorted(set(left) & set(right))
    return interval([left[seed] - right[seed] for seed in seeds], reps)


def placements(games, seat="challenger"):
    counts = [0] * 8
    for game in games:
        for place, who in enumerate(game["order"]):
            counts[place] += who == seat
    return counts
