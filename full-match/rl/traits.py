"""Read a one-arm-per-trait arena run and print each trait's placement and real-board fight rates.

Every arm is the adopted baseline with `favorTrait` set to one trait; the reference arm is the baseline itself.
Placement is the share of cross-policy comparisons won against the baseline in the other four seats. Fight
rates come from the real boards the run was scored against (stages 24 and later are the 1450+ benchmark
finals when the run used `PAC_REPLAY_BOARDS=.full-build/experiments/elite-boards.json`).

    cd full-match && python3 -m rl.traits trait-arms-v9 --reference v9
"""
import argparse
from collections import Counter
import json
from pathlib import Path
from statistics import mean

ROOT = Path(__file__).resolve().parents[2]
ARENA = ROOT / ".full-build/experiments/arena"
TRAITS = ("normal flying field dark ground psychic grass bug water aquatic poison fairy fighting fire ghost rock monster "
          "amorphous wild sound flora steel electric ice baby human dragon light gourmet fossil artificial").split()


def read(name, arm):
    """Placement score per seed and fight totals per stage for one arm."""
    seeds, wins, fights = {}, Counter(), Counter()
    for shard in (ARENA / name / arm).glob("*.json"):
        for game in json.loads(shard.read_text()):
            order = game["order"]
            score = sum(order[index + 1:].count("incumbent") for index, seat in enumerate(order) if seat == "challenger") / 16
            seeds.setdefault(game["seed"], []).append(score)
            for stage, won, played in game["replay"]:
                wins[stage] += won
                fights[stage] += played
    return {seed: mean(values) for seed, values in seeds.items()}, wins, fights


def rate(wins, fights, stages):
    played = sum(fights[stage] for stage in stages)
    return sum(wins[stage] for stage in stages) / played if played else float("nan")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("name")
    parser.add_argument("--reference", default="v9")
    parser.add_argument("--middle", default="18,20,22", help="Stages scored against real mid-game boards.")
    parser.add_argument("--late", default="24,26,28", help="Stages scored against the benchmark boards.")
    args = parser.parse_args()
    middle, late = ([int(stage) for stage in text.split(",")] for text in (args.middle, args.late))
    base, base_wins, base_fights = read(args.name, args.reference)
    rows = []
    for trait in TRAITS:
        seeds, wins, fights = read(args.name, trait)
        shared = [seeds[seed] - base[seed] for seed in seeds if seed in base]
        if not shared:
            continue
        spread = (sum((value - mean(shared)) ** 2 for value in shared) / max(1, len(shared) - 1) / len(shared)) ** .5
        rows.append({"trait": trait, "placement": mean(shared), "error": spread,
                     "middle": rate(wins, fights, middle) - rate(base_wins, base_fights, middle),
                     "late": rate(wins, fights, late) - rate(base_wins, base_fights, late), "games": 2 * len(shared)})
    rows.sort(key=lambda row: -row["placement"])
    print(f"reference: middle {100 * rate(base_wins, base_fights, middle):.1f}%  late {100 * rate(base_wins, base_fights, late):.1f}%"
          f"  by stage {[(stage, round(100 * base_wins[stage] / base_fights[stage], 1)) for stage in sorted(base_fights) if stage >= 18]}")
    for row in rows:
        print(f"{row['trait']:11s} placement {100 * row['placement']:+6.2f} ±{196 * row['error']:.2f}  "
              f"middle {100 * row['middle']:+6.2f}  late {100 * row['late']:+6.2f}  ({row['games']} games)")
    print(json.dumps({row["trait"]: [round(100 * row["placement"], 2), round(100 * row["middle"], 2), round(100 * row["late"], 2)]
                      for row in rows}))


if __name__ == "__main__":
    main()
