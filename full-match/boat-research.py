#!/usr/bin/env python3
"""Run the headroom oracles, paired spending rollouts and combat-aware value corpus together on one Boat fleet."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("research-campaign")

import argparse
from base64 import b64decode
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
import gzip
import json
from pathlib import Path
from queue import Queue
from random import Random
import re
import runpy
import shutil
from statistics import mean
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread
from time import monotonic, sleep

ablation = __import__("preparation-ablation")
from boat_fleet import Fleet
SHARD_GAMES = 64  # Large shards amortize process start. Sixteen-game shards were a third slower per game.
ROOT = ablation.ROOT
OUTPUT = ROOT / ".full-build/experiments/research-fast"
ORACLE_SEED, PAIRED_SEED, CORPUS_SEED = 1_650_000_001, 1_700_100_001, 1_520_000_001
ORACLES = {
    "gold": ("craft.json", ["--oracle-gold=2"]),
    "xp": ("craft.json", ["--oracle-xp=2"]),
    "rolls": ("craft.json", ["--oracle-rolls=2"]),
    "lineup": ("craft-lineup.json", []),
}
PRELUDE = ('set -eu\ninputs=$1\nresults=$(mktemp -d)\nexport NODE_PATH="$PWD/.upstream/node_modules"\n'
           f'export PAC_NO_SCHEMA_TRACKING=2\nGAMES={SHARD_GAMES}\n')
SCRIPTS = {
    "oracle": PRELUDE + r"""candidate=$2
seed=$3
shift 3
node "$inputs/self-play.cjs" "--candidate=$inputs/$candidate" "--opponent=$inputs/craft.json" "--seed=$seed" \
  "--validation-games=$GAMES" --workers=16 "--output=$results" "$@" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({ seed, order }) => ({ seed, order }))))' "$results/validation.json"
rm -rf "$results"
""",
    "paired": PRELUDE + r"""node "$inputs/self-play.cjs" "--spending-search=$inputs/craft.json" "--seed=$2" "--roots=$3" "--futures=$4" \
  --workers=16 "--output=$results" >&2
cat "$results/spending-search.json"
rm -rf "$results"
""",
    "corpus": PRELUDE + r"""node "$inputs/self-play.cjs" "--candidate=$inputs/craft.json" "--opponent=$inputs/craft.json" --capture-value-states \
  --explore-spending=0.3 "--seed=$2" --validation-games=32 --workers=16 "--output=$results" >&2
base64 -w0 "$results/value-states.jsonl.gz"
rm -rf "$results"
""",
}


def cached(path, produce, binary=False):
    if not path.is_file():
        content = produce()
        pending = path.with_suffix(".pending")
        pending.write_bytes(content) if binary else pending.write_text(content)
        pending.replace(path)
    return path.read_bytes() if binary else path.read_text()


def oracle_report(games_by_arm):
    report = {}
    for arm, games in games_by_arm.items():
        by_seed = defaultdict(list)
        for game in games:
            order = game["order"]
            by_seed[game["seed"]].append(sum(order[index + 1:].count("incumbent")
                                             for index, seat in enumerate(order) if seat == "challenger") / 16)
        scores = [mean(values) for _, values in sorted(by_seed.items())]
        rng = Random(246031)
        draws = sorted(mean(rng.choices(scores, k=len(scores))) for _ in range(10_000))
        report[arm] = {"games": len(games), "score": mean(scores), "interval95": [draws[250], draws[9749]],
                       "meanPlace": mean(index + 1 for game in games for index, seat in enumerate(game["order"]) if seat == "challenger")}
    return report


def paired_report(shards):
    roots = [root for shard in shards for root in shard["roots"]]
    report = {"roots": len(roots), "games": sum(shard["games"] for shard in shards), "intents": {}}
    for intent in ("bank", "level", "roll"):
        differences, alternative, baseline = [], [], []
        for root in roots:
            ranks, craft = root["ranks"].get(intent), root["ranks"].get("craft")
            if not ranks or not craft or len(ranks) != len(craft) or None in ranks or None in craft:
                continue
            differences.append(mean(ranks) - mean(craft))
            alternative.extend(ranks)
            baseline.extend(craft)
        if len(differences) < 5:
            continue
        rng = Random(246031)
        draws = sorted(mean(rng.choices(differences, k=len(differences))) for _ in range(10_000))
        left, right = mean(alternative), mean(baseline)
        covariance = mean((a - left) * (b - right) for a, b in zip(alternative, baseline))
        spread = (mean((a - left) ** 2 for a in alternative) * mean((b - right) ** 2 for b in baseline)) ** .5
        report["intents"][intent] = {
            "roots": len(differences), "placeChange": mean(differences), "interval95": [draws[250], draws[9749]],
            "sameFutureCorrelation": covariance / spread if spread else 0,
            "rootsFavoringIntent": mean(difference < 0 for difference in differences)}
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--boat", type=int, default=90)
    parser.add_argument("--oracle-games", type=int, default=512)
    parser.add_argument("--paired-shards", type=int, default=60)
    parser.add_argument("--corpus-games", type=int, default=4096)
    parser.add_argument("--roots", type=int, default=6)
    parser.add_argument("--futures", type=int, default=6)
    parser.add_argument("--delete-fleet", action="store_true", help="Delete the workers afterwards instead of keeping them warm.")
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    for name in ("oracle", "paired", "corpus"):
        (OUTPUT / name).mkdir(exist_ok=True)
    with TemporaryDirectory(prefix="pac-research-inputs-") as temporary:
        inputs = Path(temporary) / "research-inputs"
        inputs.mkdir()
        bundle = OUTPUT / "self-play.cjs"
        ablation.build_bundle(bundle)
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(ablation.CRAFT, inputs / "craft.json")
        (inputs / "craft-lineup.json").write_text(json.dumps({**json.loads(ablation.CRAFT.read_text()), "combatLineup": 2}))
        manifest = {"bundleSha256": ablation.digest(bundle), "craftSha256": ablation.digest(ablation.CRAFT),
                    "shardGames": SHARD_GAMES, "oracleSeed": ORACLE_SEED, "pairedSeed": PAIRED_SEED, "corpusSeed": CORPUS_SEED,
                    "oracles": {arm: options for arm, (_, options) in ORACLES.items()}, "roots": args.roots, "futures": args.futures}
        registration = OUTPUT / "manifest.json"
        if registration.exists() and json.loads(registration.read_bytes()) != manifest:
            raise ValueError("The registered research inputs changed. Use a fresh output folder.")
        ablation.write_json(registration, manifest)
        fleet = Fleet(inputs, args.boat, keep=not args.delete_fleet)
        started = monotonic()
        try:
            jobs = {}
            with ThreadPoolExecutor(max_workers=args.boat) as pool:
                # Longest shards first so the tail of the run is short.
                for index in range(args.paired_shards):
                    seed = PAIRED_SEED + 1000 * index
                    jobs[pool.submit(cached, OUTPUT / "paired" / f"{seed}.json",
                                     lambda seed=seed: fleet.run(SCRIPTS["paired"], "paired", [seed, args.roots, args.futures]))] = ("paired", seed)
                for arm, (candidate, options) in ORACLES.items():
                    (OUTPUT / "oracle" / arm).mkdir(exist_ok=True)
                    for offset in range(0, args.oracle_games // 2, SHARD_GAMES // 2):
                        seed = ORACLE_SEED + offset
                        jobs[pool.submit(cached, OUTPUT / "oracle" / arm / f"{seed}.json",
                                         lambda seed=seed, candidate=candidate, options=options:
                                         fleet.run(SCRIPTS["oracle"], "oracle", [candidate, seed - 1_000_000, *options]))] = ("oracle", arm)
                for index in range(args.corpus_games // 32):  # Captured states are large, so these shards stay at 32 games.
                    seed = CORPUS_SEED + 128 * index
                    jobs[pool.submit(cached, OUTPUT / "corpus" / f"{seed}.jsonl.gz",
                                     lambda seed=seed: b64decode(fleet.run(SCRIPTS["corpus"], "corpus", [seed])), True)] = ("corpus", seed)
                done = defaultdict(int)
                for job in as_completed(jobs):
                    job.result()
                    kind = jobs[job][0]
                    done[kind] += 1
                    if sum(done.values()) % 40 == 0 or sum(done.values()) == len(jobs):
                        print(f"{round(monotonic() - started)}s {dict(done)} of {len(jobs)} shards.", flush=True)
        finally:
            fleet.close()
    games = {arm: [game for file in sorted((OUTPUT / "oracle" / arm).glob("*.json")) for game in json.loads(file.read_text())]
             for arm in ORACLES}
    shards = [json.loads(file.read_text()) for file in sorted((OUTPUT / "paired").glob("*.json"))]
    report = {"manifestSha256": ablation.digest(registration), "seconds": round(monotonic() - started),
              "oracles": oracle_report(games), "paired": paired_report(shards),
              "corpusShards": len(list((OUTPUT / "corpus").glob("*.jsonl.gz")))}
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
