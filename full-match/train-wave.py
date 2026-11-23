#!/usr/bin/env python3
"""Train one 1,024-game direct-RL wave in synchronized updates."""
from base64 import b64decode, b64encode
from gzip import compress, decompress
from hashlib import sha256
import fcntl
import argparse
from decimal import Decimal
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
import json
from math import isfinite
import os
import re
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from threading import Lock, Semaphore
from time import monotonic, sleep, time_ns

from gradient_audit import audit_wave

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / ".full-build/distributed-rl"
BIN = ROOT / ".upstream/node_modules/.bin"
ENV = dict(os.environ, PATH=str(Path.home() / ".local/node/bin") + ":" + os.environ["PATH"],
           NODE_PATH=str(ROOT / ".upstream/node_modules"))
DEFAULT_SHARDS = 8
GAMES_PER_UPDATE = 128
UPDATES = 8
BOAT = ROOT / ".full-build/boat/boat"
REMOTE_BOOT = """#!/bin/sh
set -eu
sh setup.sh
ln -sfn .upstream .full-upstream
.upstream/node_modules/.bin/esbuild full-match/self-play.ts --bundle --platform=node --format=cjs --packages=external --tsconfig=tsconfig.full.json --outfile=.native-bundle.cjs --log-level=warning
printf 'PAC_BOAT_WARM_READY\n'
while [ ! -f .wave-stop ]; do sleep 2; done
"""
REMOTE = r"""#!/bin/sh
set -eu
workspace=$6
weights="$workspace/weights"
results="$workspace/results"
printf '%s  %s\n' "$3" "$weights/checkpoint.json" "$4" "$weights/sparring.json" | sha256sum -c - >/dev/null
seed=$1
games=$2
trace=$5
shift 6
if [ -s .native-bundle.cjs ]; then
  export PAC_NATIVE_BUNDLE="$PWD/.native-bundle.cjs"
fi
set -- --rl --rl-full-actions --rl-gradient-only --rl-worker-gradients --rl-balance-phases \
  --rl-checkpoint="$weights/checkpoint.json" --rl-sparring="$weights/sparring.json" --seed="$seed" --games="$games" \
  --workers="$games" --generations=1 --validation-games=2 --rl-trace="$trace" --output="$results" "$@"
if [ -n "${PAC_RETAINED_NATIVE_SOCKET:-}" ]; then
  for attempt in $(seq 1 50); do
    [ ! -S "$PAC_RETAINED_NATIVE_SOCKET" ] || break
    sleep 0.1
  done
fi
if [ -n "${PAC_RETAINED_NATIVE_SOCKET:-}" ] && [ -S "$PAC_RETAINED_NATIVE_SOCKET" ] &&
  node -e '
const net=require("node:net"),fs=require("node:fs");
const [socket,output,...args]=process.argv.slice(1);
const client=net.createConnection(socket);
let data="";
client.setEncoding("utf8");
client.on("connect",()=>client.end(JSON.stringify(args)));
client.on("data",chunk=>data+=chunk);
client.on("error",error=>{console.error(error.message);process.exitCode=1});
client.on("end",()=>{
  const reply=JSON.parse(data);
  if(!reply.success)throw Error(reply.error);
  const [update]=JSON.parse(fs.readFileSync(output+"/rl-training.json","utf8"));
  console.log("PAC_RL_UPDATE="+JSON.stringify(update));
  console.log("PAC_RL_TIMING="+JSON.stringify({elapsedMs:reply.elapsedMs}));
  console.log("PAC_RL_RETAINED=1");
});
' -- "$PAC_RETAINED_NATIVE_SOCKET" "$results" "$@"
then
  :
else
  sh full-match/run-native.sh "$@"
fi
node -e '
const fs=require("node:fs"), zlib=require("node:zlib");
const gradient=zlib.gzipSync(fs.readFileSync(process.argv[1])).toString("base64");
for(let i=0;i<gradient.length;i+=3500)console.log("PAC_GRADIENT_CHUNK="+gradient.slice(i,i+3500))
console.log("PAC_GRADIENT_COMPLETE="+gradient.length)
' "$results/rl-gradient.json"
"""
PACKED_WEIGHTS = """set -eu
count=$1
shift
node -e '
const fs=require("node:fs"), zlib=require("node:zlib"), path=require("node:path");
const count=Number(process.argv[1]);
const directory=process.argv[2], parts=process.argv.slice(3,2+count);
const packed=parts.join("");
const bytes=Buffer.from(packed.slice(1),"base64");
const values=JSON.parse((packed[0]==="b" ? zlib.brotliDecompressSync(bytes) : zlib.gunzipSync(bytes)));
if(values.sparringUsesCheckpoint===true)values["sparring.json"]=values["checkpoint.json"];
fs.mkdirSync(directory,{recursive:true});
for(const name of ["checkpoint.json","sparring.json","opponent.json"]){
  if(Object.hasOwn(values,name))fs.writeFileSync(path.join(directory,name),values[name]);
}
' "$count" "$@"
shift "$count"
exec sh train-wave.sh "$@"
"""


def packed_weights(directory):
    files = {path.name: path.read_text() for path in directory.glob("*.json")}
    if files["sparring.json"] == files["checkpoint.json"]:
        del files["sparring.json"]
        files["sparringUsesCheckpoint"] = True
    raw = json.dumps(files, separators=(",", ":")).encode()
    payload = "g" + b64encode(compress(raw, compresslevel=9)).decode()
    # The Boat command arrives as one shell argument on Linux.
    if len(payload) >= 124_000:
        try:
            result = subprocess.run(["node", "-e",
                'const z = require("node:zlib"), fs = require("node:fs");'
                'process.stdout.write(z.brotliCompressSync(fs.readFileSync(0),'
                '{params:{[z.constants.BROTLI_PARAM_QUALITY]:10}}));'],
                cwd=ROOT, env=ENV, input=raw, capture_output=True, check=True, timeout=5)
        except (OSError, subprocess.SubprocessError):
            return ()
        payload = "b" + b64encode(result.stdout).decode()
        if len(payload) >= 124_000:
            return ()
    return tuple(payload[index:index + 32_000] for index in range(0, len(payload), 32_000))


def boat_quota():
    if not BOAT.is_file():
        return {}
    try:
        result = subprocess.run([str(BOAT), "limits", "--all", "--json", "--no-update"],
                                text=True, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=10, check=True)
        return json.loads(result.stdout)
    except (OSError, ValueError, subprocess.SubprocessError):
        return {}


def available_boat_slots(quota, requested, prepaid=Decimal("0")):
    if not quota.get("canStart"):
        return 0, Decimal("0")
    capacity = max(0, quota["maxActiveSandboxes"] - quota["activeSandboxes"])
    if quota["nextStartDollars"] == 0:
        return min(requested, capacity, *(quota["starts"][period]["remaining"] for period in ("minute", "hour", "day"))), Decimal("0")
    if prepaid <= 0 or quota["keepGoing"]["enabled"] or quota["subscriptionRemainingSeconds"] < 100_000:
        return 0, Decimal("0")
    worst_start = max(Decimal(str(bracket["dollars"])) for bracket in quota["overagePrices"]["startBrackets"])
    balance = Decimal(str(quota["packBalanceDollars"]))
    count = min(requested, capacity, quota["starts"]["minute"]["limit"], int(min(balance, prepaid) // worst_start))
    return count, worst_start


def remote_bundle(directory):
    directory.mkdir()
    for name in ("engine.ts", "preparation.ts", "replays.ts", "types.ts", "tsconfig.full.json", "setup.sh"):
        shutil.copyfile(ROOT / name, directory / name)
    subdirectory = directory / "full-match"
    subdirectory.mkdir()
    for source in [*(ROOT / "full-match").glob("*.ts"), ROOT / "full-match/coach.mjs", ROOT / "full-match/run-native.sh"]:
        shutil.copyfile(source, subdirectory / source.name)
    (directory / "boot.sh").write_text(REMOTE_BOOT)
    (directory / "train-wave.sh").write_text(REMOTE)


class WarmBoatPool:
    def __init__(self, source, folder, retain_native=False):
        self.source = source
        self.folder = folder
        self.vms = {}
        self.retain_native = retain_native
        self.socket = f"/tmp/pac-{folder.name}-{time_ns()}.sock"

    def publish(self):
        workers = {index: vm["id"] for index, vm in self.vms.items() if vm["id"]}
        if workers:
            registry = self.folder / "active-boat.json"
            pending = registry.with_suffix(".tmp")
            pending.write_text(json.dumps({"directory": self.source.name, "workers": workers}) + "\n")
            pending.replace(registry)

    def adopt(self, prior_wave, pool, share=False, registry=None):
        listing = subprocess.run([str(BOAT), "list", "--json", "--no-update"], cwd=ROOT, env=ENV,
                                 capture_output=True, text=True, timeout=10, check=True)
        idle = {vm["id"] for vm in json.loads(listing.stdout)["sandboxes"] if vm["state"] == "idle"}
        candidates = {}
        for log in sorted(prior_wave.glob("boat-slot-*.log")):
            text = log.read_text(errors="replace")
            ready = re.search(r"\b(bx_[a-z0-9]+) ready in", text)
            if ready and ready[1] in idle and "PAC_BOAT_WARM_READY" in text:
                candidates[int(log.name.split("-")[2])] = ready[1]
        active_file = registry or prior_wave / "active-boat.json"
        if active_file.is_file():
            prior = json.loads(active_file.read_text())
            candidates.update({int(index): vm for index, vm in prior["workers"].items() if vm in idle})

        def install(vm_id):
            if share:
                return vm_id
            try:
                subprocess.run([str(BOAT), "push", "--no-update", "--to",
                    f"/home/user/{self.source.name}", vm_id, str(self.source)],
                    cwd=ROOT, env=ENV, capture_output=True, timeout=20, check=True)
                return vm_id
            except (OSError, subprocess.SubprocessError):
                return None

        for index, vm_id in zip(candidates, pool.map(install, candidates.values())):
            if vm_id:
                self.vms[index] = {"process": None, "id": vm_id}
        print(f"Reused {len(self.vms)} idle Boat workers from {prior_wave.name}", flush=True)
        self.publish()

    def ensure(self, index, keep=False):
        vm = self.vms.get(index)
        if vm and vm["process"].poll() is None:
            return vm
        boot_log = self.folder / f"boat-slot-{index}-{time_ns()}.log"
        with boot_log.open("w") as log:
            process = subprocess.Popen([str(BOAT), "run", "--personal", "--no-env", "--type", "xlarge",
                "--timeout", "1200", "--no-update", "--push", str(self.source),
                *(["--keep"] if keep else []), "--", "sh", "boot.sh"],
                cwd=ROOT, env=ENV, stdout=log, stderr=subprocess.STDOUT)
        vm = {"process": process, "log": boot_log, "id": None}
        self.vms[index] = vm
        return vm

    def locate(self, vm):
        if vm["process"] is None:
            return True
        boot = vm["log"].read_text(errors="replace")
        ready = re.search(r"\b(bx_[a-z0-9]+) ready in", boot)
        if ready:
            vm["id"] = ready[1]
        return "PAC_BOAT_WARM_READY" in boot and vm["id"] is not None

    def retained_socket(self, vm, games):
        if not self.retain_native:
            return None
        with vm.setdefault("daemonLock", Lock()):
            if "daemonPid" not in vm:
                start = ('export NODE_PATH="$PWD/.upstream/node_modules"; '
                         'exec node "$PWD/.native-bundle.cjs" --shard-daemon --shard-socket="$1" --workers="$2"')
                try:
                    receipt = subprocess.run([
                        str(BOAT), "exec", "--detach", "--no-update", "--cwd", self.source.name,
                        vm["id"], "--", "sh", "-c", start, "retain", self.socket, str(games),
                    ], cwd=ROOT, env=ENV, capture_output=True, text=True, timeout=20, check=True)
                    vm["daemonPid"] = json.loads(receipt.stdout)["pid"]
                except (OSError, ValueError, KeyError, subprocess.SubprocessError):
                    vm["daemonPid"] = None
            return self.socket if vm["daemonPid"] else None

    def run(self, vm, weights, log, output, seed, games, trace, best_sparring, target_temperature=1,
            decision_trace=1, packed=(), scripted_seats=2, early_terminal_through=0):
        deadline = monotonic() + 180
        while not self.locate(vm):
            if vm["process"].poll() is not None or monotonic() >= deadline:
                raise RuntimeError(f"Boat runner did not become ready ({vm['log'].name})")
            sleep(1)
        vm_id = vm["id"]
        retained_socket = self.retained_socket(vm, games)
        workspace = f".training/{self.folder.name}/{seed}"
        scripted = (weights / "opponent.json").is_file()
        trainer = [
            str(seed), str(games),
            sha256((weights / "checkpoint.json").read_bytes()).hexdigest(),
            sha256((weights / "sparring.json").read_bytes()).hexdigest(),
            str(trace),
            workspace,
            *(["--rl-sparring-best-within-kind"] if best_sparring else []),
            *([f"--opponent={workspace}/weights/opponent.json"] if scripted else []),
            *([f"--rl-scripted-seats={scripted_seats}"] if scripted_seats != 2 else []),
            *([f"--rl-target-temperature={target_temperature}"] if target_temperature != 1 else []),
            *([f"--rl-decision-trace={decision_trace}"] if decision_trace != 1 else []),
            *([f"--rl-early-terminal-through={early_terminal_through}"] if early_terminal_through else []),
        ]
        before_push = monotonic()
        if packed:
            command = ["sh", "-c", PACKED_WEIGHTS, "unpack", str(len(packed) + 1), f"{workspace}/weights",
                       *packed, *trainer]
        else:
            subprocess.run([str(BOAT), "push", "--no-update", "--to",
                            f"/home/user/{self.source.name}/{workspace}/weights", vm_id, str(weights)],
                           cwd=ROOT, env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT,
                           timeout=60, check=True)
            command = ["sh", "train-wave.sh", *trainer]
        if retained_socket:
            command = ["env", f"PAC_RETAINED_NATIVE_SOCKET={retained_socket}", *command]
        before_exec = monotonic()
        with log.open("w") as stream, subprocess.Popen([
            str(BOAT), "exec", "--no-update", "--stream", "--timeout", "330",
            "--cwd", self.source.name, vm_id, "--", *command,
        ], cwd=ROOT, env=ENV, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) as process:
            succeeded = None
            for line in process.stdout:
                try:
                    frame = json.loads(line)
                except ValueError:
                    stream.write(line)
                else:
                    if frame.get("type") in ("stdout", "stderr"):
                        stream.write(frame["data"])
                    if frame.get("type") == "exit":
                        succeeded = frame.get("success")
                stream.flush()
            if process.wait() != 0 or succeeded is False:
                raise RuntimeError(f"Boat shard {seed} failed")
        before_decode = monotonic()
        gradient, report, remote = load_boat_gradient(log, output, seed, games, trace, best_sparring,
                                                      scripted, target_temperature, decision_trace, scripted_seats,
                                                      early_terminal_through)
        report["boatTiming"] = {
            "weights": round(before_exec - before_push, 3), "command": round(before_decode - before_exec, 3),
            "decode": round(monotonic() - before_decode, 3), "inlineWeights": bool(packed)
        }
        return gradient, report, remote

    def close(self):
        def stop_retained(vm):
            try:
                subprocess.run([
                    str(BOAT), "exec", "--kill", str(vm["daemonPid"]), "--no-update", vm["id"],
                ], cwd=ROOT, env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=12)
            except (OSError, subprocess.SubprocessError):
                pass

        if self.retain_native:
            with ThreadPoolExecutor(max_workers=16) as workers:
                list(workers.map(stop_retained, (vm for vm in self.vms.values() if vm.get("daemonPid"))))
        for vm in self.vms.values():
            if vm["process"] is None:
                continue
            self.locate(vm)
            if vm["id"] and vm["process"].poll() is None:
                try:
                    subprocess.run([str(BOAT), "exec", "--no-update", "--timeout", "8", "--cwd",
                        self.source.name, vm["id"], "--", "touch", ".wave-stop"],
                        cwd=ROOT, env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=12)
                except subprocess.SubprocessError:
                    pass


def verify_gradient(header, seed, games, trace, best_sparring, scripted=False, target_temperature=1,
                    decision_trace=1, scripted_seats=2, early_terminal_through=0):
    if (header.get("seed") != seed or header.get("games") != games or header.get("trace") != trace
            or header.get("sparringBestWithinKind", False) != best_sparring
            or bool(header.get("scriptedOpponentHash")) != scripted
            or header.get("scriptedSeats", 2) != scripted_seats
            or header.get("earlyTerminalThrough", 0) != early_terminal_through
            or header.get("targetTemperature", 1) != target_temperature
            or header.get("decisionTrace", 1) != decision_trace):
        raise ValueError(f"Shard {seed} has different rollout settings.")


def load_boat_gradient(log, output, seed, games, trace, best_sparring, scripted=False, target_temperature=1,
                       decision_trace=1, scripted_seats=2, early_terminal_through=0):
    lines = log.read_text().splitlines()
    chunks = "".join(line.partition("=")[2] for line in lines if line.startswith("PAC_GRADIENT_CHUNK="))
    sizes = [int(line.partition("=")[2]) for line in lines if line.startswith("PAC_GRADIENT_COMPLETE=")]
    if sizes != [len(chunks)]:
        raise ValueError("Incomplete remote gradient transfer.")
    data = decompress(b64decode(chunks, validate=True))
    header = json.loads(data)
    verify_gradient(header, seed, games, trace, best_sparring, scripted, target_temperature, decision_trace,
                    scripted_seats, early_terminal_through)
    report = read_report(log, games)
    elapsed = next((json.loads(line.partition("=")[2])["elapsedMs"] for line in lines
                    if line.startswith("PAC_RL_TIMING=")), None)
    if elapsed is not None:
        report["nativeSeconds"] = elapsed / 1000
    if "PAC_RL_RETAINED=1" in lines:
        report["retainedNative"] = True
    output.mkdir(exist_ok=True)
    gradient = output / "rl-gradient.json"
    pending = gradient.with_suffix(".pending")
    pending.write_bytes(data)
    pending.replace(gradient)
    (output / "boat.txt").write_text("complete\n")
    return gradient, report, True


def read_report(log, games):
    report = next(json.loads(line.partition("=")[2]) for line in log.read_text().splitlines() if line.startswith("PAC_RL_UPDATE="))
    if report["lobbies"] != games:
        raise ValueError(f"Incomplete shard {log.name}")
    return report


def collect_boat_tail(primary, backup, accept, hedge_after, max_hedges):
    """Accept one result per shard, giving the slow tail a second Boat attempt."""
    start = monotonic()
    waiting = {job: (index, False) for index, job in enumerate(primary)}
    hedged = set()
    accepted = {}
    errors = {}
    hedge_wins = 0

    def launch(index):
        waiting[backup(index)] = (index, True)
        hedged.add(index)

    while len(accepted) < len(primary):
        remaining = set(range(len(primary))) - accepted.keys()
        delay = hedge_after - (monotonic() - start)
        if delay <= 0 and len(remaining) <= max_hedges:
            for index in sorted(remaining - hedged):
                if len(hedged) < max_hedges and not primary[index].done():
                    launch(index)
        if not waiting:
            failed = min(remaining)
            raise RuntimeError(f"No successful Boat attempt for shard {failed}") from errors.get(failed)
        ready, _ = wait(waiting, timeout=max(0, delay) if delay > 0 else None, return_when=FIRST_COMPLETED)
        for job in sorted(ready, key=lambda item: waiting[item][1]):
            index, is_hedge = waiting.pop(job)
            if index in accepted:
                continue
            error = job.exception()
            if error is not None:
                errors[index] = error
                if not is_hedge and index not in hedged:
                    launch(index)
                if not any(attempt == index for attempt, _ in waiting.values()):
                    raise RuntimeError(f"Both Boat attempts failed for shard {index}") from error
                continue
            accepted[index] = accept(index, job.result())
            hedge_wins += is_hedge
            for other, (attempt, _) in list(waiting.items()):
                if attempt == index and other.cancel():
                    waiting.pop(other)
    return [accepted[index] for index in range(len(primary))], len(hedged), hedge_wins



def native(log, bundle, output, base, sparring, seed, games, workers, trace, best_sparring, scripted=None,
           target_temperature=1, decision_trace=1):
    args = [
        "node", str(bundle), "--rl", "--rl-full-actions", "--rl-gradient-only", "--rl-worker-gradients", "--rl-balance-phases",
        f"--rl-checkpoint={base}", f"--rl-sparring={sparring}", f"--seed={seed}",
        f"--games={games}", f"--workers={workers}", "--generations=1",
        "--validation-games=2", f"--rl-trace={trace}", f"--output={output}",
        *(["--rl-sparring-best-within-kind"] if best_sparring else []),
        *([f"--opponent={scripted.resolve()}"] if scripted else []),
        *([f"--rl-target-temperature={target_temperature}"] if target_temperature != 1 else []),
        *([f"--rl-decision-trace={decision_trace}"] if decision_trace != 1 else []),
    ]
    gradient = output / "rl-gradient.json"
    if not gradient.exists():
        with log.open("w") as stream:
            subprocess.run(args, cwd=ROOT, env=ENV, stdout=stream, stderr=subprocess.STDOUT, check=True)
    header = json.loads(gradient.read_text())
    verify_gradient(header, seed, games, trace, best_sparring, scripted is not None,
                    target_temperature, decision_trace)
    return gradient, read_report(log, games), (output / "boat.txt").is_file()


def local_with_retry(log, bundle, output, model, opponent, seed, games, workers, trace, best_sparring,
                     scripted=None, target_temperature=1, decision_trace=1):
    try:
        return native(log, bundle, output, model, opponent, seed, games, workers, trace, best_sparring,
                      scripted, target_temperature, decision_trace)
    except (OSError, ValueError, subprocess.SubprocessError, StopIteration) as error:
        suffix = f".failed-{time_ns()}"
        if output.exists():
            output.replace(output.with_name(output.name + suffix))
        if log.exists():
            log.replace(log.with_name(log.name + suffix))
        print(f"Retrying shard {seed} after {type(error).__name__}", flush=True)
        return native(log, bundle, output, model, opponent, seed, games, workers, trace, best_sparring,
                      scripted, target_temperature, decision_trace)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wave", type=int)
    parser.add_argument("base", type=Path)
    parser.add_argument("sparring", type=Path)
    parser.add_argument("seed", type=int)
    parser.add_argument("--workers-per-shard", type=int, default=2)
    parser.add_argument("--parallel-shards", type=int, default=DEFAULT_SHARDS, choices=(8, 16, 32, 64))
    parser.add_argument("--placement-trace", type=float, default=1.0,
                        help="Stage trace for bootstrapping placement returns from the critic.")
    parser.add_argument("--decision-trace", type=float, default=1.0)
    parser.add_argument("--early-terminal-through", type=int, default=0,
                        help="Use the actual final placement for decisions through this stage.")
    parser.add_argument("--expanded-critic", action="store_true")
    parser.add_argument("--expanded-observation", action="store_true", help="Give the actor the richer board and shop inputs.")
    parser.add_argument("--expanded-entities", action="store_true", help="Give action targets their own unit, item, and shop inputs.")
    parser.add_argument("--sparring-best-within-kind", action="store_true")
    parser.add_argument("--frozen-sparring", type=Path, nargs="+",
                        help="Rotate these fixed checkpoints instead of using recent training snapshots.")
    parser.add_argument("--scripted-opponent", type=Path, help="Use this project-owned policy in the opponent seats.")
    parser.add_argument("--scripted-seats", type=int, choices=(2, 3), default=2,
                        help="Replace one frozen opponent with Craft while keeping all four learner seats.")
    parser.add_argument("--target-temperature", type=float, default=1,
                        help="Control exploration among legal targets within the selected action type.")
    parser.add_argument("--actor-scale", type=float, default=8)
    parser.add_argument("--require-incumbent", "--require-parent", type=Path,
                        help="Require the starting weights to match the checkpoint in this registry.")
    parser.add_argument("--boat", action="store_true", help="Use included Boat starts when available.")
    parser.add_argument("--boat-only", action="store_true", help="Require every training shard to run on Boat.")
    parser.add_argument("--boat-hedge-after", type=float, default=0,
                        help="Retry a slow batch tail on spare Boat VMs after this many seconds.")
    parser.add_argument("--boat-inline-weights", action="store_true",
                        help="Send compressed weights in the same Boat request that starts each shard.")
    parser.add_argument("--boat-retained-workers", action="store_true",
                        help="Reuse native subprocesses between updates on each retained Boat VM.")
    parser.add_argument("--reuse-boat-wave", type=int, help="Attach to idle workers started by this prior wave.")
    parser.add_argument("--share-boat-pool", action="store_true",
                        help="Use a running wave's installed workers in an isolated workspace.")
    parser.add_argument("--boat-pool", type=Path,
                        help="Worker registry for a preprovisioned shared Boat pool.")
    parser.add_argument("--boat-prepaid-cap", type=Decimal, default=Decimal("0"),
                        help="Explicit spending cap for extra starts from the prepaid wallet.")
    args = parser.parse_args()
    if not args.boat_prepaid_cap.is_finite() or args.boat_prepaid_cap < 0 or args.boat_prepaid_cap and not args.boat:
        parser.error("A prepaid Boat cap must be a nonnegative dollar amount and requires --boat.")
    if args.reuse_boat_wave is not None and (not args.boat or not 0 < args.reuse_boat_wave < args.wave):
        parser.error("Worker reuse requires --boat and an earlier wave number.")
    if args.share_boat_pool and (args.reuse_boat_wave is None or args.boat_prepaid_cap):
        parser.error("Shared workers require an earlier Boat wave and no extra prepaid starts.")
    if args.boat_pool and not args.share_boat_pool:
        parser.error("A custom worker registry requires --share-boat-pool.")
    if args.boat_only and not args.boat:
        parser.error("Boat-only training requires --boat.")
    if args.boat_retained_workers and (not args.boat_only or not args.share_boat_pool):
        parser.error("Retained native workers require a shared Boat-only pool.")
    if args.scripted_seats != 2 and (not args.boat_only or not args.scripted_opponent):
        parser.error("Three scripted seats require a scripted opponent and Boat-only training.")
    if not 0 <= args.early_terminal_through <= 40 or args.early_terminal_through and (
        not args.boat_only or args.decision_trace == 1
    ):
        parser.error("Early terminal targets require an action-level trace and Boat-only training.")
    if args.frozen_sparring:
        if not args.boat_only or args.parallel_shards % len(args.frozen_sparring):
            parser.error("A frozen sparring pool requires evenly divisible Boat-only shards.")
        if any(not path.is_file() for path in args.frozen_sparring):
            parser.error("Every frozen sparring checkpoint must exist.")
        args.frozen_sparring = tuple(path.resolve() for path in args.frozen_sparring)
        if len(set(args.frozen_sparring)) != len(args.frozen_sparring):
            parser.error("Frozen sparring checkpoints must be distinct.")
    if not isfinite(args.boat_hedge_after) or args.boat_hedge_after < 0 or args.boat_hedge_after and not args.boat_only:
        parser.error("Speculative retries require Boat-only training and a nonnegative timeout.")
    if not 1 <= args.workers_per_shard <= GAMES_PER_UPDATE // args.parallel_shards:
        parser.error("Invalid number of workers per shard.")
    if not isfinite(args.placement_trace) or not 0 <= args.placement_trace <= 1:
        parser.error("The placement trace must be between zero and one.")
    if (not isfinite(args.decision_trace) or not 0 <= args.decision_trace <= 1
            or args.decision_trace != 1 and args.placement_trace != 1):
        parser.error("An action-level trace requires a stage trace of 1 and a value from zero to one.")
    if not isfinite(args.actor_scale) or not 0 < args.actor_scale <= 512:
        parser.error("The actor scale must be positive and at most 512.")
    if not isfinite(args.target_temperature) or not .1 <= args.target_temperature <= 1:
        parser.error("The target temperature must be between 0.1 and 1.")
    folder = DIST / f"wave-{args.wave}"
    folder.mkdir(exist_ok=True)
    with (folder / "runner.lock").open("a") as owner:
        try:
            fcntl.flock(owner, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            parser.error(f"Wave {args.wave} already has a runner.")
        if args.require_incumbent and not (folder / "local-plan.json").is_file():
            approved = json.loads(args.require_incumbent.read_text())
            if sha256(args.base.read_bytes()).hexdigest() != approved.get("checkpointSha256"):
                parser.error("The starting weights must match the registered training parent.")
        run_wave(args, folder)


def run_wave(args, folder):
    games_per_shard = GAMES_PER_UPDATE // args.parallel_shards
    local_slots = Semaphore(max(1, 16 // args.workers_per_shard))
    spec = {
        "updates": UPDATES, "gamesPerUpdate": GAMES_PER_UPDATE,
        "base": str(args.base.resolve()), "sparring": str(args.sparring.resolve()),
        "firstSeed": args.seed, "parallelShards": args.parallel_shards, "workersPerShard": args.workers_per_shard,
    }
    if args.placement_trace != 1:
        spec["placementTrace"] = args.placement_trace
    if args.decision_trace != 1:
        spec["decisionTrace"] = args.decision_trace
    if args.early_terminal_through:
        spec["earlyTerminalThrough"] = args.early_terminal_through
    if args.expanded_critic:
        spec["expandedCritic"] = True
    if args.expanded_observation:
        spec["expandedObservation"] = True
    if args.expanded_entities:
        spec["expandedEntities"] = True
    if args.sparring_best_within_kind:
        spec["sparringBestWithinKind"] = True
    if args.frozen_sparring:
        spec["frozenSparring"] = [{"path": str(path), "sha256": sha256(path.read_bytes()).hexdigest()}
                                 for path in args.frozen_sparring]
    if args.actor_scale != 8:
        spec["actorScale"] = args.actor_scale
    if args.scripted_opponent:
        spec["scriptedOpponentSha256"] = sha256(args.scripted_opponent.read_bytes()).hexdigest()
    if args.scripted_seats != 2:
        spec["scriptedSeats"] = args.scripted_seats
    if args.target_temperature != 1:
        spec["targetTemperature"] = args.target_temperature
    spec_file = folder / "local-plan.json"
    if spec_file.exists() and json.loads(spec_file.read_text()) != spec:
        raise ValueError("The existing wave uses a different schedule.")
    spec_file.write_text(json.dumps(spec) + "\n")
    (folder / "label.txt").write_text(f"Wave {args.wave} · 1,024-game direct self-play · shared native gameplay action space\n")
    reservation_file = folder / "boat-reservations.json"
    reserved = Decimal(reservation_file.read_text()) if reservation_file.exists() else Decimal("0")
    base = args.base.resolve()
    sparring = args.sparring.resolve()
    hedge_capacity = 8 if args.boat_hedge_after else 0
    with (TemporaryDirectory(prefix="pac-wave-") as scratch,
          ThreadPoolExecutor(max_workers=args.parallel_shards + hedge_capacity) as pool,
          ThreadPoolExecutor(max_workers=max(1, hedge_capacity)) as spare_pool):
        bundle = Path(scratch) / "self-play.cjs"
        subprocess.run([str(BIN / "esbuild"), "full-match/self-play.ts", "--bundle", "--platform=node",
                        "--format=cjs", "--packages=external", "--tsconfig=tsconfig.full.json",
                        f"--outfile={bundle}", "--log-level=warning"], cwd=ROOT, env=ENV, check=True)
        if args.expanded_critic or args.expanded_observation or args.expanded_entities:
            initial = Path(scratch) / "initialized-network"
            extensions = ([f"--initialize-critic={base}"] if args.expanded_critic else [])
            if args.expanded_observation:
                extensions.append(f"--initialize-actor={base}")
            if args.expanded_entities:
                extensions.append(f"--initialize-entities={base}")
            subprocess.run(["node", str(bundle), *extensions, f"--output={initial}"],
                           cwd=ROOT, env=ENV, check=True)
            base = initial / "checkpoint.json"
        checkpoints = [base]
        source_name = f"pac-wave-{args.reuse_boat_wave or args.wave}"
        if args.reuse_boat_wave is not None:
            registry = args.boat_pool or DIST / f"wave-{args.reuse_boat_wave}" / "active-boat.json"
            if registry.is_file():
                source_name = json.loads(registry.read_text())["directory"]
        source = Path(scratch) / source_name
        boat = WarmBoatPool(source, folder, args.boat_retained_workers) if args.boat else None
        if boat:
            remote_bundle(source)
            if args.reuse_boat_wave is not None:
                try:
                    boat.adopt(DIST / f"wave-{args.reuse_boat_wave}", pool, args.share_boat_pool, args.boat_pool)
                except (OSError, ValueError, subprocess.SubprocessError) as error:
                    print(f"Could not reuse Boat workers: {error}", flush=True)
        try:
            for update in range(UPDATES):
                batch = folder / f"update-{update + 1:02}"
                batch.mkdir(exist_ok=True)
                checkpoint = batch / "checkpoint.json"
                marker = batch / "report.json"
                if not marker.exists():
                    first = args.seed + update * GAMES_PER_UPDATE
                    seeds = range(first, first + GAMES_PER_UPDATE, games_per_shard)
                    model = checkpoints[-1]
                    opponent = checkpoints[update - 2] if update >= 2 else sparring
                    opponents = args.frozen_sparring or (opponent,)
                    batch_started = monotonic()
                    dispatch = []
                    cloud, reserve_each = available_boat_slots(
                        boat_quota() if args.boat and not args.share_boat_pool else {},
                        args.parallel_shards, args.boat_prepaid_cap - reserved)
                    if boat:
                        existing = {index for index, vm in boat.vms.items()
                                    if vm["process"] is None or vm["process"].poll() is None}
                        fresh = [index for index, seed in enumerate(seeds)
                                 if index not in existing and not (batch / f"seed-{seed}" / "rl-gradient.json").is_file()][:cloud]
                        if fresh and reserve_each:
                            reserved += reserve_each * len(fresh)
                            pending_reservation = reservation_file.with_suffix(".tmp")
                            pending_reservation.write_text(str(reserved))
                            pending_reservation.replace(reservation_file)
                        for index in fresh:
                            boat.ensure(index)
                        active = existing | set(fresh)
                        # Boat honors Git ignores when the source directory lives in the workspace.
                        if active:
                            for index, frozen in enumerate(opponents):
                                weights = Path(scratch) / f"weights-{update + 1}-{index}"
                                weights.mkdir()
                                shutil.copyfile(model, weights / "checkpoint.json")
                                shutil.copyfile(frozen, weights / "sparring.json")
                                if args.scripted_opponent:
                                    shutil.copyfile(args.scripted_opponent, weights / "opponent.json")
                                dispatch.append((weights, packed_weights(weights) if args.boat_inline_weights else ()))
                    else:
                        active = set()

                    # Matched branches use the same seeds. Spread each seed's replicas across VMs.
                    slots = sorted(active)
                    if args.boat_only and len(slots) < args.parallel_shards:
                        raise RuntimeError(f"Boat-only wave has {len(slots)} of {args.parallel_shards} required workers.")
                    rotation = args.wave * 11 if args.share_boat_pool and len(slots) >= args.parallel_shards else 0
                    if rotation:
                        rotation %= len(slots)
                        slots = slots[rotation:] + slots[:rotation]
                    standby = slots[args.parallel_shards:]
                    match_opponent = [(index + update) % len(opponents) for index in range(len(seeds))]

                    def run_shard(index, seed):
                        log = batch / f"{seed}.log"
                        out = batch / f"seed-{seed}"
                        if args.boat_only and (out / "rl-gradient.json").is_file() and not (out / "boat.txt").is_file():
                            out.replace(out.with_name(f"{out.name}.local-backup-{time_ns()}"))
                        if not (out / "rl-gradient.json").is_file():
                            remote = [slots[index]] if rotation or args.boat_only else [index] if index in active else []
                            if args.boat_only and standby:
                                retry = index % len(standby)
                                remote.extend([standby[retry], standby[(retry + 1) % len(standby)]])
                            if remote:
                                weights, packed = dispatch[match_opponent[index]]
                            for slot in dict.fromkeys(remote):
                                try:
                                    return boat.run(boat.vms[slot], weights, log, out, seed, games_per_shard,
                                                    args.placement_trace, args.sparring_best_within_kind,
                                                    args.target_temperature, args.decision_trace, packed, args.scripted_seats,
                                                    args.early_terminal_through)
                                except (OSError, RuntimeError, ValueError, subprocess.SubprocessError, StopIteration) as error:
                                    if log.exists():
                                        log.replace(batch / f"{seed}.boat-failure-{slot}")
                                    print(f"Boat shard {seed} on slot {slot} failed: {error}", flush=True)
                            if args.boat_only:
                                raise RuntimeError(f"Boat-only shard {seed} has no completed remote attempt.")
                        with local_slots:
                            return local_with_retry(log, bundle, out, model, opponent, seed,
                                                    games_per_shard, args.workers_per_shard,
                                                    args.placement_trace, args.sparring_best_within_kind,
                                                    args.scripted_opponent, args.target_temperature,
                                                    args.decision_trace)

                    hedge_count = hedge_wins = 0
                    if args.boat_hedge_after and standby:
                        attempts = batch / f".attempts-{time_ns()}"
                        (attempts / "first").mkdir(parents=True)
                        (attempts / "backup").mkdir()

                        def cloud_attempt(index, backup=False, *, current_seeds=seeds, current_slots=slots,
                                          current_standby=standby, current_batch=batch, current_attempts=attempts,
                                          current_dispatch=dispatch, current_match_opponent=match_opponent):
                            seed = current_seeds[index]
                            out = current_batch / f"seed-{seed}"
                            if (out / "rl-gradient.json").is_file() and (out / "boat.txt").is_file():
                                return (out / "rl-gradient.json"), read_report(current_batch / f"{seed}.log", games_per_shard), True
                            directory = current_attempts / ("backup" if backup else "first")
                            slot = current_standby[index % len(current_standby)] if backup else current_slots[index]
                            weights, packed = current_dispatch[current_match_opponent[index]]
                            return boat.run(boat.vms[slot], weights, directory / f"{seed}.log",
                                            directory / f"seed-{seed}", seed, games_per_shard,
                                            args.placement_trace, args.sparring_best_within_kind,
                                            args.target_temperature, args.decision_trace, packed, args.scripted_seats,
                                            args.early_terminal_through)

                        def publish_attempt(index, result):
                            gradient, report, remote = result
                            seed = seeds[index]
                            out = batch / f"seed-{seed}"
                            if gradient.parent != out:
                                log = gradient.parent.parent / f"{seed}.log"
                                if out.exists():
                                    out.replace(out.with_name(f"{out.name}.interrupted-{time_ns()}"))
                                log.replace(batch / f"{seed}.log")
                                gradient.parent.replace(out)
                            return (out / "rl-gradient.json"), report, remote

                        jobs = [pool.submit(cloud_attempt, index) for index in range(len(seeds))]
                        results, hedge_count, hedge_wins = collect_boat_tail(
                            jobs, lambda index: spare_pool.submit(cloud_attempt, index, True),
                            publish_attempt, args.boat_hedge_after, min(hedge_capacity, len(standby)))
                    else:
                        jobs = [pool.submit(run_shard, index, seed) for index, seed in enumerate(seeds)]
                        results = [job.result() for job in jobs]
                    gradients, reports, remote = zip(*results)
                    collected_at = monotonic()
                    merge_options = [f"--actor-scale={args.actor_scale}"]
                    if args.frozen_sparring:
                        schedule = batch / "sparring-schedule.json"
                        schedule.write_text(json.dumps({seed: str(opponents[i]) for seed, i in zip(seeds, match_opponent)}))
                        merge_options.append(f"--sparring-schedule={schedule}")
                    merge = subprocess.run([str(BIN / "tsx"), "--tsconfig", "tsconfig.full.json",
                        "full-match/merge-gradients.ts", str(model), str(checkpoint), ".65",
                        *map(str, gradients), *merge_options], cwd=ROOT, env=ENV, check=True,
                        text=True, stdout=subprocess.PIPE)
                    result = json.loads(merge.stdout.splitlines()[-1])
                    if result["games"] != GAMES_PER_UPDATE:
                        raise ValueError("Synchronized update has the wrong game count.")
                    if args.boat_only and not all(remote):
                        raise ValueError("Boat-only wave received a local gradient.")
                    result["boatShards"] = sum(remote)
                    merged_at = monotonic()
                    result["collectSeconds"] = round(collected_at - batch_started, 3)
                    result["mergeSeconds"] = round(merged_at - collected_at, 3)
                    result["updateSeconds"] = round(merged_at - batch_started, 3)
                    if args.boat_hedge_after:
                        result["hedgeAttempts"] = hedge_count
                        result["hedgeWins"] = hedge_wins
                    if args.boat_inline_weights:
                        result["inlineBoatShards"] = sum(report.get("boatTiming", {}).get("inlineWeights", False)
                                                         for report in reports)
                    if args.boat_retained_workers:
                        result["retainedBoatShards"] = sum(report.get("retainedNative", False) for report in reports)
                    result["newBoatStarts"] = len(fresh) if boat else 0
                    if boat:
                        boat.publish()
                    result["decisions"] = sum(report["decisions"] for report in reports)
                    result["checkpointFileSha256"] = sha256(checkpoint.read_bytes()).hexdigest()
                    temporary = marker.with_suffix(".tmp")
                    temporary.write_text(json.dumps(result) + "\n")
                    temporary.replace(marker)
                    print("PAC_RL_UPDATE=" + json.dumps(result), flush=True)
                else:
                    saved = json.loads(marker.read_text())
                    if saved.get("games") != GAMES_PER_UPDATE or not checkpoint.is_file():
                        raise ValueError(f"Incomplete completed update in {batch}")
                    if args.boat_only and saved.get("boatShards") != args.parallel_shards:
                        raise ValueError(f"Boat-only wave has local gradients in {batch}")
                    expected = saved.get("checkpointFileSha256")
                    if expected and sha256(checkpoint.read_bytes()).hexdigest() != expected:
                        raise ValueError(f"Checkpoint checksum changed in {batch}")
                checkpoints.append(checkpoint)
        finally:
            if boat:
                boat.close()
        final = DIST / f"checkpoint-{args.wave}.json"
        temporary = final.with_suffix(".pending")
        temporary.write_bytes(checkpoints[-1].read_bytes())
        temporary.replace(final)
        try:
            audit = audit_wave(folder)
            print("PAC_RL_GRADIENT_AUDIT=" + json.dumps({
                "games": audit["trainingGames"], "medianActorCosine": audit["medianActorCosine"]
            }), flush=True)
        except (OSError, ValueError, KeyError) as error:
            print(f"Gradient audit unavailable for completed Wave {args.wave}: {error}", flush=True)


if __name__ == "__main__":
    main()
