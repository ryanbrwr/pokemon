"""Golden-game determinism test, on Boat.

A fixed set of games is replayed on two different workers. Every game must finish, both workers must agree, and the
outcomes must match the recorded ones. Run `check` before trusting an experiment after any simulator change.

  cd full-match && ../.venv-rl/bin/python -m rl.golden check      # compare with rl/golden.json, exit 1 on any difference
  cd full-match && ../.venv-rl/bin/python -m rl.golden record     # after an intended change to game behaviour
"""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("golden")

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory
from time import monotonic

from boat_fleet import SIMULATE, Fleet
from . import track

ablation = __import__("preparation-ablation")
ROOT = track.ROOT
GOLDEN = Path(__file__).with_name("golden.json")
CHECKPOINT = ROOT / ".full-build/distributed-rl/checkpoint-122.json"
SEED = 1_990_000_001
# name: (state-tracking level, seat kind, games, extra simulator flags). Cases that share `same` must play identical games.
CASES = {
    "craft-plain": ("none", "craft", 32, [], "craft"),
    "craft-no-change-log": ("1", "craft", 32, [], "craft"),
    "craft-lean-fields": ("2", "craft", 32, [], "craft"),
    "oracle-gold": ("2", "craft", 16, ["--oracle-gold=2"], "oracle"),
    "value-capture": ("2", "craft", 16, ["--capture-value-states", "--explore-spending=0.3"], None),
    "learner-plain": ("none", "learner", 16, [], "learner"),
    "learner-lean-fields": ("2", "learner", 16, [], "learner"),
    # The warm simulator (boat_fleet.SIMULATE) must play the same games as a fresh process, including after other shards.
    "craft-warm": ("warm", "craft", 32, [], "craft"),
    "learner-warm": ("warm", "learner", 16, [], "learner"),
    "oracle-gold-warm": ("warm", "craft", 16, ["--oracle-gold=2"], "oracle"),
}
SHARD = r"""set -eu
""" + SIMULATE + r"""
inputs=$1; level=$2; kind=$3; seed=$4; games=$5
shift 5
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
run=node
if [ "$level" = warm ]; then export PAC_NO_SCHEMA_TRACKING=2; run=simulate
elif [ "$level" != none ]; then export PAC_NO_SCHEMA_TRACKING=$level; fi
if [ "$kind" = learner ]; then
  set -- --rl-full-actions "--rl-eval=$inputs/learner.json" --rl-eval-best-within-kind "$@"
else
  set -- "--candidate=$inputs/craft.json" "$@"
fi
$run "$inputs/self-play.cjs" "--opponent=$inputs/craft.json" "--seed=$seed" "--validation-games=$games" --workers=16 \
  "--output=$results" "$@" >&2
node -e '
const fs = require("fs"), crypto = require("crypto"), zlib = require("zlib");
const digest = text => crypto.createHash("sha256").update(text).digest("hex").slice(0, 16);
const out = { games: require(process.argv[1] + "/validation.json").validation[0].results.map(game => digest(JSON.stringify([game.seed, game.order]))) };
const states = process.argv[1] + "/value-states.jsonl.gz";
if (fs.existsSync(states)) out.states = digest(zlib.gunzipSync(fs.readFileSync(states)));
process.stdout.write(JSON.stringify(out));' "$results"
rm -rf "$results"
"""


def play(workers):
    folder = ROOT / ".full-build/experiments/golden"
    folder.mkdir(parents=True, exist_ok=True)
    bundle = folder / "self-play.cjs"
    bundle.unlink(missing_ok=True)  # Always test the code as it is now.
    ablation.build_bundle(bundle)
    with TemporaryDirectory(prefix="pac-golden-") as temporary:
        inputs = Path(temporary) / "golden-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(ablation.CRAFT, inputs / "craft.json")
        shutil.copyfile(CHECKPOINT, inputs / "learner.json")
        fleet = Fleet(inputs, workers)
        try:
            def one(job):
                name, replica = job
                level, kind, games, flags, _ = CASES[name]
                try:
                    return job, json.loads(fleet.run(SHARD, "golden", [level, kind, SEED - 1_000_000, games, *flags]))
                except RuntimeError as error:
                    return job, {"error": str(error)[-300:]}
            with ThreadPoolExecutor(max_workers=workers) as pool:
                outcomes = dict(pool.map(one, [(name, replica) for name in CASES for replica in (0, 1)]))
        finally:
            fleet.close()
    return outcomes, ablation.digest(bundle)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("action", choices=("check", "record"))
    parser.add_argument("--boat", type=int, default=14)
    args = parser.parse_args()
    started = monotonic()
    outcomes, bundle = play(args.boat)
    recorded = json.loads(GOLDEN.read_text())["cases"] if GOLDEN.is_file() else {}
    rows, failures = [], []
    for name, (level, kind, games, flags, same) in CASES.items():
        first, second = outcomes[(name, 0)], outcomes[(name, 1)]
        finished = "error" not in first and "error" not in second
        repeatable = finished and first == second
        twin = next((other for other in CASES if other != name and same and CASES[other][4] == same), None)
        consistent = not twin or not finished or "error" in outcomes[(twin, 0)] or first["games"] == outcomes[(twin, 0)]["games"]
        matches = None if name not in recorded or not finished else first == recorded[name]
        ok = finished and repeatable and consistent and matches is not False
        rows.append([name, kind, level, games, finished, repeatable, consistent, matches, ok])
        if not ok:
            failures.append(name + (": " + (first.get("error") or second.get("error") or "") if not finished else ""))
    run = track.start(f"golden-{args.action}", "test", {"bundleSha256": bundle, "seed": SEED, "cases": list(CASES)}, group="tests")
    run.log({"cases": track.table(["case", "seat", "trackingLevel", "games", "finished", "sameOnTwoWorkers", "sameAcrossSpeedLevels",
                                   "matchesRecorded", "ok"], rows)})
    run.summary.update({"passed": not failures, "failures": len(failures), "seconds": monotonic() - started})
    run.finish()
    for row in rows:
        print("PASS" if row[-1] else "FAIL", row[0].ljust(22), f"finished={row[4]} repeatable={row[5]} acrossLevels={row[6]} matchesRecorded={row[7]}")
    if args.action == "record":
        if any(not row[4] or not row[5] for row in rows):
            sys.exit("Not recorded: a game failed to finish or two workers disagreed.")
        GOLDEN.write_text(json.dumps({"seed": SEED, "bundleSha256": bundle, "cases": {name: outcomes[(name, 0)] for name in CASES}}, indent=1) + "\n")
        print(f"Recorded {len(CASES)} cases to {GOLDEN.name}.")
    if failures:
        sys.exit("Golden games failed: " + "; ".join(failures))


if __name__ == "__main__":
    main()
