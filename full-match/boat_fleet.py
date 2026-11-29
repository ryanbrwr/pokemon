#!/usr/bin/env python3
"""A Boat worker fleet that stays warm between runs.

  python3 full-match/boat_fleet.py up [240]  # warm the fleet before a run
  python3 full-match/boat_fleet.py status
  python3 full-match/boat_fleet.py down      # delete every registered worker
"""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
from queue import Queue
import re
import shutil
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Thread
from time import monotonic, sleep

from fleet_backend import WORKER_CAPACITY, worker_addon, stage_worker_addon, worker_backend_env

ROOT = Path(__file__).resolve().parents[1]
REGISTRY = ROOT / ".full-build/experiments/fleet.json"
WORKSPACE = "pac-fleet"
SIZE = 240  # The account allows 300 active sandboxes; the rest is headroom for other sessions.
# Each run gives its workers one more hour; a fleet nothing uses stops on its own an hour after its last run.
HOLD = ["--ttl", "3600"]
EXTRA_START_DOLLARS = 0.07  # Boat's most expensive extra-start bracket.
MAX_EXTRA_DOLLARS = 20.0  # Per boot, so a broken workspace cannot drain the extra-start allowance.
FAILED_BOOTS = 5  # Stop starting workers when this many fail before any becomes ready.


# Shards per worker at once. Two fill the cores one leaves idle at its tail, but only on workers nothing else uses: every
# run's Fleet hands out all workers, so on a shared fleet two slots per run stacked 48+ processes and two resident warm
# simulators (13 GB each with --stage-matched) on one 16-core, 32 GB worker and shards hit the 560 s timeout.
SLOTS = 1
# Shell function for shard scripts: `simulate BUNDLE ARGS...` plays an evaluation shard on a warm Node process for this
# bundle and slot, starting one if none is alive, so a shard skips process start, bundle load and JIT warm-up. It falls back
# to a fresh process if the daemon cannot take the shard, so a daemon fault never loses a shard.
SIMULATE = WORKER_CAPACITY + r"""
simulate() {
  bundle=$1; shift
  if [ -n "${PAC_WORKER:-}" ] && [ -x "$PAC_WORKER" ] && "$PAC_WORKER" --supports "$@" >/dev/null 2>&1; then
    "$PAC_WORKER" "$@" >&2
    return $?
  fi
  slot=""
  # At most two warm simulators per worker (each holds 17 Node processes); a third concurrent shard runs fresh.
  for candidate in 0 1; do
    lock="/tmp/pac-slot-$candidate.lock"
    # A shard killed by a timeout leaves its lock behind; a lock whose owner is gone is free.
    if [ -d "$lock" ] && ! kill -0 "$(cat "$lock/pid" 2>/dev/null || echo 0)" 2>/dev/null; then rm -rf "$lock"; fi
    if mkdir "$lock" 2>/dev/null; then echo $$ > "$lock/pid"; slot=$candidate; break; fi
  done
  if [ -z "$slot" ]; then node "$bundle" "$@" >&2; return; fi
  trap 'rm -rf "/tmp/pac-slot-'"$slot"'.lock"' EXIT
  release() { rm -rf "/tmp/pac-slot-$slot.lock"; }
  bundle_digest=$(sha256sum < "$bundle")
  addon=""
  addon_digest=""
  if [ "${PAC_RUST_COMBAT:-0}" = 1 ] || [ "${PAC_RUST_COMBAT_COMPARE:-0}" = 1 ] || [ "${PAC_RUST_GAME:-0}" = 1 ]; then
    addon=${PAC_SIM_NODE:-}
    if [ -z "$addon" ]; then
      base=$(dirname "$bundle")
      for candidate in "$base/pac_sim.node" "$base/sim-rs/node/pac_sim.node" \
        "$base/../sim-rs/node/pac_sim.node" "$PWD/sim-rs/node/pac_sim.node"; do
        if [ -f "$candidate" ]; then addon=$candidate; break; fi
      done
    fi
    addon_digest=$(sha256sum < "$addon") || return 1
    export PAC_SIM_NODE="$addon"
  fi
  worker_count=$(worker_capacity)
  sum=$(printf '%s\n' "$bundle_digest" "$addon_digest" "$addon" "$worker_count" "${PAC_RUST_COMBAT:-0}" \
    "${PAC_RUST_COMBAT_COMPARE:-0}" "${PAC_RUST_GAME:-0}" "${PAC_RUST_COMBAT_THREADS:-1}" "${PAC_RUST_COMBAT_STATS:-}" "${PAC_RUST_GAME_VERIFY_DIR:-}" | sha256sum)
  socket="/tmp/pac-eval-$slot.sock"
  state="/tmp/pac-eval-$slot.state"
  # Alive means the socket answers for this bundle. A recorded PID is not enough: setsid can fork, and a wrong PID made
  # every shard start another simulator while the old one (16 processes, up to 13 GB) kept running unseen.
  if [ "$(cat "$state" 2>/dev/null)" != "$sum" ] || ! node -e '
const socket = require("net").connect(process.argv[1]);
socket.on("connect", () => { socket.destroy(); process.exit(0) }); socket.on("error", () => process.exit(1));' "$socket"; then
    # A simulator holds up to 13 GB (with replay boards). Without room for one, play this shard fresh instead.
    if [ "$(awk '/MemAvailable/ { print int($2 / 1048576) }' /proc/meminfo)" -lt 16 ]; then
      release; node "$bundle" "$@" >&2; return
    fi
    pkill -f -- "--shard-socket=$socket" 2>/dev/null || true
    for _ in $(seq 1 50); do pgrep -f -- "--shard-socket=$socket" > /dev/null || break; sleep 0.1; done
    pkill -9 -f -- "--shard-socket=$socket" 2>/dev/null || true
    rm -f "$socket"
    setsid nohup node "$bundle" --evaluation-daemon "--shard-socket=$socket" "--workers=$worker_count" \
      > "/tmp/pac-eval-$slot.log" 2>&1 < /dev/null &
    echo "$sum" > "$state"
    for _ in $(seq 1 100); do [ -S "$socket" ] && break; sleep 0.1; done
  fi
  if node -e '
const net = require("net");
const socket = net.connect(process.argv[1], () => socket.end(JSON.stringify(process.argv.slice(2))));
let body = ""; socket.setEncoding("utf8"); socket.on("data", chunk => body += chunk);
socket.on("error", () => process.exit(2));
socket.on("close", () => { try { process.exit(JSON.parse(body).success ? 0 : 3) } catch { process.exit(4) } });
' "$socket" "$@"; then release; return; fi
  release
  echo "Warm simulator on slot $slot could not play this shard; using a fresh process." >&2
  node "$bundle" "$@" >&2
}
"""


def start_slots(quota, requested, spent):
    """Workers Boat can start now: included starts first, then paid extra starts within this boot's cap."""
    capacity = max(0, quota.get("maxActiveSandboxes", 0) - quota.get("activeSandboxes", 0))
    if not quota.get("canStart") or quota.get("nextStartDollars") is None:
        return 0
    if quota["nextStartDollars"] == 0:
        included = min(quota["starts"][period]["remaining"] for period in ("minute", "hour", "day"))
        return min(requested, capacity, included)
    extra = quota.get("keepGoing") or {}
    if not extra.get("enabled") or extra.get("capReached"):
        return 0
    affordable = int((MAX_EXTRA_DOLLARS - spent) // EXTRA_START_DOLLARS)
    return max(0, min(requested, capacity, 30, affordable))


def shard_games(total, workers, sizes=(64, 32, 16)):
    """Games per shard that finish a batch soonest. A worker plays 16 games at once, so a shard below 16 wastes cores.
    Measured: 64 games took 102 s as one shard and 135 s as four, so a shard start costs about a third of a game."""
    def cost(size):
        shards = -(-total // size)
        return -(-shards // workers) * (size / 16 + 1 / 3)
    return min(sizes, key=lambda size: (cost(size), -size))


def check_workspace(source):
    """Build the worker workspace here first, exactly as a worker's boot does, so a missing file fails in seconds
    on the Mac instead of after five minutes on every new worker."""
    with TemporaryDirectory(prefix="pac-fleet-check-") as temporary:
        copy = Path(temporary) / source.name
        shutil.copytree(source, copy)
        for link in (".upstream", ".full-upstream"):
            (copy / link).symlink_to(ROOT / link)
        build = subprocess.run([str(ROOT / ".upstream/node_modules/.bin/esbuild"), "full-match/self-play.ts", "--bundle",
                                "--platform=node", "--format=cjs", "--packages=external", "--tsconfig=tsconfig.full.json",
                                "--outfile=" + str(Path(temporary) / "check.cjs"), "--log-level=error"],
                               cwd=copy, capture_output=True, text=True, timeout=120)
        if build.returncode:
            raise RuntimeError("The worker workspace does not build, so no workers were started:\n" + build.stderr[-1500:])


class Fleet:
    """Reuses registered idle workers, boots only the shortfall in waves of thirty a minute, and hands out
    workers as soon as each is ready. The workspace holds only dependencies, so any bundle can be pushed to it."""

    def __init__(self, inputs, count, keep=True, slots=1):
        self.wave = runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
        self.boat, self.env = str(self.wave["BOAT"]), self.wave["ENV"]
        self.inputs, self.count, self.keep, self.slots = inputs, count, keep, slots
        addon = worker_addon(ROOT)
        stage_worker_addon(addon, inputs)
        self.backend_env = worker_backend_env(addon, f"/home/user/{WORKSPACE}/{inputs.name}")
        self.idle = Queue()
        self.failed = set()
        self.machines = []
        self.temporary = TemporaryDirectory(prefix="pac-fleet-")
        source = Path(self.temporary.name) / WORKSPACE
        self.wave["remote_bundle"](source, include_worker_addon=False)
        (REGISTRY.parent / "fleet-boot").mkdir(parents=True, exist_ok=True)
        self.pool = self.wave["WarmBoatPool"](source, REGISTRY.parent / "fleet-boot")
        self.workspace = WORKSPACE
        registered = json.loads(REGISTRY.read_text())["machines"] if REGISTRY.is_file() else []
        live = self.live()
        reused = [machine for machine in registered if machine in live][:count]
        self.booting = True
        # Push the run's inputs in the background: each worker takes shards as soon as its own push lands,
        # instead of the whole run waiting for the slowest of 240 pushes.
        self.installing = ThreadPoolExecutor(max_workers=60)
        for machine in reused:
            self.installing.submit(self.install, machine)
        self.installing.shutdown(wait=False)
        shortfall = count - len(reused)
        if shortfall > 0:
            check_workspace(source)
        print(f"Reusing {len(reused)} warm Boat workers. Starting {max(0, shortfall)} more.", flush=True)
        if shortfall > 0:
            granted = start_slots(self.wave["boat_quota"](), min(shortfall, 30), 0)
            if not granted and not reused:
                raise RuntimeError("Boat cannot start included workers right now. No workers were started.")
            Thread(target=self.boot, args=(shortfall,), daemon=True).start()
        else:
            self.booting = False

    def call(self, arguments, timeout, **options):
        return subprocess.run([self.boat, *arguments], cwd=ROOT, env=self.env, capture_output=True, text=True,
                              timeout=timeout, **options)

    def live(self):
        listing = self.call(["list", "--json", "--no-update"], 20, check=True)
        return {vm["id"] for vm in json.loads(listing.stdout)["sandboxes"] if vm["state"] == "idle"}

    def install(self, machine):
        try:
            self.call(["extend", *HOLD, "--no-update", machine], 20, check=True)
            self.call(["push", "--no-update", "--to", f"/home/user/{self.workspace}/{self.inputs.name}", machine,
                       str(self.inputs)], 120, check=True)
        except (OSError, subprocess.SubprocessError) as error:
            print(f"Boat worker {machine} could not be installed: {error}", flush=True)
            return
        self.machines.append(machine)
        for _ in range(self.slots):  # A machine is handed out once per concurrent shard it may run.
            self.idle.put(machine)

    def boot(self, shortfall):
        started, pending, failed, spent = 0, {}, 0, 0.0
        reused = len(self.machines)
        next_wave, deadline = monotonic(), monotonic() + 900
        installers = ThreadPoolExecutor(max_workers=30)
        while (started < shortfall or pending) and monotonic() < deadline:
            if failed >= FAILED_BOOTS and len(self.machines) <= reused:
                print(f"{failed} Boat workers failed to boot and none became ready. Starting no more.", flush=True)
                shortfall = started
            if started < shortfall and monotonic() >= next_wave:
                # Ask Boat each wave, so the start caps and other sessions' workers are respected.
                quota = self.wave["boat_quota"]()
                granted = start_slots(quota, min(shortfall - started, 30), spent)
                if quota.get("nextStartDollars"):
                    spent += granted * EXTRA_START_DOLLARS
                for index in range(started, started + granted):
                    pending[index] = self.pool.ensure(index, keep=True)
                started += granted
                next_wave = monotonic() + (62 if granted else 20)
            for index, vm in list(pending.items()):
                if self.pool.locate(vm):
                    installers.submit(self.install, vm["id"])
                    del pending[index]
                elif vm["process"].poll() not in (None, 0):
                    del pending[index]
                    failed += 1
                    errors = [line for line in vm["log"].read_text(errors="replace").splitlines() if "ERROR" in line or "Error:" in line]
                    print(f"Boat worker {index} failed to boot: {(errors or ['see ' + vm['log'].name])[0].strip()[:200]}", flush=True)
            sleep(1)
        installers.shutdown(wait=True)
        self.booting = False
        print(f"{len(self.machines)} Boat workers are ready.", flush=True)

    def run(self, script, name, arguments, timeout=560):
        """Play one shard on Boat only. A worker that fails is retired and another one takes the shard."""
        for _ in range(4):
            machine = self.idle.get(timeout=1200)
            while machine in self.failed:  # A retired worker's other slots are still queued; drop them.
                machine = self.idle.get(timeout=1200)
            try:
                response = self.call(["exec", "--no-update", "--timeout", str(timeout), "--cwd", self.workspace, machine, "--",
                                      "env", *self.backend_env, "sh", "-c", script, name, self.inputs.name, *map(str, arguments)], timeout + 40)
                # A long exec can print progress lines before its result; the result is the last JSON line.
                frame = json.loads([line for line in response.stdout.splitlines() if line.strip()][-1])
                if response.returncode or frame.get("success") is not True:
                    raise ValueError((frame.get("stderr") or frame.get("error") or response.stdout or response.stderr)[-400:])
                self.idle.put(machine)
                return frame["stdout"]
            except (OSError, ValueError, KeyError, IndexError, subprocess.SubprocessError) as error:
                if machine in self.machines:
                    self.machines.remove(machine)
                self.failed.add(machine)
                print(f"{name} shard {arguments} failed on {machine}: {str(error)[-300:]}", flush=True)
        raise RuntimeError(f"{name} shard {arguments} failed on four Boat workers.")

    def close(self):
        self.installing.shutdown(wait=True)
        booted = []
        for vm in self.pool.vms.values():
            identifier = vm.get("id")
            if not identifier and vm.get("log"):
                found = re.search(r"\b(bx_[a-z0-9]+)\b", vm["log"].read_text(errors="replace"))
                identifier = found and found[1]
            if identifier:
                booted.append(identifier)
            if vm.get("process") and vm["process"].poll() is None:
                vm["process"].terminate()
        if self.keep:
            # Healthy workers stay registered for the next run and stop on their own if none comes.
            with ThreadPoolExecutor(max_workers=30) as pool:
                list(pool.map(lambda machine: self.call(["extend", *HOLD, "--no-update", machine], 20),
                              self.machines))
            # Keep workers this run did not use. A run that asks for fewer workers than the fleet holds must not drop the rest.
            previous = json.loads(REGISTRY.read_text())["machines"] if REGISTRY.is_file() else []
            kept = self.machines + [machine for machine in previous if machine not in self.machines and machine not in self.failed]
            REGISTRY.write_text(json.dumps({"workspace": self.workspace, "machines": kept}) + "\n")
            # A worker dropped after a failed shard is no longer registered, so `down` would never reach it. Held workers
            # never stop on their own, so give it back a lifetime instead of leaving it running unseen.
            with ThreadPoolExecutor(max_workers=30) as pool:
                list(pool.map(lambda machine: self.call(["extend", "--ttl", "2700", "--no-update", machine], 20),
                              self.failed - set(self.machines)))
            retired = [machine for machine in booted if machine not in self.machines]
        else:
            retired = sorted(set(booted) | set(self.machines))
            REGISTRY.unlink(missing_ok=True)
        delete(self, retired)
        self.temporary.cleanup()


def delete(fleet, machines):
    def one(machine):
        try:
            fleet.call(["delete", "--yes", "--no-update", machine], 30)
        except (OSError, subprocess.SubprocessError):
            print(f"Delete Boat worker {machine} by hand.", flush=True)
    with ThreadPoolExecutor(max_workers=30) as pool:
        list(pool.map(one, machines))


def up(count):
    """Warm the fleet ahead of a run, since Boat starts only thirty workers a minute."""
    with TemporaryDirectory(prefix="pac-fleet-up-") as temporary:
        inputs = Path(temporary) / "warm"
        inputs.mkdir()
        fleet = Fleet(inputs, count)
        while fleet.booting:
            sleep(5)
        fleet.close()
        print(f"{len(fleet.machines)} Boat workers are warm.")


def main():
    if sys.argv[1:2] == ["up"]:
        return up(int(sys.argv[2]) if len(sys.argv) > 2 else SIZE)
    wave = runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
    registered = json.loads(REGISTRY.read_text())["machines"] if REGISTRY.is_file() else []
    listing = subprocess.run([str(wave["BOAT"]), "list", "--json", "--no-update"], cwd=ROOT, env=wave["ENV"],
                             capture_output=True, text=True, check=True, timeout=20)
    live = {vm["id"] for vm in json.loads(listing.stdout)["sandboxes"]}
    mine = [machine for machine in registered if machine in live]
    if sys.argv[1:] == ["down"]:
        for machine in mine:
            subprocess.run([str(wave["BOAT"]), "delete", "--yes", "--no-update", machine], cwd=ROOT, env=wave["ENV"],
                           capture_output=True, timeout=30)
        REGISTRY.unlink(missing_ok=True)
        print(f"Deleted {len(mine)} registered Boat workers.")
    else:
        print(f"{len(mine)} registered Boat workers are alive ({len(live)} sandboxes on the account).")


if os.environ.get("PAC_FLEET_REFERENCE") != "1":
    from native_fleet import FleetClient as Fleet, command as fleet_command, shard_games
    if __name__ == "__main__":
        native = fleet_command()
        os.execvp(native[0], [*native, *sys.argv[1:]])
elif __name__ == "__main__":
    main()
