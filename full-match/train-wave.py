#!/usr/bin/env python3
"""Train a direct-RL wave in synchronized updates."""
from base64 import b64decode, b64encode
from gzip import compress, decompress
from hashlib import sha256
import fcntl
import argparse
from decimal import Decimal
from collections import Counter
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
import json
from math import isfinite
import os
import re
from pathlib import Path
import shutil
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Lock, Semaphore
import tarfile
from time import monotonic, sleep, time_ns

from boat_scheduler import collect_boat_dynamic
from boat_weight_cache import CACHE_READY, CACHE_REJECTED, WeightCacheBatch
from gradient_audit import audit_wave
from fleet_backend import WORKER_CAPACITY, worker_addon, stage_worker_addon, worker_backend_env

ROOT = Path(__file__).resolve().parents[1]
DIST = Path(os.environ.get("PAC_FLEET_DIST", ROOT / ".full-build/distributed-rl"))
BIN = ROOT / ".upstream/node_modules/.bin"
ENV = dict(os.environ, PATH=str(Path.home() / ".local/node/bin") + ":" + os.environ["PATH"],
           NODE_PATH=str(ROOT / ".upstream/node_modules"))
DEFAULT_SHARDS = 8
GAMES_PER_UPDATE = 128
UPDATES = 8
BOAT = ROOT / ".full-build/boat/boat"
NATIVE_BUILD = (".upstream/node_modules/.bin/esbuild full-match/self-play.ts --bundle --platform=node --format=cjs "
                "--packages=external --tsconfig=tsconfig.full.json --outfile=.native-bundle.cjs --log-level=warning")
CACHED_NATIVE_BUILD = 'NODE_PATH="$PWD/.upstream/node_modules" node full-match/build-native-cached.cjs .native-bundle.cjs'
REMOTE_BOOT = """#!/bin/sh
set -eu
sh setup.sh
ln -sfn .upstream .full-upstream
{native_build}
printf 'PAC_BOAT_WARM_READY\n'
while [ ! -f .wave-stop ]; do sleep 2; done
"""
REMOTE = "#!/bin/sh\n" + WORKER_CAPACITY + r"""
set -eu
workspace=$6
weights="$workspace/weights"
results="$workspace/results"
printf '%s  %s\n' "$3" "$weights/checkpoint.json" "$4" "$weights/sparring.json" | sha256sum -c - >/dev/null
seed=$1
games=$2
trace=$5
shift 6
workers=$games
capacity=$(worker_capacity)
[ "$workers" -le "$capacity" ] || workers=$capacity
if [ -z "${PAC_NATIVE_BUNDLE:-}" ] && [ -s .native-bundle.cjs ]; then
  export PAC_NATIVE_BUNDLE="$PWD/.native-bundle.cjs"
fi
worker_gradients=true
if [ -z "${PAC_RETAINED_NATIVE_SOCKET:-}" ]; then
  for argument in "$@"; do
    case "$argument" in --rl-round-feedback=*) worker_gradients=false ;; esac
  done
fi
if [ "$worker_gradients" = true ]; then
  set -- --rl-worker-gradients "$@"
fi
set -- --rl --rl-full-actions --rl-gradient-only --rl-balance-phases \
  --rl-checkpoint="$weights/checkpoint.json" --rl-sparring="$weights/sparring.json" --seed="$seed" --games="$games" \
  --workers="$workers" --generations=1 --validation-games=2 --rl-trace="$trace" --output="$results" "$@"
if [ "$worker_gradients" = true ] && [ -n "${PAC_RETAINED_NATIVE_SOCKET:-}" ]; then
  for attempt in $(seq 1 50); do
    [ ! -S "$PAC_RETAINED_NATIVE_SOCKET" ] || break
    sleep 0.1
  done
fi
if [ "$worker_gradients" = true ] && [ -n "${PAC_RETAINED_NATIVE_SOCKET:-}" ] && [ -S "$PAC_RETAINED_NATIVE_SOCKET" ] &&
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
  if [ "${PAC_REQUIRE_RETAINED_NATIVE:-}" = 1 ]; then
    printf '%s\n' 'Multiplexed shard requires a successful retained daemon request.' >&2
    exit 1
  fi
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
if [ -n "${PAC_WAVE_RUNNER:-}" ]; then
  exec sh -c "$PAC_WAVE_RUNNER" train-wave "$@"
fi
exec sh train-wave.sh "$@"
"""
SCP_WEIGHTS = """set -eu
archive=$1
shift
mkdir -p "$6/weights"
tar -xzf "$archive" -C "$6/weights"
rm -f "$archive"
if [ -n "${PAC_WAVE_RUNNER:-}" ]; then
  exec sh -c "$PAC_WAVE_RUNNER" train-wave "$@"
fi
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
    start_price = quota.get("nextStartDollars")
    window = quota.get("startWindowFull") or {}
    if not quota.get("canStart") or start_price is None or window.get("cause") == "ceiling":
        return 0, Decimal("0")
    capacity = max(0, quota["maxActiveSandboxes"] - quota["activeSandboxes"])
    if start_price == 0:
        return min(requested, capacity, *(quota["starts"][period]["remaining"] for period in ("minute", "hour", "day"))), Decimal("0")
    if prepaid <= 0 or quota["keepGoing"]["enabled"] or quota["subscriptionRemainingSeconds"] < 100_000:
        return 0, Decimal("0")
    worst_start = max(Decimal(str(bracket["dollars"])) for bracket in quota["overagePrices"]["startBrackets"])
    balance = Decimal(str(quota["packBalanceDollars"]))
    count = min(requested, capacity, quota["starts"]["minute"]["limit"], int(min(balance, prepaid) // worst_start))
    return count, worst_start


def remote_bundle(directory, cache_native_templates=False, *, include_worker_addon=True):
    directory.mkdir()
    if include_worker_addon:
        stage_worker_addon(worker_addon(ROOT), directory)
    for name in ("engine.ts", "preparation.ts", "replays.ts", "types.ts", "tsconfig.full.json", "setup.sh"):
        shutil.copyfile(ROOT / name, directory / name)
    subdirectory = directory / "full-match"
    subdirectory.mkdir()
    extras = ("coach.mjs", "run-native.sh", "build-native-cached.cjs")
    for source in [*(ROOT / "full-match").glob("*.ts"), *(ROOT / "full-match" / name for name in extras)]:
        shutil.copyfile(source, subdirectory / source.name)
    # Sources import measured tables from benchmark/, so the worker build needs them too.
    (subdirectory / "benchmark").mkdir()
    for source in (ROOT / "full-match" / "benchmark").glob("*.json"):
        shutil.copyfile(source, subdirectory / "benchmark" / source.name)
    native_build = CACHED_NATIVE_BUILD if cache_native_templates else NATIVE_BUILD
    (directory / "boot.sh").write_text(REMOTE_BOOT.format(native_build=native_build))
    (directory / "train-wave.sh").write_text(REMOTE)


class WarmBoatPool:
    def __init__(self, source, folder, retain_native=False, scp_weights=False, shards_per_vm=1):
        self.source = source
        self.worker_addon = worker_addon(ROOT)
        self.backend_env = worker_backend_env(self.worker_addon, f"/home/user/{source.name}")
        self.folder = folder
        self.vms = {}
        self.retain_native = retain_native
        self.scp_weights = scp_weights
        self.shards_per_vm = shards_per_vm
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

        planner_bundle = None
        if candidates and self.worker_addon:
            # An adopted workspace may have been compiled before the planner addon existed.
            pending = self.source / "planner.pending.cjs"
            subprocess.run([str(BIN / "esbuild"), "full-match/self-play.ts", "--bundle", "--platform=node",
                            "--format=cjs", "--packages=external", "--tsconfig=tsconfig.full.json",
                            "--outfile=" + str(pending), "--log-level=warning"], cwd=ROOT, check=True)
            planner_bundle = self.source / ("planner_" + sha256(pending.read_bytes()).hexdigest() + ".cjs")
            pending.replace(planner_bundle)

        def install(vm_id):
            try:
                if share:
                    if planner_bundle:
                        for asset in (self.source / self.worker_addon[1], planner_bundle):
                            subprocess.run([str(BOAT), "push", "--no-update", "--to",
                                f"/home/user/{self.source.name}/{asset.name}", vm_id, str(asset)],
                                cwd=ROOT, env=ENV, capture_output=True, timeout=60, check=True)
                    return vm_id
                subprocess.run([str(BOAT), "push", "--no-update", "--to",
                    f"/home/user/{self.source.name}", vm_id, str(self.source)],
                    cwd=ROOT, env=ENV, capture_output=True, timeout=20, check=True)
                return vm_id
            except (OSError, subprocess.SubprocessError):
                return None

        for index, vm_id in zip(candidates, pool.map(install, candidates.values())):
            if vm_id:
                self.vms[index] = {"process": None, "id": vm_id}
                if planner_bundle:
                    self.vms[index]["plannerBundle"] = f"/home/user/{self.source.name}/{planner_bundle.name}"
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

    def retained_socket(self, vm, games, lane):
        if not self.retain_native:
            return None
        socket = f"{self.socket[:-5]}-{lane}.sock" if self.shards_per_vm > 1 else self.socket
        with vm.setdefault("daemonLock", Lock()):
            daemons = vm.setdefault("daemonPids", {})
            if lane not in daemons:
                start = ('export NODE_PATH="$PWD/.upstream/node_modules"; '
                         'exec node "$3" --shard-daemon --shard-socket="$1" --workers="$2"')
                try:
                    receipt = subprocess.run([
                        str(BOAT), "exec", "--detach", "--no-update", "--cwd", self.source.name,
                        vm["id"], "--", "env", *self.backend_env, "sh", "-c", start, "retain", socket, str(games),
                        vm.get("plannerBundle", ".native-bundle.cjs"),
                    ], cwd=ROOT, env=ENV, capture_output=True, text=True, timeout=20, check=True)
                    daemons[lane] = json.loads(receipt.stdout)["pid"]
                except (OSError, ValueError, KeyError, subprocess.SubprocessError):
                    daemons[lane] = None
            return socket if daemons[lane] else None

    def stage_weight_cache(self, vm, batch, seed, stats=None):
        if stats is None:
            stats = {}
        with vm.setdefault("weightCacheLock", Lock()):
            verified = vm.setdefault("weightCacheKeys", set())
            if batch.keys <= verified:
                return True

            remote = [str(BOAT), "exec", "--no-update", "--timeout", "20",
                      "--cwd", self.source.name, vm["id"], "--"]

            def remote_stdout(command):
                receipt = subprocess.run(remote + command, cwd=ROOT, env=ENV, capture_output=True,
                                         text=True, timeout=25, check=False)
                if receipt.returncode:
                    raise ValueError("Unsuccessful cache control command")
                frame = json.loads(receipt.stdout)
                if (not isinstance(frame, dict) or frame.get("success") is not True
                        or not isinstance(frame.get("stdout"), str)):
                    raise ValueError("Invalid cache control receipt")
                return frame["stdout"]

            try:
                before_inventory = monotonic()
                missing = batch.missing_objects(remote_stdout(batch.remote_inventory()))
                stats["cacheInventorySeconds"] = round(monotonic() - before_inventory, 3)
                stats["cacheMissingObjects"] = len(missing)
                if missing:
                    archive = batch.archive_for(missing)
                    if archive is None:
                        return False
                    archive_name = f"pac-cache-{self.folder.name}-{seed}-{time_ns()}.tar.gz"
                    before_upload = monotonic()
                    subprocess.run([str(BOAT), "scp", "--no-update", str(archive),
                                    f"{vm['id']}:/home/user/{self.source.name}/{archive_name}"],
                                   cwd=ROOT, env=ENV, capture_output=True, timeout=30, check=True)
                    stats["cacheBootstrapSeconds"] = round(monotonic() - before_upload, 3)
                    stats["cacheBootstrapBytes"] = archive.stat().st_size
                    staged = remote_stdout(batch.remote_install(archive_name, missing))
                    if not batch.attested(staged):
                        return False
            except (OSError, ValueError, subprocess.SubprocessError):
                return False
            verified.update(batch.keys)
            return True

    def execute_shard(self, vm_id, command, log, mode="w"):
        with log.open(mode) as stream, subprocess.Popen([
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
            return process.wait() == 0 and succeeded is not False

    def run(self, vm, weights, log, output, seed, games, trace, best_sparring, target_temperature=1,
            decision_trace=1, packed=(), scripted_seats=2, early_terminal_through=0, terminal_critic=False, greedy_target_mix=0, scripted_participation=1, late_learners_from_stage=0, frozen_placement_credit=False, round_feedback=0, late_learners_through_stage=0, round_feedback_craft_only=False, prep_reversal_penalty=0, train_ranked_targets=False, advantage_exponential=False, balance_preparation_states=False,
            *, learner_seats=4, cached_weights=None, stage20_town_economy_only=False, early_market_only=False, both_option_readouts_only=False, lane=0):
        deadline = monotonic() + 180
        while not self.locate(vm):
            if vm["process"].poll() is not None or monotonic() >= deadline:
                raise RuntimeError(f"Boat runner did not become ready ({vm['log'].name})")
            sleep(1)
        vm_id = vm["id"]
        retained_socket = self.retained_socket(vm, min(games, 16), lane)
        multiplexed = self.shards_per_vm > 1
        if multiplexed and not retained_socket:
            raise RuntimeError(f"Retained native shard lane {lane} did not start on {vm_id}")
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
            *([f"--rl-learner-seats={learner_seats}"] if learner_seats != 4 else []),
            *([f"--rl-target-temperature={target_temperature}"] if target_temperature != 1 else []),
            *([f"--rl-decision-trace={decision_trace}"] if decision_trace != 1 else []),
            *([f"--rl-round-feedback={round_feedback}"] if round_feedback else []),
            *(["--rl-round-feedback-craft-only"] if round_feedback_craft_only else []),
            *(["--rl-train-ranked-targets"] if train_ranked_targets else []),
            *(["--expanded-stage20-town-economy"] if stage20_town_economy_only else []),
            *(["--rl-early-market-only"] if early_market_only else []),
            *(["--both-option-readouts-only"] if both_option_readouts_only else []),
            *(["--rl-advantage-exponential"] if advantage_exponential else []),
            *(["--rl-balance-preparation-states"] if balance_preparation_states else []),
            *([f"--rl-prep-reversal-penalty={prep_reversal_penalty}"] if prep_reversal_penalty else []),
            *([f"--rl-early-terminal-through={early_terminal_through}"] if early_terminal_through else []),
            *(["--rl-terminal-critic"] if terminal_critic else []),
            *([f"--rl-greedy-target-mix={greedy_target_mix}"] if greedy_target_mix else []),
            *([f"--scripted-participation={scripted_participation}"] if scripted_participation != 1 else []),
            *placement_credit_flags(frozen_placement_credit),
            *([f"--rl-late-learners-from-stage={late_learners_from_stage}"] if late_learners_from_stage else []),
            *([f"--rl-late-learners-through-stage={late_learners_through_stage}"] if late_learners_through_stage else []),
        ]
        def standard_command():
            if self.scp_weights:
                archive = f"pac-weights-{self.folder.name}-{seed}.tar.gz"
                try:
                    subprocess.run([str(BOAT), "scp", "--no-update", str(weights.with_suffix(".tar.gz")),
                                    f"{vm_id}:/home/user/{self.source.name}/{archive}"],
                                   cwd=ROOT, env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT,
                                   timeout=30, check=True)
                    return ["sh", "-c", SCP_WEIGHTS, "unpack", archive, *trainer], True
                except (OSError, subprocess.SubprocessError):
                    pass
            if packed:
                return ["sh", "-c", PACKED_WEIGHTS, "unpack", str(len(packed) + 1), f"{workspace}/weights",
                        *packed, *trainer], False
            subprocess.run([str(BOAT), "push", "--no-update", "--to",
                            f"/home/user/{self.source.name}/{workspace}/weights", vm_id, str(weights)],
                           cwd=ROOT, env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT,
                           timeout=60, check=True)
            return ["sh", "train-wave.sh", *trainer], False

        def execute(command, mode="w"):
            env = self.backend_env.copy()
            if vm.get("plannerBundle"):
                env.append(f"PAC_NATIVE_BUNDLE={vm['plannerBundle']}")
            if retained_socket:
                env.append(f"PAC_RETAINED_NATIVE_SOCKET={retained_socket}")
            if multiplexed:
                env.append("PAC_REQUIRE_RETAINED_NATIVE=1")
            if round_feedback or multiplexed or vm.get("plannerBundle"):
                if command[:2] == ["sh", "train-wave.sh"]:
                    command = ["sh", "-c", REMOTE, "train-wave", *trainer]
                else:
                    env.append(f"PAC_WAVE_RUNNER={REMOTE}")
            return self.execute_shard(vm_id, ["env", *env, *command] if env else command, log, mode)

        before_push = monotonic()
        scp = cached = cache_fallback = False
        extra_transfer = 0
        cached_command = None
        cache_stage_stats = {}
        if cached_weights:
            expected = {"checkpoint": trainer[2], "sparring": trainer[3],
                        "opponent": sha256((weights / "opponent.json").read_bytes()).hexdigest() if scripted else None}
            if cached_weights.hashes == expected:
                cached_command = cached_weights.command(f"{workspace}/weights", trainer)
        if cached_command and self.stage_weight_cache(vm, cached_weights.batch, seed, cache_stage_stats):
            before_exec = monotonic()
            succeeded = execute(cached_command)
            lines = log.read_text().splitlines()
            attestations = [line[len(CACHE_READY):] for line in lines if line.startswith(CACHE_READY)]
            if not succeeded and lines.count(CACHE_REJECTED) == 1 and not attestations and not any(
                    line.startswith(("PAC_RL_", "PAC_GRADIENT_")) for line in lines):
                with vm["weightCacheLock"]:
                    vm["weightCacheKeys"].difference_update(cached_weights.batch.keys)
                cache_fallback = True
                before_fallback = monotonic()
                command, scp = standard_command()
                extra_transfer = monotonic() - before_fallback
                succeeded = execute(command, "a")
            elif succeeded:
                if len(attestations) != 1 or json.loads(attestations[0]) != cached_weights.hashes:
                    raise ValueError(f"Cached weights attestation mismatch for shard {seed}")
                cached = True
        else:
            cache_fallback = cached_weights is not None
            command, scp = standard_command()
            before_exec = monotonic()
            succeeded = execute(command)
        if not succeeded:
            raise RuntimeError(f"Boat shard {seed} failed")
        before_decode = monotonic()
        gradient, report, remote = load_boat_gradient(log, output, seed, games, trace, best_sparring,
                                                      scripted, target_temperature, decision_trace, scripted_seats,
                                                      early_terminal_through, terminal_critic, greedy_target_mix, scripted_participation, late_learners_from_stage, frozen_placement_credit, round_feedback, late_learners_through_stage, round_feedback_craft_only, prep_reversal_penalty,
                                                      train_ranked_targets=train_ranked_targets,
                                                      advantage_exponential=advantage_exponential,
                                                      balance_preparation_states=balance_preparation_states,
                                                      learner_seats=learner_seats, stage20_town_economy_only=stage20_town_economy_only, early_market_only=early_market_only)
        report["boatTiming"] = {
            "weights": round(before_exec - before_push + extra_transfer, 3),
            "command": round(before_decode - before_exec - extra_transfer, 3),
            "decode": round(monotonic() - before_decode, 3), "inlineWeights": bool(packed), "scpWeights": scp,
            "cachedWeights": cached, "cacheFallback": cache_fallback, **cache_stage_stats
        }
        return gradient, report, remote

    def close(self):
        def stop_retained(daemon):
            vm_id, pid = daemon
            try:
                subprocess.run([
                    str(BOAT), "exec", "--kill", str(pid), "--no-update", vm_id,
                ], cwd=ROOT, env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=12)
            except (OSError, subprocess.SubprocessError):
                pass

        if self.retain_native:
            daemons = [(vm["id"], pid) for vm in self.vms.values()
                       for pid in vm.get("daemonPids", {}).values() if pid]
            with ThreadPoolExecutor(max_workers=16) as workers:
                list(workers.map(stop_retained, daemons))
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


def placement_credit_flags(mode):
    if mode == "craft":
        return ["--rl-craft-placement-credit"]
    return ["--rl-frozen-placement-credit"] if mode else []


def verify_gradient(header, seed, games, trace, best_sparring, scripted=False, target_temperature=1,
                    decision_trace=1, scripted_seats=2, early_terminal_through=0, terminal_critic=False, greedy_target_mix=0, scripted_participation=1, late_learners_from_stage=0, frozen_placement_credit=False, round_feedback=0, late_learners_through_stage=0, round_feedback_craft_only=False, prep_reversal_penalty=0, train_ranked_targets=False, advantage_exponential=False, balance_preparation_states=False,
                    *, learner_seats=4, stage20_town_economy_only=False, early_market_only=False):
    if (header.get("seed") != seed or header.get("games") != games or header.get("trace") != trace
            or header.get("sparringBestWithinKind", False) != best_sparring
            or bool(header.get("scriptedOpponentHash")) != scripted
            or header.get("scriptedSeats", 2) != scripted_seats
            or header.get("learnerSeats", 4) != learner_seats
            or header.get("stage20TownEconomyOnly", False) != stage20_town_economy_only
            or header.get("earlyMarketOnly", False) != early_market_only
            or header.get("earlyTerminalThrough", 0) != early_terminal_through
            or header.get("terminalCritic", False) != terminal_critic
            or header.get("greedyTargetMix", 0) != greedy_target_mix
            or header.get("trainRankedTargets", False) != train_ranked_targets
            or header.get("advantageExponential", False) != advantage_exponential
            or header.get("balancePreparationStates", False) != balance_preparation_states
            or header.get("scriptedParticipation", 1) != scripted_participation
            or header.get("frozenPlacementCredit", False) != (frozen_placement_credit is True)
            or header.get("craftPlacementCredit", False) != (frozen_placement_credit == "craft")
            or header.get("lateLearnersFromStage", 0) != late_learners_from_stage
            or header.get("lateLearnersThroughStage", 0) != late_learners_through_stage
            or header.get("targetTemperature", 1) != target_temperature
            or header.get("decisionTrace", 1) != decision_trace
            or header.get("roundFeedback", 0) != round_feedback
            or header.get("roundFeedbackCraftOnly", False) != round_feedback_craft_only
            or header.get("prepReversalPenalty", 0) != prep_reversal_penalty):
        raise ValueError(f"Shard {seed} has different rollout settings.")


def load_boat_gradient(log, output, seed, games, trace, best_sparring, scripted=False, target_temperature=1,
                       decision_trace=1, scripted_seats=2, early_terminal_through=0, terminal_critic=False, greedy_target_mix=0, scripted_participation=1, late_learners_from_stage=0, frozen_placement_credit=False, round_feedback=0, late_learners_through_stage=0, round_feedback_craft_only=False, prep_reversal_penalty=0, train_ranked_targets=False, advantage_exponential=False, balance_preparation_states=False,
                       *, learner_seats=4, stage20_town_economy_only=False, early_market_only=False):
    lines = log.read_text().splitlines()
    chunks = "".join(line.partition("=")[2] for line in lines if line.startswith("PAC_GRADIENT_CHUNK="))
    sizes = [int(line.partition("=")[2]) for line in lines if line.startswith("PAC_GRADIENT_COMPLETE=")]
    if sizes != [len(chunks)]:
        raise ValueError("Incomplete remote gradient transfer.")
    data = decompress(b64decode(chunks, validate=True))
    header = json.loads(data)
    verify_gradient(header, seed, games, trace, best_sparring, scripted, target_temperature, decision_trace,
                    scripted_seats, early_terminal_through, terminal_critic, greedy_target_mix, scripted_participation, late_learners_from_stage, frozen_placement_credit, round_feedback, late_learners_through_stage, round_feedback_craft_only, prep_reversal_penalty,
                    train_ranked_targets=train_ranked_targets,
                    advantage_exponential=advantage_exponential,
                    balance_preparation_states=balance_preparation_states,
                    learner_seats=learner_seats, stage20_town_economy_only=stage20_town_economy_only, early_market_only=early_market_only)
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
           target_temperature=1, decision_trace=1, terminal_critic=False, greedy_target_mix=0, scripted_participation=1, late_learners_from_stage=0, frozen_placement_credit=False, round_feedback=0, late_learners_through_stage=0, scripted_seats=2, round_feedback_craft_only=False, prep_reversal_penalty=0, train_ranked_targets=False, advantage_exponential=False, balance_preparation_states=False,
           *, learner_seats=4, stage20_town_economy_only=False, early_market_only=False, both_option_readouts_only=False):
    args = [
        "node", str(bundle), "--rl", "--rl-full-actions", "--rl-gradient-only",
        *([f"--rl-round-feedback={round_feedback}"] if round_feedback else []),
        *(["--rl-worker-gradients"] if not round_feedback or both_option_readouts_only else []),
        *(["--rl-round-feedback-craft-only"] if round_feedback_craft_only else []),
        *(["--rl-train-ranked-targets"] if train_ranked_targets else []),
        *(["--expanded-stage20-town-economy"] if stage20_town_economy_only else []),
        *(["--rl-early-market-only"] if early_market_only else []),
        *(["--both-option-readouts-only"] if both_option_readouts_only else []),
        *(["--rl-advantage-exponential"] if advantage_exponential else []),
        *(["--rl-balance-preparation-states"] if balance_preparation_states else []),
        *([f"--rl-prep-reversal-penalty={prep_reversal_penalty}"] if prep_reversal_penalty else []),
        "--rl-balance-phases",
        f"--rl-checkpoint={base}", f"--rl-sparring={sparring}", f"--seed={seed}",
        f"--games={games}", f"--workers={workers}", "--generations=1",
        "--validation-games=2", f"--rl-trace={trace}", f"--output={output}",
        *(["--rl-sparring-best-within-kind"] if best_sparring else []),
        *([f"--opponent={scripted.resolve()}"] if scripted else []),
        *([f"--rl-target-temperature={target_temperature}"] if target_temperature != 1 else []),
        *([f"--rl-decision-trace={decision_trace}"] if decision_trace != 1 else []),
        *(["--rl-terminal-critic"] if terminal_critic else []),
        *([f"--rl-greedy-target-mix={greedy_target_mix}"] if greedy_target_mix else []),
        *([f"--scripted-participation={scripted_participation}"] if scripted_participation != 1 else []),
        *placement_credit_flags(frozen_placement_credit),
        *([f"--rl-late-learners-from-stage={late_learners_from_stage}"] if late_learners_from_stage else []),
        *([f"--rl-late-learners-through-stage={late_learners_through_stage}"] if late_learners_through_stage else []),
        *([f"--rl-scripted-seats={scripted_seats}"] if scripted_seats != 2 else []),
        *([f"--rl-learner-seats={learner_seats}"] if learner_seats != 4 else []),
    ]
    gradient = output / "rl-gradient.json"
    if not gradient.exists():
        with log.open("w") as stream:
            subprocess.run(args, cwd=ROOT, env=ENV, stdout=stream, stderr=subprocess.STDOUT, check=True)
    header = json.loads(gradient.read_text())
    verify_gradient(header, seed, games, trace, best_sparring, scripted is not None,
                    target_temperature, decision_trace, scripted_seats=scripted_seats, terminal_critic=terminal_critic,
                    greedy_target_mix=greedy_target_mix, scripted_participation=scripted_participation,
                    late_learners_from_stage=late_learners_from_stage, frozen_placement_credit=frozen_placement_credit,
                    round_feedback=round_feedback, late_learners_through_stage=late_learners_through_stage,
                    round_feedback_craft_only=round_feedback_craft_only,
                    prep_reversal_penalty=prep_reversal_penalty, train_ranked_targets=train_ranked_targets,
                    advantage_exponential=advantage_exponential,
                    balance_preparation_states=balance_preparation_states,
                    learner_seats=learner_seats, stage20_town_economy_only=stage20_town_economy_only, early_market_only=early_market_only)
    return gradient, read_report(log, games), (output / "boat.txt").is_file()


def local_with_retry(log, bundle, output, model, opponent, seed, games, workers, trace, best_sparring,
                     scripted=None, target_temperature=1, decision_trace=1, terminal_critic=False, greedy_target_mix=0, scripted_participation=1, late_learners_from_stage=0, frozen_placement_credit=False, round_feedback=0, late_learners_through_stage=0, scripted_seats=2, round_feedback_craft_only=False, prep_reversal_penalty=0, train_ranked_targets=False, advantage_exponential=False, balance_preparation_states=False,
                     *, learner_seats=4, stage20_town_economy_only=False, early_market_only=False, both_option_readouts_only=False):
    try:
        return native(log, bundle, output, model, opponent, seed, games, workers, trace, best_sparring,
                      scripted, target_temperature, decision_trace, terminal_critic, greedy_target_mix, scripted_participation, late_learners_from_stage, frozen_placement_credit, round_feedback, late_learners_through_stage, scripted_seats, round_feedback_craft_only, prep_reversal_penalty,
                      train_ranked_targets=train_ranked_targets,
                    advantage_exponential=advantage_exponential,
                    balance_preparation_states=balance_preparation_states,
                    learner_seats=learner_seats, stage20_town_economy_only=stage20_town_economy_only, early_market_only=early_market_only,
                    both_option_readouts_only=both_option_readouts_only)
    except (OSError, ValueError, subprocess.SubprocessError, StopIteration) as error:
        suffix = f".failed-{time_ns()}"
        if output.exists():
            output.replace(output.with_name(output.name + suffix))
        if log.exists():
            log.replace(log.with_name(log.name + suffix))
        print(f"Retrying shard {seed} after {type(error).__name__}", flush=True)
        return native(log, bundle, output, model, opponent, seed, games, workers, trace, best_sparring,
                      scripted, target_temperature, decision_trace, terminal_critic, greedy_target_mix, scripted_participation, late_learners_from_stage, frozen_placement_credit, round_feedback, late_learners_through_stage, scripted_seats, round_feedback_craft_only, prep_reversal_penalty,
                      train_ranked_targets=train_ranked_targets,
                    advantage_exponential=advantage_exponential,
                    balance_preparation_states=balance_preparation_states,
                    learner_seats=learner_seats, stage20_town_economy_only=stage20_town_economy_only, early_market_only=early_market_only,
                    both_option_readouts_only=both_option_readouts_only)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wave", type=int)
    parser.add_argument("base", type=Path)
    parser.add_argument("sparring", type=Path)
    parser.add_argument("seed", type=int)
    parser.add_argument("--updates", type=int, choices=range(1, UPDATES + 1), default=UPDATES,
                        help="Number of synchronized training updates. Each uses 128 games by default.")
    parser.add_argument("--games-per-update", type=int, choices=(32, 64, GAMES_PER_UPDATE), default=GAMES_PER_UPDATE,
                        help="Use a smaller batch for a Craft screening pilot.")
    parser.add_argument("--extend", action="store_true",
                        help="Increase the update budget while keeping the existing wave schedule.")
    parser.add_argument("--workers-per-shard", type=int, default=2)
    parser.add_argument("--local-worker-budget", type=int,
                        help="Cap the number of native workers across local training shards.")
    parser.add_argument("--parallel-shards", type=int, default=DEFAULT_SHARDS, choices=(4, 8, 16, 32, 64))
    evaluation_mode = parser.add_mutually_exclusive_group()
    evaluation_mode.add_argument("--defer-benchmarks", action="store_true",
                        help="Leave the benchmark dispatch to the runner coordinating concurrent waves.")
    evaluation_mode.add_argument("--craft-quick", action="store_true",
                        help="Run only a 32-game mirrored Craft preview after training.")
    evaluation_mode.add_argument("--craft-first", action="store_true",
                                 help="Run a Craft preview and confirm positive results using additional Craft games.")
    parser.add_argument("--placement-trace", type=float, default=1.0,
                        help="Stage trace for bootstrapping placement returns from the critic.")
    parser.add_argument("--decision-trace", type=float, default=1.0,
                        help="Bootstrap between actions. With a stage trace, apply inside each preparation phase.")
    parser.add_argument("--round-feedback", type=float, default=0,
                        help="Mix PvP round results into placement training credit.")
    parser.add_argument("--round-feedback-craft-only", action="store_true",
                        help="Only use direct rounds against the three fixed scripted opponents for round credit.")
    parser.add_argument("--early-terminal-through", type=int, default=0,
                        help="Use the actual final placement for decisions through this stage.")
    parser.add_argument("--terminal-critic", action="store_true",
                        help="Fit the value function to terminal placement while bootstrapping the actor.")
    parser.add_argument("--expanded-critic", action="store_true")
    parser.add_argument("--expanded-observation", action="store_true", help="Give the actor the richer board and shop inputs.")
    parser.add_argument("--factorized-actions", action="store_true",
                        help="Learn the action kind and its legal target through separate distributions.")
    parser.add_argument("--preparation-history", action="store_true",
                        help="Add the learner's action counts for the current preparation phase.")
    parser.add_argument("--action-effects", action="store_true",
                        help="Add visible placement, lock, and end-preparation effects to native action features.")
    parser.add_argument("--expanded-entities", action="store_true", help="Give action targets their own unit, item, and shop inputs.")
    parser.add_argument("--expanded-move-intents", action="store_true",
                        help="Learn state-dependent logits for placement and replacement intents.")
    parser.add_argument("--expanded-late-board-effects", action="store_true",
                        help="Learn from native synergy and completed-item changes on late-game actions.")
    parser.add_argument("--expanded-preparation-revisit", action="store_true",
                        help="Learn move and switch target preferences from preparation layout history.")
    parser.add_argument("--expanded-stage20-town-economy", action="store_true",
                        help="Train only the native stage 20 TOWN economic kind head with terminal placement credit.")
    parser.add_argument("--expanded-early-market", action="store_true",
                        help="Train only native buy and remove logits during stage 4–8 fights.")
    parser.add_argument("--sparring-best-within-kind", action="store_true")
    parser.add_argument("--frozen-sparring", type=Path, nargs="+",
                        help="Rotate these fixed checkpoints instead of using recent training snapshots.")
    parser.add_argument("--scripted-opponent", type=Path, help="Use this project-owned policy in the opponent seats.")
    parser.add_argument("--scripted-participation", type=float, default=1,
                        help="Fraction of stages in which a fixed scripted opponent prepares.")
    parser.add_argument("--late-learners-from-stage", type=int, default=0,
                        help="Stage from 1 to 60 where two learners take over after a scripted opening.")
    parser.add_argument("--late-learners-through-stage", type=int, default=0,
                        help="Inclusive last takeover stage. With zero, learners keep playing to the end.")
    placement_credit = parser.add_mutually_exclusive_group()
    placement_credit.add_argument("--frozen-placement-credit", action="store_true",
                                  help="Share terminal credit between lobby placement and placement against frozen opponents.")
    placement_credit.add_argument("--craft-placement-credit", dest="frozen_placement_credit", action="store_const", const="craft",
                                  help="Blend final placement and placement against fixed scripted seats for the actor.")
    parser.add_argument("--scripted-seats", type=int, choices=(2, 3, 4), default=2,
                        help="Set the number of seats reserved for the fixed scripted policy.")
    parser.add_argument("--learner-seats", type=int, choices=(2, 4), default=4,
                        help="Use two learning seats and assign the other two to the frozen checkpoint.")
    parser.add_argument("--target-temperature", type=float, default=1,
                        help="Control exploration among legal targets within the selected action type.")
    parser.add_argument("--greedy-target-mix", type=float, default=0,
                        help="Mix ranked and sampled targets while preserving legal action kind probabilities.")
    parser.add_argument("--balance-preparation-states", action="store_true",
                        help="Balance each preparation phase by distinct native board and economy states.")
    parser.add_argument("--advantage-exponential", action="store_true",
                        help="Use centered exponential weights for terminal actor advantages.")
    parser.add_argument("--train-ranked-targets", action="store_true",
                        help="Collect rollouts with the benchmark target decoder.")
    parser.add_argument("--prep-reversal-penalty", type=float, default=0,
                        help="Apply an exploration penalty to immediate preparation reversals during training.")
    parser.add_argument("--actor-scale", type=float, default=8)
    parser.add_argument("--kind-actor-scale", type=float,
                        help="Override the action-kind step size for a factorized policy.")
    parser.add_argument("--late-option-readout-only", action="store_true",
                        help="Update the late nonlinear readout and critic while freezing the rest of the actor.")
    parser.add_argument("--both-option-readouts-only", action="store_true",
                        help="Update both nonlinear readouts and the critic while freezing the rest of the actor.")
    parser.add_argument("--early-readout-target-kl", type=float, default=0,
                        help="Calibrate the early readout independently in both-readout training.")
    parser.add_argument("--late-readout-target-kl", type=float, default=0,
                        help="Calibrate the late actor step against native policy menus after a synchronized update.")
    parser.add_argument("--late-readout-menus", "--readout-menus", type=Path, nargs="+",
                        help="Fixed native menu captures for an opt-in readout trust region.")
    parser.add_argument("--require-incumbent", "--require-parent", type=Path,
                        help="Require the starting weights to match the checkpoint in this registry.")
    parser.add_argument("--boat", action="store_true", help="Use included Boat starts when available.")
    parser.add_argument("--boat-only", action="store_true", help="Require every training shard to run on Boat.")
    parser.add_argument("--boat-hedge-after", type=float, default=0,
                        help="Retry a slow batch tail on spare Boat VMs after this many seconds.")
    parser.add_argument("--boat-inline-weights", action="store_true",
                        help="Send compressed weights in the same Boat request that starts each shard.")
    parser.add_argument("--boat-scp-weights", action="store_true",
                        help="Upload compressed weights over SCP on large Boat-only native waves.")
    parser.add_argument("--boat-cache-weights", action="store_true",
                        help="Send exact cached weights inline on Boat, with full SCP as the fallback.")
    parser.add_argument("--boat-retained-workers", action="store_true",
                        help="Reuse native subprocesses between updates on each retained Boat VM.")
    parser.add_argument("--boat-dynamic-shards", action="store_true",
                        help="Schedule fixed logical shards across a smaller shared Boat-only pool.")
    parser.add_argument("--boat-shards-per-vm", type=int, choices=(1, 2), default=1,
                        help="Run two independent retained 8-game shards on each shared Boat worker.")
    parser.add_argument("--reuse-boat-wave", type=int, help="Attach to idle workers started by this prior wave.")
    parser.add_argument("--share-boat-pool", action="store_true",
                        help="Use a running wave's installed workers in an isolated workspace.")
    parser.add_argument("--boat-pool", type=Path,
                        help="Worker registry for a preprovisioned shared Boat pool.")
    parser.add_argument("--boat-prepaid-cap", type=Decimal, default=Decimal("0"),
                        help="Explicit spending cap for extra starts from the prepaid wallet.")
    args = parser.parse_args()
    if args.both_option_readouts_only:
        if args.late_option_readout_only or args.expanded_stage20_town_economy or args.expanded_early_market:
            parser.error("Both-readout training requires exclusive optimizer scope.")
        if args.early_readout_target_kl or args.late_readout_target_kl or args.late_readout_menus:
            if (not 0 < args.early_readout_target_kl <= .05 or not 0 < args.late_readout_target_kl <= .05
                    or len(args.late_readout_menus or []) < 4
                    or not all(path.is_file() for path in args.late_readout_menus)):
                parser.error("Both-readout calibration requires two KL targets up to .05 and at least four native menu files.")
    elif args.early_readout_target_kl:
        parser.error("Early calibration requires both-readout training.")
    elif args.late_readout_target_kl or args.late_readout_menus:
        if (not args.late_option_readout_only or not 0 < args.late_readout_target_kl <= .05
                or len(args.late_readout_menus or []) < 4 or
                not all(path.is_file() for path in args.late_readout_menus)):
            parser.error("Late calibration requires late-readout-only training, a KL target up to .05, and at least four menu files.")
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
    if args.boat_cache_weights:
        args.boat_scp_weights = True
    if args.boat_scp_weights and (not args.boat_only or args.boat_inline_weights):
        parser.error("Compressed SCP requires Boat-only training with no inline weights.")
    if args.boat_retained_workers and (not args.boat_only or not args.share_boat_pool):
        parser.error("Retained native workers require a shared Boat-only pool.")
    if args.boat_dynamic_shards and (not args.boat_only or not args.share_boat_pool or args.boat_hedge_after):
        parser.error("Dynamic Boat shards require a shared Boat-only pool without speculative hedges.")
    if args.boat_shards_per_vm == 2 and (not args.boat_dynamic_shards or not args.boat_retained_workers
                                       or args.games_per_update // args.parallel_shards != 8):
        parser.error("Two shards per VM require dynamic retained Boat workers and 8 games per shard.")
    if (not 0 <= args.scripted_participation <= 1 or
            args.scripted_participation != 1 and not args.scripted_opponent):
        parser.error("Scripted participation needs a fixed scripted opponent and a fraction from zero to one.")
    if args.frozen_placement_credit and not args.scripted_opponent:
        parser.error("Opponent placement credit requires a scripted opponent.")
    if args.frozen_placement_credit == "craft" and (not args.both_option_readouts_only
            or args.scripted_seats not in (3, 4) or args.scripted_participation != 1):
        parser.error("Craft placement credit requires both readouts and three or four full-strength scripted seats.")
    if not 0 <= args.late_learners_from_stage <= 60 or args.late_learners_from_stage and (
            not args.scripted_opponent or args.scripted_participation != 1):
        parser.error("Training stage takeover requires a start stage from 1 to 60 and full-strength scripted opponents.")
    if not 0 <= args.late_learners_through_stage <= 60 or args.late_learners_through_stage and (
            not args.late_learners_from_stage or args.late_learners_through_stage < args.late_learners_from_stage):
        parser.error("The training takeover end stage must be at or after its start stage, and at most 60.")
    if args.scripted_seats != 2 and not args.scripted_opponent:
        parser.error("Changing the scripted seat count requires a scripted opponent.")
    if args.scripted_seats == 4 and (args.learner_seats != 4 or args.frozen_sparring or
            args.frozen_placement_credit is True or args.late_learners_from_stage or args.scripted_participation != 1):
        parser.error("Four scripted seats require four learners and a full-strength scripted opponent throughout the game.")
    if args.learner_seats != 4 and not args.scripted_opponent:
        parser.error("Two learner seats require a fixed scripted opponent.")
    if not 0 <= args.early_terminal_through <= 40 or args.early_terminal_through and (
        not args.boat_only or args.decision_trace == 1 or args.placement_trace != 1
    ):
        parser.error("Early terminal targets require an action-level trace and Boat-only training.")
    if args.frozen_sparring:
        if args.parallel_shards % len(args.frozen_sparring):
            parser.error("A frozen sparring pool requires an evenly divisible shard count.")
        if any(not path.is_file() for path in args.frozen_sparring):
            parser.error("Every frozen sparring checkpoint must exist.")
        args.frozen_sparring = tuple(path.resolve() for path in args.frozen_sparring)
        if len(set(args.frozen_sparring)) != len(args.frozen_sparring):
            parser.error("Frozen sparring checkpoints must be distinct.")
    if not isfinite(args.boat_hedge_after) or args.boat_hedge_after < 0 or args.boat_hedge_after and not args.boat_only:
        parser.error("Speculative retries require Boat-only training and a nonnegative timeout.")
    if args.games_per_update % args.parallel_shards or not 1 <= args.workers_per_shard <= args.games_per_update // args.parallel_shards:
        parser.error("Invalid number of workers per shard.")
    if args.local_worker_budget is not None and args.local_worker_budget < args.workers_per_shard:
        parser.error("The local worker budget must fit at least one shard.")
    if not isfinite(args.placement_trace) or not 0 <= args.placement_trace <= 1:
        parser.error("The placement trace must be between zero and one.")
    if not isfinite(args.decision_trace) or not 0 <= args.decision_trace <= 1:
        parser.error("The action trace must be between zero and one.")
    if not isfinite(args.round_feedback) or not 0 <= args.round_feedback <= .5:
        parser.error("Round feedback must be between zero and 0.5.")
    if args.round_feedback and (args.placement_trace != 1 or args.decision_trace != 1):
        parser.error("Round feedback requires both traces to be 1.")
    if args.round_feedback_craft_only and (
            not args.round_feedback or not args.scripted_opponent or args.scripted_seats not in (3, 4)
            or args.scripted_participation != 1):
        parser.error("Craft-only round feedback requires positive feedback and three or four full-strength scripted opponents.")
    if not 0 <= args.greedy_target_mix < 1 or args.greedy_target_mix and args.target_temperature != 1:
        parser.error("Greedy target mixing requires a fraction below one and ordinary target temperature.")
    if args.advantage_exponential and (args.placement_trace != 1 or args.decision_trace != 1
            or args.round_feedback or args.frozen_placement_credit):
        parser.error("Exponential actor advantages require unblended terminal placement credit.")
    if args.train_ranked_targets and (args.greedy_target_mix or args.target_temperature != 1):
        parser.error("Ranked training targets require the ordinary target temperature and no target mixing.")
    if args.train_ranked_targets and not (args.factorized_actions or
            json.loads(args.base.read_text()).get("factorizedActions") is True):
        parser.error("Ranked training targets require a factorized action policy.")
    if not isfinite(args.prep_reversal_penalty) or not 0 <= args.prep_reversal_penalty <= 2:
        parser.error("The preparation reversal penalty must be between zero and two.")
    if args.terminal_critic and args.placement_trace == args.decision_trace == 1:
        parser.error("Terminal critic supervision needs a bootstrapped actor trace.")
    if not isfinite(args.actor_scale) or not 0 < args.actor_scale <= 512:
        parser.error("The actor scale must be positive and at most 512.")
    if args.kind_actor_scale is not None and (
            not isfinite(args.kind_actor_scale) or not 0 < args.kind_actor_scale <= 512 or
            not (args.factorized_actions or json.loads(args.base.read_text()).get("factorizedActions") is True)):
        parser.error("An independent action-kind scale requires a factorized model and a scale in (0, 512].")
    revisit_base = json.loads(args.base.read_text())
    revisit = args.expanded_preparation_revisit or revisit_base.get("moveVisitReadout") is not None
    if revisit and (not (args.factorized_actions or revisit_base.get("factorizedActions") is True)
                    or args.placement_trace != 1 or args.decision_trace != 1 or args.round_feedback
                    or args.frozen_placement_credit or args.train_ranked_targets
                    or args.prep_reversal_penalty or args.late_option_readout_only):
        parser.error("Preparation revisit training requires stochastic factorized actions and unshaped terminal returns.")
    if args.expanded_early_market and (
            not (args.factorized_actions or revisit_base.get("factorizedActions") is True)
            or args.placement_trace != 1 or args.decision_trace != 1 or args.round_feedback
            or args.frozen_placement_credit or args.train_ranked_targets or args.advantage_exponential
            or args.balance_preparation_states or args.prep_reversal_penalty or args.late_option_readout_only
            or args.expanded_stage20_town_economy):
        parser.error("Early market requires a factorized policy and unshaped native terminal training.")
    if args.expanded_stage20_town_economy and (
            not (args.factorized_actions or revisit_base.get("factorizedActions") is True)
            or args.placement_trace != 1 or args.decision_trace != 1 or args.round_feedback
            or args.greedy_target_mix or args.target_temperature != 1 or args.advantage_exponential
            or args.balance_preparation_states or args.late_option_readout_only):
        parser.error("Stage 20 town economy requires factorized actions and ordinary terminal training.")
    if args.both_option_readouts_only and (
            not revisit_base.get("optionReadout") or revisit or args.decision_trace != 1
            or args.placement_trace != 1 and (not args.terminal_critic or args.frozen_placement_credit)
            or args.round_feedback and not args.round_feedback_craft_only or args.frozen_placement_credit is True):
        parser.error("Both-readout stage traces require terminal critic supervision and unblended placement credit.")
    if args.late_option_readout_only and not revisit_base.get("optionReadout"):
        parser.error("Late-only updates require a checkpoint with trainable nonlinear readouts.")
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
    if args.defer_benchmarks:
        return
    evaluation_args = [str(args.wave)]
    if args.boat:
        pool = args.boat_pool or folder / "active-boat.json"
        if pool.is_file():
            evaluation_args.extend(("--boat-pool", str(pool.resolve())))
    if args.boat_only:
        evaluation_args.append("--boat-only")
    if args.local_worker_budget is not None:
        evaluation_args.extend(("--local-worker-budget", str(args.local_worker_budget)))
    benchmarks = ["evaluate-craft"]
    if args.craft_quick or args.craft_first:
        evaluation_args.append("--quick" if args.craft_quick else "--craft-first")
        if args.boat_dynamic_shards:
            evaluation_args.append("--boat-dynamic-shards")
    elif (DIST / "incumbent.json").is_file():
        benchmarks.insert(0, "evaluate-incumbent")
    failures = [
        name for name in benchmarks
        if subprocess.run([sys.executable, f"full-match/{name}.py", *evaluation_args],
                          cwd=ROOT, env=ENV).returncode
    ]
    if failures:
        raise RuntimeError("Checkpoint saved. Benchmark failed for " + ", ".join(failures))


def run_wave(args, folder):
    games_per_shard = args.games_per_update // args.parallel_shards
    local_slots = Semaphore(max(1, (args.local_worker_budget or 16) // args.workers_per_shard))
    spec = {
        "updates": args.updates, "gamesPerUpdate": args.games_per_update,
        "base": str(args.base.resolve()), "sparring": str(args.sparring.resolve()),
        "firstSeed": args.seed, "parallelShards": args.parallel_shards, "workersPerShard": args.workers_per_shard,
    }
    if args.boat_dynamic_shards:
        spec["boatDynamicShards"] = True
    if args.boat_shards_per_vm > 1:
        spec["boatShardsPerVm"] = args.boat_shards_per_vm
    if args.boat_scp_weights:
        spec["boatScpWeights"] = True
    if args.boat_cache_weights:
        spec["boatCacheWeights"] = True
    if args.placement_trace != 1:
        spec["placementTrace"] = args.placement_trace
    if args.decision_trace != 1:
        spec["decisionTrace"] = args.decision_trace
    if args.round_feedback:
        spec["roundFeedback"] = args.round_feedback
    if args.round_feedback_craft_only:
        spec["roundFeedbackCraftOnly"] = True
    if args.prep_reversal_penalty:
        spec["prepReversalPenalty"] = args.prep_reversal_penalty
    if args.early_terminal_through:
        spec["earlyTerminalThrough"] = args.early_terminal_through
    if args.terminal_critic:
        spec["terminalCritic"] = True
    if args.expanded_critic:
        spec["expandedCritic"] = True
    if args.expanded_observation:
        spec["expandedObservation"] = True
    if args.factorized_actions:
        spec["factorizedActions"] = True
    if args.preparation_history:
        spec["preparationHistory"] = True
    if args.expanded_entities:
        spec["expandedEntities"] = True
    if args.expanded_move_intents:
        spec["expandedMoveIntents"] = True
    if args.expanded_late_board_effects:
        spec["expandedLateBoardEffects"] = True
    if args.expanded_preparation_revisit:
        spec["expandedPreparationRevisit"] = True
    if args.expanded_stage20_town_economy:
        spec["stage20TownEconomyOnly"] = True
    if args.expanded_early_market:
        spec["earlyMarketOnly"] = True
    if args.train_ranked_targets:
        spec["trainRankedTargets"] = True
    if args.advantage_exponential:
        spec["advantageExponential"] = True
    if args.balance_preparation_states:
        spec["balancePreparationStates"] = True
    if args.action_effects:
        spec["actionEffects"] = True
    if args.sparring_best_within_kind:
        spec["sparringBestWithinKind"] = True
    if args.frozen_sparring:
        spec["frozenSparring"] = [{"path": str(path), "sha256": sha256(path.read_bytes()).hexdigest()}
                                 for path in args.frozen_sparring]
    if args.actor_scale != 8:
        spec["actorScale"] = args.actor_scale
    if args.kind_actor_scale is not None:
        spec["kindActorScale"] = args.kind_actor_scale
    if args.late_option_readout_only:
        spec["lateOptionReadoutOnly"] = True
    if args.both_option_readouts_only:
        spec["bothOptionReadoutsOnly"] = True
    if args.early_readout_target_kl:
        spec["earlyReadoutTargetKl"] = args.early_readout_target_kl
    if args.late_readout_target_kl:
        spec["lateReadoutTargetKl"] = args.late_readout_target_kl
        spec["lateReadoutMenus"] = [sha256(path.read_bytes()).hexdigest() for path in args.late_readout_menus]
    if args.scripted_opponent:
        spec["scriptedOpponentSha256"] = sha256(args.scripted_opponent.read_bytes()).hexdigest()
    if args.scripted_seats != 2:
        spec["scriptedSeats"] = args.scripted_seats
    if args.learner_seats != 4:
        spec["learnerSeats"] = args.learner_seats
    if args.scripted_participation != 1:
        spec["scriptedParticipation"] = args.scripted_participation
    if args.frozen_placement_credit == "craft":
        spec["craftPlacementCredit"] = True
    elif args.frozen_placement_credit:
        spec["frozenPlacementCredit"] = True
    if args.late_learners_from_stage:
        spec["lateLearnersFromStage"] = args.late_learners_from_stage
    if args.late_learners_through_stage:
        spec["lateLearnersThroughStage"] = args.late_learners_through_stage
    if args.target_temperature != 1:
        spec["targetTemperature"] = args.target_temperature
    if args.greedy_target_mix:
        spec["greedyTargetMix"] = args.greedy_target_mix
    spec_file = folder / "local-plan.json"
    if spec_file.exists():
        previous = json.loads(spec_file.read_text())
        if previous != spec and not (
            args.extend and 0 < previous.get("updates", 0) < args.updates
            and {**previous, "updates": args.updates} == spec
        ):
            raise ValueError("The existing wave uses a different schedule.")
    pending_plan = spec_file.with_suffix(".pending")
    pending_plan.write_text(json.dumps(spec) + "\n")
    pending_plan.replace(spec_file)
    training_label = "direct self-play with Craft placement credit" if args.frozen_placement_credit == "craft" else "direct self-play"
    (folder / "label.txt").write_text(
        f"Wave {args.wave} · {args.updates * args.games_per_update:,}-game {training_label} · shared native gameplay action space\n"
    )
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
        if (args.expanded_critic or args.expanded_observation or args.expanded_entities or args.expanded_move_intents
                or args.expanded_late_board_effects or args.expanded_preparation_revisit or args.expanded_stage20_town_economy or args.expanded_early_market
                or args.action_effects
                or args.preparation_history or args.factorized_actions):
            initial = Path(scratch) / "initialized-network"
            extensions = ([f"--initialize-critic={base}"] if args.expanded_critic else [])
            if args.expanded_observation:
                extensions.append(f"--initialize-actor={base}")
            if args.expanded_entities:
                extensions.append(f"--initialize-entities={base}")
            if args.expanded_move_intents:
                extensions.append(f"--initialize-move-intents={base}")
            if args.expanded_late_board_effects:
                extensions.append(f"--initialize-late-board-effects={base}")
            if args.expanded_preparation_revisit:
                extensions.append(f"--initialize-preparation-revisit={base}")
            if args.expanded_stage20_town_economy:
                extensions.append(f"--initialize-stage20-town-economy={base}")
            if args.expanded_early_market:
                extensions.append(f"--initialize-early-market={base}")
            if args.action_effects:
                extensions.append(f"--initialize-action-effects={base}")
            if args.preparation_history:
                extensions.append(f"--initialize-preparation-history={base}")
            if args.factorized_actions:
                extensions.append(f"--initialize-factorized-actions={base}")
            subprocess.run(["node", str(bundle), *extensions, f"--output={initial}"],
                           cwd=ROOT, env=ENV, check=True)
            base = initial / "checkpoint.json"
        move_visit_training = json.loads(base.read_text()).get("moveVisitReadout") is not None
        checkpoints = [base]
        source_name = f"pac-wave-{args.reuse_boat_wave or args.wave}"
        if args.reuse_boat_wave is not None:
            registry = args.boat_pool or DIST / f"wave-{args.reuse_boat_wave}" / "active-boat.json"
            if registry.is_file():
                source_name = json.loads(registry.read_text())["directory"]
        source = Path(scratch) / source_name
        boat = WarmBoatPool(source, folder, args.boat_retained_workers, args.boat_scp_weights,
                            args.boat_shards_per_vm) if args.boat else None
        if boat:
            remote_bundle(source)
            if args.reuse_boat_wave is not None:
                try:
                    boat.adopt(DIST / f"wave-{args.reuse_boat_wave}", pool, args.share_boat_pool, args.boat_pool)
                except (OSError, ValueError, subprocess.SubprocessError) as error:
                    print(f"Could not reuse Boat workers: {error}", flush=True)
        quarantined_slots = set()
        try:
            for update in range(args.updates):
                batch = folder / f"update-{update + 1:02}"
                batch.mkdir(exist_ok=True)
                checkpoint = batch / "checkpoint.json"
                marker = batch / "report.json"
                if not marker.exists():
                    first = args.seed + update * args.games_per_update
                    seeds = range(first, first + args.games_per_update, games_per_shard)
                    model = checkpoints[-1]
                    opponent = checkpoints[update - 2] if update >= 2 else sparring
                    opponents = args.frozen_sparring or (opponent,)
                    batch_started = monotonic()
                    dispatch = []
                    cache_batch = WeightCacheBatch(Path(scratch) / f"cache-{update + 1}", ENV) if args.boat_cache_weights else None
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
                                if args.boat_scp_weights:
                                    with tarfile.open(weights.with_suffix(".tar.gz"), "w:gz", compresslevel=6) as archive:
                                        for file in sorted(weights.iterdir()):
                                            archive.add(file, arcname=file.name)
                                cached = cache_batch.prepare(weights) if cache_batch else None
                                dispatch.append((weights, packed_weights(weights) if args.boat_inline_weights else (), cached))
                    else:
                        active = set()

                    # Matched branches use the same seeds. Spread each seed's replicas across VMs.
                    slots = sorted(active)
                    if args.boat_dynamic_shards:
                        slots = [slot for slot in slots if slot not in quarantined_slots]
                        if len({boat.vms[slot]["id"] for slot in slots}) != len(slots):
                            raise ValueError("A dynamic Boat pool must list each VM once.")
                        if not slots:
                            raise RuntimeError("No healthy retained Boat workers for dynamic shards.")
                    elif args.boat_only and len(slots) < args.parallel_shards:
                        raise RuntimeError(f"Boat-only wave has {len(slots)} of {args.parallel_shards} required workers.")
                    rotation = args.wave * 11 if args.share_boat_pool and len(slots) >= args.parallel_shards else 0
                    if rotation:
                        rotation %= len(slots)
                        slots = slots[rotation:] + slots[:rotation]
                    standby = slots[args.parallel_shards:]
                    match_opponent = [(index + update) % len(opponents) for index in range(len(seeds))]

                    def run_shard(index, seed, assigned_slot=None, lane=0):
                        log = batch / f"{seed}.log"
                        out = batch / f"seed-{seed}"
                        if args.boat_only and (out / "rl-gradient.json").is_file() and not (out / "boat.txt").is_file():
                            out.replace(out.with_name(f"{out.name}.local-backup-{time_ns()}"))
                        if not (out / "rl-gradient.json").is_file():
                            if assigned_slot is not None:
                                remote = [assigned_slot]
                            else:
                                remote = [slots[index]] if rotation or args.boat_only else [index] if index in active else []
                                if args.boat_only and standby:
                                    retry = index % len(standby)
                                    remote.extend([standby[retry], standby[(retry + 1) % len(standby)]])
                            if remote:
                                weights, packed, cached = dispatch[match_opponent[index]]
                            for slot in dict.fromkeys(remote):
                                try:
                                    return boat.run(boat.vms[slot], weights, log, out, seed, games_per_shard,
                                                    args.placement_trace, args.sparring_best_within_kind,
                                                    args.target_temperature, args.decision_trace, packed, args.scripted_seats,
                                                    args.early_terminal_through, args.terminal_critic, args.greedy_target_mix, args.scripted_participation, args.late_learners_from_stage, args.frozen_placement_credit, args.round_feedback, args.late_learners_through_stage, args.round_feedback_craft_only, args.prep_reversal_penalty,
                                                    train_ranked_targets=args.train_ranked_targets,
                                                    advantage_exponential=args.advantage_exponential,
                                                    balance_preparation_states=args.balance_preparation_states,
                                                    learner_seats=args.learner_seats, stage20_town_economy_only=args.expanded_stage20_town_economy, early_market_only=args.expanded_early_market, cached_weights=cached,
                                                    both_option_readouts_only=args.both_option_readouts_only, lane=lane)
                                except (OSError, RuntimeError, ValueError, subprocess.SubprocessError, StopIteration) as error:
                                    if log.exists():
                                        log.replace(batch / f"{seed}.boat-failure-{slot}")
                                    print(f"Boat shard {seed} on slot {slot} failed: {error}", flush=True)
                            if args.boat_only:
                                raise RuntimeError(f"Boat-only shard {seed} has no completed remote attempt.")
                        with local_slots:
                            return local_with_retry(log, bundle, out, model, opponents[match_opponent[index]], seed,
                                                    games_per_shard, args.workers_per_shard,
                                                    args.placement_trace, args.sparring_best_within_kind,
                                                    args.scripted_opponent, args.target_temperature,
                                                    args.decision_trace, args.terminal_critic, args.greedy_target_mix,
                                                    args.scripted_participation, args.late_learners_from_stage,
                                                    args.frozen_placement_credit, args.round_feedback,
                                                    args.late_learners_through_stage, args.scripted_seats, args.round_feedback_craft_only, args.prep_reversal_penalty,
                                                    train_ranked_targets=args.train_ranked_targets,
                                                    advantage_exponential=args.advantage_exponential,
                                                    balance_preparation_states=args.balance_preparation_states,
                                                    learner_seats=args.learner_seats, stage20_town_economy_only=args.expanded_stage20_town_economy, early_market_only=args.expanded_early_market,
                                                    both_option_readouts_only=args.both_option_readouts_only)

                    hedge_count = hedge_wins = 0
                    if args.boat_dynamic_shards:
                        lanes = [(slot, lane) for lane in range(args.boat_shards_per_vm) for slot in slots]
                        results = collect_boat_dynamic(
                            pool, len(seeds), lanes,
                            lambda index, lane: run_shard(index, seeds[index], *lane), quarantined_slots,
                            physical_slot=lambda lane: lane[0],
                        )
                    elif args.boat_hedge_after and standby:
                        attempts = batch / f".attempts-{time_ns()}"
                        (attempts / "first").mkdir(parents=True)
                        (attempts / "backup").mkdir()

                        def cloud_attempt(index, backup=False, *, current_seeds=seeds, current_slots=slots,
                                          current_standby=standby, current_batch=batch, current_attempts=attempts,
                                          current_dispatch=dispatch, current_match_opponent=match_opponent):
                            seed = current_seeds[index]
                            out = current_batch / f"seed-{seed}"
                            gradient = out / "rl-gradient.json"
                            if gradient.is_file() and (out / "boat.txt").is_file():
                                verify_gradient(json.loads(gradient.read_text()), seed, games_per_shard,
                                                args.placement_trace, args.sparring_best_within_kind,
                                                args.scripted_opponent is not None, args.target_temperature,
                                                args.decision_trace, args.scripted_seats, args.early_terminal_through,
                                                args.terminal_critic, args.greedy_target_mix, args.scripted_participation,
                                                args.late_learners_from_stage, args.frozen_placement_credit,
                                                args.round_feedback, args.late_learners_through_stage, args.round_feedback_craft_only, args.prep_reversal_penalty,
                                                train_ranked_targets=args.train_ranked_targets,
                                                advantage_exponential=args.advantage_exponential,
                                                balance_preparation_states=args.balance_preparation_states,
                                                learner_seats=args.learner_seats, stage20_town_economy_only=args.expanded_stage20_town_economy, early_market_only=args.expanded_early_market)
                                return gradient, read_report(current_batch / f"{seed}.log", games_per_shard), True
                            directory = current_attempts / ("backup" if backup else "first")
                            slot = current_standby[index % len(current_standby)] if backup else current_slots[index]
                            weights, packed, cached = current_dispatch[current_match_opponent[index]]
                            return boat.run(boat.vms[slot], weights, directory / f"{seed}.log",
                                            directory / f"seed-{seed}", seed, games_per_shard,
                                            args.placement_trace, args.sparring_best_within_kind,
                                            args.target_temperature, args.decision_trace, packed, args.scripted_seats,
                                            args.early_terminal_through, args.terminal_critic, args.greedy_target_mix, args.scripted_participation, args.late_learners_from_stage, args.frozen_placement_credit, args.round_feedback, args.late_learners_through_stage, args.round_feedback_craft_only, args.prep_reversal_penalty,
                                            train_ranked_targets=args.train_ranked_targets,
                                            advantage_exponential=args.advantage_exponential,
                                            balance_preparation_states=args.balance_preparation_states,
                                            learner_seats=args.learner_seats, stage20_town_economy_only=args.expanded_stage20_town_economy, early_market_only=args.expanded_early_market, cached_weights=cached,
                                            both_option_readouts_only=args.both_option_readouts_only)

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
                    if any(report.get("prepReversalPenalty", 0) != args.prep_reversal_penalty for report in reports):
                        raise ValueError("Shard reports have different preparation reversal penalties.")
                    if any(report.get("trainRankedTargets", False) != args.train_ranked_targets for report in reports):
                        raise ValueError("Shard reports have different target selection settings.")
                    if any(report.get("advantageExponential", False) != args.advantage_exponential for report in reports):
                        raise ValueError("Shard reports have different actor advantage settings.")
                    if any(report.get("balancePreparationStates", False) != args.balance_preparation_states
                           for report in reports):
                        raise ValueError("Shard reports have different preparation state balancing.")
                    if any(report.get("stage20TownEconomyOnly", False) != args.expanded_stage20_town_economy for report in reports):
                        raise ValueError("Shard reports have different stage 20 town economy training scopes.")
                    if any(report.get("earlyMarketOnly", False) != args.expanded_early_market for report in reports):
                        raise ValueError("Shard reports have different early market training scopes.")
                    if any(report.get("learnerSeats", 4) != args.learner_seats for report in reports):
                        raise ValueError("Shard reports have different learner seat counts.")
                    collected_at = monotonic()
                    merge_options = [f"--actor-scale={args.actor_scale}"]
                    if args.kind_actor_scale is not None:
                        merge_options.append(f"--kind-actor-scale={args.kind_actor_scale}")
                    if args.late_option_readout_only:
                        merge_options.append("--late-option-readout-only")
                    if args.both_option_readouts_only:
                        merge_options.append("--both-option-readouts-only")
                    if args.expanded_stage20_town_economy:
                        merge_options.append("--stage20-town-economy-only")
                    if args.expanded_early_market:
                        merge_options.append("--early-market-only")
                    if args.frozen_sparring:
                        schedule = batch / "sparring-schedule.json"
                        schedule.write_text(json.dumps({seed: str(opponents[i]) for seed, i in zip(seeds, match_opponent)}))
                        merge_options.append(f"--sparring-schedule={schedule}")
                    proposal_name = "both-readouts-proposal.json" if args.both_option_readouts_only else "late-proposal.json"
                    merge_path = batch / proposal_name if args.late_readout_target_kl else checkpoint
                    merge = subprocess.run([str(BIN / "tsx"), "--tsconfig", "tsconfig.full.json",
                        "full-match/merge-gradients.ts", str(model), str(merge_path), ".65",
                        *map(str, gradients), *merge_options], cwd=ROOT, env=ENV, check=True,
                        text=True, stdout=subprocess.PIPE)
                    result = json.loads(merge.stdout.splitlines()[-1])
                    if args.late_readout_target_kl:
                        report = subprocess.run([str(BIN / "tsx"), "--tsconfig", "tsconfig.full.json",
                            "full-match/calibrate-late-readout.ts", str(model), str(merge_path), str(checkpoint),
                            str(args.late_readout_target_kl), "--project-coefficients",
                            *(["--both-option-readouts-only", f"--early-target-kl={args.early_readout_target_kl}"]
                              if args.both_option_readouts_only else []), *map(str, args.late_readout_menus)],
                            cwd=ROOT, env=ENV, check=True, text=True, stdout=subprocess.PIPE)
                        key = "bothReadoutCalibration" if args.both_option_readouts_only else "lateReadoutCalibration"
                        result[key] = json.loads(report.stdout.splitlines()[-1])
                        result["unscaledCheckpointHash"] = result.pop("checkpointHash")
                    if args.prep_reversal_penalty:
                        result["prepReversalPenalty"] = args.prep_reversal_penalty
                    if result.get("stage20TownEconomyOnly", False) != args.expanded_stage20_town_economy:
                        raise ValueError("Merged update has a different stage 20 town economy training scope.")
                    if result.get("bothOptionReadoutsOnly", False) != args.both_option_readouts_only:
                        raise ValueError("Merged update has a different both-readout optimizer scope.")
                    if args.both_option_readouts_only and (
                            result.get("placementTrace", 1) != args.placement_trace
                            or result.get("terminalCritic", False) != args.terminal_critic):
                        raise ValueError("Merged both-readout update has different stage credit settings.")
                    if result.get("earlyMarketOnly", False) != args.expanded_early_market:
                        raise ValueError("Merged update has a different early market training scope.")
                    if args.expanded_early_market and result.get("greedyTargetMix", 0) != args.greedy_target_mix:
                        raise ValueError("Merged early market update has a different greedy target mixture.")
                    if result.get("learnerSeats", 4) != args.learner_seats:
                        raise ValueError("Merged update has a different learner seat count.")
                    if result.get("moveVisitReadout", False) != move_visit_training:
                        raise ValueError("Merged update has different preparation revisit training settings.")
                    if move_visit_training:
                        if result.get("greedyTargetMix", 0) != args.greedy_target_mix:
                            raise ValueError("Merged revisit update has a different greedy target mixture.")
                        audit = Counter()
                        for report in reports:
                            audit.update(report["moveVisitAudit"])
                        result["moveVisitAudit"] = dict(audit)
                    if result["games"] != args.games_per_update:
                        raise ValueError("Synchronized update has the wrong game count.")
                    if args.boat_only and not all(remote):
                        raise ValueError("Boat-only wave received a local gradient.")
                    if args.round_feedback:
                        if any(report.get("roundFeedback") != args.round_feedback
                               or report.get("roundFeedbackCraftOnly", False) != args.round_feedback_craft_only
                               for report in reports):
                            raise ValueError("Shard reports have different round feedback.")
                        result["roundFeedback"] = args.round_feedback
                        if args.round_feedback_craft_only:
                            result["roundFeedbackCraftOnly"] = True
                        for metric in ("feedbackDecisions", "pvpRounds", "pvpWins"):
                            result[metric] = sum(report[metric] for report in reports)
                    if args.late_learners_through_stage:
                        for key in ("lateLearnersFromStage", "lateLearnersThroughStage"):
                            if any(report.get(key) != spec[key] for report in reports):
                                raise ValueError(f"Shard reports have different takeover stages for {key}.")
                            result[key] = spec[key]
                    if args.train_ranked_targets:
                        result["trainRankedTargets"] = True
                    if args.advantage_exponential:
                        result["advantageExponential"] = True
                    if args.balance_preparation_states:
                        result["balancePreparationStates"] = True
                    result["boatShards"] = sum(remote)
                    if all(remote) and all("boatTiming" in report for report in reports):
                        timing = {name: [report["boatTiming"][name] for report in reports]
                                  for name in ("weights", "command", "decode")}
                        if all("nativeSeconds" in report for report in reports):
                            timing["native"] = [report["nativeSeconds"] for report in reports]
                        result["boatTimings"] = {name: {"median": round(median(values), 3), "max": max(values)}
                                                 for name, values in timing.items()}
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
                    if args.boat_scp_weights:
                        result["scpBoatShards"] = sum(report.get("boatTiming", {}).get("scpWeights", False)
                                                      for report in reports)
                    if args.boat_cache_weights:
                        result["cachedBoatShards"] = sum(report.get("boatTiming", {}).get("cachedWeights", False)
                                                          for report in reports)
                        result["cacheFallbackBoatShards"] = sum(report.get("boatTiming", {}).get("cacheFallback", False)
                                                                 for report in reports)
                        bootstraps = [report["boatTiming"] for report in reports
                                      if report.get("boatTiming", {}).get("cacheBootstrapBytes", 0)]
                        result["cacheBootstrapShards"] = len(bootstraps)
                        result["cacheBootstrapBytes"] = sum(row["cacheBootstrapBytes"] for row in bootstraps)
                        if bootstraps:
                            times = [row["cacheBootstrapSeconds"] for row in bootstraps]
                            result["cacheBootstrapSeconds"] = {"median": round(median(times), 3), "max": max(times)}
                    if args.boat_retained_workers:
                        result["retainedBoatShards"] = sum(report.get("retainedNative", False) for report in reports)
                    result["newBoatStarts"] = len(fresh) if boat else 0
                    if args.boat_dynamic_shards:
                        result["dynamicBoatWorkers"] = len(slots)
                        result["quarantinedBoatWorkers"] = len(quarantined_slots)
                        if args.boat_shards_per_vm > 1:
                            result["boatShardsPerVm"] = args.boat_shards_per_vm
                            result["dynamicBoatLanes"] = len(lanes)
                    if boat:
                        boat.publish()
                    result["decisions"] = sum(report["decisions"] for report in reports)
                    for metric in ("latePrepDecisions", "openingSeatsReached"):
                        if all(metric in report for report in reports):
                            result[metric] = sum(report[metric] for report in reports)
                    result["checkpointFileSha256"] = sha256(checkpoint.read_bytes()).hexdigest()
                    temporary = marker.with_suffix(".tmp")
                    temporary.write_text(json.dumps(result) + "\n")
                    temporary.replace(marker)
                    print("PAC_RL_UPDATE=" + json.dumps(result), flush=True)
                else:
                    saved = json.loads(marker.read_text())
                    if saved.get("games") != args.games_per_update or not checkpoint.is_file():
                        raise ValueError(f"Incomplete completed update in {batch}")
                    if saved.get("stage20TownEconomyOnly", False) != args.expanded_stage20_town_economy:
                        raise ValueError(f"Completed update has different stage 20 town economy scope in {batch}")
                    if saved.get("earlyMarketOnly", False) != args.expanded_early_market:
                        raise ValueError(f"Completed update has different early market scope in {batch}")
                    if saved.get("craftPlacementCredit", False) != (args.frozen_placement_credit == "craft"):
                        raise ValueError(f"Completed update has different Craft placement credit in {batch}")
                    if args.expanded_early_market and saved.get("greedyTargetMix", 0) != args.greedy_target_mix:
                        raise ValueError(f"Completed early market update has a different greedy target mixture in {batch}")
                    if saved.get("moveVisitReadout", False) != move_visit_training:
                        raise ValueError(f"Completed update has different preparation revisit settings in {batch}")
                    if move_visit_training and saved.get("greedyTargetMix", 0) != args.greedy_target_mix:
                        raise ValueError(f"Completed revisit update has a different greedy target mixture in {batch}")
                    if saved.get("balancePreparationStates", False) != args.balance_preparation_states:
                        raise ValueError(f"Completed update has different preparation state balancing in {batch}")
                    if saved.get("advantageExponential", False) != args.advantage_exponential:
                        raise ValueError(f"Completed update has different actor advantage settings in {batch}")
                    if saved.get("learnerSeats", 4) != args.learner_seats:
                        raise ValueError(f"Completed update has a different learner seat count in {batch}")
                    if saved.get("kindActorScale") != args.kind_actor_scale:
                        raise ValueError(f"Completed update has a different action-kind scale in {batch}")
                    if saved.get("bothOptionReadoutsOnly", False) != args.both_option_readouts_only:
                        raise ValueError(f"Completed update has a different both-readout optimizer scope in {batch}")
                    if args.both_option_readouts_only and (
                            saved.get("placementTrace", 1) != args.placement_trace
                            or saved.get("terminalCritic", False) != args.terminal_critic):
                        raise ValueError(f"Completed both-readout update has different stage credit settings in {batch}")
                    if saved.get("lateOptionReadoutOnly", False) != args.late_option_readout_only:
                        raise ValueError(f"Completed update has a different nonlinear readout scope in {batch}")
                    if saved.get("trainRankedTargets", False) != args.train_ranked_targets:
                        raise ValueError(f"Completed update has different target selection in {batch}")
                    if saved.get("prepReversalPenalty", 0) != args.prep_reversal_penalty:
                        raise ValueError(f"Completed update has a different preparation reversal penalty in {batch}")
                    if args.round_feedback and (
                            saved.get("roundFeedback") != args.round_feedback
                            or saved.get("roundFeedbackCraftOnly", False) != args.round_feedback_craft_only):
                        raise ValueError(f"Completed update has different round feedback in {batch}")
                    if args.late_learners_through_stage and any(
                            saved.get(key) != spec[key] for key in ("lateLearnersFromStage", "lateLearnersThroughStage")):
                        raise ValueError(f"Completed update has different takeover stages in {batch}")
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
                "games": audit["trainingGames"], "medianActorCosine": audit["medianActorCosine"],
                **({"medianReadoutCosine": audit["medianReadoutCosine"]} if "medianReadoutCosine" in audit else {}),
            }), flush=True)
        except (OSError, ValueError, KeyError) as error:
            print(f"Gradient audit unavailable for completed Wave {args.wave}: {error}", flush=True)


if __name__ == "__main__":
    from native_fleet import dispatch_supported
    dispatch_supported("train-wave", "supports-wave", sys.argv[1:])
    main()
