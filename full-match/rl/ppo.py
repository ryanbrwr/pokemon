"""Synchronous distributed PPO on the Boat fleet, with every shard's episodes kept on the worker that played them.

One update:
  1. Rollout. Each shard plays its games with the current checkpoint (`pac-worker --rl-ppo-save=DIR`) and leaves
     its episodes (raw binary, training/binary.rs, with the behaviour log-probabilities and values) on that worker's disk. Only summary
     statistics come back.
  2. Epochs. For e = 0..E-1 the host pushes checkpoint theta_e to the same workers; each computes one epoch's
     clipped-surrogate gradient of its own saved shard (`pac-worker --rl-ppo-load=DIR`, same flags as the rollout)
     and returns it with its KL to the behaviour policy. `pac-train --merge-gradients` sums the shards, normalised
     by the total decision weight, into theta_{e+1}. If the mean KL of theta_e already exceeds 1.5 x the target,
     the epoch's gradient is discarded and the update ends at theta_e.

Shard i always runs on machine i mod n, so data is read where it was written. A worker that fails drops its shard
from the rest of the update. Extra trainer flags (--worker-flag) go to both the rollout and every epoch.

Used by rl/self_learning.py with --ppo-epochs E (full mode only).
"""
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import base64
import gzip
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
from time import monotonic

ROOT = Path(__file__).resolve().parents[2]
TRAIN = ROOT / "sim-rs/target/release/pac-train"
REMOTE = "/home/user/pac-fleet/ppo"
SCRIPT = r"""set -u
seed=$1 games=$2 seats=$3 data=$6 phase=$7 extra=${8:-}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf '%s' "$4" | base64 -d > "$work/opponent.json"
gzip -dc "$5" > "$work/checkpoint.json"
if [ "$phase" = rollout ]; then
  rm -rf "$data"; mkdir -p "$(dirname "$data")"
  set -- --rl-ppo-save="$data"
else
  set -- --rl-ppo-load="$data"
fi
# shellcheck disable=SC2086
"$PAC_WORKER" --rl --rl-full-actions --rl-balance-phases --rl-trace=1 $extra "$@" --rl-learner-seats="$seats" \
  --rl-checkpoint="$work/checkpoint.json" --opponent="$work/opponent.json" \
  --generations=1 --games="$games" --workers=16 --seed="$seed" --validation-games=2 \
  --output="$work/out" > "$work/log" 2>&1 || { printf 'PAC_ERROR='; tail -c 1500 "$work/log" | tr '\n' '|'; echo; exit 0; }
grep '^PAC_RL_UPDATE=' "$work/log" | tail -1
if [ "$phase" = rollout ]; then
  printf 'PAC_BYTES=%s\n' "$(du -sk "$data" | cut -f1)"
else
  printf 'PAC_GRADIENT='; gzip -c "$work/out/rl-gradient.json" | base64 | tr -d '\n'; echo
fi
"""


def field(lines, prefix):
    return next((line[len(prefix):] for line in reversed(lines) if line.startswith(prefix)), None)


def ownership(stats):
    """Ownership-group statistics summed over shards: the learner seats' score against the Craft seats of the
    training games, and how often the network's choice was Craft's, by the kind Craft chose."""
    row = {}
    trials = sum(r.get("craftSeatTrials", 0) for r in stats)
    if trials:
        row["craftSeatScore"] = sum(r.get("craftSeatWins", 0) for r in stats) / trials
        row["craftSeatTrials"] = trials
    for key in ("craftAgreementSampled", "craftAgreementGreedy"):
        sums = {}
        for r in stats:
            for kind, (hits, n) in (r.get(key) or {}).items():
                sums[kind] = [sums.get(kind, [0, 0])[0] + hits, sums.get(kind, [0, 0])[1] + n]
        if sums:
            row[key] = {kind: {"agreement": round(hits / max(1, n), 4), "n": n} for kind, (hits, n) in sorted(sums.items())}
    labels = sum(r.get("craftLabels", 0) for r in stats)
    if labels:
        row["craftCrossEntropy"] = sum(r.get("craftCrossEntropySum", r.get("craftCrossEntropy", 0) * r.get("craftLabels", 0))
                                       for r in stats) / labels
    return row


class Shards:
    """Runs shard i on machine i mod n, the shards of one machine one after another."""

    def __init__(self, fleet, name, update):
        self.fleet, self.name, self.update = fleet, name, update
        self.root = f"{REMOTE}/{name}"

    def machine(self, shard):
        return self.fleet.machines[shard % len(self.fleet.machines)]

    def push(self, checkpoint):
        digest = sha256(checkpoint.read_bytes()).hexdigest()[:24]
        local = Path(tempfile.gettempdir()) / f"pac-ppo-{digest}"
        local.mkdir(exist_ok=True)
        (local / "checkpoint.json.gz").write_bytes(gzip.compress(checkpoint.read_bytes()))
        return local, f"{self.root}/ckpt-{digest}"

    def run(self, jobs, checkpoint, timeout):
        """jobs: {shard: args}; returns {shard: stdout lines} for the shards that succeeded."""
        local, remote = self.push(checkpoint)
        groups = defaultdict(list)
        for shard, args in jobs.items():
            groups[self.machine(shard)].append((shard, [*args[:3], args[3], f"{remote}/checkpoint.json.gz", *args[4:]]))
        results = {}
        self.push_seconds = 0.0

        def one(machine):
            started = monotonic()
            try:
                self.fleet.ensure(machine, local, remote)
            except Exception as error:
                print(f"push to {machine} failed: {str(error)[-300:]}", flush=True)
                return
            self.push_seconds = max(self.push_seconds, monotonic() - started)
            for shard, args in groups[machine]:
                try:
                    out = self.fleet.exec(machine, ["env", f"PAC_WORKER={self.fleet.worker}", "sh", "-c", SCRIPT, "shard",
                                                    *map(str, args)], timeout)
                except Exception as error:
                    print(f"shard {shard} on {machine} failed: {str(error)[-300:]}", flush=True)
                    continue
                lines = out.splitlines()
                error = field(lines, "PAC_ERROR=")
                if error is not None:
                    print(f"shard {shard} on {machine} failed: {error[-600:]}", flush=True)
                    continue
                results[shard] = lines

        with ThreadPoolExecutor(len(groups)) as pool:
            list(pool.map(one, groups))
        return results

    def cleanup(self):
        def one(machine):
            try:
                self.fleet.exec(machine, ["rm", "-rf", self.root], 300)
            except Exception as error:
                print(f"cleanup on {machine} failed: {str(error)[-200:]}", flush=True)

        with ThreadPoolExecutor(len(self.fleet.machines)) as pool:
            list(pool.map(one, self.fleet.machines))
        self.fleet.pushed = {(m, r) for m, r in getattr(self.fleet, "pushed", set()) if not r.startswith(self.root + "/")}


def ppo_update(fleet, args, checkpoint, following, update, rival_file):
    """One PPO update from `checkpoint` to `following`; returns the row self_learning logs."""
    shards = Shards(fleet, args.name, update)
    rival = base64.b64encode(Path(rival_file).read_bytes()).decode()
    extra = " ".join(args.worker_flag)
    first = args.first_seed + update * args.shards * args.games
    data = lambda shard: f"{shards.root}/u{update}/s{shard}"
    job = lambda shard, phase: [first + shard * args.games, args.games, args.learner_seats, rival, data(shard), phase, extra]
    began = monotonic()
    shards.cleanup()
    try:
        replies = shards.run({s: job(s, "rollout") for s in range(args.shards)}, checkpoint, timeout=1800)
        rollout_seconds = monotonic() - began
        live = sorted(replies)
        if len(live) < 2:
            raise SystemExit(f"PPO rollout: only {len(live)} shards succeeded")
        stats = [json.loads(field(replies[s], "PAC_RL_UPDATE=")) for s in live]
        counts = {}
        for row in stats:
            for key, value in (row.get("actionCounts") or {}).items():
                counts[key] = counts.get(key, 0) + value
        total = sum(counts.values()) or 1
        episodes = sum(r["episodes"] for r in stats)
        row = {"opponent": Path(rival_file).name, "shards": len(live),
               "meanReward": sum(r["meanReward"] * r["episodes"] for r in stats) / max(1, episodes),
               "decisions": sum(r["decisions"] for r in stats), "strategies": {},
               "dataMegabytes": round(sum(int(field(replies[s], "PAC_BYTES=") or 0) for s in live) / 1024, 1),
               "actionShares": {k: round(100 * v / total, 2) for k, v in sorted(counts.items())},
               "rolloutSeconds": round(rollout_seconds),
               "playSeconds": round(max(r.get("playSeconds", 0) for r in stats)),
               "saveSeconds": round(max(r.get("seconds", 0) - r.get("playSeconds", 0) for r in stats)), "epochs": []}
        row.update(ownership(stats))
        print(json.dumps({"update": update + 1, "rollout": {k: row[k] for k in (
            "shards", "meanReward", "decisions", "dataMegabytes", "rolloutSeconds", "playSeconds", "saveSeconds")}}), flush=True)
        theta = Path(checkpoint)
        folder = following.parent / f"ppo-{update}"
        folder.mkdir(exist_ok=True)
        for epoch in range(args.ppo_epochs):
            started = monotonic()
            replies = shards.run({s: job(s, "epoch") for s in live}, theta, timeout=1800)
            gradient_seconds = monotonic() - started
            live = sorted(replies)
            if len(live) < 2:
                raise SystemExit(f"PPO epoch {epoch}: only {len(live)} shards succeeded")
            parts = [json.loads(field(replies[s], "PAC_RL_UPDATE=")) for s in live]
            add = lambda key: sum(p.get(key, 0) for p in parts)
            decisions, weight = add("decisions"), add("weight")
            kl = add("klSum") / max(1, decisions)
            stat = {"epoch": epoch, "shards": len(live), "kl": kl, "clipFraction": add("clipped") / max(1, decisions),
                    "meanRatio": add("ratioSum") / max(1, decisions), "valueLoss": add("valueLossSum") / max(1e-12, weight),
                    "decisions": decisions, "gradientSeconds": round(gradient_seconds),
                    "pushSeconds": round(shards.push_seconds),
                    "workerSeconds": round(max(p.get("seconds", 0) for p in parts)),
                    "loadSeconds": round(max(p.get("loadSeconds", 0) for p in parts))}
            if add("craftLabels"):
                stat["craftLabels"] = add("craftLabels")
                if epoch == 0:
                    # Before any update on these games: held-out agreement with Craft and its cross-entropy.
                                row.update({k: v for k, v in ownership(parts).items() if k in ("craftAgreementGreedy", "craftCrossEntropy")})
            if epoch > 0 and kl > 1.5 * args.ppo_target_kl:
                stat["stopped"] = True
                row["epochs"].append(stat)
                print(json.dumps({"update": update + 1, **stat}), flush=True)
                break
            paths = []
            for s in live:
                path = folder / f"{s}.json"
                path.write_bytes(gzip.decompress(base64.b64decode(field(replies[s], "PAC_GRADIENT="))))
                paths.append(str(path))
            following_epoch = folder / f"theta-{epoch + 1}.json"
            started = monotonic()
            adam = [f"--adam={Path(following).parent / 'adam.json'}"] if getattr(args, "adam", False) else []
            merged = subprocess.run([str(TRAIN), "--merge-gradients", *adam, str(theta), str(following_epoch), str(args.rate), *paths],
                                    cwd=ROOT, capture_output=True, text=True)
            if merged.returncode:
                raise SystemExit(f"merge failed: {merged.stderr[-800:]}")
            stat["mergeSeconds"] = round(monotonic() - started, 1)
            for path in paths:
                Path(path).unlink()
            theta = following_epoch
            row["epochs"].append(stat)
            print(json.dumps({"update": update + 1, **stat}), flush=True)
        shutil.copyfile(theta, following)
        shutil.rmtree(folder)
        row["epochsApplied"] = sum(1 for e in row["epochs"] if not e.get("stopped"))
        row["finalKl"] = row["epochs"][-1]["kl"]
        return row
    finally:
        shards.cleanup()
