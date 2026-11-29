"""Train the Craft-plus-network learner across the Boat fleet: many actors, one learner.

Each update sends one shard of games to each worker. A worker plays its shard with the current checkpoint
(four network seats on top of the adopted Craft policy, four Craft seats) and returns its gradient; the host
merges every shard's gradient into one update with `pac-train --merge-gradients`, which normalises by the
total decision weight across shards. With 32 shards of 64 games an update averages over 2,048 games, ten
times the batch a single machine can play.

The network makes Craft's preparation choice each round: keep Craft's own plan, one of four setting presets,
or one of the spending macros (bank, level, roll). Every --eval-every updates the checkpoint plays an arena
match against the adopted Craft baseline on fresh seeds, scored on placement.

    cd full-match && ../.venv-rl/bin/python -m rl.foundation_wave --name fw-v10 --updates 30 --boat 32
"""
import argparse
import base64
import gzip
import json
import math
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from queue import Queue
import subprocess
import sys
import threading
from time import monotonic

ROOT = Path(__file__).resolve().parents[2]
FLEET = ROOT / "sim-rs/target/release/pac-fleet"
TRAIN = ROOT / "sim-rs/target/release/pac-train"
BOAT = ROOT / ".full-build/boat/boat"
OUT = ROOT / ".full-build/experiments/foundation-wave"
CHUNK = 60_000
SCRIPT = """set -u
seed=$1 games=$2 rate=$3 weight=$4
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf '%s' "$5" | base64 -d > "$work/foundation.json"
printf '%s' "$6" | base64 -d > "$work/opponent.json"
shift 6
# The checkpoint was staged on this worker (Fleet.stage): large networks exceed the argument limit.
base64 -d < "$1" | gzip -dc > "$work/checkpoint.json"
"$PAC_WORKER" --rl --rl-foundation="$work/foundation.json" --rl-spending-macros --rl-strategy-weight="$weight" \\
  --rl-checkpoint="$work/checkpoint.json" --opponent="$work/opponent.json" --rl-gradient-only \\
  --generations=1 --games="$games" --workers=16 --seed="$seed" --validation-games=2 --rl-rate="$rate" --rl-trace=1 \\
  --output="$work/out" > "$work/log" 2>&1 || { printf 'PAC_ERROR='; tail -c 1500 "$work/log" | tr '\n' '|'; echo; exit 0; }
grep '^PAC_RL_UPDATE=' "$work/log" | tail -1
printf 'PAC_GRADIENT='; gzip -c "$work/out/rl-gradient.json" | base64 | tr -d '\\n'; echo
"""
# Direct-action learner: the network makes every decision in its four seats (no Craft plan underneath).
FULL_SCRIPT = SCRIPT.replace(
    '"$PAC_WORKER" --rl --rl-foundation="$work/foundation.json" --rl-spending-macros --rl-strategy-weight="$weight" \\\n',
    '"$PAC_WORKER" --rl --rl-full-actions \\\n')
assert FULL_SCRIPT != SCRIPT


def blank():
    """The trainer's blank network (training/mod.rs Learner::blank); any shared starting file works."""
    encoder = [[0.15 * math.sin((r + 1) * 13.31 + c * 43.57) for c in range(18)] for r in range(24)]
    return {"version": 5, "updates": 0, "encoder": encoder, "actor": [[0.0] * 90 for _ in range(16)],
            "critic": [0.0] * 42, "identity": [[0.0] * 512 for _ in range(16)], "steering": [[0.0] * 90 for _ in range(2)]}


def text(event):
    """The output carried by one streamed exec event, whatever its field is called."""
    return "".join(v for k, v in event.items() if isinstance(v, str) and k != "type")


class Fleet:
    """Runs shard scripts on the registered Boat workers with `boat exec`, one shard per worker at a time."""

    def __init__(self, count, offset=0):
        registry = json.loads((ROOT / ".full-build/experiments/fleet.json").read_text())["machines"]
        listing = subprocess.run([str(BOAT), "list", "--json", "--no-update"], cwd=ROOT, capture_output=True, text=True, check=True)
        live = {vm["id"] for vm in json.loads(listing.stdout)["sandboxes"] if vm["state"] == "idle"}
        candidates = [machine for machine in registry if machine in live]
        if not candidates:
            raise SystemExit("No registered Boat workers are running. Start some with `pac-fleet up 32` or an arena run.")
        digest = sha256((ROOT / "sim-rs/fleet/dist/linux-x64/pac-worker").read_bytes()).hexdigest()
        self.worker = f"/home/user/pac-fleet/pac-worker-{digest}"
        # Installed binaries come from arena runs on the same build, which may have used only some workers:
        # keep the first `count` workers that already hold this build.
        def installed(machine):
            try:
                return self.exec(machine, ["sh", "-c", f'test -x {self.worker} && echo ok || echo missing'], 60).strip() == "ok"
            except Exception:
                return False
        # Short Boat calls (checks, pushes, lifetime renewals) run at most 16 at a time.
        self.calls = threading.BoundedSemaphore(16)
        with ThreadPoolExecutor(16) as pool:
            checks = list(pool.map(installed, candidates))
        self.machines = [m for m, ok in zip(candidates, checks) if ok][offset:offset + count]
        if not self.machines:
            raise SystemExit("No workers hold the current Linux worker; run any arena match on this build first "
                             "or install it with `python3 -m rl.install_worker`.")
        print(f"{len(self.machines)} workers hold this build.", flush=True)
        self.extend()

    def extend(self):
        """Boat lifetimes only renew when asked: keep this fleet's workers alive one more hour."""
        def one(machine):
            subprocess.run([str(BOAT), "extend", "--ttl", "3600", "--no-update", machine], cwd=ROOT, capture_output=True)
        with ThreadPoolExecutor(16) as pool:
            list(pool.map(one, self.machines))

    def exec(self, machine, command, timeout):
        result = subprocess.run([str(BOAT), "exec", "--no-update", "--timeout", str(timeout), "--cwd", "pac-fleet", machine, "--",
                                 *command], cwd=ROOT, capture_output=True, text=True, timeout=timeout + 60)
        lines = result.stdout.strip().splitlines()
        frame = json.loads(lines[-1]) if lines else {}
        if frame.get("type") == "exit":
            # Longer commands come back as a stream of output events followed by an exit event.
            events = [json.loads(line) for line in lines]
            frame = {"exitCode": frame.get("exitCode"), "stderr": "",
                     "stdout": "".join(text(e) for e in events if e.get("type") == "stdout")}
            frame["stderr"] = "".join(text(e) for e in events if e.get("type") == "stderr")
        if "stdout" not in frame:
            raise RuntimeError(f"{machine}: no command result ({result.returncode}): {result.stdout[-300:]} {result.stderr[-300:]}")
        if frame.get("exitCode") != 0 or frame.get("stdoutTruncated"):
            raise RuntimeError(f"{machine}: exit {frame.get('exitCode')} {frame.get('stderr', '')[-600:]}")
        return frame["stdout"]

    script = SCRIPT

    def stage(self, payload):
        """Writes the base64 checkpoint to every worker in chunks; returns its path there."""
        path = f"/tmp/pac-wave-{sha256(payload.encode()).hexdigest()[:24]}.b64"

        def one(machine):
            self.exec(machine, ["sh", "-c", f"rm -f {path}.part"], 120)
            # The worker runs each command as one shell string, which Linux caps at 128 KiB.
            for i in range(0, len(payload), CHUNK):
                self.exec(machine, ["sh", "-c", f'printf %s "$1" >> {path}.part', "stage", payload[i:i + CHUNK]], 120)
            self.exec(machine, ["sh", "-c", f"mv {path}.part {path}"], 120)

        with ThreadPoolExecutor(len(self.machines)) as pool:
            list(pool.map(one, self.machines))
        return path

    def ensure(self, machine, local, remote):
        """Copies a local folder to the worker once (folders are named by content, so a copy never goes stale)."""
        if (machine, remote) in getattr(self, "pushed", set()):
            return
        with self.calls:
            result = subprocess.run([str(BOAT), "push", "--no-update", "--to", remote, machine, str(local)], cwd=ROOT,
                                    capture_output=True, text=True, timeout=300)
        if result.returncode:
            raise RuntimeError(f"{machine}: push failed {result.stderr[-300:]}")
        self.pushed = getattr(self, "pushed", set()) | {(machine, remote)}

    def run_all(self, jobs, timeout, script=None, files=None):
        script = script or self.script
        free = Queue()
        for machine in self.machines:
            free.put(machine)

        def one(args):
            for _ in range(3):
                try:
                    machine = free.get(timeout=900)
                except Exception:
                    raise RuntimeError("no Boat worker came free for 15 minutes; the fleet may have stopped") from None
                try:
                    if files:
                        self.ensure(machine, *files)
                    out = self.exec(machine, ["env", f"PAC_WORKER={self.worker}", "sh", "-c", script, "shard", *map(str, args)], timeout)
                    free.put(machine)
                    return out
                except Exception as error:  # A broken worker leaves the pool; the shard goes to another.
                    print(f"shard retry after {str(error)[-300:]}", flush=True)
            raise RuntimeError("shard failed on three workers")

        with ThreadPoolExecutor(len(self.machines)) as pool:
            return list(pool.map(one, jobs))

    def close(self):
        pass


def evaluate(name, checkpoint, foundation, games, first_seed, boat, full=False):
    arm = f"net=learner:{checkpoint}" if full else \
        f"net=learner:{checkpoint},--rl-foundation={foundation},--rl-spending-macros,--stage-matched-stages=24/26/28"
    command = [sys.executable, "-m", "rl.arena", "--name", name, "--games", str(games), "--boat", str(boat), "--no-early-stop",
               "--first-seed", str(first_seed), "--arm", arm]
    result = subprocess.run(command, cwd=ROOT / "full-match", capture_output=True, text=True)
    lines = [line for line in result.stdout.splitlines() if line.startswith('{"experiment"')]
    if result.returncode or not lines:
        return {"error": (result.stderr or result.stdout)[-400:]}
    return json.loads(lines[-1])["arms"]["net"]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--updates", type=int, default=30)
    parser.add_argument("--boat", type=int, default=32)
    parser.add_argument("--shards", type=int, default=32)
    parser.add_argument("--games", type=int, default=64, help="Games per shard (at most 200).")
    parser.add_argument("--rate", type=float, default=1500.0)
    parser.add_argument("--strategy-weight", type=float, default=8.0)
    parser.add_argument("--first-seed", type=int, default=11_000_000_001)
    parser.add_argument("--eval-every", type=int, default=5)
    parser.add_argument("--eval-games", type=int, default=1024)
    parser.add_argument("--checkpoint", help="Start from this checkpoint instead of the blank network.")
    parser.add_argument("--full-actions", action="store_true",
                        help="Train the direct-action learner (--rl-full-actions) instead of the Craft foundation; "
                             "pair with a checkpoint such as `pac-train --blank-rich OUT.json`.")
    args = parser.parse_args()
    record = json.loads((ROOT / "full-match/benchmark/baseline.json").read_text())
    craft = ROOT / "full-match/benchmark" / record["baseline"]
    folder = OUT / args.name
    folder.mkdir(parents=True, exist_ok=True)
    state_file = folder / "state.json"
    state = json.loads(state_file.read_text()) if state_file.is_file() else {"update": 0, "history": [], "baseline": record["baseline"]}
    current = folder / f"checkpoint-{state['update']}.json"
    if not current.is_file():
        current.write_text(json.dumps(json.loads(Path(args.checkpoint).read_text()) if args.checkpoint else blank()))
    policy = base64.b64encode(craft.read_bytes()).decode()
    if True:
        fleet = Fleet(args.boat)
        fleet.script = FULL_SCRIPT if args.full_actions else SCRIPT
        try:
            while state["update"] < args.updates:
                update, started = state["update"], monotonic()
                payload = base64.b64encode(gzip.compress(current.read_bytes())).decode()
                staged = fleet.stage(payload)
                base_seed = args.first_seed + update * args.shards * args.games
                jobs = [[base_seed + shard * args.games, args.games, args.rate, args.strategy_weight, policy, policy, staged]
                        for shard in range(args.shards)]
                replies = fleet.run_all(jobs, timeout=900)
                shard_dir = folder / f"update-{update}"
                shard_dir.mkdir(exist_ok=True)
                stats, paths = [], []
                for index, reply in enumerate(replies):
                    lines = reply.splitlines()
                    errors = [line for line in lines if line.startswith("PAC_ERROR=")]
                    if errors:
                        raise SystemExit(f"shard {index} failed on its worker: {errors[0][10:]}")
                    stats += [json.loads(line[len("PAC_RL_UPDATE="):]) for line in lines if line.startswith("PAC_RL_UPDATE=")]
                    encoded = next(line[len("PAC_GRADIENT="):] for line in lines if line.startswith("PAC_GRADIENT="))
                    path = shard_dir / f"gradient-{index}.json"
                    path.write_bytes(gzip.decompress(base64.b64decode(encoded)))
                    paths.append(str(path))
                following = folder / f"checkpoint-{update + 1}.json"
                merged = subprocess.run([str(TRAIN), "--merge-gradients", str(current), str(following), str(args.rate), *paths],
                                        cwd=ROOT, capture_output=True, text=True)
                if merged.returncode:
                    raise SystemExit(f"merge failed: {merged.stderr[-800:]}")
                report = json.loads(merged.stdout.splitlines()[-1])
                row = {"update": update + 1, "seconds": round(monotonic() - started), "games": report.get("games"),
                       "effectiveDecisions": report.get("effectiveDecisions"),
                       "meanReward": round(sum(r.get("meanReward", 0) for r in stats) / max(1, len(stats)), 4),
                       "strategies": merge_counts(stats)}
                for path in paths:
                    Path(path).unlink()
                current = following
                state["update"] = update + 1
                if state["update"] % args.eval_every == 0 or state["update"] == args.updates:
                    row["evaluation"] = evaluate(f"{args.name}-u{state['update']}", current, craft, args.eval_games,
                                                 args.first_seed + 500_000_000 + state["update"] * 10_000, args.boat,
                                                 args.full_actions)
                state["history"].append(row)
                state_file.write_text(json.dumps(state, indent=1))
                print(json.dumps(row), flush=True)
        finally:
            fleet.close()


def merge_counts(stats):
    counts = {}
    for row in stats:
        for key, value in (row.get("actionCounts") or {}).items():
            if key.startswith("strategy"):
                counts[key] = counts.get(key, 0) + value
    total = sum(counts.values()) or 1
    return {key[len("strategy"):] or key: round(100 * value / total) for key, value in sorted(counts.items())}


if __name__ == "__main__":
    main()
