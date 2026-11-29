#!/usr/bin/env python3
"""Fit the placement value model and test Craft plus that model against Craft, entirely on Boat workers."""
import argparse
from base64 import b64decode
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
import gzip
import json
import os
from pathlib import Path
from random import Random
import shutil
from statistics import mean
import subprocess
from tempfile import TemporaryDirectory

swap = __import__("preparation-control-swap")
ablation = swap.ablation
OUTPUT = ablation.ROOT / ".full-build/experiments/value-search"
EVALUATION_SEED = 1_600_000_001
SHARD_PAIRS = 8
TRAIN = r"""set -eu
python3 -m venv .venv >&2 || python3 -m pip install --user virtualenv >&2
if [ -x .venv/bin/pip ]; then pip=.venv/bin/pip; python=.venv/bin/python; else pip="python3 -m pip"; python=python3; fi
$pip install -q --index-url https://download.pytorch.org/whl/cpu --extra-index-url https://pypi.org/simple torch==2.7.1 "numpy<2.1" >&2
PAC_VALUE_DIR="$PWD/data" $python train-value-model.py "$@" >&2
for file in value-model.json value-model-report.json; do
  printf 'PAC_FILE_BEGIN %s\n' "$file"
  gzip -9c "data/$file" | base64 -w0
  printf '\nPAC_FILE_END\n'
done
"""
EVALUATE = r"""set -eu
inputs=$1
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
node "$inputs/self-play.cjs" "--candidate=$inputs/craft.json" "--opponent=$inputs/craft.json" \
  "--spending-book=$inputs/model.json" "--seed=$2" "--validation-games=$3" --workers=16 "--output=$results" >&2
node -e '
const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify({ results: trial.results.map(({ seed, order, valueGain, spendingChoices }) =>
  ({ seed, order, valueGain, spendingChoices })) }));
' "$results/validation.json"
rm -rf "$results"
"""


def train(args):
    if os.environ.get("PAC_FLEET_REFERENCE") != "1":
        root = Path(__file__).resolve().parents[1]
        binary = Path(os.environ.get("PAC_ARENA_BIN", root / "sim-rs/target/release/pac-arena"))
        command = [str(binary)] if binary.exists() else ["cargo", "run", "--quiet", "--release",
            "--manifest-path", str(root / "sim-rs/arena/Cargo.toml"), "--"]
        subprocess.run([*command, "fit-value", str(args.corpus.resolve()),
                        f"--epochs={args.epochs}", f"--margin={args.margin}"], check=True, cwd=root)
        return
    wave = swap.runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
    with TemporaryDirectory(prefix="pac-value-train-") as temporary:
        stage = Path(temporary) / "pac-value-train"
        (stage / "data/corpus").mkdir(parents=True)
        shards = sorted(args.corpus.glob("*.jsonl.gz"))
        for shard in shards:
            shutil.copyfile(shard, stage / "data/corpus" / shard.name)
        shutil.copyfile(Path(__file__).with_name("train-value-model.py"), stage / "train-value-model.py")
        (stage / "train.sh").write_text(TRAIN)
        print(f"Fitting on one xlarge Boat worker from {len(shards)} shards.", flush=True)
        target = args.corpus.parent
        with (target / "train.log").open("w") as log:
            response = subprocess.run([str(wave["BOAT"]), "run", "--personal", "--no-env", "--type", "xlarge", "--timeout", "3000",
                                       "--no-update", "--push", str(stage), "--", "sh", "train.sh", f"--epochs={args.epochs}",
                                       f"--margin={args.margin}"], cwd=wave["ROOT"], env=wave["ENV"], stdout=subprocess.PIPE,
                                      stderr=log, text=True, timeout=3300)
    lines = response.stdout.splitlines()
    found = 0
    for index, line in enumerate(lines):
        if line.startswith("PAC_FILE_BEGIN "):
            (target / line.split()[1]).write_bytes(gzip.decompress(b64decode(lines[index + 1])))
            found += 1
    if response.returncode or found != 2:
        raise RuntimeError(f"Boat training failed (exit {response.returncode}). Check {target / 'train.log'}.")
    print((target / "value-model-report.json").read_text())


def evaluate(args):
    if os.environ.get("PAC_FLEET_REFERENCE") != "1":
        root = Path(__file__).resolve().parents[1]
        binary = Path(os.environ.get("PAC_ARENA_BIN", root / "sim-rs/target/release/pac-arena"))
        command = [str(binary)] if binary.exists() else ["cargo", "run", "--quiet", "--release",
            "--manifest-path", str(root / "sim-rs/arena/Cargo.toml"), "--"]
        options = [f"--games={args.games}", f"--boat={args.boat}"]
        if args.decision_margin is not None:
            options.append(f"--decision-margin={args.decision_margin}")
        subprocess.run([*command, "evaluate-value", *options], cwd=root, check=True)
        return
    bundle = OUTPUT / "self-play.cjs"
    model = OUTPUT / "value-model.json"
    if args.decision_margin is not None:
        # The same fitted weights with a different threshold for departing from Craft.
        variant = OUTPUT / f"value-model-margin-{args.decision_margin}.json"
        variant.write_text(json.dumps({**json.loads(model.read_text()), "margin": args.decision_margin}))
        model = variant
    output = OUTPUT / f"evaluation-{ablation.digest(model)[:10]}"
    output.mkdir(exist_ok=True)
    pairs = args.games // 2
    fleet = swap.BoatFleet(output, bundle, model, args.boat)
    shutil.copyfile(fleet.inputs / "curve.json", fleet.inputs / "model.json")

    def shard(seed):
        target = output / f"{seed}.json"
        if target.is_file():
            return json.loads(target.read_bytes())
        for _ in range(4):
            machine = fleet.idle.get(timeout=900)
            try:
                response = fleet.call(["exec", "--no-update", "--timeout", "420", "--cwd", fleet.workspace, machine, "--",
                                       "sh", "-c", EVALUATE, "value-evaluation", fleet.inputs.name, str(seed - 1_000_000),
                                       str(2 * SHARD_PAIRS)], 460)
                frame = json.loads(response.stdout)
                if response.returncode or frame.get("success") is not True:
                    raise ValueError("Remote evaluation failed: " + frame.get("stderr", "")[-300:])
                report = json.loads(frame["stdout"])
                if [game["seed"] for game in report["results"]] != [seed + index // 2 for index in range(2 * SHARD_PAIRS)]:
                    raise ValueError("Unexpected mirrored seeds.")
                fleet.idle.put(machine)
                ablation.write_json(target, report)
                return report
            except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
                print(f"Boat shard {seed} failed on {machine}: {error}", flush=True)
        raise RuntimeError(f"Shard {seed} failed on four Boat workers.")

    try:
        # The pushed inputs were staged before the model copy existed, so push it to every worker.
        for machine in fleet.machines:
            fleet.call(["push", "--no-update", "--to", f"/home/user/{fleet.workspace}/{fleet.inputs.name}", machine,
                        str(fleet.inputs)], 180, check=True)
        seeds = [EVALUATION_SEED + offset for offset in range(0, pairs, SHARD_PAIRS)]
        games = []
        with ThreadPoolExecutor(max_workers=len(fleet.machines)) as pool:
            for index, job in enumerate(as_completed([pool.submit(shard, seed) for seed in seeds]), 1):
                games.extend(job.result()["results"])
                if index % 8 == 0 or index == len(seeds):
                    print(f"{index}/{len(seeds)} shards evaluated.", flush=True)
    finally:
        fleet.close()
    by_seed = defaultdict(list)
    for game in games:
        order = game["order"]
        by_seed[game["seed"]].append(sum(order[index + 1:].count("incumbent")
                                         for index, seat in enumerate(order) if seat == "challenger") / 16)
    scores = [mean(values) for _, values in sorted(by_seed.items())]
    rng = Random(246031)
    draws = sorted(mean(rng.choices(scores, k=len(scores))) for _ in range(10_000))
    gain = defaultdict(float)
    choices = defaultdict(int)
    for game in games:
        for key, value in (game.get("valueGain") or {}).items():
            gain[key] += value
        for key, value in (game.get("spendingChoices") or {}).items():
            choices[key] += value
    report = {"modelSha256": ablation.digest(model), "bundleSha256": ablation.digest(bundle), "games": len(games),
              "seedPairs": len(scores), "firstSeed": EVALUATION_SEED, "score": mean(scores),
              "interval95": [draws[250], draws[9749]], "parity": .5,
              "challengerPlacements": [sum(game["order"][place] == "challenger" for game in games) for place in range(8)],
              "decisions": gain["decisions"], "changedFraction": gain["changed"] / max(1, gain["decisions"]),
              "meanPredictedGain": gain["gain"] / max(1, gain["changed"]), "intentChoices": choices}
    ablation.write_json(output / "report.json", report)
    print(json.dumps(report, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", choices=("train", "evaluate"))
    parser.add_argument("--epochs", type=int, default=10)
    parser.add_argument("--margin", type=float, default=.1)
    parser.add_argument("--games", type=int, default=1024)
    parser.add_argument("--boat", type=int, default=30)
    parser.add_argument("--decision-margin", type=float)
    parser.add_argument("--corpus", type=Path, default=OUTPUT / "corpus", help="Captured shards. The model is written beside this folder.")
    args = parser.parse_args()
    if args.games % (2 * SHARD_PAIRS) or not 1 <= args.boat <= 30:
        parser.error("Use whole 16-game mirrored shards and at most 30 Boat workers.")
    (train if args.phase == "train" else evaluate)(args)


if __name__ == "__main__":
    main()
