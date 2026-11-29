"""Score network checkpoints against Craft on a chosen slice of the registered Boat workers.

Each arm is a checkpoint with evaluation flags (for example `--rl-own=rerolls`: the network owns rerolls and Craft,
through the same menus, plays the rest). Arms play mirrored pairs on shared seeds against the opponent policy; the
score is the share of (arm seat, Craft seat) pairs the arm wins, with a bootstrap interval over seeds, and with
--reference the paired difference of every other arm on the same seeds.

Unlike rl/arena.py this only runs commands on workers that already exist (`--worker-offset`, `--boat`), so two
experiments can share the fleet; rl/self_learning.py uses it as the gate of ownership-group training (--own).

    cd full-match && ../.venv-rl/bin/python -m rl.own_gate --name own-rerolls --games 2048 --boat 64 --worker-offset 128 \
        --arm clone=CKPT,--rl-own=rerolls --arm trained=CKPT2,--rl-own=rerolls --reference clone
"""
import argparse
import base64
import gzip
from hashlib import sha256
import json
from pathlib import Path
import tempfile

from rl import stats

ROOT = Path(__file__).resolve().parents[2]
BENCH = ROOT / "full-match/benchmark"
OUT = ROOT / ".full-build/experiments/own-gate"
SCRIPT = r"""set -u
seed=$1 games=$2 extra=${5:-}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf '%s' "$3" | base64 -d > "$work/opponent.json"
gzip -dc "$4" > "$work/checkpoint.json"
# shellcheck disable=SC2086
"$PAC_WORKER" --rl-full-actions --rl-eval="$work/checkpoint.json" --rl-eval-best-within-kind $extra --opponent="$work/opponent.json" \
  --seed="$seed" --validation-games="$games" --workers=16 --output="$work/out" > "$work/log" 2>&1 \
  || { printf 'PAC_ERROR='; tail -c 1500 "$work/log" | tr '\n' '|'; echo; exit 0; }
printf 'PAC_GAMES='
node -e 'const t = require(process.argv[1]).validation[0];
process.stdout.write(JSON.stringify(t.results.map(g => ({ seed: g.seed, order: g.order }))));' "$work/out/validation.json"
echo
"""


def policy_file(name):
    if name == "baseline":
        return BENCH / json.loads((BENCH / "baseline.json").read_text())["baseline"]
    path = Path(name).expanduser()
    return path if path.is_file() else BENCH / name


def play(fleet, arms, games, first_seed, opponent, shard=64):
    """arms: {label: (checkpoint path, [flags])}. Returns {label: [{"seed", "order"}, ...]}."""
    rival = base64.b64encode(policy_file(opponent).read_bytes()).decode()
    stage = Path(tempfile.mkdtemp(prefix="pac-own-gate-"))
    remotes = {}
    for label, (checkpoint, _) in arms.items():
        data = Path(checkpoint).read_bytes()
        digest = sha256(data).hexdigest()[:24]
        (stage / f"{digest}.json.gz").write_bytes(gzip.compress(data))
        remotes[label] = digest
    folder = sha256("".join(sorted(remotes.values())).encode()).hexdigest()[:24]
    local = stage.rename(stage.with_name(f"pac-own-gate-{folder}-{stage.name[-6:]}"))
    remote = f"/home/user/pac-fleet/own-gate-{folder}"
    jobs, owners = [], []
    for offset in range(0, games // 2, shard // 2):
        for label, (_, flags) in arms.items():
            jobs.append([first_seed + offset, min(shard, games - 2 * offset), rival, f"{remote}/{remotes[label]}.json.gz", " ".join(flags)])
            owners.append(label)
    replies = fleet.run_all(jobs, timeout=900, script=SCRIPT, files=(local, remote))
    played = {label: [] for label in arms}
    for label, reply in zip(owners, replies):
        lines = reply.splitlines()
        errors = [line for line in lines if line.startswith("PAC_ERROR=")]
        if errors:
            raise SystemExit(f"gate shard of {label} failed on its worker: {errors[0][10:]}")
        played[label] += json.loads(next(line[len("PAC_GAMES="):] for line in lines if line.startswith("PAC_GAMES=")))
    return played


def gate(fleet, arms, games, first_seed, opponent="baseline", reference=None):
    """The arena's result shape: {label: {mean, low, high, n, difference?}} against the Craft seats."""
    played = play(fleet, arms, games, first_seed, opponent)
    scores = {label: stats.pair_scores(rows) for label, rows in played.items()}
    result = {}
    for label, by_seed in scores.items():
        result[label] = {**stats.interval(by_seed.values()), "games": len(played[label])}
        if reference and label != reference:
            result[label]["difference"] = stats.paired_interval(by_seed, scores[reference])
    return result


def main():
    from rl.foundation_wave import Fleet
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--arm", action="append", required=True, help="label=CHECKPOINT[,--flag[=value]...]")
    parser.add_argument("--games", type=int, default=2048)
    parser.add_argument("--first-seed", type=int, default=1_650_000_001)
    parser.add_argument("--boat", type=int, default=64)
    parser.add_argument("--worker-offset", type=int, default=0)
    parser.add_argument("--opponent", default="baseline")
    parser.add_argument("--reference")
    args = parser.parse_args()
    arms = {}
    for text in args.arm:
        label, _, body = text.partition("=")
        checkpoint, *flags = body.split(",")
        arms[label] = (checkpoint, flags)
    fleet = Fleet(args.boat, args.worker_offset)
    result = gate(fleet, arms, args.games, args.first_seed, args.opponent, args.reference)
    OUT.mkdir(parents=True, exist_ok=True)
    report = {"experiment": args.name, "games": args.games, "firstSeed": args.first_seed, "opponent": args.opponent,
              "arms": {label: {"checkpoint": str(arms[label][0]), "flags": arms[label][1], **row} for label, row in result.items()}}
    (OUT / f"{args.name}.json").write_text(json.dumps(report, indent=1))
    try:
        from rl import track
        for label, row in result.items():
            run = track.start(f"{args.name}/{label}", "evaluation", {"experiment": args.name, "arm": label, "games": args.games,
                              "firstSeed": args.first_seed, "opponent": args.opponent, "flags": arms[label][1], "parity": .5},
                              group=args.name, tags=["own-gate"], concurrent=True)
            track.final(run, {"score": row["mean"], "scoreLow": row["low"], "scoreHigh": row["high"],
                              **({"difference": row["difference"]["mean"], "differenceLow": row["difference"]["low"],
                                  "differenceHigh": row["difference"]["high"]} if "difference" in row else {})})
            run.finish()
    except Exception as error:  # The numbers are on disk; tracking must not lose them.
        print(f"tracking failed: {error}", flush=True)
    print(json.dumps(report), flush=True)


if __name__ == "__main__":
    main()
