"""DAgger for the behaviour clone: the clone plays, Craft v10 labels every state it reaches, refit, repeat.

Each round the current checkpoint plays four seats against four Craft v10 seats (`pac-worker --capture-dagger`).
At every state the clone reaches, Craft's own next choice in the network's menu is recorded as the target
(control.rs craft_choice: Craft's preparation runs against the live game with its commands refused; carousel
states take Craft's steering target, fight states Craft's advance). With probability --beta per seat and turn,
Craft's choice is also the one played (round 1 by default), so early rounds reach states near Craft's.

The fit runs on one worker that keeps the whole corpus (the plain clone corpus already uploaded there, plus
every DAgger round), so only the new DAgger shards pass through this machine, each on its way to that worker.
It starts from the current checkpoint, upweights the given kinds, and the result plays the arena against
Craft v10 plus the roster and choices leave-one-out arms.

    cd full-match && ../.venv-rl/bin/python -m rl.dagger --name dagger-v6 --rounds 3 --boat 16
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import sys
import time

from rl.clone import DIST, ROOT, Workers, boat, copy, digest, run

OUT = ROOT / ".full-build/experiments/dagger"
CURVE = ROOT / ".full-build/experiments/preparation-control-swap/swap/craft-level-curve.json"
START = ROOT / ".full-build/experiments/clone/bc-v6/clone.json"
FIT_HOST = "bx_2948dpku"
# The plain v6 clone corpus already on the fit worker (rl.clone --name bc-v6).
BASE_DATA = "/home/user/pac-fleet/clone-bc-v6/fit/data"
FIRST_SEED = 410_000_001
EVAL_SEED = 1_990_000_001


def collect(workers, folder, remote_data, checkpoint, craft, games, shard, first_seed, beta, fit_host):
    """Play DAgger shards on the fleet; each shard is copied here (kept as corpus) and on to the fit worker."""
    data = folder / "data"
    data.mkdir(parents=True, exist_ok=True)
    shards = [(first_seed + offset, min(shard, games - 2 * offset)) for offset in range(0, games // 2, shard // 2)]
    todo = [s for s in shards if not (data / f"{s[0]}.jsonl.gz").is_file()]
    run(fit_host, f"mkdir -p {remote_data}", 60)
    staged = set()
    remote = workers.folder

    def work(machine, job):
        for host in {machine, fit_host}:
            boat("extend", "--ttl", "3600", "--no-update", host, timeout=60)
        seed, count = job
        if (data / f"{seed}.jsonl.gz").is_file():  # Played already; only the copy to the fit worker failed.
            copy(data / f"{seed}.jsonl.gz", f"{fit_host}:{remote_data}/{seed}.jsonl.gz")
            return
        if machine not in staged:
            copy(checkpoint, f"{machine}:{remote}/dagger-{folder.name}.json")
            copy(craft, f"{machine}:{remote}/craft.json")
            staged.add(machine)
        out = f"{remote}/dagger-{seed}"
        command = (f"rm -rf {out} && {workers.binaries['pac-worker']} --rl-full-actions --rl-eval-best-within-kind "
                   f"--rl-eval={remote}/dagger-{folder.name}.json --opponent={remote}/craft.json --capture-dagger "
                   f"--dagger-beta={beta} --seed={seed - 1_000_000} --validation-games={count} --workers=16 "
                   f"--output={out} > {out}.log 2>&1 || {{ tail -c 1500 {out}.log; exit 1; }}; "
                   f"cat {out}/clone-*.jsonl.gz > {out}/shard.jsonl.gz && ls -l {out}/shard.jsonl.gz | awk '{{print $5}}'")
        started = time.monotonic()
        size = run(machine, command, 3000).strip().splitlines()[-1]
        pending = data / f"{seed}.part"
        copy(f"{machine}:{out}/shard.jsonl.gz", pending)
        pending.replace(data / f"{seed}.jsonl.gz")
        run(machine, f"rm -rf {out} {out}.log", 60)
        copy(data / f"{seed}.jsonl.gz", f"{fit_host}:{remote_data}/{seed}.jsonl.gz")
        print(f"dagger shard {seed}: {count} games, {int(size) / 1e6:.1f} MB, {time.monotonic() - started:.0f}s", flush=True)

    workers.each(todo, work)
    # Shards collected earlier may not have reached the fit worker yet.
    present = set(run(fit_host, f"mkdir -p {remote_data} && ls {remote_data}", 60).split())
    for seed, _ in shards:
        if f"{seed}.jsonl.gz" not in present:
            copy(data / f"{seed}.jsonl.gz", f"{fit_host}:{remote_data}/{seed}.jsonl.gz")


def fit(workers, fit_host, folder, init, data_dirs, options):
    result, report = folder / "clone.json", folder / "fit-report.json"
    if result.is_file() and report.is_file():
        return result
    remote = f"{workers.folder}/{folder.parent.name}-{folder.name}"
    run(fit_host, f"rm -rf {remote} && mkdir -p {remote}", 60)
    copy(init, f"{fit_host}:{remote}/init.json")
    files = " ".join(f"{d}/*.jsonl.gz" for d in data_dirs)
    run(fit_host, f"cd {remote} && nohup {workers.binaries['pac-train']} --fit-clone init.json clone.json {' '.join(options)} "
                  f"{files} > report.json 2> progress.log & echo started", 120)
    print(f"fit started on {fit_host}", flush=True)
    seen = 0
    while True:
        time.sleep(60)
        # Exec does not renew a worker's lifetime; a fit outlasting it would stop the worker.
        boat("extend", "--ttl", "3600", "--no-update", fit_host, timeout=60)
        status = run(fit_host, f"cd {remote}; cat progress.log; echo; test -s report.json && echo FIT_DONE; "
                     f"pgrep -f 'pac-train.*--fit-clone' >/dev/null && echo FIT_RUNNING", 120)
        lines = status.splitlines()
        rows = [line for line in lines if line.startswith("{")]
        for line in rows[seen:]:
            print(line, flush=True)
        seen = len(rows)
        if "FIT_DONE" in lines:
            break
        if "FIT_RUNNING" not in lines:
            raise SystemExit(f"fit stopped without a report: {status[-1500:]}")
    copy(f"{fit_host}:{remote}/report.json", report)
    copy(f"{fit_host}:{remote}/clone.json", result)
    return result


def evaluate(name, checkpoint, games, boat_count, first_seed):
    curve = f"curve:{CURVE}"
    arms = [f"net=learner:{checkpoint}",
            f"loo-roster=learner:{checkpoint},--rl-eval-preparation-control=anchor-loo-roster,{curve}",
            f"loo-choices=learner:{checkpoint},--rl-eval-preparation-control=anchor-loo-choices,{curve}"]
    command = [sys.executable, "-m", "rl.arena", "--name", name, "--games", str(games), "--boat", str(boat_count),
               "--no-early-stop", "--first-seed", str(first_seed), *[x for arm in arms for x in ("--arm", arm)]]
    result = subprocess.run(command, cwd=ROOT / "full-match", capture_output=True, text=True)
    # The arena prints its result as one JSON line (native runner) or indented JSON.
    lines = [line for line in result.stdout.splitlines() if line.startswith('{"experiment"')]
    if lines:
        return json.loads(lines[-1])
    start = result.stdout.rfind('{\n  "experiment"')
    if result.returncode or start < 0:
        raise SystemExit(f"arena failed: {(result.stderr or result.stdout)[-1500:]}")
    return json.loads(result.stdout[start:])


def summary(evaluation, report):
    arms = {k: {"mean": round(v["mean"], 4), "low": round(v["low"], 4), "high": round(v["high"], 4)}
            for k, v in evaluation["arms"].items()}
    held = report.get("heldOut", {})
    kinds = {k[5:]: {"kindMass": round(v["kindMass"], 3), "withinKind": round(v["targetWithinKind"], 3)}
             for k, v in held.items() if k.startswith("kind/")}
    sources = {k[7:]: round(v["bestWithinKindExact"], 3) for k, v in held.items() if k.startswith("source/")}
    return {"arena": arms, "heldOut": {"all": round(held.get("all", {}).get("bestWithinKindExact", 0), 3),
                                       "kinds": kinds, "sourcesExact": sources}}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--games", type=int, default=256, help="DAgger games per round.")
    parser.add_argument("--shard-games", type=int, default=16)
    parser.add_argument("--boat", type=int, default=16)
    parser.add_argument("--worker-offset", type=int, default=0, help="Skip this many registered live workers.")
    parser.add_argument("--machines", help="Comma-separated worker ids to use instead of the registry slice.")
    parser.add_argument("--beta", type=float, nargs="*", default=[0.5, 0.0, 0.0],
                        help="Per round: chance that Craft's choice is played on a seat's turn (last value repeats).")
    parser.add_argument("--start", default=str(START))
    parser.add_argument("--fit-host", default=FIT_HOST)
    parser.add_argument("--base-data", default=BASE_DATA)
    parser.add_argument("--kind-weight", default="sell:3,buy:2,choice:3,town:3,remove:2")
    parser.add_argument("--fit", action="append", default=[], help="Extra pac-train --fit-clone option.")
    parser.add_argument("--eval-games", type=int, default=1024)
    args = parser.parse_args()
    root = OUT / args.name
    root.mkdir(parents=True, exist_ok=True)
    record = json.loads((ROOT / "full-match/benchmark/baseline.json").read_text())
    craft = ROOT / "full-match/benchmark" / record["baseline"]
    machines = args.machines.split(",") if args.machines else None
    workers = Workers(args.boat, f"dagger-{args.name}", args.worker_offset, machines)
    if args.fit_host not in workers.machines:
        workers.install(args.fit_host)
    checkpoint = Path(args.start).resolve()
    data_dirs = [args.base_data]
    print(f"DAgger {args.name}: start {checkpoint} ({digest(checkpoint)[:12]})", flush=True)
    for round_index in range(1, args.rounds + 1):
        folder = root / f"round-{round_index}"
        folder.mkdir(exist_ok=True)
        beta = args.beta[min(round_index - 1, len(args.beta) - 1)]
        remote_data = f"{workers.folder}/round-{round_index}-data"
        collect(workers, folder, remote_data, checkpoint, craft, args.games, args.shard_games,
                FIRST_SEED + round_index * 10_000_000, beta, args.fit_host)
        data_dirs.append(remote_data)
        options = [f"--kind-weight={args.kind_weight}", "--epochs=4", "--rate=0.001", *args.fit]
        checkpoint = fit(workers, args.fit_host, folder, checkpoint, data_dirs, options)
        evaluation = folder / "evaluation.json"
        if not evaluation.is_file():
            evaluation.write_text(json.dumps(evaluate(f"{args.name}-r{round_index}", checkpoint, args.eval_games, args.boat,
                                                      EVAL_SEED + round_index * 1_000_000), indent=1))
        row = {"round": round_index, "beta": beta, "checkpoint": str(checkpoint),
               **summary(json.loads(evaluation.read_text()), json.loads((folder / "fit-report.json").read_text()))}
        (folder / "summary.json").write_text(json.dumps(row, indent=1))
        print("ROUND " + json.dumps(row), flush=True)


if __name__ == "__main__":
    main()
