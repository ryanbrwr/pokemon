"""Evolutionary search over Craft settings on the Boat fleet.

Each generation is one arena run: the current best, the survivors of the previous generation (re-tested on
fresh seeds), combinations of those survivors, and new mutants, all against the adopted baseline on shared
seeds. A survivor is promoted only on its re-test, so the choice made on one generation's seeds is never
scored on those same seeds. Fitness is the paired placement difference from the current best plus a share of
the late-stage fight rate against real replay boards.

    cd full-match && ../.venv-rl/bin/python -m rl.search --name craft-search --generations 12 --boat 128
"""
import argparse
from collections import Counter
import json
from pathlib import Path
from random import Random
import subprocess
import sys
from time import monotonic

ROOT = Path(__file__).resolve().parents[2]
BENCHMARK = ROOT / "full-match/benchmark"
ARENA = ROOT / ".full-build/experiments/arena"
# Numeric settings are searched across their whole range; switches are sampled less often.
SWITCHES = ("lateHorizon", "lateBank", "lateMarket", "marketDiscipline", "carryItems", "carouselPreference", "lateCarousel",
            "saveForNine", "traitDepth", "lineupProgression", "tempoRepair", "carryTransition", "lateDraft", "draftRoles")
SKIPPED = {"searchDepth"}
LATE = (22, 24, 26)


def late_rate(name, arm):
    wins, fights = Counter(), Counter()
    for shard in (ARENA / name / arm).glob("*.json"):
        for game in json.loads(shard.read_text()):
            for stage, won, played in game["replay"]:
                wins[stage] += won
                fights[stage] += played
    played = sum(fights[stage] for stage in LATE)
    return sum(wins[stage] for stage in LATE) / played if played else 0.0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--generations", type=int, default=12)
    parser.add_argument("--arms", type=int, default=20)
    parser.add_argument("--games", type=int, default=1536)
    parser.add_argument("--boat", type=int, default=128)
    parser.add_argument("--first-seed", type=int, default=8_100_000_001)
    parser.add_argument("--late-weight", type=float, default=0.5)
    parser.add_argument("--seed", type=int, default=1)
    args = parser.parse_args()
    schema = json.loads((BENCHMARK / "policy-schema.json").read_text())
    record = json.loads((BENCHMARK / "baseline.json").read_text())
    base = json.loads((BENCHMARK / record["baseline"]).read_text())
    # Required settings plus the 31 trait weights (optional settings read at run time).
    numeric = [key for key, rule in schema.items() if (rule["required"] or key.startswith("traitWeight")) and key not in SKIPPED]
    state_file = ROOT / ".full-build/experiments" / f"{args.name}.json"
    state = json.loads(state_file.read_text()) if state_file.is_file() else {
        "baseline": record["baseline"], "best": {}, "survivors": [], "generation": 0, "history": []}
    if state["baseline"] != record["baseline"]:
        raise SystemExit("The adopted baseline changed since this search began. Use a new --name.")
    rng = Random(args.seed * 7919 + state["generation"])

    def value(change, key):
        return change.get(key, base.get(key, schema[key]["default"]))

    def mutate(change):
        child = dict(change)
        for _ in range(rng.choices((1, 2, 3), (5, 3, 2))[0]):
            key = rng.choice(numeric) if rng.random() < .75 else rng.choice(SWITCHES)
            low, high = schema[key]["min"], schema[key]["max"]
            step = max(1, round((high - low) * rng.uniform(.05, .25)))
            child[key] = min(high, max(low, value(child, key) + rng.choice((-1, 1)) * step))
        return {key: number for key, number in child.items() if number != base.get(key, schema[key]["default"])}

    while state["generation"] < args.generations:
        generation = state["generation"]
        best, survivors = state["best"], [row["change"] for row in state["survivors"]]
        candidates = {"best": best}
        for index, change in enumerate(survivors):
            candidates[f"s{index}"] = change
        # Combine survivors' moves away from the best, then fill with mutants of the best and of survivors.
        for first in range(len(survivors)):
            for second in range(first + 1, len(survivors)):
                merged = {**best, **{k: v for k, v in survivors[first].items() if best.get(k) != v},
                          **{k: v for k, v in survivors[second].items() if best.get(k) != v}}
                if merged not in candidates.values() and len(candidates) < args.arms // 2:
                    candidates[f"x{first}{second}"] = merged
        attempts = 0
        while len(candidates) < args.arms and attempts < 400:
            attempts += 1
            child = mutate(rng.choice([best, best, *survivors]))
            if child not in candidates.values():
                candidates[f"m{len(candidates)}"] = child
        name = f"{args.name}-g{generation}"
        command = [sys.executable, "-m", "rl.arena", "--name", name, "--games", str(args.games), "--boat", str(args.boat),
                   "--first-seed", str(args.first_seed + generation * 100_000), "--no-early-stop", "--reference", "best"]
        for label, change in candidates.items():
            command += ["--arm", f"{label}=" + ",".join([*(f"policy:{k}={v}" for k, v in change.items()), "--stage-matched"])]
        started = monotonic()
        output = subprocess.run(command, cwd=ROOT / "full-match", capture_output=True, text=True)
        lines = [line for line in output.stdout.splitlines() if line.startswith('{"experiment"')]
        if output.returncode or not lines:
            raise SystemExit(f"Arena run {name} failed: {(output.stderr or output.stdout)[-600:]}")
        arms = json.loads(lines[-1])["arms"]
        reference_late = late_rate(name, "best")
        rows = []
        for label, change in candidates.items():
            if label == "best":
                continue
            difference = arms[label]["difference"]
            late = late_rate(name, label) - reference_late
            rows.append({"label": label, "change": change, "placement": difference["mean"], "low": difference["low"],
                         "high": difference["high"], "late": late, "fitness": difference["mean"] + args.late_weight * late})
        rows.sort(key=lambda row: -row["fitness"])
        # Only re-tested survivors and their combinations of re-tested parts may be promoted, on these fresh seeds.
        proven = [row for row in rows if row["label"].startswith("s") and row["low"] > 0 and row["fitness"] > 0]
        promoted = proven[0] if proven else None
        if promoted:
            state["best"] = promoted["change"]
        state["survivors"] = [row for row in rows if row["fitness"] > 0 and (not promoted or row["change"] != promoted["change"])][:4]
        state["generation"] = generation + 1
        state["history"].append({"generation": generation, "seconds": round(monotonic() - started), "bestLate": reference_late,
                                 "promoted": promoted, "top": rows[:6]})
        state_file.write_text(json.dumps(state, indent=1))
        print(f"g{generation} {round(monotonic() - started)}s best late {100 * reference_late:.1f}% "
              f"promoted {promoted['change'] if promoted else None}", flush=True)
        for row in rows[:5]:
            print(f"   {row['label']:4s} {100 * row['placement']:+.2f} [{100 * row['low']:+.2f}, {100 * row['high']:+.2f}] "
                  f"late {100 * row['late']:+.2f}  {row['change']}", flush=True)
    print("best", json.dumps(state["best"]))


if __name__ == "__main__":
    main()
