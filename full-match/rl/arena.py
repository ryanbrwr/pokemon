"""Tracked evaluation of any set of policies against Craft on shared mirrored seeds, on the Boat fleet.

Each arm is its own live Weights & Biases run, grouped under the experiment name, with a running placement score
while games arrive and stage-by-stage curves (gold, level, health, stars, items, round win rate) at the end.

  cd full-match && ../.venv-rl/bin/python -m rl.arena --name gold-dose --games 1024 \
      --arm craft= --arm gold1=--oracle-gold=1 --arm gold2=--oracle-gold=2 --arm lineup=policy:combatLineup=2

Shards are sized so the whole run fits the fleet in as few rounds as possible (rl/boat_fleet.shard_games). An arm stops
early when, at 256, 512, 1024, ... games, its Bonferroni-adjusted interval excludes parity or is within --precision
(default one point) of its mean; pass --no-early-stop to play
every game, for example when the estimate itself, not the verdict, is the point.

Arms start from the adopted baseline and play against it unless --base or --opponent say otherwise ('craft' is the original
profile). Add `--stage-matched` to an arm to also score it against real ranked boards from replay files, stage by stage.

Arm tokens, comma separated: `--flag=value` (simulator flag), `policy:key=value` (override one Craft setting),
`learner:PATH` (a neural checkpoint plays instead of a scripted policy), `curve:PATH` (Craft level curve for control arms).

Leave-one-out arm, Craft with rerolls handed to a checkpoint:
  --arm loo-rerolls=learner:CKPT,--rl-eval-preparation-control=anchor-loo-rerolls,curve:CURVE.json
"""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("arena")

import argparse
from collections import defaultdict
import hashlib
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
from pathlib import Path
import re
import shutil
from tempfile import TemporaryDirectory
from time import monotonic

from baseline import baseline as adopted_baseline
from boat_fleet import SIMULATE, SIZE, SLOTS, Fleet, shard_games
from . import stats, store, track

ablation = __import__("preparation-ablation")
ROOT = track.ROOT
FIRST_SEED = 1_650_000_001
FIELDS = ("life", "level", "gold", "stars", "completedItems", "field", "bench")
SHARD = r"""set -eu
""" + SIMULATE + r"""
inputs=$1; mode=$2; subject=$3; seed=$4; games=$5
shift 5
# Flags may point at files staged with the inputs.
count=$#
while [ "$count" -gt 0 ]; do
  argument=$1; shift
  set -- "$@" "$(printf %s "$argument" | sed "s|__INPUTS__|$inputs|")"
  count=$((count - 1))
done
results=$(mktemp -d)
export NODE_PATH="$PWD/.upstream/node_modules"
# The golden-game test (rl/golden.py) confirms this plays identical games for scripted and neural seats.
export PAC_NO_SCHEMA_TRACKING=2
# A larger young generation: with warm simulators, 53.7 s instead of 60.5 s per 64 games on a dedicated worker, same games.
export NODE_OPTIONS="--max-semi-space-size=64"
if [ -s "$inputs/replay-boards.json" ]; then export PAC_STAGE_LINEUPS="$PWD/$inputs/replay-boards.json"; fi
if [ "$mode" = learner ]; then
  set -- --rl-full-actions "--rl-eval=$inputs/$subject" --rl-eval-best-within-kind "$@"
else
  set -- "--candidate=$inputs/$subject" "$@"
fi
simulate "$inputs/self-play.cjs" "--opponent=$inputs/craft.json" "--seed=$seed" "--validation-games=$games" --workers=16 \
  "--output=$results" --capture-opponent-rounds --capture-both-board-audits "$@" >&2
node -e '
const fields = ["life", "level", "gold", "stars", "completedItems", "field", "bench"];
const trial = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(trial.results.map(game => {
  const boards = {};
  for (const [stage, rows] of Object.entries(game.preFightBoards || {})) for (const row of rows) {
    const cell = ((boards[stage] ||= {})[row.policy] ||= Object.fromEntries([["n", 0], ...fields.map(field => [field, 0])]));
    cell.n++; for (const field of fields) cell[field] += row[field];
  }
  // With --stage-matched: fights of this policy against real ranked boards from replay files at the same stage.
  const replay = (game.stageMatched || []).filter(row => row.policy === "challenger").map(row => [row.stage, row.wins, row.fights]);
  // With --context-effects: whole boards with the measured effect of single and paired edits, for fitting a board model.
  const context = (game.stageMatched || []).filter(row => row.context).map(row => ({ policy: row.policy, stage: row.stage, ...row.context }));
  // Each seat's stage-10 state and finishing place, for fitting which trait to build from the early game.
  const early = (game.stageMatched || []).filter(row => row.early).map(row => ({ policy: row.policy, seat: row.seat, place: row.place, ...row.early }));
  return { seed: game.seed, order: game.order, rounds: (game.opponentRounds || []).map(round => [round.stage, round.result]), boards,
    ...(replay.length ? { replay } : {}), ...(context.length ? { context } : {}), ...(early.length ? { early } : {}) };
})));' "$results/validation.json"
rm -rf "$results"
"""


COLD = SHARD.replace('simulate "$inputs/self-play.cjs"', 'node "$inputs/self-play.cjs"')


def from_validation(game):
    """The same compact record from a full validation.json result already on disk."""
    boards = {}
    for stage, rows in (game.get("preFightBoards") or {}).items():
        for row in rows:
            cell = boards.setdefault(stage, {}).setdefault(row["policy"], {"n": 0, **{field: 0 for field in FIELDS}})
            cell["n"] += 1
            for field in FIELDS:
                cell[field] += row[field]
    return {"seed": game["seed"], "order": game["order"], "boards": boards,
            "rounds": [[round["stage"], round["result"]] for round in game.get("opponentRounds") or []]}


def stage_rows(experiment, arm, games):
    boards = defaultdict(lambda: defaultdict(lambda: defaultdict(float)))
    rounds = defaultdict(lambda: [0, 0])
    replay = defaultdict(lambda: [0, 0])
    for game in games:
        for stage, wins, fights in game.get("replay", []):
            replay[int(stage)][0] += wins
            replay[int(stage)][1] += fights
        for stage, policies in game.get("boards", {}).items():
            for policy, cell in policies.items():
                for key, amount in cell.items():
                    boards[int(stage)][policy][key] += amount
        for stage, result in game.get("rounds", []):
            rounds[int(stage)][0] += result == "WIN"
            rounds[int(stage)][1] += 1
    rows = []
    for stage in sorted(set(boards) | set(rounds) | set(replay)):
        row = {"experiment": experiment, "arm": arm, "stage": stage}
        for policy, label in (("challenger", "policy"), ("incumbent", "craft")):
            cell = boards.get(stage, {}).get(policy)
            if cell and cell["n"]:
                row[f"{label}_seats"] = cell["n"]
                row.update({f"{label}_{field}": cell[field] / cell["n"] for field in FIELDS})
        if rounds[stage][1]:
            row["round_win_rate"] = rounds[stage][0] / rounds[stage][1]
            row["rounds"] = rounds[stage][1]
        if replay[stage][1]:
            row["replay_win_rate"] = replay[stage][0] / replay[stage][1]
        rows.append(row)
    return rows


def record(run, experiment, arm, games, seconds=None):
    """Final metrics for one arm: summary columns for the runs table and curves with the stage on the x axis."""
    store.write_games(experiment, arm, games)
    score = stats.interval(stats.pair_scores(games).values())
    rows = stage_rows(experiment, arm, games)
    if rows:
        store.write_rows("stages", f"{experiment}--{arm}", rows)
    run.define_metric("stage", hidden=True)
    run.define_metric("by_stage/*", step_metric="stage")
    for row in rows:
        run.log({"stage": row["stage"], **{f"by_stage/{key}": value for key, value in row.items()
                                           if key not in ("experiment", "arm", "stage") and not key.endswith("seats")}})
    early = [(row["round_win_rate"], row["rounds"]) for row in rows if 4 <= row["stage"] <= 13 and "rounds" in row]
    places = stats.placements(games)
    results = {"score": score["mean"], "score_low": score["low"], "score_high": score["high"], "first_places": places[0],
               "mean_place": sum((place + 1) * count for place, count in enumerate(places)) / max(1, sum(places))}
    late = [row["replay_win_rate"] for row in rows if 20 <= row["stage"] <= 26 and "replay_win_rate" in row]
    if late:
        # The number to steer by: late fights against real ranked boards, where the baseline is weakest.
        results["late_replay_win_rate"] = sum(late) / len(late)
    if early:
        results["early_round_win_rate"] = sum(rate * count for rate, count in early) / sum(count for _, count in early)
    if seconds:
        results["games_per_second"] = len(games) / seconds
    track.final(run, results)
    run.summary.update({"games": len(games), "seed_pairs": score["n"]})
    track.bar(run, "placements", ["place", "seats"], [[place + 1, count] for place, count in enumerate(places)], "place", "seats",
              f"{arm}: where its seats finished")
    return score


def checkpoints(games):
    """Planned looks for early stopping: 256, 512, 1024, ... games, short of the full budget."""
    looks, size = [], 256
    while size < games:
        looks.append(size)
        size *= 2
    return looks


def stop_confidence(looks):
    """Bonferroni over the looks and the final analysis, so stopping wrongly stays under 5% per arm."""
    return 1 - .05 / (len(looks) + 1)


def decided(games, done, offsets, looks, first_seed, tested, precision=.01, reference=None):
    """Test each planned look once, on exactly its first seeds, as soon as all of them have finished.
    Returns the look's interval when it excludes the null or is already within `precision` of its mean, otherwise None.
    Without a reference the null is parity with Craft. With one, `reference` is (games, done) of the reference arm and the
    test is on the paired difference over the same seeds, which removes the seed-to-seed noise the two arms share."""
    for look in looks:
        needed = [offset for offset in offsets if offset < look // 2]
        if look in tested or any(offset not in done or reference and offset not in reference[1] for offset in needed):
            continue
        tested.add(look)
        limit = first_seed + look // 2
        scores = stats.pair_scores([game for game in games if game["seed"] < limit])
        if reference:
            baseline = stats.pair_scores([game for game in reference[0] if game["seed"] < limit])
            values, null = [scores[seed] - baseline[seed] for seed in sorted(scores) if seed in baseline], 0
        else:
            values, null = list(scores.values()), .5
        result = stats.interval(values, reps=2000, confidence=stop_confidence(looks))
        if result["low"] > null or result["high"] < null or result["high"] - result["low"] <= 2 * precision:
            return {**result, "games": 2 * len(values), "paired": bool(reference)}
    return None


def parse_arm(text, inputs, craft):
    label, _, body = text.partition("=")
    if not re.fullmatch(r"[a-z0-9-]+", label):
        raise ValueError(f"Arm labels are lowercase letters, digits and dashes: {label!r}")
    mode, subject, flags, policy = "candidate", "base.json", [], {}
    for token in filter(None, body.split(",")):
        if token.startswith("policy:"):
            key, _, amount = token[7:].partition("=")
            policy[key] = int(amount)
        elif token.startswith("learner:"):
            source = Path(token[8:]).expanduser().resolve()
            mode, subject = "learner", f"learner-{label}.json"
            shutil.copyfile(source, inputs / subject)
        elif token.startswith("curve:"):
            staged = f"curve-{label}.json"
            shutil.copyfile(Path(token[6:]).expanduser().resolve(), inputs / staged)
            flags.append(f"--rl-eval-craft-level-curve=__INPUTS__/{staged}")
        elif token.startswith("--"):
            flags.append(token)
        else:
            raise ValueError(f"Unknown arm token {token!r}")
    if policy:
        subject = f"policy-{label}.json"
        (inputs / subject).write_text(json.dumps({**craft, **policy}))
    return label, {"mode": mode, "subject": subject, "flags": flags, "policy": policy}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--arm", action="append", default=[])
    parser.add_argument("--relog", action="store_true", help="Log an experiment already on disk again, without playing games.")
    parser.add_argument("--games", type=int, default=1024, help="Games per arm, in mirrored pairs on shared seeds.")
    parser.add_argument("--first-seed", type=int, default=FIRST_SEED)
    parser.add_argument("--boat", type=int, default=SIZE)
    parser.add_argument("--no-early-stop", dest="early_stop", action="store_false",
                        help="Play every game even when an arm is already clearly above or below parity.")
    parser.add_argument("--reference", help="Arm to compare every other arm with on the same seeds (paired differences), "
                        "for arm-against-arm questions. A Craft arm is a poor reference: it scores exactly 50% on every seed.")
    parser.add_argument("--no-cache", action="store_true", help="Replay shards even when identical games are cached.")
    parser.add_argument("--slots", type=int, default=SLOTS, help="Shards each worker runs at once.")
    parser.add_argument("--cold", action="store_true", help="Start a fresh simulator per shard, one shard per worker (the old path).")
    parser.add_argument("--base", default="baseline", help="Policy that `policy:` overrides and empty arms start from: "
                        "'baseline' (the adopted one in benchmark/baseline.json), 'craft' (the original profile) or a policy file.")
    parser.add_argument("--opponent", default="baseline", help="Policy in the other four seats, named the same way.")
    parser.add_argument("--precision", type=float, default=.01,
                        help="Also stop an arm once its adjusted interval is within this much of its mean.")
    args = parser.parse_args()
    if not re.fullmatch(r"[a-z0-9-]+", args.name) or args.games % 16:
        parser.error("Use a lowercase experiment name and a multiple of 16 games per arm.")
    folder = ROOT / ".full-build/experiments/arena" / args.name
    if args.relog:
        for arm in sorted(path for path in folder.iterdir() if path.is_dir()):
            games = [game for file in sorted(arm.glob("*.json")) for game in json.loads(file.read_text())]
            run = track.start(f"{args.name}/{arm.name}", "evaluation", {"experiment": args.name, "arm": arm.name, "games": len(games),
                              "opponent": "Craft", "parity": .5}, group=args.name, tags=["relogged"])
            record(run, args.name, arm.name, games)
            run.finish()
        return
    if not args.arm:
        parser.error("Give at least one --arm.")
    folder.mkdir(parents=True, exist_ok=True)
    bundle = folder / "self-play.cjs"
    ablation.build_bundle(bundle)
    def named(choice):
        return adopted_baseline() if choice == "baseline" else ablation.CRAFT if choice == "craft" else Path(choice).expanduser().resolve()
    base_file, opponent_file = named(args.base), named(args.opponent)
    craft = json.loads(base_file.read_text())
    replays = ROOT / ".full-build/experiments/replay-boards.json"
    with TemporaryDirectory(prefix="pac-arena-") as temporary:
        inputs = Path(temporary) / "arena-inputs"
        inputs.mkdir()
        shutil.copyfile(bundle, inputs / "self-play.cjs")
        # "craft.json" is the opponent and "base.json" the starting policy for the arms, whichever versions were named.
        shutil.copyfile(opponent_file, inputs / "craft.json")
        shutil.copyfile(base_file, inputs / "base.json")
        if replays.is_file():
            shutil.copyfile(replays, inputs / "replay-boards.json")
        arms = dict(parse_arm(text, inputs, craft) for text in args.arm)
        if args.reference and args.reference not in arms:
            parser.error(f"--reference {args.reference} is not one of the arms.")
        bundle_sha = ablation.digest(bundle)
        slots = 1 if args.cold else args.slots
        script = COLD if args.cold else SHARD
        shard = shard_games(len(arms) * args.games, args.boat * slots)
        looks = checkpoints(args.games) if args.early_stop else []
        config = {"experiment": args.name, "games": args.games, "firstSeed": args.first_seed, "opponent": opponent_file.name,
                  "base": base_file.name, "parity": .5,
                  "shardGames": shard, "workers": args.boat, "slots": slots, "warmSimulator": not args.cold, "bundleSha256": ablation.digest(bundle),
                  "opponentSha256": ablation.digest(opponent_file), "baseSha256": ablation.digest(base_file), "earlyStopLooks": looks,
                  "earlyStopConfidence": stop_confidence(looks), "earlyStopPrecision": args.precision}
        runs = {label: track.start(f"{args.name}/{label}", "evaluation", {**config, "arm": label, **spec}, group=args.name,
                                   tags=[spec["mode"]], concurrent=True) for label, spec in arms.items()}
        for run in runs.values():
            run.define_metric("games", hidden=True)
            run.define_metric("running/*", step_metric="games")
        fleet = Fleet(inputs, args.boat, slots=slots)
        started = monotonic()
        games, done, tested, stopped = defaultdict(list), defaultdict(set), defaultdict(set), {}
        offsets = list(range(0, args.games // 2, shard // 2))
        try:
            with ThreadPoolExecutor(max_workers=args.boat * slots) as pool:
                jobs = {}
                # Seed order, interleaved across arms: every arm reaches each checkpoint together, and the shards an
                # early stop cancels are the ones still waiting for a worker.
                for offset in offsets:
                    for label, spec in arms.items():
                        (folder / label).mkdir(exist_ok=True)
                        seed, count = args.first_seed + offset, min(shard, args.games - 2 * offset)
                        arguments = [spec["mode"], spec["subject"], seed - 1_000_000, count, *spec["flags"]]
                        key = None if args.no_cache else shard_key(bundle_sha, inputs, spec, seed, count)
                        jobs[pool.submit(cached, folder / label / f"{seed}-{count}.json",
                                         lambda arguments=arguments: fleet.run(script, "arena", arguments), key)] = (label, offset)
                for index, job in enumerate(as_completed(jobs), 1):
                    label, offset = jobs[job]
                    if job.cancelled():
                        continue
                    games[label].extend(json.loads(job.result()))
                    done[label].add(offset)
                    live = stats.interval(stats.pair_scores(games[label]).values(), reps=500)
                    runs[label].log({"games": len(games[label]), "running/score": live["mean"], "running/low": live["low"],
                                     "running/high": live["high"], "running/seconds": monotonic() - started})
                    # The reference keeps playing while any arm still needs it; each other arm is tested as soon as it
                    # (and, when paired, the reference) has finished a look.
                    for other in ([label] if label != args.reference else list(arms)):
                        if other in stopped or other == args.reference or not done[other]:
                            continue
                        decision = decided(games[other], done[other], offsets, looks, args.first_seed, tested[other], args.precision,
                                           (games[args.reference], done[args.reference]) if args.reference else None)
                        if decision:
                            stopped[other] = decision
                            cancelled = sum(job.cancel() for job, (owner, _) in jobs.items() if owner == other)
                            kind = "difference from " + args.reference if args.reference else "score"
                            print(f"{other} stopped at {decision['games']} games: {kind} {decision['low']:.3f} to "
                                  f"{decision['high']:.3f}. {cancelled} shards cancelled.", flush=True)
                    if args.reference and args.reference not in stopped and looks and \
                            all(other in stopped for other in arms if other != args.reference):
                        stopped[args.reference] = {"games": len(games[args.reference])}
                        sum(job.cancel() for job, (owner, _) in jobs.items() if owner == args.reference)
                    if index % 20 == 0 or index == len(jobs):
                        print(f"{index}/{len(jobs)} shards after {round(monotonic() - started)}s.", flush=True)
        finally:
            fleet.close()
        seconds = monotonic() - started
    report = {}
    baseline = stats.pair_scores(games[args.reference]) if args.reference else None
    for label, run in runs.items():
        run.summary.update({"stopped_early": label in stopped, "stopped_at_games": stopped.get(label, {}).get("games")})
        report[label] = record(run, args.name, label, games[label], seconds)
        if baseline and label != args.reference:
            difference = stats.paired_interval(stats.pair_scores(games[label]), baseline)
            track.final(run, {"difference": difference["mean"], "difference_low": difference["low"],
                              "difference_high": difference["high"]})
            run.summary.update({"reference": args.reference, "paired_seeds": difference["n"]})
            report[label]["difference"] = difference
        run.finish()
    print(json.dumps({"experiment": args.name, "seconds": round(seconds), "arms": report}, indent=2))


CACHE = ROOT / ".full-build/results/shard-cache"


def shard_key(bundle_sha, inputs, spec, seed, count):
    """Everything that decides a shard's games: simulator build, the policy or checkpoint bytes, flags (with the bytes of
    any staged file they name), seeds and the record format. Equal keys are equal games, so any experiment may reuse them."""
    def content(name):
        return hashlib.sha256((inputs / name).read_bytes()).hexdigest()
    flags = [re.sub(r"__INPUTS__/(\S+)", lambda match: "file:" + content(match[1]), flag) for flag in spec["flags"]]
    payload = [bundle_sha, hashlib.sha256(COLD.encode()).hexdigest(), spec["mode"], content(spec["subject"]),
               content("craft.json"), flags, seed, count,
               content("replay-boards.json") if any(f.startswith("--stage-matched") for f in spec["flags"]) else None]
    return hashlib.sha256(json.dumps(payload).encode()).hexdigest()


def cached(path, produce, key=None):
    shared = CACHE / f"{key}.json" if key else None
    if not path.is_file():
        if shared and shared.is_file():
            path.write_text(shared.read_text())
        else:
            pending = path.with_suffix(".pending")
            pending.write_text(produce())
            pending.replace(path)
            if shared:
                CACHE.mkdir(parents=True, exist_ok=True)
                staged = shared.with_suffix(".pending")
                staged.write_text(path.read_text())
                staged.replace(shared)
    return path.read_text()


if __name__ == "__main__":
    main()
