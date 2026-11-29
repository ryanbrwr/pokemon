"""Self-improving Craft: search, confirm, adopt, repeat, with nobody launching the steps.

Each cycle:
  1. Search (rl.search): a few generations of candidate settings (whole-game plans, including the trait
     weights) against the adopted baseline on shared seeds; candidates are promoted inside the search only
     on a re-test.
  2. Confirm: the search's best plays the adopted baseline on a sealed block of fresh seeds. Adopt only when
     the 95% lower bound is above 50%.
  3. Adopt: write the next craft-vN.json, update baseline.json with the evidence, commit. The next cycle
     searches against the new baseline, so every adopted version becomes the opponent to beat.

Generations take about three to four minutes on the fleet. Stops at --hours.

    cd full-match && ../.venv-rl/bin/python -u -m rl.craft_loop --boat 256 --hours 8
"""
import argparse
from datetime import date
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import sys
from time import monotonic

from rl import track

ROOT = Path(__file__).resolve().parents[2]
BENCH = ROOT / "full-match/benchmark"
STATE = ROOT / ".full-build/experiments"


def run(command, **options):
    return subprocess.run(command, cwd=ROOT / "full-match", capture_output=True, text=True, **options)


def confirm(name, change, games, first_seed, boat):
    arm = "candidate=" + ",".join([*(f"policy:{k}={v}" for k, v in change.items()), "--stage-matched"])
    result = run([sys.executable, "-m", "rl.arena", "--name", name, "--games", str(games), "--boat", str(boat), "--no-early-stop",
                  "--first-seed", str(first_seed), "--arm", arm])
    lines = [line for line in result.stdout.splitlines() if line.startswith('{"experiment"')]
    if result.returncode or not lines:
        raise SystemExit(f"confirmation {name} failed: {(result.stderr or result.stdout)[-500:]}")
    return json.loads(lines[-1])["arms"]["candidate"]


def adopt(change, evidence, search_name):
    record = json.loads((BENCH / "baseline.json").read_text())
    history = record.pop("history", [])
    previous = record["baseline"]
    version = int(re.search(r"v(\d+)", previous).group(1)) + 1
    old = json.loads((BENCH / previous).read_text())
    new = {**old, **change}
    target = BENCH / f"craft-v{version}.json"
    target.write_text(json.dumps(new, indent=2) + "\n")
    schema = json.loads((BENCH / "policy-schema.json").read_text())
    fresh = {"baseline": target.name, "baselineSha256": sha256(target.read_bytes()).hexdigest(), "previous": previous,
             "previousSha256": record["baselineSha256"], "adopted": date.today().isoformat(), "use": record["use"],
             "changesFromPrevious": {k: [old.get(k, schema[k]["default"]), v] for k, v in change.items()},
             "requires": record["requires"],
             "evidence": {"freshSealedSeeds": evidence, "note": f"Found and adopted by rl.craft_loop (search {search_name})."},
             "history": [record, *history]}
    (BENCH / "baseline.json").write_text(json.dumps(fresh, indent=1) + "\n")
    message = (f"Adopt Craft v{version} (automatic)\n\n{100 * evidence['scoreVsPrevious']:.1f}% "
               f"[{100 * evidence['interval95'][0]:.1f}, {100 * evidence['interval95'][1]:.1f}] against {previous} over "
               f"{evidence['games']} fresh games.\nChanges: {json.dumps(change)}\n\n"
               "Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>")
    subprocess.run(["git", "add", str(target), str(BENCH / "baseline.json")], cwd=ROOT)
    subprocess.run(["git", "commit", "-q", "-m", message], cwd=ROOT)
    return version


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--boat", type=int, default=256)
    parser.add_argument("--hours", type=float, default=8.0)
    parser.add_argument("--generations", type=int, default=4, help="Search generations between confirmations.")
    parser.add_argument("--arms", type=int, default=48)
    parser.add_argument("--games", type=int, default=2048)
    parser.add_argument("--confirm-games", type=int, default=8192)
    parser.add_argument("--resume", help="Continue this existing search for the first cycle.")
    parser.add_argument("--first-seed", type=int, default=300_000_000_001)
    args = parser.parse_args()
    logger = track.start("craft-loop", "craft-loop", config=vars(args), group="craft-loop")
    began, cycle, rejected = monotonic(), 0, []
    name = args.resume
    while (monotonic() - began) / 3600 < args.hours:
        record = json.loads((BENCH / "baseline.json").read_text())
        version = int(re.search(r"v(\d+)", record["baseline"]).group(1))
        if not name:
            name = f"craft-loop-v{version}-{cycle}"
        state_file = STATE / f"{name}.json"
        done = json.loads(state_file.read_text())["generation"] if state_file.is_file() else 0
        searched = None if args.resume and cycle == 0 and state_file.is_file() else run([sys.executable, "-u", "-m", "rl.search", "--name", name, "--generations", str(done + args.generations),
                        "--arms", str(args.arms), "--games", str(args.games), "--boat", str(args.boat), "--seed", str(version * 100 + cycle),
                        "--first-seed", str(args.first_seed + version * 50_000_000 + cycle * 5_000_000)])
        if searched is not None and searched.returncode:
            raise SystemExit(f"search failed: {(searched.stderr or searched.stdout)[-500:]}")
        state = json.loads(state_file.read_text())
        best = state["best"]
        cycle += 1
        row = {"cycle": cycle, "baseline": record["baseline"], "generation": state["generation"], "best": best}
        if best and best not in rejected:
            seed = args.first_seed + 900_000_000 + version * 10_000_000 + cycle * 100_000
            result = confirm(f"craft-loop-confirm-v{version}-{cycle}", best, args.confirm_games, seed, args.boat)
            row["confirm"] = result
            if result["low"] > 0.5:
                evidence = {"firstSeed": seed, "games": args.confirm_games, "scoreVsPrevious": result["mean"],
                            "interval95": [result["low"], result["high"]], "tool": f"rl.craft_loop confirm cycle {cycle}"}
                row["adopted"] = f"craft-v{adopt(best, evidence, name)}"
                name, rejected = None, []
            else:
                rejected.append(best)
        logger.log({"cycle": cycle, "version": version + (1 if "adopted" in row else 0),
                    **({"confirm/score": row["confirm"]["mean"], "confirm/low": row["confirm"]["low"]} if "confirm" in row else {})})
        print(json.dumps(row), flush=True)
    logger.finish()


if __name__ == "__main__":
    main()
