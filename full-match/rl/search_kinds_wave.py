"""Fleet runs for simulator search over every decision group (sim-rs/src/worker/expert.rs).

Each arm plays the same seeds from one checkpoint with the residual Craft prior and Craft's formation
(four network seats, four Craft v10 seats) and its own `--rl-search-*` flags:

    --arm off=                                   search off
    --arm on=--rl-search-targets,--rl-search-kinds=economy,buy,sell,choice,town
    --arm act=--rl-search-targets,--rl-search-act,--rl-search-rate=1,--rl-search-per-stage=16

(a `+` inside one flag stands for a comma, e.g. `--rl-search-kinds=economy+buy`). The report gives each arm's
placements and score against the Craft seats, search statistics by decision group and horizon, and for every pair
of arms the per-seed difference with a 95% interval. `--gradients` also returns each shard's gradient and merges
them into one update per arm. Shards run detached on the workers and are polled, so a slow shard never holds an
API call open; workers come from the END of the fleet registry and are kept alive while the run lasts.

    cd full-match && ../.venv-rl/bin/python -m rl.search_kinds_wave --name sk-act --shards 32 --games 16 \\
        --arm off= --arm act=--rl-search-targets,--rl-search-act,--rl-search-rate=1,--rl-search-per-stage=16
"""
import argparse
import base64
import gzip
import hashlib
import json
import math
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import tempfile
import threading
from time import monotonic, sleep

from .foundation_wave import BOAT, ROOT, TRAIN, text

OUT = ROOT / ".full-build/experiments/search-kinds"
CALLS = threading.Semaphore(16)  # The Boat API times out under heavier concurrency.
RUN = """set -u
job=$1 seed=$2 games=$3 rate=$4 gradient=$5 flags=$6 threads=${7:-16}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gzip -dc "$here/checkpoint.json.gz" > "$work/checkpoint.json"
start=$(date +%s%N)
# shellcheck disable=SC2046
if "$PAC_WORKER" --rl --rl-full-actions --rl-balance-phases --rl-craft-prior=4 --rl-craft-formation \\
  --rl-checkpoint="$work/checkpoint.json" --opponent="$here/opponent.json" \\
  --rl-scripted-seats=4 --rl-learner-seats=4 --rl-gradient-only --rl-game-report \\
  --generations=1 --games="$games" --workers="$threads" --seed="$seed" --validation-games=2 --rl-rate="$rate" --rl-trace=1 \\
  $(printf '%s' "$flags" | base64 -d) --output="$work/out" > "$work/log" 2>&1; then
  echo "PAC_WALL=$(( ($(date +%s%N) - start) / 1000000 ))" > "$job.part"
  grep '^PAC_RL_UPDATE=' "$work/log" | tail -1 >> "$job.part"
  if [ "$gradient" = 1 ]; then gzip -c "$work/out/rl-gradient.json" > "$job.gradient.gz"; fi
else
  { printf 'PAC_ERROR='; tail -c 1500 "$work/log" | tr '\\n' '|'; echo; } > "$job.part"
fi
mv "$job.part" "$job.done"
"""


def boat(*command, timeout=120, tries=4):
    """One Boat CLI call, retried: the API drops calls under load."""
    error = None
    for attempt in range(tries):
        try:
            with CALLS:
                result = subprocess.run([str(BOAT), *command], cwd=ROOT, capture_output=True, text=True, timeout=timeout + 60)
            if result.returncode == 0:
                return result.stdout
            error = RuntimeError(f"boat {command[0]} failed: {result.stdout[-300:]} {result.stderr[-300:]}")
        except subprocess.TimeoutExpired as expired:
            error = expired
        sleep(3 * (attempt + 1))
    raise error


def run(machine, script, *args, timeout=120, tries=4):
    """Runs a shell script on a worker and returns its stdout (one JSON frame, or a stream of JSON events)."""
    out = boat("exec", "--no-update", "--timeout", str(timeout), "--cwd", "pac-fleet", machine, "--", "sh", "-c", script, "sk", *map(str, args),
               timeout=timeout, tries=tries)
    lines = out.strip().splitlines()
    frame = json.loads(lines[-1]) if lines else {}
    if frame.get("type") == "exit":
        events = [json.loads(line) for line in lines]
        frame = {"exitCode": frame.get("exitCode"), "stdout": "".join(text(e) for e in events if e.get("type") == "stdout")}
    if "stdout" not in frame or frame.get("exitCode") != 0 or frame.get("stdoutTruncated"):
        raise RuntimeError(f"{machine}: {json.dumps(frame)[-400:]}")
    return frame["stdout"]


def workers(count):
    """The last `count` registered workers that are running (training loops take theirs from the front)."""
    registry = json.loads((ROOT / ".full-build/experiments/fleet.json").read_text())["machines"]
    live = {vm["id"] for vm in json.loads(boat("list", "--json", "--no-update"))["sandboxes"] if vm["state"] in ("idle", "running", "busy")}
    return [m for m in registry if m in live][-count:]


def keep_alive(machines, stop):
    while not stop.is_set():
        def one(machine):
            try:
                boat("extend", "--ttl", "3600", "--no-update", machine, tries=2)
            except Exception as error:
                print(f"extend {machine}: {str(error)[-120:]}", flush=True)
        with ThreadPoolExecutor(16) as pool:
            list(pool.map(one, machines))
        stop.wait(600)


def install(machines, checkpoint, opponent):
    """Pushes this build's worker, the checkpoint, the opponent and the shard script; returns (worker path, folder)."""
    source = (ROOT / "sim-rs/fleet/dist/linux-x64/pac-worker").read_bytes()
    digest = hashlib.sha256(source).hexdigest()
    target = f"/home/user/pac-fleet/pac-worker-{digest}"
    files = {"worker.gz": gzip.compress(source, 6, mtime=0), "checkpoint.json.gz": gzip.compress(checkpoint.read_bytes(), 6, mtime=0),
             "opponent.json": opponent.read_bytes(), "run.sh": RUN.encode()}
    tag = hashlib.sha256(b"".join(hashlib.sha256(v).digest() for v in files.values())).hexdigest()[:16]
    remote = f"/home/user/pac-fleet/sk-{tag}"
    with tempfile.TemporaryDirectory() as folder:
        bundle = Path(folder) / "bundle"
        bundle.mkdir()
        for name, data in files.items():
            (bundle / name).write_bytes(data)
        sums = "\\n".join(f"{hashlib.sha256(v).hexdigest()}  {k}" for k, v in files.items())
        publish = (f'cd {remote} && printf "{sums}\\n" | sha256sum -c - >/dev/null && gzip -dc worker.gz > w.$$ && chmod +x w.$$ '
                   f'&& mv -f w.$$ {target} && echo "{digest}  {target}" | sha256sum -c - >/dev/null && echo ok')

        def one(machine):
            for _ in range(3):
                try:
                    if run(machine, f"test -x {target} && test -f {remote}/run.sh && cd {remote} && printf \"{sums}\\n\" | sha256sum -c - >/dev/null && echo ok || echo no").strip() == "ok":
                        return machine
                    boat("push", "--no-update", "--to", remote, machine, str(bundle), timeout=300)
                    if run(machine, publish).strip() == "ok":
                        return machine
                except Exception as error:
                    print(f"install {machine}: {str(error)[-200:]}", flush=True)
            return None
        with ThreadPoolExecutor(16) as pool:
            ready = [m for m in pool.map(one, machines) if m]
    return target, remote, ready


def play(machines, worker, remote, jobs, folder, gradients, limit, slots=1, threads=16):
    """Starts one detached shard per worker at a time and polls until every job is back. Returns their outputs."""
    pending = list(enumerate(jobs))[::-1]
    free, running, done, failures = list(machines) * slots, {}, {}, {}
    deadline = monotonic() + limit

    def start(machine, index, job):
        name = f"{remote}/job-{job['arm']}-{job['seed']}"
        command = (f'rm -f {name}.done {name}.part {name}.gradient.gz; PAC_WORKER={worker} nohup sh {remote}/run.sh {name} {job["seed"]} {job["games"]} '
                   f'{job["rate"]} {int(gradients)} {job["flags"]} {threads} > {name}.log 2>&1 < /dev/null & echo started')
        try:
            return run(machine, command).strip() == "started"
        except Exception as error:
            print(f"start {machine}: {str(error)[-200:]}", flush=True)
            return False

    def poll(machine, index, job):
        name = f"{remote}/job-{job['arm']}-{job['seed']}"
        try:
            out = run(machine, f"test -f {name}.done && cat {name}.done || echo PAC_WAIT", tries=2)
            if out.startswith("PAC_WAIT"):
                return None
            if "PAC_ERROR=" in out or "PAC_RL_UPDATE=" not in out:
                return ("error", out[-1500:])
            if gradients:
                data = run(machine, f"base64 {name}.gradient.gz | tr -d '\\n'", timeout=300)
                (folder / f"gradient-{job['arm']}-{index}.json").write_bytes(gzip.decompress(base64.b64decode(data)))
            return ("ok", out)
        except Exception as error:
            print(f"poll {machine}: {str(error)[-200:]}", flush=True)
            return None

    with ThreadPoolExecutor(16) as pool:
        while len(done) < len(jobs):
            if monotonic() > deadline:
                # Report on the shards that are back; the stragglers' processes are stopped.
                print(f"time limit: {len(done)}/{len(jobs)} shards back", flush=True)
                tag = worker[-64:-52]

                def halt(machine):
                    try:
                        run(machine, f'pkill -f "[p]ac-worker-{tag}" || true', tries=2)
                    except Exception:
                        pass
                list(pool.map(halt, {m for m, _ in running.values()}))
                break
            launches = []
            while free and pending:
                machine, (index, job) = free.pop(), pending.pop()
                launches.append((machine, index, job, pool.submit(start, machine, index, job)))
            for machine, index, job, future in launches:
                if future.result():
                    running[index] = (machine, job)
                else:  # A worker that cannot start a shard leaves the pool.
                    pending.append((index, job))
            if not running and pending and not free:
                raise SystemExit("no worker can start a shard")
            sleep(10)
            polls = [(m, i, j, pool.submit(poll, m, i, j)) for i, (m, j) in list(running.items())]
            for machine, index, job, future in polls:
                reply = future.result()
                if reply is None:
                    continue
                del running[index]
                free.append(machine)
                if reply[0] == "ok":
                    done[index] = reply[1]
                else:
                    failures[index] = failures.get(index, 0) + 1
                    print(f"shard {index} ({job['arm']}) failed: {reply[1][-600:]}", flush=True)
                    if failures[index] >= 2:
                        raise SystemExit("shard failed twice")
                    pending.append((index, job))
    return [done[i] for i in sorted(done)]


def placements(game):
    """(mean placement of the network seats, their score against the Craft seats) for one game."""
    order = game["order"]
    network = [i for i, name in enumerate(order) if name == "learner"]
    craft = [i for i, name in enumerate(order) if name != "learner"]
    wins = sum(1 for n in network for c in craft if n < c)
    return sum(n + 1 for n in network) / len(network), wins / (len(network) * len(craft))


def interval(values):
    n = len(values)
    mean = sum(values) / n
    half = 1.96 * math.sqrt(sum((v - mean) ** 2 for v in values) / max(1, n - 1) / n)
    return {"mean": mean, "low": mean - half, "high": mean + half, "n": n}


def pool_kinds(reports, games):
    """Adds the per-shard search statistics by decision group (expert.rs summary `kinds`) and derives the rates."""
    total = {}

    def add(into, row):
        for key, value in row.items():
            if isinstance(value, dict):
                add(into.setdefault(key, {}), value)
            else:
                into[key] = into.get(key, 0) + value
    for report in reports:
        add(total, report.get("kinds") or {})
    out = {}
    for kind, row in total.items():
        n = row["targets"]
        entry = {"targets": n, "targetsPerGame": n / max(1, games), "secondsPerDecision": row["seconds"] / n,
                 "childrenPerDecision": row["children"] / n, "candidatesPerDecision": row["candidates"] / n, "horizons": {}}
        def against(source, into):
            for key, label in (("againstSampled", "Sampled"), ("againstTop", "NetworkTop"), ("againstCraft", "Craft")):
                a = source.get(key)
                if a:
                    into[f"compared{label}"] = a["n"]
                    into[f"bestDiffersFrom{label}"] = a["differs"] / a["n"]
                    into[f"meanGapTo{label}"] = a["gap"] / a["n"]
        against(row, entry)  # Gaps pooled over horizons mix score units; read them per horizon.
        for horizon, h in sorted(row["horizons"].items()):
            entry["horizons"][horizon] = {"targets": h["targets"], "secondsPerDecision": h["seconds"] / h["targets"],
                                          "childrenPerDecision": h["children"] / h["targets"],
                                          "gapUnit": "placement credit" if horizon == "0" else "HP + wealth"}
            against(h, entry["horizons"][horizon])
        # Held-out gain of each selection rule over the sampled option, in places (expert.rs `rules`).
        for name, rule in sorted((row.get("rules") or {}).items()):
            m = rule["n"]
            mean = rule["gain"] / m
            half = 1.96 * math.sqrt(max(0.0, rule["gainSquares"] / m - mean * mean) / m)
            entry.setdefault("rules", {})[name] = {"decisions": m, "picksAnotherOption": rule["differs"] / m,
                                                    "placesGained": 3.5 * mean, "low": 3.5 * (mean - half), "high": 3.5 * (mean + half)}
        out[kind] = entry
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--boat", type=int, default=32)
    parser.add_argument("--shards", type=int, default=32)
    parser.add_argument("--games", type=int, default=16)
    parser.add_argument("--rate", type=float, default=1500.0)
    parser.add_argument("--first-seed", type=int, default=23_000_000_001)
    parser.add_argument("--checkpoint", default=str(ROOT / ".full-build/experiments/dagger/dagger-v6/round-1/clone.json"))
    parser.add_argument("--arm", action="append", required=True, help="label=flag,flag,... ('+' inside a flag is a comma)")
    parser.add_argument("--gradients", action="store_true", help="Return every shard's gradient and merge one update per arm.")
    parser.add_argument("--slots", type=int, default=1, help="Shards a worker runs at once; each gets 16/slots threads. "
                        "Small shards come back as they finish, so a time limit loses little.")
    parser.add_argument("--limit", type=int, default=7200, help="Seconds allowed per arm.")
    args = parser.parse_args()
    if args.boat > 32:
        raise SystemExit("at most 32 workers")
    record = json.loads((ROOT / "full-match/benchmark/baseline.json").read_text())
    folder = OUT / args.name
    folder.mkdir(parents=True, exist_ok=True)
    checkpoint = Path(args.checkpoint)
    machines = workers(args.boat)
    stop = threading.Event()
    threading.Thread(target=keep_alive, args=(machines, stop), daemon=True).start()
    worker, remote, machines = install(machines, checkpoint, ROOT / "full-match/benchmark" / record["baseline"])
    print(json.dumps({"workers": len(machines), "worker": worker[-16:], "remote": remote}), flush=True)
    if not machines:
        raise SystemExit("no worker took the install")
    summary_file = folder / "summary.json"
    summary = json.loads(summary_file.read_text()) if summary_file.is_file() else {"arms": {}}
    summary.update({"name": args.name, "workers": len(machines), "shards": args.shards, "games": args.games, "checkpoint": str(checkpoint),
                    "baseline": record["baseline"], "firstSeed": args.first_seed})
    try:
        for spec in args.arm:
            label, _, flags = spec.partition("=")
            flags = [f.replace("+", ",") for f in flags.split(",") if f]
            encoded = base64.b64encode(" ".join(flags).encode()).decode() or "IA=="
            jobs = [{"arm": label, "seed": args.first_seed + shard * args.games, "games": args.games, "rate": args.rate, "flags": encoded}
                    for shard in range(args.shards)]
            started = monotonic()
            replies = play(machines, worker, remote, jobs, folder, args.gradients, args.limit, args.slots, max(1, 16 // args.slots))
            stats, walls = [], []
            for reply in replies:
                lines = reply.splitlines()
                stats += [json.loads(line[len("PAC_RL_UPDATE="):]) for line in lines if line.startswith("PAC_RL_UPDATE=")]
                walls += [int(line[len("PAC_WALL="):]) / 1000 for line in lines if line.startswith("PAC_WALL=")]
            (folder / f"stats-{label}.json").write_text(json.dumps(stats))
            games = [g for s in stats for g in s.get("gameReport", [])]
            scored = {str(g["seed"]): placements(g) for g in games}
            row = {"flags": flags, "seconds": round(monotonic() - started), "games": len(games), "shardWallMean": sum(walls) / max(1, len(walls)),
                   "meanGameSeconds": sum(g["seconds"] for g in games) / max(1, len(games)),
                   "networkPlacement": interval([v[0] for v in scored.values()]),
                   "scoreVsCraft": interval([v[1] for v in scored.values()]),
                   "orders": {str(g["seed"]): g["order"] for g in games}, "scored": scored}
            reports = [s["searchTargetsReport"] for s in stats if "searchTargetsReport" in s]
            if reports:
                targets = sum(r["targets"] for r in reports)
                row["search"] = {"settings": reports[0]["settings"], "targets": targets, "targetsPerGame": targets / max(1, len(games)),
                                 "searchSecondsPerGame": sum(r["searchSeconds"] for r in reports) / max(1, len(games)),
                                 "children": sum(r["children"] for r in reports), "failedChildren": sum(r["failedChildren"] for r in reports),
                                 "kinds": pool_kinds(reports, len(games))}
                row["searchCrossEntropy"] = [s.get("searchCrossEntropy") for s in stats]
            if args.gradients:
                paths = sorted(str(p) for p in folder.glob(f"gradient-{label}-*.json"))
                row["gradientHashes"] = [hashlib.sha256(Path(p).read_bytes()).hexdigest()[:16] for p in paths]
                merged = subprocess.run([str(TRAIN), "--merge-gradients", str(checkpoint), str(folder / f"checkpoint-{label}.json"), str(args.rate), *paths],
                                        cwd=ROOT, capture_output=True, text=True)
                if merged.returncode:
                    raise SystemExit(f"merge failed: {merged.stderr[-800:]}")
                row["merge"] = json.loads(merged.stdout.splitlines()[-1])
                for p in paths:
                    Path(p).unlink()
            summary["arms"][label] = row
            summary_file.write_text(json.dumps(summary, indent=1))
            print(json.dumps({label: {k: v for k, v in row.items() if k not in ("orders", "scored")}}), flush=True)
    finally:
        stop.set()
    arms = summary["arms"]
    pairs = {}
    for a in arms:
        for b in arms:
            shared = sorted(set(arms[a]["scored"]) & set(arms[b]["scored"]))
            if a < b and shared:
                pairs[f"{b}-minus-{a}"] = {
                    "sameOrders": all(arms[a]["orders"][s] == arms[b]["orders"][s] for s in shared),
                    "networkPlacement": interval([arms[b]["scored"][s][0] - arms[a]["scored"][s][0] for s in shared]),
                    "scoreVsCraft": interval([arms[b]["scored"][s][1] - arms[a]["scored"][s][1] for s in shared])}
    summary["pairs"] = pairs
    summary_file.write_text(json.dumps(summary, indent=1))
    print(json.dumps({"pairs": pairs}), flush=True)


if __name__ == "__main__":
    main()
