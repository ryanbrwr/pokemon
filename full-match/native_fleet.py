"""Compatibility client for the pac-fleet Rust scheduler."""

from concurrent.futures import Future
import itertools
import json
import os
import shutil
from pathlib import Path
import subprocess
from threading import Lock, Thread

ROOT = Path(__file__).resolve().parents[1]


def cargo_command():
    return shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")


def build_local_worker():
    if os.environ.get("PAC_WORKER") or (ROOT / "sim-rs/target/release/pac-worker").is_file():
        return
    subprocess.run([cargo_command(), "build", "--quiet", "--release", "--locked",
                    "--manifest-path", str(ROOT / "sim-rs/Cargo.toml"),
                    "--bin", "pac-worker", "--bin", "pac-train"], check=True)


def command():
    configured = os.environ.get("PAC_FLEET_BIN")
    if configured:
        return [configured]
    binary = ROOT / "sim-rs/target/release/pac-fleet"
    if binary.is_file():
        return [str(binary)]
    return [cargo_command(), "run", "--quiet", "--release", "--manifest-path",
            str(ROOT / "sim-rs/fleet/Cargo.toml"), "--"]


class _Slots:
    def __init__(self, client):
        self.client = client

    def get(self, timeout=1200):
        return self.client.request("acquire", timeout=int(timeout))

    def put(self, machine):
        self.client.request("release", machine=machine)


class FleetClient:
    workspace = "pac-fleet"

    def __init__(self, inputs, count, keep=True, slots=1):
        self.inputs = Path(inputs)
        from fleet_backend import stage_worker_addon, worker_addon, worker_backend_env
        addon = worker_addon(ROOT)
        stage_worker_addon(addon, self.inputs)
        backend = worker_backend_env(addon, f"/home/user/pac-fleet/{self.inputs.name}")
        self._closed_machines = None
        self._lock = Lock()
        self._ids = itertools.count()
        startup = Future()
        self._pending = {None: startup}
        self._process = subprocess.Popen([*command(), "serve", str(self.inputs.resolve()),
            str(count), str(int(keep)), str(slots)], cwd=ROOT, text=True, encoding="utf8",
            env={**os.environ, "PAC_FLEET_SCRIPT_WORKSPACE": "1", "PAC_FLEET_SCRIPT_ENV": json.dumps(backend)},
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=1)
        self.idle = _Slots(self)
        self._reader = Thread(target=self._read, daemon=True)
        self._reader.start()
        startup.result()

    def _read(self):
        try:
            for line in self._process.stdout:
                response = json.loads(line)
                with self._lock:
                    future = self._pending.pop(response["id"])
                if "error" in response:
                    future.set_exception(RuntimeError(response["error"]))
                else:
                    future.set_result(response["result"])
        finally:
            with self._lock:
                pending = list(self._pending.values())
                self._pending.clear()
            for future in pending:
                future.set_exception(RuntimeError("pac-fleet closed the connection"))

    def request(self, op, **options):
        future = Future()
        with self._lock:
            request_id = next(self._ids)
            self._pending[request_id] = future
            try:
                self._process.stdin.write(json.dumps(dict(id=request_id, op=op, **options)) + "\n")
                self._process.stdin.flush()
            except OSError:
                self._pending.pop(request_id)
                raise
        return future.result()

    @property
    def machines(self):
        return self._closed_machines if self._closed_machines is not None else self.request("info")["machines"]

    @property
    def booting(self):
        return self.request("info")["booting"]

    def run(self, script, name, arguments, timeout=560):
        return self.request("run", script=script, name=name, args=list(map(str, arguments)), timeout=timeout)

    def call(self, arguments, timeout, **options):
        reply = self.request("call", args=list(map(str, arguments)), timeout=timeout)
        result = subprocess.CompletedProcess(arguments, **reply)
        if options.get("check"):
            result.check_returncode()
        return result

    def close(self):
        if self._closed_machines is not None:
            return
        self._closed_machines = self.machines
        try:
            return self.request("close")
        finally:
            self._process.stdin.close()
            self._process.wait()
            self._reader.join()


def shard_games(total, workers, sizes=(64, 32, 16)):
    result = subprocess.run([*command(), "shard-games", str(total), str(workers), *map(str, sizes)],
                            cwd=ROOT, text=True, capture_output=True, check=True)
    return int(result.stdout)


def dispatch_controller(operation):
    """Run a Rust controller operation without opening a fleet lease."""
    import sys
    if os.environ.get("PAC_FLEET_REFERENCE") == "1":
        return
    cmd = command()
    os.execvp(cmd[0], [*cmd, operation, *sys.argv[1:]])


def dispatch_supported(operation, probe, args):
    """Select a verified native invocation before the reference process mutates its output."""
    if os.environ.get("PAC_FLEET_REFERENCE") == "1" or any(x in {"-h", "--help"} for x in args):
        return
    build_local_worker()
    native = command()
    result = subprocess.run([*native, probe, *args], cwd=ROOT, capture_output=True, text=True)
    if result.returncode == 0:
        os.execvp(native[0], [*native, operation, *args])
    if os.environ.get("PAC_FLEET_NATIVE_ONLY", "1") == "1":
        raise SystemExit(result.stderr.strip() or "Native worker rejected the requested invocation")


def dispatch_research(mode):
    """Keep installed Python entry points compatible with the native research runner."""
    import sys
    if os.environ.get("PAC_FLEET_REFERENCE") == "1" or "--help" in sys.argv[1:]:
        return
    binary = Path(os.environ.get("PAC_ARENA_BIN", ROOT / "sim-rs/target/release/pac-arena"))
    cmd = [str(binary)] if binary.exists() else [cargo_command(), "run", "--quiet", "--release", "--manifest-path",
        str(ROOT / "sim-rs/arena/Cargo.toml"), "--"]
    if mode in {"arena", "loop", "prep-ablation", "craft-corpus", "control-swap"}:
        build_local_worker()
        probe = subprocess.run([*cmd, "supports-" + mode, *sys.argv[1:]], capture_output=True, text=True)
        if probe.returncode:
            if os.environ.get("PAC_FLEET_NATIVE_ONLY", "1") == "1":
                raise SystemExit(probe.stderr.strip() or "Native research request unsupported")
            return
    os.execvp(cmd[0], [*cmd, mode, *sys.argv[1:]])

def dispatch_fit(mode):
    """Execute a standalone numerical fit from its original working directory."""
    import sys
    if os.environ.get("PAC_FLEET_REFERENCE") == "1" or any(x in {"-h", "--help"} for x in sys.argv[1:]):
        return
    binary = Path(os.environ.get("PAC_FIT", ROOT / "sim-rs/research/target/release/pac-fit"))
    cmd = [str(binary)] if binary.exists() else [cargo_command(), "run", "--quiet", "--release", "--manifest-path",
        str(ROOT / "sim-rs/research/Cargo.toml"), "--"]
    if mode == "value":
        os.environ.setdefault("PAC_VALUE_DIR", str(ROOT / ".full-build/experiments/value-search"))
    os.execvp(cmd[0], [*cmd, mode, *sys.argv[1:]])
