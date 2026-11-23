"""Measure whether independent halves of a rollout batch agree on the update."""

import argparse
from collections import defaultdict
import json
from math import sqrt
from pathlib import Path
from statistics import median


ACTION_KINDS = ("advance", "reroll", "xp", "buy", "sell", "move", "choice", "equip",
                "combine", "town", "lock", "remove", "berry", "catch", "switch", "steer")


def agreement(left, right):
    dot = sum(a * b for a, b in zip(left, right))
    left_norm = sum(a * a for a in left)
    right_norm = sum(b * b for b in right)
    return (dot, left_norm, right_norm)


def cosine(dot, left_norm, right_norm):
    return dot / sqrt(left_norm * right_norm) if left_norm and right_norm else None


def audit_update(batch):
    report = json.loads((batch / "report.json").read_text())
    shards = sorted((json.loads(file.read_text()) for file in batch.glob("seed-*/rl-gradient.json")),
                    key=lambda shard: shard["seed"])
    if (len(shards) != report["shards"] or sum(shard["games"] for shard in shards) != report["games"] or
        len({shard["seed"] for shard in shards}) != len(shards) or
        any(shard["baseHash"] != report["baseHash"] for shard in shards)):
        raise ValueError(f"Incomplete or inconsistent gradients in {batch.name}")

    groups = defaultdict(list)
    for shard in shards:
        groups[shard.get("sparringHash")].append(shard)
    halves = [[shard for group in groups.values() for shard in group[parity::2]] for parity in (0, 1)]
    if any(len(group) % 2 for group in groups.values()) or any(not half for half in halves):
        raise ValueError("Independent halves require an even shard count per sparring checkpoint.")

    def flatten(half, kind):
        weight = sum(shard["weight"] for shard in half)
        rows = [shard["gradient"]["actor"][kind] + shard["gradient"]["identity"][kind] for shard in half]
        if any(len(row) != len(rows[0]) for row in rows):
            raise ValueError("Gradient dimensions differ within one update.")
        return [sum(values) / weight for values in zip(*rows)]

    parts = {}
    for index, kind in enumerate(ACTION_KINDS):
        left, right = (flatten(half, index) for half in halves)
        if len(left) != len(right):
            raise ValueError("Gradient dimensions differ between the batch halves.")
        parts[kind] = agreement(left, right)
    dot, left_norm, right_norm = map(sum, zip(*parts.values()))
    return {"update": report["update"], "games": report["games"], "actorCosine": cosine(dot, left_norm, right_norm),
            "byAction": {kind: cosine(*values) for kind, values in parts.items()}}


def audit_wave(folder):
    updates = [audit_update(batch) for batch in sorted(folder.glob("update-*")) if (batch / "report.json").is_file()]
    if not updates:
        raise ValueError("No completed updates have gradients to audit.")

    def median_defined(values):
        usable = [value for value in values if value is not None]
        return median(usable) if usable else None

    result = {
        "trainingGames": sum(update["games"] for update in updates),
        "medianActorCosine": median_defined(update["actorCosine"] for update in updates),
        "medianCosineByAction": {kind: median_defined(update["byAction"][kind] for update in updates)
                                 for kind in ACTION_KINDS},
        "updates": updates,
    }
    pending = folder / "gradient-audit.pending"
    pending.write_text(json.dumps(result, indent=2) + "\n")
    pending.replace(folder / "gradient-audit.json")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wave", type=Path)
    args = parser.parse_args()
    print(json.dumps(audit_wave(args.wave)))
