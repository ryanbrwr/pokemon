"""One tracked iteration of the research loop, entirely on Boat: collect Craft games, fit the value model, test it.

  cd full-match && ../.venv-rl/bin/python -m rl.loop --name iter-001
"""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("loop")

import argparse
import ast
from base64 import b64decode
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
from pathlib import Path
import re
import shutil
from tempfile import TemporaryDirectory
from time import monotonic
from types import SimpleNamespace
from zlib import crc32

import wandb

from boat_fleet import SIZE, Fleet, shard_games
from . import stats, store, track

research = __import__("boat-research")
value = __import__("boat-value")
ablation = research.ablation
ROOT = track.ROOT
EVALUATION_SEED = 1_600_000_001
EVALUATE = research.PRELUDE + r"""node "$inputs/self-play.cjs" "--candidate=$inputs/craft.json" "--opponent=$inputs/craft.json" \
  "--spending-book=$inputs/model.json" "--seed=$2" "--validation-games=$3" --workers=16 "--output=$results" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({ seed, order, valueGain, spendingChoices }) => ({ seed, order, valueGain, spendingChoices }))))' "$results/validation.json"
rm -rf "$results"
"""
COLLECT = research.SCRIPTS["corpus"].replace("--validation-games=32", '"--validation-games=$3"')
assert COLLECT != research.SCRIPTS["corpus"]


def staged(folder, bundle, model=None):
    inputs = Path(folder) / "loop-inputs"
    inputs.mkdir()
    shutil.copyfile(bundle, inputs / "self-play.cjs")
    shutil.copyfile(ablation.CRAFT, inputs / "craft.json")
    if model:
        shutil.copyfile(model, inputs / "model.json")
    return inputs


def on_fleet(inputs, workers, jobs, label):
    """jobs maps a result file to (script, arguments, binary). Returns seconds of play."""
    fleet = Fleet(inputs, workers)
    started = monotonic()
    try:
        with ThreadPoolExecutor(max_workers=workers) as pool:
            futures = [pool.submit(research.cached, path, (lambda script=script, arguments=arguments, binary=binary:
                       b64decode(fleet.run(script, label, arguments)) if binary else fleet.run(script, label, arguments)), binary)
                       for path, (script, arguments, binary) in jobs.items()]
            for index, job in enumerate(as_completed(futures), 1):
                job.result()
                if index % 16 == 0 or index == len(futures):
                    print(f"{label}: {index}/{len(futures)} shards after {round(monotonic() - started)}s.", flush=True)
    finally:
        fleet.close()
    return monotonic() - started, len(fleet.machines)


def collect(args, folder, bundle, group):
    corpus = folder / "corpus"
    corpus.mkdir(parents=True, exist_ok=True)
    first = 1_800_000_001 + (crc32(args.name.encode()) % 10_000) * 10_000
    # Captured states are large, so collection shards stay at 32 games or fewer. Seeds are 128 apart either way.
    size = shard_games(args.collect_games, args.boat, sizes=(32, 16))
    jobs = {corpus / f"{first + 128 * index}-{size}.jsonl.gz": (COLLECT, [first + 128 * index, size], True)
            for index in range(args.collect_games // size)}
    run = track.start(f"{args.name}/collect", "collect", {"games": args.collect_games, "firstSeed": first, "explore": .3,
                      "workers": args.boat, "bundleSha256": ablation.digest(bundle)}, group=group)
    with TemporaryDirectory(prefix="pac-loop-") as temporary:
        seconds, workers = on_fleet(staged(temporary, bundle), args.boat, jobs, "collect")
    track.final(run, {"seconds": seconds, "games_per_second": args.collect_games / max(1, seconds), "workers_ready": workers,
                      "megabytes": sum(file.stat().st_size for file in corpus.glob("*.jsonl.gz")) / 1e6})
    run.finish()
    return corpus


def fit(args, corpus, group):
    run = track.start(f"{args.name}/fit", "fit", {"epochs": args.epochs, "margin": args.margin, "shards": len(list(corpus.glob('*.jsonl.gz')))},
                      group=group)
    started = monotonic()
    value.train(SimpleNamespace(corpus=corpus, epochs=args.epochs, margin=args.margin))
    folder = corpus.parent
    rows = []
    for line in (folder / "train.log").read_text().splitlines():
        match = re.match(r"(full|scalars) epoch (\d+)/\d+ holdout (\{.*\})", line)
        if match:
            metrics = ast.literal_eval(match[3])
            rows.append({"fit": args.name, "model": match[1], "epoch": int(match[2]), **metrics})
            run.log({f"{match[1]}/holdout_cross_entropy": metrics["crossEntropy"], f"{match[1]}/holdout_rmse": metrics["rmse"],
                     "epoch": int(match[2])})
    store.write_rows("epochs", args.name, rows)
    report = json.loads((folder / "value-model-report.json").read_text())
    track.final(run, {f"{scope}/{model}/rmse": metrics["rmse"] for scope in ("holdout", "holdoutEligible")
                      for model, metrics in report[scope].items()})
    run.log({"greedy_intent": track.table(["margin", "changedFraction", "meanPredictedGain", "estimatedPlacementChange", "low", "high"],
            [[float(margin), row["changedFraction"], row["meanPredictedGain"], row["estimatedPlacementChange"], *row["interval95"]]
             for margin, row in report["greedyIntent"].items()])})
    run.summary.update({"seconds": monotonic() - started, "states/train": report["states"]["train"]})
    artifact = wandb.Artifact(f"value-model-{args.name}", type="model")
    artifact.add_file(str(folder / "value-model.json"))
    run.log_artifact(artifact)
    run.finish()
    return folder / "value-model.json"


def evaluate(args, folder, bundle, model, group):
    output = folder / "evaluation"
    output.mkdir(exist_ok=True)
    size = shard_games(args.eval_games, args.boat)
    jobs = {output / f"{EVALUATION_SEED + offset}-{size}.json": (EVALUATE, [EVALUATION_SEED + offset - 1_000_000, size], False)
            for offset in range(0, args.eval_games // 2, size // 2)}
    run = track.start(f"{args.name}/evaluate", "evaluation", {"games": args.eval_games, "firstSeed": EVALUATION_SEED, "opponent": "Craft",
                      "margin": args.margin, "modelSha256": ablation.digest(model), "parity": .5}, group=group)
    with TemporaryDirectory(prefix="pac-loop-") as temporary:
        seconds, _ = on_fleet(staged(temporary, bundle, model), args.boat, jobs, "evaluate")
    games = [game for file in sorted(output.glob("*.json")) for game in json.loads(file.read_text())]
    store.write_games(args.name, "craft+value", games)
    score = stats.interval(stats.pair_scores(games).values())
    decisions = sum((game.get("valueGain") or {}).get("decisions", 0) for game in games)
    changed = sum((game.get("valueGain") or {}).get("changed", 0) for game in games)
    intents = {intent: sum((game.get("spendingChoices") or {}).get(intent, 0) for game in games) for intent in ("craft", "bank", "level", "roll")}
    track.final(run, {"score": score["mean"], "score_low": score["low"], "score_high": score["high"],
                      "beats_craft": score["low"] > .5, "changed_fraction": changed / max(1, decisions),
                      "games_per_second": len(games) / max(1, seconds)})
    run.summary["games"] = len(games)
    track.bar(run, "placements", ["place", "seats"], [[place + 1, count] for place, count in enumerate(stats.placements(games))],
              "place", "seats", "Where the model's seats finished")
    track.bar(run, "intents", ["intent", "decisions"], [[intent, count] for intent, count in intents.items()], "intent", "decisions",
              "Spending choices taken")
    run.finish()
    return score


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--name", required=True)
    parser.add_argument("--collect-games", type=int, default=4096)
    parser.add_argument("--eval-games", type=int, default=1024)
    parser.add_argument("--epochs", type=int, default=8)
    parser.add_argument("--margin", type=float, default=.05)
    parser.add_argument("--boat", type=int, default=SIZE)
    args = parser.parse_args()
    if args.collect_games % 32 or args.eval_games % 64 or not re.fullmatch(r"[a-z0-9-]+", args.name):
        parser.error("Use a lowercase name, a multiple of 32 collection games and of 64 evaluation games.")
    folder = ROOT / ".full-build/experiments/loop" / args.name
    folder.mkdir(parents=True, exist_ok=True)
    bundle = folder / "self-play.cjs"
    ablation.build_bundle(bundle)
    corpus = collect(args, folder, bundle, args.name)
    model = fit(args, corpus, args.name)
    score = evaluate(args, folder, bundle, model, args.name)
    print(json.dumps({"name": args.name, "score": score}, indent=2))
    if not track.logged_in():
        print(f"Recorded offline. After `wandb login`: .venv-rl/bin/wandb sync --yes {track.FOLDER}/wandb/offline-run-*")


if __name__ == "__main__":
    main()
