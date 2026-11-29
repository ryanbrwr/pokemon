#!/usr/bin/env python3
"""Ladder steps 1 and 2 on one Boat fleet: gold accounting, the resource price list, then a search over Craft's settings."""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("ladder")

import argparse
from base64 import b64encode
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
import os
from pathlib import Path
from random import Random
import shutil
from statistics import mean
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic

research = __import__("boat-research")
ablation = research.ablation
ROOT = ablation.ROOT
OUTPUT = ROOT / ".full-build/experiments/ladder"
AUDIT_SEED, PRICE_SEED, SEARCH_SEED, FINAL_SEED = 1_710_000_001, 1_720_000_001, 1_800_000_001, 1_900_000_001
PRICES = {
    "gold1": ["--oracle-gold=1"], "gold2": ["--oracle-gold=2"], "gold4": ["--oracle-gold=4"],
    "gold2-early": ["--oracle-gold=2", "--oracle-through=9"],
    "gold2-mid": ["--oracle-gold=2", "--oracle-from=10", "--oracle-through=19"],
    "gold2-late": ["--oracle-gold=2", "--oracle-from=20"],
    "life10": ["--oracle-life=10"], "items3": ["--oracle-items=1"], "level-at-10": ["--oracle-level-stage=10"],
}
# Economy and tempo settings only. Search-heavy and human-lineup settings stay fixed.
TUNABLE = {
    "freeSpendUntil": (4, 8), "earlyReserve": (0, 24), "healthyReserve": (18, 50), "lateReserve": (0, 46),
    "healthToRollDown": (24, 58), "midRolls": (2, 13), "lateRolls": (7, 27), "levelPace": (-2, 2),
    "levelNineStage": (21, 28), "xpReserve": (0, 20), "pairValue": (3, 20), "traitValue": (3, 15),
    "carryItems": (0, 7), "componentHoldUntil": (2, 8), "saveForNine": (0, 1), "lateBank": (0, 3),
    "lateMarket": (0, 2), "marketDiscipline": (0, 2), "tempoRepair": (0, 1), "inspectShopBeforeRolling": (0, 1),
}
research.SCRIPTS.update({
    "policy": research.PRELUDE + r"""printf '%s' "$2" | base64 -d > "$results/candidate.json"
seed=$3
shift 3
node "$inputs/self-play.cjs" "--candidate=$results/candidate.json" "--opponent=$inputs/craft.json" "--seed=$seed" \
  --validation-games=16 --workers=16 "--output=$results/out" "$@" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(({ seed, order }) => ({ seed, order }))))' "$results/out/validation.json"
rm -rf "$results"
""",
    "gold": research.PRELUDE + r"""node "$inputs/self-play.cjs" "--candidate=$inputs/craft.json" "--opponent=$inputs/craft.json" --capture-gold \
  "--seed=$2" --validation-games=16 --workers=16 "--output=$results" >&2
node -e 'const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.filter((_, index) => index % 2 === 0).map(({ seed, goldAudit }) => ({ seed, goldAudit }))))' "$results/validation.json"
rm -rf "$results"
""",
})


def pair_scores(games):
    by_seed = defaultdict(list)
    for game in games:
        order = game["order"]
        by_seed[game["seed"]].append(sum(order[index + 1:].count("incumbent")
                                         for index, seat in enumerate(order) if seat == "challenger") / 16)
    return [mean(values) for _, values in sorted(by_seed.items())]


def summary(games):
    scores = pair_scores(games)
    rng = Random(246031)
    draws = sorted(mean(rng.choices(scores, k=len(scores))) for _ in range(4000))
    return {"games": len(games), "score": mean(scores), "interval95": [draws[100], draws[3899]]}


def gold_report(shards):
    seats = [seat for shard in shards for game in shard for seat in game["goldAudit"]]
    def per_round(keys, group):
        rounds = sum(seat["rounds"] for seat in group)
        return {key: sum(seat["rows"].get(key, 0) for seat in group) / rounds for key in keys} if rounds else {}
    keys = sorted({key for seat in seats for key in seat["rows"]})
    totals = lambda group, key: sum(sum(value for name, value in seat["rows"].items() if name.endswith("/" + key)) for seat in group)
    def ledger(group):
        rounds = sum(seat["rounds"] for seat in group)
        bought, sold = -totals(group, "buy"), totals(group, "sell")
        retained = sum(seat["retained"] for seat in group)
        rerolls, empty = totals(group, "rerolls"), totals(group, "emptyRerolls")
        return {"seats": len(group), "roundsPerSeat": rounds / len(group),
                "perRound": {"income": totals(group, "income") / rounds, "interest": totals(group, "interest") / rounds,
                             "boughtUnits": bought / rounds, "soldUnits": sold / rounds, "rerollGold": -totals(group, "reroll") / rounds,
                             "xpGold": -totals(group, "xp") / rounds, "other": totals(group, "other") / rounds},
                "perSeat": {"endGoldUnspent": mean(seat["endGold"] for seat in group), "boardValueAtEnd": retained / len(group),
                            "lostOnResale": (bought - sold - retained) / len(group), "rerolls": rerolls / len(group),
                            "freeRerolls": totals(group, "freeRerolls") / len(group),
                            "rerollsWithNoPurchase": empty / len(group), "unitsBought": totals(group, "buys") / len(group)},
                "emptyRerollShare": empty / rerolls if rerolls else 0}
    return {"all": ledger(seats), "top4": ledger([seat for seat in seats if seat["place"] <= 4]),
            "bottom4": ledger([seat for seat in seats if seat["place"] > 4]),
            "byPhasePerRound": per_round(keys, seats)}


def mutate(policy, rng, changes):
    child = dict(policy)
    for name in rng.sample(sorted(TUNABLE), changes):
        low, high = TUNABLE[name]
        step = max(1, round((high - low) / 8)) * rng.choice((-2, -1, 1, 2))
        child[name] = max(low, min(high, child.get(name, 0) + step))
    return child


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--boat", type=int, default=90)
    parser.add_argument("--audit-games", type=int, default=1024)
    parser.add_argument("--price-games", type=int, default=512)
    parser.add_argument("--generations", type=int, default=4)
    parser.add_argument("--population", type=int, default=30)
    parser.add_argument("--search-games", type=int, default=256)
    parser.add_argument("--final-games", type=int, default=1024)
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    craft = json.loads(ablation.CRAFT.read_text())
    bundle = OUTPUT / "self-play.cjs"
    if not bundle.exists():
        # The cached build produces identical games faster.
        subprocess.run(["node", "full-match/build-native-cached.cjs", str(bundle)], cwd=ROOT, check=True,
                       env=dict(os.environ, NODE_PATH=str(ROOT / ".upstream/node_modules")))
    manifest = {"bundleSha256": ablation.digest(bundle), "craftSha256": ablation.digest(ablation.CRAFT), "prices": PRICES,
                "tunable": TUNABLE, "seeds": {"audit": AUDIT_SEED, "price": PRICE_SEED, "search": SEARCH_SEED, "final": FINAL_SEED}}
    registration = OUTPUT / "manifest.json"
    if registration.exists() and json.loads(registration.read_bytes()) != json.loads(ablation.json_bytes(manifest)):
        raise ValueError("The registered ladder inputs changed. Use a fresh output folder.")
    ablation.write_json(registration, manifest)
    with TemporaryDirectory(prefix="pac-ladder-inputs-") as temporary:
        inputs = Path(temporary) / "ladder-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        shutil.copyfile(ablation.CRAFT, inputs / "craft.json")
        fleet = research.Fleet(OUTPUT, inputs, args.boat)
        started = monotonic()
        report = {"manifestSha256": ablation.digest(registration)}

        def evaluate(pool, folder, tasks):
            """tasks: name -> (policy, first seed, games, extra options). Returns name -> games."""
            jobs = {}
            for name, (policy, first, games, options) in tasks.items():
                (folder / name).mkdir(parents=True, exist_ok=True)
                text = b64encode(json.dumps(policy, separators=(",", ":")).encode()).decode()
                for offset in range(0, games // 2, 8):
                    seed = first + offset
                    jobs[pool.submit(research.cached, folder / name / f"{seed}.json",
                                     lambda seed=seed, text=text, options=options:
                                     fleet.run("policy", [text, seed - 1_000_000, *options]))] = name
            for job in as_completed(jobs):
                job.result()
            return {name: [game for file in sorted((folder / name).glob("*.json")) for game in json.loads(file.read_text())]
                    for name in tasks}

        try:
            with ThreadPoolExecutor(max_workers=args.boat) as pool:
                (OUTPUT / "gold").mkdir(exist_ok=True)
                gold_jobs = [pool.submit(research.cached, OUTPUT / "gold" / f"{AUDIT_SEED + 64 * index}.json",
                                         lambda index=index: fleet.run("gold", [AUDIT_SEED + 64 * index]))
                             for index in range(args.audit_games // 16)]
                prices = evaluate(pool, OUTPUT / "price", {arm: (craft, PRICE_SEED, args.price_games, options)
                                                            for arm, options in PRICES.items()})
                for job in gold_jobs:
                    job.result()
                report["gold"] = gold_report([json.loads(file.read_text()) for file in sorted((OUTPUT / "gold").glob("*.json"))])
                report["prices"] = {arm: summary(games) for arm, games in prices.items()}
                report["stepOneSeconds"] = round(monotonic() - started)
                ablation.write_json(OUTPUT / "report.json", report)
                print(f"{report['stepOneSeconds']}s gold accounting and price list complete.", flush=True)

                rng = Random(90211)
                history = {}
                population = {}
                for index in range(args.population):
                    population[f"g0-{index}"] = mutate(craft, rng, 1 if index < args.population // 2 else 2)
                for generation in range(args.generations):
                    seeds = SEARCH_SEED + 10_000 * generation
                    elites = sorted(history, key=lambda name: -mean(history[name]["scores"]))[:4] if history else []
                    tasks = {name: (policy, seeds, args.search_games, []) for name, policy in population.items()}
                    tasks.update({name: (history[name]["policy"], seeds, args.search_games, []) for name in elites})
                    played = evaluate(pool, OUTPUT / "search" / f"generation-{generation}", tasks)
                    for name, games in played.items():
                        entry = history.setdefault(name, {"policy": tasks[name][0], "scores": []})
                        entry["scores"].append(mean(pair_scores(games)))
                    ranked = sorted(history, key=lambda name: -mean(history[name]["scores"]))
                    print(f"{round(monotonic() - started)}s generation {generation}: best " +
                          ", ".join(f"{name} {mean(history[name]['scores']):.3f}x{len(history[name]['scores'])}" for name in ranked[:4]),
                          flush=True)
                    parents = [history[name]["policy"] for name in ranked[:6]]
                    population = {}
                    for index in range(args.population):
                        base = dict(rng.choice(parents))
                        if index % 3 == 0:
                            other = rng.choice(parents)
                            base = {key: (base if rng.random() < .5 else other).get(key, 0) for key in base}
                        population[f"g{generation + 1}-{index}"] = mutate(base, rng, rng.choice((1, 1, 2)))
                ranked = sorted((name for name in history if len(history[name]["scores"]) >= 2),
                                key=lambda name: -mean(history[name]["scores"]))[:3] or \
                    sorted(history, key=lambda name: -mean(history[name]["scores"]))[:3]
                finals = evaluate(pool, OUTPUT / "final", {name: (history[name]["policy"], FINAL_SEED, args.final_games, [])
                                                            for name in ranked})
                report["search"] = {
                    "candidatesTried": len(history),
                    "finalists": {name: {"searchScores": history[name]["scores"], "fresh": summary(finals[name]),
                                         "changes": {key: [craft.get(key, 0), value] for key, value in history[name]["policy"].items()
                                                     if craft.get(key, 0) != value}} for name in ranked}}
                for name in ranked:
                    ablation.write_json(OUTPUT / f"finalist-{name}.json", history[name]["policy"])
        finally:
            fleet.close()
    report["seconds"] = round(monotonic() - started)
    ablation.write_json(OUTPUT / "report.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
