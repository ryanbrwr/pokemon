"""Behaviour cloning from the adopted Craft baseline (Craft v10) on the Boat fleet.

Craft plays every seat (four labelled seats against four opponents). At each of its choices the worker records the
menu the direct-action network would see at that moment, in the network's own features, with Craft's choice as a
one-hot target (`pac-worker --capture-craft-clone`): preparation actions, the closing advance, carousel steering, and
the advance Craft takes at every fight or timer state where the network would be asked again. One worker then fits the
network to those labels (`pac-train --fit-clone`, Adam on the trainer's own supervised gradient, held-out games by
hash), and the cloned checkpoint plays the arena against Craft v10 on fresh seeds.

    cd full-match && ../.venv-rl/bin/python -m rl.clone --name bc-v10 --games 3200 --boat 16

Every step resumes: finished shards, the fit and the evaluation are kept under
.full-build/experiments/clone/NAME. The labelled menus follow the shape of --init (default: the blank version-6 network; --init v5 is the blank version 5 grown
with the critic, board observation, entities, action effects, preparation history and kind options), so a checkpoint
with a different observation or heads gets matching labels by passing it as --init.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
import math
from pathlib import Path
from queue import Queue
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
BOAT = ROOT / ".full-build/boat/boat"
DIST = ROOT / "sim-rs/fleet/dist/linux-x64"
TRAIN = ROOT / "sim-rs/target/release/pac-train"
OUT = ROOT / ".full-build/experiments/clone"
CORPUS = ROOT / ".full-build/experiments/clone-corpus"
REMOTE = "/home/user/pac-fleet"
GROWTH = ["critic", "actor", "entities", "action-effects", "preparation-history", "kind-options"]
# Collection seeds sit far from the arena's default range (1,650,000,001 and up) and from evaluation seeds below.
FIRST_SEED = 310_000_001
EVAL_SEED = 1_970_000_001


def text(event):
    return "".join(v for k, v in event.items() if isinstance(v, str) and k != "type")


def boat(*arguments, timeout=120):
    return subprocess.run([str(BOAT), *arguments], cwd=ROOT, capture_output=True, text=True, timeout=timeout)


def run(machine, script, timeout):
    """One `sh -c script` on a worker; returns its stdout. Handles single-frame and streamed exec replies."""
    result = boat("exec", "--no-update", "--timeout", str(timeout), "--cwd", "pac-fleet", machine, "--", "sh", "-c", script,
                  timeout=timeout + 90)
    lines = [line for line in result.stdout.strip().splitlines() if line.strip()]
    frame = json.loads(lines[-1]) if lines else {}
    if frame.get("type") == "exit":
        events = [json.loads(line) for line in lines]
        frame = {"exitCode": frame.get("exitCode"),
                 "stdout": "".join(text(e) for e in events if e.get("type") == "stdout"),
                 "stderr": "".join(text(e) for e in events if e.get("type") == "stderr")}
    if "stdout" not in frame:
        raise RuntimeError(f"{machine}: no command result ({result.returncode}): {result.stdout[-300:]} {result.stderr[-300:]}")
    if frame.get("exitCode") not in (0, None) or frame.get("success") is False:
        raise RuntimeError(f"{machine}: exit {frame.get('exitCode')}: {(frame.get('stderr') or '')[-800:]} {frame['stdout'][-400:]}")
    return frame["stdout"]


def copy(source, destination, timeout=900):
    result = boat("scp", "--no-update", str(source), str(destination), timeout=timeout)
    if result.returncode:
        raise RuntimeError(f"scp {source} -> {destination}: {result.stderr[-400:]}")


def digest(path):
    return sha256(Path(path).read_bytes()).hexdigest()


class Workers:
    """Registered idle Boat workers (read-only use of the shared registry), each holding this build's binaries."""

    def __init__(self, count, name, offset=0, machines=None):
        registry = json.loads((ROOT / ".full-build/experiments/fleet.json").read_text())["machines"]
        listing = json.loads(boat("list", "--json", "--no-update", timeout=60).stdout)
        live = {vm["id"] for vm in listing["sandboxes"] if vm["state"] == "idle"}
        self.machines = machines or [m for m in registry if m in live][offset:offset + count]
        if not self.machines:
            raise SystemExit("No registered Boat workers are running. Start some with an arena run first.")
        self.folder = f"{REMOTE}/clone-{name}"
        self.binaries = {binary: f"{REMOTE}/{binary}-{digest(DIST / binary)}" for binary in ("pac-worker", "pac-train")}
        with ThreadPoolExecutor(len(self.machines)) as pool:
            ready = list(pool.map(self.install, self.machines))
        self.machines = [m for m, ok in zip(self.machines, ready) if ok]
        print(f"{len(self.machines)} workers ready.", flush=True)

    def install(self, machine):
        try:
            boat("extend", "--ttl", "3600", "--no-update", machine, timeout=60)
            for binary, path in self.binaries.items():
                if run(machine, f"test -x {path} && echo ok || echo missing", 60).strip() != "ok":
                    copy(DIST / binary, f"{machine}:{path}.part")
                    run(machine, f"chmod +x {path}.part && mv {path}.part {path}", 60)
            run(machine, f"mkdir -p {self.folder}", 60)
            return True
        except Exception as error:  # A broken worker is left out of this run.
            print(f"{machine} skipped: {str(error)[-300:]}", flush=True)
            return False

    def each(self, jobs, work):
        """Run work(machine, job) for every job, one job per worker at a time; a failed job moves to another worker."""
        free = Queue()
        for machine in self.machines:
            free.put(machine)

        def one(job):
            for attempt in range(3):
                machine = free.get()
                try:
                    result = work(machine, job)
                    free.put(machine)
                    return result
                except Exception as error:
                    print(f"job {job} failed on {machine} (attempt {attempt + 1}): {str(error)[-400:]}", flush=True)
                    free.put(machine)
            raise RuntimeError(f"job {job} failed three times")

        with ThreadPoolExecutor(len(self.machines)) as pool:
            return list(pool.map(one, jobs))


def initial(folder, init):
    path = folder / "init.json"
    if path.is_file():
        return path
    if init == "v5":
        return grown_v5(folder, path)
    if init:
        path.write_text(Path(init).read_text())
        return path
    # The current network: a blank version-6 checkpoint with the rich observation.
    subprocess.run([str(TRAIN), "--blank-rich", str(path)], check=True, capture_output=True)
    return path


def grown_v5(folder, path):
    blank = {"version": 5, "updates": 0,
             "encoder": [[0.15 * math.sin((r + 1) * 13.31 + c * 43.57) for c in range(18)] for r in range(24)],
             "actor": [[0.0] * 90 for _ in range(16)], "critic": [0.0] * 42, "identity": [[0.0] * 512 for _ in range(16)],
             "steering": [[0.0] * 90 for _ in range(2)]}
    (folder / "blank.json").write_text(json.dumps(blank))
    grown = folder / "grown"
    subprocess.run([str(TRAIN), *[f"--initialize-{mode}={folder / 'blank.json'}" for mode in GROWTH], f"--output={grown}"],
                   check=True, capture_output=True)
    (grown / "checkpoint.json").replace(path)
    return path


def collect(workers, data, init, craft, games, shard_games, first_seed, stage_from):
    data.mkdir(parents=True, exist_ok=True)
    manifest = {"initSha256": digest(init), "craftSha256": digest(craft), "workerSha256": digest(DIST / "pac-worker"),
                "firstSeed": first_seed, "shardGames": shard_games, "fromStage": stage_from}
    saved = data / "manifest.json"
    if saved.is_file():
        old = json.loads(saved.read_text())
        if {k: v for k, v in old.items() if k != "workerSha256"} != {k: v for k, v in manifest.items() if k != "workerSha256"}:
            raise SystemExit(f"{data} was collected with other inputs: {old}")
    else:
        saved.write_text(json.dumps(manifest, indent=1))
    remote = workers.folder
    shards = [(first_seed + offset, min(shard_games, games - 2 * offset)) for offset in range(0, games // 2, shard_games // 2)]
    todo = [shard for shard in shards if not (data / f"{shard[0]}.jsonl.gz").is_file()]
    print(f"{len(shards) - len(todo)}/{len(shards)} shards already collected.", flush=True)
    staged = set()

    def work(machine, shard):
        seed, count = shard
        if machine not in staged:
            copy(init, f"{machine}:{remote}/init.json")
            copy(craft, f"{machine}:{remote}/craft.json")
            staged.add(machine)
        out = f"{remote}/shard-{seed}"
        # The worker's evaluation seeds are seed + 1,000,000 + game/2 (schedule.rs validation_seats).
        command = (f"rm -rf {out} && {workers.binaries['pac-worker']} --rl-full-actions --rl-eval={remote}/init.json "
                   f"--opponent={remote}/craft.json --rl-eval-start-stage=60 --capture-craft-clone "
                   f"--capture-craft-trajectory-from-stage={stage_from} "
                   f"--seed={seed - 1_000_000} --validation-games={count} --workers=16 --output={out} > {out}.log 2>&1 "
                   f"|| {{ tail -c 1500 {out}.log; exit 1; }}; cat {out}/clone-*.jsonl.gz > {out}/shard.jsonl.gz && "
                   f"ls -l {out}/shard.jsonl.gz | awk '{{print $5}}'")
        started = time.monotonic()
        size = run(machine, command, 3000).strip().splitlines()[-1]
        pending = data / f"{seed}.part"
        copy(f"{machine}:{out}/shard.jsonl.gz", pending)
        pending.replace(data / f"{seed}.jsonl.gz")
        run(machine, f"rm -rf {out} {out}.log", 60)
        print(f"shard {seed}: {count} games, {int(size) / 1e6:.1f} MB, {time.monotonic() - started:.0f}s", flush=True)

    workers.each(todo, work)
    return [data / f"{seed}.jsonl.gz" for seed, _ in shards]


def fit(workers, folder, init, files, options):
    result = folder / "clone.json"
    report = folder / "fit-report.json"
    if result.is_file() and report.is_file():
        return result
    machine = workers.machines[0]
    remote = f"{workers.folder}/fit"
    run(machine, f"rm -rf {remote} && mkdir -p {remote}/data", 60)
    copy(init, f"{machine}:{remote}/init.json")
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda f: copy(f, f"{machine}:{remote}/data/{f.name}"), files))
    command = (f"cd {remote} && nohup {workers.binaries['pac-train']} --fit-clone init.json clone.json {' '.join(options)} "
               f"data/*.jsonl.gz > report.json 2> progress.log & echo started")
    run(machine, command, 120)
    print(f"fit started on {machine}", flush=True)
    seen = 0
    while True:
        time.sleep(60)
        boat("extend", "--ttl", "3600", "--no-update", machine, timeout=60)
        status = run(machine, f"cd {remote}; cat progress.log; echo; test -s report.json && echo FIT_DONE; "
                     f"pgrep -f 'pac-train.*--fit-clone' >/dev/null && echo FIT_RUNNING", 120)
        lines = status.splitlines()
        for line in [l for l in lines if l.startswith("{")][seen:]:
            print(line, flush=True)
        seen = len([l for l in lines if l.startswith("{")])
        if "FIT_DONE" in lines:
            break
        if "FIT_RUNNING" not in lines:
            raise SystemExit(f"fit stopped without a report: {status[-1500:]}")
    copy(f"{machine}:{remote}/report.json", report)
    copy(f"{machine}:{remote}/clone.json", result)
    return result


def evaluate(name, checkpoint, games, boat_count, first_seed):
    command = [sys.executable, "-m", "rl.arena", "--name", name, "--games", str(games), "--boat", str(boat_count),
               "--no-early-stop", "--first-seed", str(first_seed), "--arm", f"net=learner:{checkpoint}"]
    result = subprocess.run(command, cwd=ROOT / "full-match", capture_output=True, text=True)
    found = [line for line in result.stdout.splitlines() if line.startswith('{"experiment"')]
    if result.returncode or not found:
        # The arena prints its result as indented JSON; take the last JSON object in the output.
        start = result.stdout.rfind('{\n  "experiment"')
        if result.returncode or start < 0:
            raise SystemExit(f"arena failed: {(result.stderr or result.stdout)[-1500:]}")
        return json.loads(result.stdout[start:])
    return json.loads(found[-1])


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--games", type=int, default=3200, help="Collection games (four labelled Craft seats each).")
    parser.add_argument("--shard-games", type=int, default=100, help="Games per worker job (even, at most 200).")
    parser.add_argument("--boat", type=int, default=16)
    parser.add_argument("--init", help="Checkpoint whose shape the labels and the clone follow (default: blank version 6; "
                        "'v5': the blank version 5 grown with critic, board, entities, effects, history and kind options).")
    parser.add_argument("--corpus", help="Corpus folder name under .full-build/experiments/clone-corpus (default: craft-v10-<init hash>). "
                        "Runs naming the same corpus reuse its shards and add only the missing games.")
    parser.add_argument("--first-seed", type=int, default=FIRST_SEED)
    parser.add_argument("--from-stage", type=int, default=1)
    parser.add_argument("--fit", action="append", default=[], help="Extra pac-train --fit-clone option, e.g. --fit=--epochs=12.")
    parser.add_argument("--eval-games", type=int, default=1024)
    parser.add_argument("--eval-seed", type=int, default=EVAL_SEED)
    parser.add_argument("--skip-eval", action="store_true")
    parser.add_argument("--collect-only", action="store_true", help="Stop once the corpus is collected.")
    parser.add_argument("--fit-shards", type=int, default=40, help="Shards the fit reads (0: all).")
    args = parser.parse_args()
    if args.shard_games % 2 or not 2 <= args.shard_games <= 200 or args.games % 2:
        parser.error("Use even game counts and at most 200 games per shard.")
    folder = OUT / args.name
    folder.mkdir(parents=True, exist_ok=True)
    record = json.loads((ROOT / "full-match/benchmark/baseline.json").read_text())
    craft = ROOT / "full-match/benchmark" / record["baseline"]
    init = initial(folder, args.init)
    workers = Workers(args.boat, args.name)
    corpus = CORPUS / (args.corpus or f"craft-v10-{digest(init)[:12]}")
    print(f"corpus: {corpus}", flush=True)
    files = collect(workers, corpus, init, craft, args.games, args.shard_games, args.first_seed, args.from_stage)
    if args.collect_only:
        return
    # Uploads to one worker run at a few MB/s and the fit keeps menus in memory, so it reads an even spread of shards.
    step = max(1, len(files) // args.fit_shards) if args.fit_shards else 1
    checkpoint = fit(workers, folder, init, files[::step][:args.fit_shards or None], args.fit)
    report = json.loads((folder / "fit-report.json").read_text())
    print(json.dumps({"heldOut": report.get("heldOut", {}).get("all"), "trainDecisions": report.get("trainDecisions")}), flush=True)
    if not args.skip_eval:
        evaluation = folder / "evaluation.json"
        if not evaluation.is_file():
            evaluation.write_text(json.dumps(evaluate(f"clone-{args.name}", checkpoint, args.eval_games, args.boat,
                                                      args.eval_seed), indent=1))
        print(evaluation.read_text(), flush=True)


if __name__ == "__main__":
    main()
