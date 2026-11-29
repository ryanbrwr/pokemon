"""Load the experiments already on disk into the tracker and the results store.

  .venv-rl/bin/python -m rl.backfill        (from full-match/)
"""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("backfill")

import ast
import json
from pathlib import Path
import re
import sys

from . import arena, stats, store, track

ROOT = track.ROOT
BUILD = ROOT / ".full-build"
EXPERIMENTS = BUILD / "experiments"


def read(path):
    return json.loads(Path(path).read_text())


def shard_games(folder):
    games = []
    for file in sorted(Path(folder).glob("*/validation.json")):
        games.extend(read(file)["validation"][0]["results"])
    return games


def arms_run(name, title, arms, config, extra=None, tags=()):
    """One run per arm, grouped by experiment, so arms line up as rows in the runs table and overlay on every chart."""
    rows = []
    for arm, games in arms.items():
        if not games:
            continue
        run = track.start(f"{name}/{arm}", "evaluation", {"experiment": name, "arm": arm, "title": title, **config}, group=name,
                          tags=["backfill", *tags])
        compact = [arena.from_validation(game) if "preFightBoards" in game or "opponentRounds" in game else game for game in games]
        score = arena.record(run, name, arm, compact)
        track.final(run, {key: value for key, value in ((extra or {}).get(arm) or {}).items() if value is not None})
        run.finish()
        rows.append({"arm": arm, "games": len(games), "score": score["mean"]})
    return rows


def waves():
    rows = []
    for file in sorted((BUILD / "distributed-rl").glob("wave-*/craft.json"), key=lambda path: int(path.parent.name.split("-")[1])):
        try:
            report = read(file)
        except ValueError:
            continue
        rows.append({"wave": int(file.parent.name.split("-")[1]), "craft_score": report.get("score"),
                     "low": (report.get("interval95") or [None, None])[0], "high": (report.get("interval95") or [None, None])[1],
                     "games": report.get("games"), "lobby_wins": (report.get("challengerPlacements") or [None])[0]})
    if not rows:
        return
    store.write_rows("waves", "craft-fixture", rows)
    run = track.start("policy-gradient-waves", "history", {"fixtureFirstSeed": 94431001, "opponent": "Craft", "note":
                      "Scores on a fixture reused for selection across 180 checkpoints. Fresh-seed scores are lower."},
                      group="history", tags=["backfill"])
    for row in rows:
        run.log({key: value for key, value in row.items() if value is not None}, step=row["wave"])
    run.finish()


def value_fit(name, folder, config):
    log, report = folder / "train.log", folder / "value-model-report.json"
    if not report.is_file():
        return
    run = track.start(name, "fit", config, group="value-model", tags=["backfill"])
    rows = []
    for line in log.read_text().splitlines() if log.is_file() else []:
        match = re.match(r"(full|scalars) epoch (\d+)/\d+ holdout (\{.*\})", line)
        if match:
            metrics = ast.literal_eval(match[3])
            rows.append({"fit": name, "model": match[1], "epoch": int(match[2]), **metrics})
            run.log({f"{match[1]}/holdout_cross_entropy": metrics["crossEntropy"], f"{match[1]}/holdout_rmse": metrics["rmse"],
                     "epoch": int(match[2])})
    if rows:
        store.write_rows("epochs", name, rows)
    summary = read(report)
    track.final(run, {f"{scope}/{model}/rmse": metrics["rmse"] for scope in ("holdout", "holdoutEligible")
                      for model, metrics in summary[scope].items()})
    run.log({"greedy_intent": track.table(["margin", "changedFraction", "meanPredictedGain", "estimatedPlacementChange", "low", "high"],
            [[float(margin), row["changedFraction"], row["meanPredictedGain"], row["estimatedPlacementChange"], *row["interval95"]]
             for margin, row in summary["greedyIntent"].items()])})
    run.summary.update({"states/train": summary["states"]["train"], "states/holdout": summary["states"]["holdout"]})
    run.finish()


def paired():
    shards = [read(file) for file in sorted((EXPERIMENTS / "research/paired").glob("*.json"))]
    rows = []
    for shard in shards:
        for root in shard["roots"]:
            craft = root["ranks"].get("craft") or []
            for intent, ranks in root["ranks"].items():
                if intent == "craft" or not ranks or None in ranks or len(ranks) != len(craft) or None in craft:
                    continue
                rows.append({"seed": root["seed"], "seat": root["seat"], "stage": root["stage"], "intent": intent,
                             "futures": len(ranks), "place": sum(ranks) / len(ranks), "craft_place": sum(craft) / len(craft),
                             "place_change": sum(ranks) / len(ranks) - sum(craft) / len(craft)})
    if not rows:
        return
    store.write_rows("decisions", "paired-rollouts", rows)
    run = track.start("paired-spending-rollouts", "search", {"roots": len({(row["seed"], row["seat"]) for row in rows}),
                      "games": sum(shard["games"] for shard in shards)}, group="diagnosis", tags=["backfill"])
    summary = []
    for intent in sorted({row["intent"] for row in rows}):
        changes = [row["place_change"] for row in rows if row["intent"] == intent]
        estimate = stats.interval(changes)
        summary.append([intent, len(changes), estimate["mean"], estimate["low"], estimate["high"],
                        sum(change < 0 for change in changes) / len(changes)])
        run.summary[f"{intent}/place_change"] = estimate["mean"]
    run.log({"by_intent": track.table(["intent", "roots", "placeChange", "low", "high", "rootsFavoringIntent"], summary),
             "roots": track.table(list(rows[0]), [list(row.values()) for row in rows])})
    run.finish()


def speed():
    rows = []
    for file in sorted(EXPERIMENTS.glob("speed*.log")):
        worker = 0
        for line in file.read_text().splitlines():
            if line.startswith("== "):
                worker += 1
            if line.startswith("RESULT "):
                _, variant, milliseconds, digest, games = line.split()
                rows.append({"benchmark": file.stem, "worker": worker, "variant": variant, "games": int(games),
                             "seconds": int(milliseconds) / 1000, "seconds_per_game": int(milliseconds) / 1000 / int(games),
                             "outcome_digest": digest})
    if not rows:
        return
    store.write_rows("speed", "simulator-variants", rows)
    run = track.start("simulator-speed", "benchmark", {"unit": "one xlarge Boat worker, Craft lobbies"}, group="infrastructure",
                      tags=["backfill"])
    run.log({"variants": track.table(list(rows[0]), [list(row.values()) for row in rows])})
    run.finish()


def main():
    arms_only = "--arms-only" in sys.argv  # Re-log the evaluation arms without duplicating the other runs.
    if not arms_only:
        waves()
    swap = EXPERIMENTS / "preparation-control-swap"
    ablation = EXPERIMENTS / "preparation-ablation/development"
    report = lambda path: read(path) if Path(path).is_file() else {}
    early = lambda arms: {arm: {"earlyWinRate": row.get("earlyWinRate"), "prepCutoffsPerGame": row.get("prepCutoffsPerGame")}
                          for arm, row in arms.items()}
    arms_run("decoder-ablation", "Wave 122 decoder ablation vs Craft", {arm: shard_games(ablation / arm) for arm in "ABCD"},
             {"arms": {"A": "original", "B": "reposition filter", "C": "formation pass", "D": "both"}, "checkpoint": "wave-122"},
             early(report(ablation / "report.json").get("arms", {})))
    lineup = report(swap / "lineup/report.json")
    arms_run("control-swap", "Economy and roster swaps, Craft lineup in every arm",
             {arm: shard_games(swap / "lineup" / arm) for arm in ("anchor-unmasked", "learner", "economy", "roster", "both")},
             {"checkpoint": "wave-122"}, early({**lineup.get("arms", {}), "anchor-unmasked": lineup.get("cappedCraft", {})}))
    loo = report(swap / "loo/report.json")
    arms_run("leave-one-out", "Craft with one decision set handed to Wave 122",
             {arm: shard_games(swap / "loo" / arm) for arm in ("anchor-unmasked", "anchor-loo-items", "anchor-loo-choices",
                                                                 "anchor-loo-rerolls", "anchor-loo-roster")},
             {"checkpoint": "wave-122"}, early(loo.get("arms", {})))
    for folder, label in (("research", "oracles-512"), ("research-fast", "oracles-1536")):
        arms = {file.name: [game for shard in sorted(file.glob("*.json")) for game in read(shard)]
                for file in sorted((EXPERIMENTS / folder / "oracle").glob("*")) if file.is_dir()}
        arms_run(label, "Craft with an unfair per-round advantage vs Craft", arms,
                 {"grant": "+2 per round, or combatLineup 2", "pipeline": folder}, tags=["headroom"])
    for folder in sorted((EXPERIMENTS / "value-search").glob("evaluation-*")):
        games = [game for file in sorted(folder.glob("1*.json")) for game in read(file)["results"]]
        summary = report(folder / "report.json")
        arms_run(f"value-search-{folder.name[-10:]}", "Craft plus value model vs Craft", {"craft+value": games},
                 {"model": summary.get("modelSha256"), "search": "one-step spending intent"},
                 {"craft+value": {"changedFraction": summary.get("changedFraction"), "meanPredictedGain": summary.get("meanPredictedGain")}})
    if arms_only:
        return
    value_fit("value-v1", EXPERIMENTS / "value-search", {"features": "board, bench, shop, rivals", "games": 8192})
    value_fit("value-v2-combat", EXPERIMENTS / "research", {"features": "v1 plus simulated combat strength", "games": 4096})
    paired()
    speed()
    print(store.query("select experiment, arm, count(*) as games, round(avg(score), 4) as score from games group by all order by 1, 2").to_string())
    if not track.logged_in():
        print(f"\nRecorded offline. After `wandb login`, upload with: .venv-rl/bin/wandb sync --yes {track.FOLDER}/wandb/offline-run-*")


if __name__ == "__main__":
    main()
