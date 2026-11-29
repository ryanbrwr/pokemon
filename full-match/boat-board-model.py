#!/usr/bin/env python3
"""Fit board models on Boat from an arena run's board-context measurements, one worker per configuration, in parallel."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("board-fit")

import argparse
from base64 import b64decode
from concurrent.futures import ThreadPoolExecutor
import gzip
import json
from pathlib import Path
import runpy
import shutil
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
CONFIGURATIONS = {
    "attention-96x3": ["--width=96", "--layers=3"],
    "attention-64x2": ["--width=64", "--layers=2"],
    "attention-128x4": ["--width=128", "--layers=4"],
    "no-attention-96x3": ["--width=96", "--layers=3", "--no-attention"],
    "no-attention-128x3": ["--width=128", "--layers=3", "--no-attention"],
    "no-attention-96x3-without-swaps": ["--width=96", "--layers=3", "--no-attention", "--without-swaps"],
}
TRAIN = r"""set -eu
python3 -m venv .venv >&2 || python3 -m pip install --user virtualenv >&2
if [ -x .venv/bin/pip ]; then pip=.venv/bin/pip; python=.venv/bin/python; else pip="python3 -m pip"; python=python3; fi
$pip install -q --index-url https://download.pytorch.org/whl/cpu --extra-index-url https://pypi.org/simple torch==2.7.1 "numpy<2.1" >&2
$python board-model.py "$@" >&2
for file in board-model.json board-model-report.json; do
  printf 'PAC_FILE_BEGIN %s\n' "$file"
  gzip -9c "$file" | base64 -w0
  printf '\nPAC_FILE_END\n'
done
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--experiment", default="context-effects-v6")
    parser.add_argument("--minutes", type=float, default=20)
    parser.add_argument("--only", nargs="*")
    parser.add_argument("--epochs", type=int, default=30)
    parser.add_argument("--output", default=None)
    args = parser.parse_args()
    wave = runpy.run_path(str(HERE / "train-wave.py"))
    output = ROOT / ".full-build/experiments/board-model" / (args.output or args.experiment)
    output.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix="pac-board-model-") as temporary:
        stage = Path(temporary) / "pac-board-model"
        stage.mkdir()
        records = 0
        with gzip.open(stage / "context.jsonl.gz", "wt") as target:
            for arm in sorted((ROOT / ".full-build/experiments/arena" / args.experiment).iterdir()):
                for shard in sorted(arm.glob("*.json")) if arm.is_dir() else []:
                    for game in json.loads(shard.read_text()):
                        for record in game.get("context", []):
                            target.write(json.dumps({"seed": game["seed"], **record}, separators=(",", ":")) + "\n")
                            records += 1
        shutil.copyfile(ROOT / ".full-upstream/app/models/precomputed/pokemons-data.csv", stage / "pokemons-data.csv")
        shutil.copyfile(HERE / "board-model.py", stage / "board-model.py")
        (stage / "train.sh").write_text(TRAIN)
        print(f"{records} boards, {(stage / 'context.jsonl.gz').stat().st_size >> 20} MB. One xlarge Boat worker per configuration.", flush=True)

        def fit(name):
            folder = output / name
            folder.mkdir(exist_ok=True)
            with (folder / "train.log").open("w") as log:
                response = subprocess.run([str(wave["BOAT"]), "run", "--personal", "--no-env", "--type", "xlarge", "--timeout", "3000",
                                           "--no-update", "--push", str(stage), "--", "sh", "train.sh", f"--minutes={args.minutes}", f"--epochs={args.epochs}",
                                           *CONFIGURATIONS[name]], cwd=wave["ROOT"], env=wave["ENV"], stdout=subprocess.PIPE,
                                          stderr=log, text=True, timeout=3300)
            lines = response.stdout.splitlines()
            found = 0
            for index, line in enumerate(lines):
                if line.startswith("PAC_FILE_BEGIN "):
                    (folder / line.split()[1]).write_bytes(gzip.decompress(b64decode(lines[index + 1])))
                    found += 1
            if response.returncode or found != 2:
                return name, f"failed (exit {response.returncode}); see {folder / 'train.log'}"
            return name, json.loads((folder / "board-model-report.json").read_text())

        names = args.only or list(CONFIGURATIONS)
        with ThreadPoolExecutor(len(names)) as pool:
            results = dict(pool.map(fit, names))
    for name, result in results.items():
        if isinstance(result, str):
            print(name, result)
            continue
        held = result["heldOut"]
        print(f"\n{name}: {result['parameters']} parameters, {len(result['history'])} epochs, ceiling correlation {held['ceilingCorrelation']:.3f}")
        for title, row in held["predictors"].items():
            print(f"  {title:18s} correlation {row['correlation']:.3f}  picked-edit gain {row['pickedEditGain']:+.2f}  "
                  f"interaction correlation {row['interactionCorrelation']:+.3f}")
        print("  choice", json.dumps(held["choice"]), "interaction", json.dumps(held["interaction"]))
        print("  swaps", json.dumps(held.get("swaps")))


if __name__ == "__main__":
    main()
