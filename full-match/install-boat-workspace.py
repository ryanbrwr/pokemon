#!/usr/bin/env python3
"""Install an isolated, compiled trainer on a retained Boat pool."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("install-workspace")

import argparse
from concurrent.futures import ThreadPoolExecutor
from decimal import Decimal
import json
from pathlib import Path
import re
import runpy
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic, sleep


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source_pool", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("namespace")
    parser.add_argument("--new-workers", type=int, default=0)
    parser.add_argument("--prepaid-cap", type=Decimal, default=Decimal(0))
    parser.add_argument("--min-ready", type=int, default=32)
    parser.add_argument("--cache-native-templates", action="store_true",
                        help="Compile the native trainer with its read-only Pokémon template cache.")
    args = parser.parse_args()
    if (not re.fullmatch(r"pac-[a-z0-9-]+", args.namespace) or not 0 <= args.new_workers <= 30
            or not 1 <= args.min_ready <= 300 or not args.prepaid_cap.is_finite() or args.prepaid_cap < 0):
        parser.error("Use a pac-* namespace, zero to 30 new workers, one to 300 required workers, and a nonnegative prepaid cap.")
    wave = runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
    original = json.loads(args.source_pool.read_text())
    args.output.mkdir(parents=True, exist_ok=True)
    if original["directory"] == args.namespace:
        parser.error("Use a new namespace to keep active trainers isolated.")
    boat = str(wave["BOAT"])
    env = wave["ENV"]
    root = wave["ROOT"]
    build_command = wave["CACHED_NATIVE_BUILD"] if args.cache_native_templates else wave["NATIVE_BUILD"]

    with TemporaryDirectory(prefix="pac-boat-source-") as temp, ThreadPoolExecutor(max_workers=32) as threads:
        bundle = Path(temp) / args.namespace
        wave["remote_bundle"](bundle, args.cache_native_templates)
        installed = wave["WarmBoatPool"](bundle, args.output)
        listing = subprocess.run([boat, "list", "--json", "--no-update"], cwd=root, env=env,
                                 capture_output=True, text=True, check=True, timeout=15)
        live = {vm["id"] for vm in json.loads(listing.stdout)["sandboxes"] if vm["state"] == "idle"}
        existing = {int(index): machine for index, machine in original["workers"].items() if machine in live}

        def install(entry):
            index, machine = entry
            try:
                subprocess.run([boat, "push", "--no-update", "--to", f"/home/user/{bundle.name}", machine, str(bundle)],
                               cwd=root, env=env, capture_output=True, check=True, timeout=45)
                response = subprocess.run([boat, "exec", "--no-update", "--timeout", "25", "--cwd", bundle.name, machine,
                    "--", "sh", "-c", """set -eu
test -d "$1/.upstream/node_modules"
ln -sfn "$1/.upstream" .upstream
ln -sfn "$1/.full-upstream" .full-upstream
""" + build_command, "initialize", f"/home/user/{original['directory']}"],
                    cwd=root, env=env, capture_output=True, text=True, check=True, timeout=35)
                if json.loads(response.stdout)["success"]:
                    return index, {"id": machine, "process": None}
            except (OSError, ValueError, subprocess.SubprocessError):
                pass
            return None

        if args.new_workers:
            count, cap = wave["available_boat_slots"](wave["boat_quota"](), args.new_workers, args.prepaid_cap)
            print(f"Starting {count} retained VMs with a prepaid reservation of at most {cap * count}.", flush=True)
            start = max(existing, default=-1) + 1
            for index in range(start, start + count):
                installed.ensure(index, keep=True)
        jobs = [threads.submit(install, entry) for entry in existing.items()]
        for job in jobs:
            entry = job.result()
            if entry:
                index, vm = entry
                installed.vms[index] = vm
        deadline = monotonic() + 150
        while not all(installed.locate(vm) for vm in installed.vms.values()) and monotonic() < deadline:
            sleep(2)
        ready = {index: vm for index, vm in installed.vms.items() if installed.locate(vm)}
        count = len(ready)
        if count < args.min_ready:
            installed.close()
            raise RuntimeError(f"Only {count} Boat workers installed the trainer.")
        owners = installed.vms
        try:
            installed.vms = ready
            installed.publish()
        finally:
            installed.vms = owners
            installed.close()
        print(f"{count} Boat workers are ready with a compiled native trainer.")


if __name__ == "__main__":
    main()
