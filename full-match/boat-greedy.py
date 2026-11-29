#!/usr/bin/env python3
"""Tempo test on Boat: Craft with simulation-chosen early purchases and lineups against plain Craft."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("early-greedy")

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic

research = __import__("boat-research")
ladder = __import__("boat-ladder")
ablation = research.ablation
ROOT = ablation.ROOT
OUTPUT = ROOT / ".full-build/experiments/early-greedy"
SEED = 1_950_000_001
ARMS = {
    "both-through-10": ["--early-greedy=10"],
    "buy-through-10": ["--early-greedy=10", "--early-greedy-mode=buy"],
    "field-through-10": ["--early-greedy=10", "--early-greedy-mode=field"],
    "both-through-20": ["--early-greedy=20"],
}
research.SCRIPTS["greedy"] = research.PRELUDE + r"""seed=$2
shift 2
node "$inputs/self-play.cjs" "--candidate=$inputs/craft.json" "--opponent=$inputs/craft.json" "--seed=$seed" \
  --validation-games=16 --workers=16 "--output=$results" "$@" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({ seed, order, greedyStats }) => ({ seed, order, greedyStats }))))' "$results/validation.json"
rm -rf "$results"
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--boat", type=int, default=90)
    parser.add_argument("--games", type=int, default=1024)
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    bundle = OUTPUT / "self-play.cjs"
    if not bundle.exists():
        subprocess.run(["node", "full-match/build-native-cached.cjs", str(bundle)], cwd=ROOT, check=True,
                       env=dict(os.environ, NODE_PATH=str(ROOT / ".upstream/node_modules")))
    manifest = {"bundleSha256": ablation.digest(bundle), "craftSha256": ablation.digest(ablation.CRAFT), "arms": ARMS, "seed": SEED}
    registration = OUTPUT / "manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != json.loads(ablation.json_bytes(manifest)):
        raise ValueError("The registered inputs changed. Use a fresh output folder.")
    ablation.write_json(registration, manifest)
    with TemporaryDirectory(prefix="pac-greedy-inputs-") as temporary:
        inputs = Path(temporary) / "greedy-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(ablation.CRAFT, inputs / "craft.json")
        fleet = research.Fleet(OUTPUT, inputs, args.boat)
        started = monotonic()
        try:
            jobs = {}
            with ThreadPoolExecutor(max_workers=args.boat) as pool:
                for arm, options in ARMS.items():
                    (OUTPUT / arm).mkdir(exist_ok=True)
                    for offset in range(0, args.games // 2, 8):
                        seed = SEED + offset
                        jobs[pool.submit(research.cached, OUTPUT / arm / f"{seed}.json",
                                         lambda seed=seed, options=options: fleet.run("greedy", [seed - 1_000_000, *options]))] = arm
                done = defaultdict(int)
                for job in as_completed(jobs):
                    job.result()
                    done[jobs[job]] += 1
                    if sum(done.values()) % 32 == 0 or sum(done.values()) == len(jobs):
                        print(f"{round(monotonic() - started)}s {dict(done)} of {len(jobs)} shards.", flush=True)
        finally:
            fleet.close()
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started), "arms": {}}
    for arm in ARMS:
        games = [game for file in sorted((OUTPUT / arm).glob("*.json")) for game in json.loads(file.read_text())]
        stats = defaultdict(int)
        for game in games:
            for key, amount in (game.get("greedyStats") or {}).items():
                stats[key] += amount
        report["arms"][arm] = {**ladder.summary(games), "perPreparation": {
            key: stats[key] / max(1, stats["preparations"]) for key in ("purchases", "swaps", "errors")}}
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
