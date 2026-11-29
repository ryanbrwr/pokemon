#!/usr/bin/env python3
"""Compare two checkpoints against the same frozen opponents and mirrored seeds."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("compare-league")

import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from pathlib import Path
from random import Random
from statistics import mean
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("league", type=Path)
    parser.add_argument("control", type=Path)
    parser.add_argument("pool", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--opponents", type=Path, nargs=4, required=True)
    parser.add_argument("--seed", type=int, required=True)
    args = parser.parse_args()
    if len(set(path.resolve() for path in args.opponents)) != 4:
        parser.error("Choose four distinct fixed opponents.")
    pool = json.loads(args.pool.read_text())
    machines = list(dict.fromkeys(pool["workers"].values()))
    if len(machines) < 64:
        parser.error("The eight comparisons need eight Boat workers each.")
    args.output.mkdir(parents=True, exist_ok=True)

    def compare(arm, opponent_index):
        checkpoint = args.league if arm == "league" else args.control
        opponent = args.opponents[opponent_index]
        folder = args.output / f"{arm}-{opponent_index + 1}-vs-{opponent.stem}"
        folder.mkdir(exist_ok=True)
        start = 8 * (2 * opponent_index + (arm == "control"))
        workers = folder / "pool.json"
        workers.write_text(json.dumps({"directory": pool["directory"],
                                       "workers": dict(enumerate(machines[start:start + 8]))}))
        with (folder / "comparison.log").open("w") as log:
            subprocess.run([
                sys.executable, str(Path(__file__).with_name("compare-checkpoints.py")),
                str(checkpoint), str(opponent), str(folder),
                "--label", opponent.stem, "--first-seed", str(args.seed + opponent_index * 200000),
                "--games", "32", "--shards", "8", "--boat-pool", str(workers),
                "--best-within-kind", "--control-best-within-kind", "--pair-details", "--boat-only",
            ], stdout=log, stderr=subprocess.STDOUT, check=True)
        return json.loads((folder / "report.json").read_text())

    rows, differences, used_seeds = [], [], set()
    with ThreadPoolExecutor(max_workers=8) as threads:
        jobs = [(threads.submit(compare, "league", i), threads.submit(compare, "control", i)) for i in range(4)]
        for league_job, control_job in jobs:
            league, control = league_job.result(), control_job.result()
            league_scores, control_scores = league["pairScores"], control["pairScores"]
            seeds = set(league_scores)
            if (seeds != control_scores.keys() or len(seeds) != 16 or used_seeds & seeds or
                league["opponentSha256"] != control["opponentSha256"] or
                league["actionInterfaceSha256"] != control["actionInterfaceSha256"]):
                raise ValueError("Comparison arms do not share a valid held-out evaluation schedule.")
            used_seeds.update(seeds)
            differences.append([league_scores[seed] - control_scores[seed] for seed in sorted(seeds)])
            rows.append({"opponent": league["label"], "opponentSha256": league["opponentSha256"],
                         "league": league["score"], "control": control["score"]})

    rng = Random(88831)
    trials = 12000
    draws = sorted(mean(mean(rng.choices(group, k=len(group))) for group in differences) for _ in range(trials))
    report = {"gamesPerArm": len(used_seeds) * 2, "opponents": rows,
              "league": mean(row["league"] for row in rows), "control": mean(row["control"] for row in rows),
              "leagueSha256": sha256(args.league.read_bytes()).hexdigest(),
              "controlSha256": sha256(args.control.read_bytes()).hexdigest(),
              "difference": mean(mean(group) for group in differences),
              "interval95": [draws[trials // 40], draws[trials * 39 // 40]]}
    pending = args.output / "report.pending"
    pending.write_text(json.dumps(report, indent=2) + "\n")
    pending.replace(args.output / "report.json")
    print(json.dumps(report))


if __name__ == "__main__":
    main()
