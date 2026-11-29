"""Fit which trait to favour from the early game, from a one-arm-per-trait arena run.

Each arm of the run favours one trait from stage 10 (`favorLate`) in all four challenger seats, on shared
seeds, and the reference arm favours none. Play is identical up to stage 10, so a given seed and seat has the
same stage-10 state in every arm, and the run observes that seat's finishing place under every choice. For
each trait, a ridge regression predicts the change in place against the reference from the stage-10 state
(owned trait counts, shop trait counts, gold, life). Folds split by seed, so a game never scores its own fit.

The output, sim-rs/data/trait-choice.json, is compiled into the policy: with `traitChoice`, each seat favours
the trait with the best predicted change at stage 10, if it beats the reference by the margin.

    cd full-match && ../.venv-rl/bin/python -m rl.trait_choice trait-late-v10 --reference v10
"""
import argparse
import json
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
ARENA = ROOT / ".full-build/experiments/arena"
SYNERGIES = ("NORMAL FLYING FIELD DARK GROUND PSYCHIC GRASS BUG WATER AQUATIC POISON FAIRY FIGHTING FIRE GHOST ROCK MONSTER "
             "AMORPHOUS WILD SOUND FLORA STEEL ELECTRIC ICE BABY HUMAN DRAGON LIGHT GOURMET FOSSIL ARTIFICIAL").split()
TRAITS = [name.lower() for name in SYNERGIES]


def features(row, types):
    owned = [row["traits"].get(name, 0) for name in SYNERGIES]
    shop = [0.0] * len(SYNERGIES)
    for name in row.get("shop", []):
        for t in types.get(name, []):
            if t in SYNERGIES:
                shop[SYNERGIES.index(t)] += .5
    return [1.0, *owned, *shop, row["gold"] / 10, row["life"] / 100]


def seats(name, arm, types):
    """(seed, seat) -> (features, place) for every challenger seat with a stage-10 record."""
    out = {}
    for shard in (ARENA / name / arm).glob("*.json"):
        for game in json.loads(shard.read_text()):
            for row in game.get("early", []):
                if row["policy"] == "challenger" and row.get("place"):
                    out[(game["seed"], row["seat"])] = (features(row, types), row["place"])
    return out


def fit(x, y, ridge):
    penalty = ridge * np.eye(x.shape[1])
    penalty[0, 0] = 0
    return np.linalg.solve(x.T @ x + penalty, x.T @ y)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("name")
    parser.add_argument("--reference", default="v10")
    parser.add_argument("--ridge", type=float, default=30.0)
    parser.add_argument("--margins", default="0,0.1,0.2,0.3")
    parser.add_argument("--folds", type=int, default=4)
    parser.add_argument("--output", default=str(ROOT / "sim-rs/data/trait-choice.json"))
    args = parser.parse_args()
    types = {unit["name"]: unit.get("types", []) for unit in json.loads((ROOT / "sim-rs/data/units.json").read_text())}
    reference = seats(args.name, args.reference, types)
    if not reference:
        raise SystemExit("No stage-10 rows; the run needs the stage-10 capture and --stage-matched.")
    arms, keys = {}, set(reference)
    for trait in TRAITS:
        rows = seats(args.name, trait, types)
        if rows:
            arms[trait] = rows
            keys &= set(rows)
    keys = sorted(keys)
    # Shared play before stage 10 means shared states; report how often that held.
    same = np.mean([all(arms[t][k][0] == reference[k][0] for t in arms) for k in keys])
    print(f"{len(keys)} seats observed under all {len(arms)} traits; identical stage-10 state across arms: {100 * same:.1f}%")
    x = np.array([reference[k][0] for k in keys])
    change = {t: np.array([arms[t][k][1] - reference[k][1] for k in keys], float) for t in arms}
    names = list(arms)
    best_fixed = min(names, key=lambda t: change[t].mean())
    print(f"best single trait: {best_fixed} {change[best_fixed].mean():+.3f} places; "
          f"oracle per seat (unreachable): {np.mean(np.minimum(0, np.min([change[t] for t in names], axis=0))):+.3f}")
    fold = np.array([hash(seed) % args.folds for seed, _ in keys])
    predicted = np.zeros((len(keys), len(names)))
    for held in range(args.folds):
        train, test = fold != held, fold == held
        for j, t in enumerate(names):
            predicted[test, j] = x[test] @ fit(x[train], change[t][train], args.ridge)
    realised = np.array([change[t] for t in names]).T
    for margin in map(float, args.margins.split(",")):
        pick = predicted.argmin(axis=1)
        use = predicted[np.arange(len(keys)), pick] < -margin
        gain = np.where(use, realised[np.arange(len(keys)), pick], 0.0)
        spread = 1.96 * gain.std() / len(gain) ** .5
        print(f"margin {margin:.1f}: switches {100 * use.mean():.0f}% of seats, held-out change {gain.mean():+.3f} places (±{spread:.3f}); "
              f"top picks {sorted(set(names[i] for i in pick[use]), key=lambda t: -np.sum(pick[use] == names.index(t)))[:5]}")
    models = {t: fit(x, change[t], args.ridge).tolist() for t in names}
    Path(args.output).write_text(json.dumps({"source": args.name, "reference": args.reference, "ridge": args.ridge,
                                             "target": "change in finishing place against the reference (negative is better)",
                                             "features": ["bias", *SYNERGIES, *(f"shop:{s}" for s in SYNERGIES), "gold/10", "life/100"],
                                             "models": models}, indent=1) + "\n")
    print("wrote", args.output)


if __name__ == "__main__":
    main()
