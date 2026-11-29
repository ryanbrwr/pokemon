"""Copy the current Linux worker build straight onto Boat workers (no arena run needed).

    cd full-match && python3 -m rl.install_worker --count 64 [--offset 0]
"""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
BOAT = str(ROOT / ".full-build/boat/boat")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--count", type=int, default=64)
    parser.add_argument("--offset", type=int, default=0)
    args = parser.parse_args()
    source = ROOT / "sim-rs/fleet/dist/linux-x64/pac-worker"
    digest = sha256(source.read_bytes()).hexdigest()
    stage = Path(tempfile.mkdtemp(prefix="pac-install-")) / f"w-{digest[:16]}"
    stage.mkdir()
    shutil.copy(source, stage / "pac-worker")
    listing = subprocess.run([BOAT, "list", "--json", "--no-update"], capture_output=True, text=True, check=True)
    live = {vm["id"] for vm in json.loads(listing.stdout)["sandboxes"] if vm["state"] == "idle"}
    registry = json.loads((ROOT / ".full-build/experiments/fleet.json").read_text())["machines"]
    machines = [m for m in registry if m in live][args.offset:args.offset + args.count]
    remote, final = f"/home/user/pac-fleet/w-{digest[:16]}", f"/home/user/pac-fleet/pac-worker-{digest}"

    def one(machine):
        for _ in range(3):
            try:
                subprocess.run([BOAT, "extend", "--ttl", "3600", "--no-update", machine], capture_output=True, timeout=60)
                check = subprocess.run([BOAT, "exec", "--no-update", "--timeout", "60", machine, "--", "sh", "-c",
                                        f"test -x {final} && echo ok"], capture_output=True, text=True, timeout=120)
                if "ok" in check.stdout:
                    return "had"
                if subprocess.run([BOAT, "push", "--no-update", "--to", remote, machine, str(stage)], capture_output=True,
                                  timeout=300, cwd=stage.parent).returncode:
                    continue
                done = subprocess.run([BOAT, "exec", "--no-update", "--timeout", "60", machine, "--", "sh", "-c",
                                       f"chmod +x {remote}/pac-worker && mv {remote}/pac-worker {final} && echo done"],
                                      capture_output=True, text=True, timeout=120)
                if "done" in done.stdout:
                    return "installed"
            except Exception:
                pass
        return "failed"

    with ThreadPoolExecutor(8) as pool:
        print(len(machines), dict(Counter(pool.map(one, machines))))


if __name__ == "__main__":
    main()
