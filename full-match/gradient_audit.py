"""Measure whether independent halves of a rollout batch agree on the update."""

import argparse
from collections import defaultdict
import json
from math import sqrt
from pathlib import Path
from statistics import median


ACTION_KINDS = ("advance", "reroll", "xp", "buy", "sell", "move", "choice", "equip",
                "combine", "town", "lock", "remove", "berry", "catch", "switch", "steer")
TOWN_ECONOMY_KINDS = ("buy", "reroll", "xp")
READOUT_HEADS = (("early", "kind"), ("early", "target"), ("late", "kind"), ("late", "target"))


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

    def flatten(half, kind, readout=None):
        weight = sum(shard["weight"] for shard in half)
        if readout:
            phase, head = readout
            rows = [shard["gradient"]["optionReadout"][phase][head][kind] for shard in half]
        elif report.get("stage20TownEconomyOnly"):
            action = ACTION_KINDS[kind]
            if action not in TOWN_ECONOMY_KINDS:
                return []
            index = TOWN_ECONOMY_KINDS.index(action)
            rows = [shard["gradient"]["stage20TownEconomy"][index] for shard in half]
            weight = max(1, weight)
        else:
            rows = [shard["gradient"]["actor"][kind] + shard["gradient"]["identity"][kind] for shard in half]
        if any(len(row) != len(rows[0]) for row in rows):
            raise ValueError("Gradient dimensions differ within one update.")
        return [sum(values) / (weight or 1) for values in zip(*rows)]

    def actor_agreement(readout=None):
        parts = {}
        for index, kind in enumerate(ACTION_KINDS):
            left, right = (flatten(half, index, readout) for half in halves)
            if len(left) != len(right):
                raise ValueError("Gradient dimensions differ between the batch halves.")
            parts[kind] = agreement(left, right)
        return {"cosine": cosine(*map(sum, zip(*parts.values()))),
                "byAction": {kind: cosine(*values) for kind, values in parts.items()}}

    actor = actor_agreement()
    result = {"update": report["update"], "games": report["games"], "actorCosine": actor["cosine"],
              "byAction": actor["byAction"]}
    if any("optionReadout" in shard["gradient"] for shard in shards):
        result["optionReadout"] = {".".join(head): actor_agreement(head) for head in READOUT_HEADS}
    return result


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
    if any("optionReadout" in update for update in updates):
        result["medianReadoutCosine"] = {
            key: median_defined(update["optionReadout"][key]["cosine"]
                                for update in updates if "optionReadout" in update)
            for key in map(".".join, READOUT_HEADS)
        }
    pending = folder / "gradient-audit.pending"
    pending.write_text(json.dumps(result, indent=2) + "\n")
    pending.replace(folder / "gradient-audit.json")
    return result


if __name__ == "__main__":
    import os
    import sys
    if os.environ.get("PAC_FLEET_REFERENCE") != "1":
        from native_fleet import command
        native = command()
        os.execvp(native[0], [*native, "gradient-audit", *sys.argv[1:]])
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wave", type=Path)
    args = parser.parse_args()
    print(json.dumps(audit_wave(args.wave)))
