"""Package the Linux game and planner addon and forward its settings to worker processes."""
from hashlib import sha256
import os
from pathlib import Path
import shutil


# Embedded in both worker entry scripts. The hosting cgroup can have fewer CPUs
# than nproc reports, and each native planner process can consume multiple cores.
WORKER_CAPACITY = r"""
worker_capacity() {
  cores=$(nproc 2>/dev/null || echo 16)
  quota=max
  period=100000
  if [ -r /sys/fs/cgroup/cpu.max ]; then
    read -r quota period < /sys/fs/cgroup/cpu.max
  elif [ -r /sys/fs/cgroup/cpu/cpu.cfs_quota_us ]; then
    quota=$(cat /sys/fs/cgroup/cpu/cpu.cfs_quota_us)
    period=$(cat /sys/fs/cgroup/cpu/cpu.cfs_period_us)
  fi
  threads=1
  if [ "${PAC_RUST_COMBAT:-0}" = 1 ] || [ "${PAC_RUST_COMBAT_COMPARE:-0}" = 1 ]; then
    threads=${PAC_RUST_COMBAT_THREADS:-1}
  fi
  awk -v cores="$cores" -v quota="$quota" -v period="$period" -v threads="$threads" 'BEGIN {
    if (quota + 0 > 0 && period + 0 > 0 && quota / period < cores) cores = quota / period
    if (threads !~ /^[1-9][0-9]*$/) threads = 1
    workers = int(cores / threads)
    print (workers < 1 ? 1 : (workers > 16 ? 16 : workers))
  }'
}
"""


def worker_addon(root):
    """Resolve an opt-in worker build, checked against the digest produced after parity."""
    if not any(os.getenv(key) == "1" for key in ("PAC_RUST_COMBAT", "PAC_RUST_COMBAT_COMPARE", "PAC_RUST_GAME")):
        return None
    directory = root / "sim-rs/fleet/dist/linux-x64"
    path = directory / "pac_sim.node"
    manifest = directory / "SHA256SUMS"
    if not path.is_file() or not manifest.is_file():
        raise ValueError("Build and verify the Linux worker addon with sh sim-rs/fleet/build-linux.sh")
    digest = sha256(path.read_bytes()).hexdigest()
    if f"{digest}  {path.name}" not in manifest.read_text().splitlines():
        raise ValueError("Linux addon digest differs from its parity-verified build. Rebuild with sh sim-rs/fleet/build-linux.sh")
    return path, "pac_sim_" + digest + ".node"


def stage_worker_addon(addon, destination):
    if addon:
        source, name = addon
        packaged = destination / name
        shutil.copyfile(source, packaged)
        if "pac_sim_" + sha256(packaged.read_bytes()).hexdigest() + ".node" != name:
            raise ValueError("The Linux addon changed while staging the worker bundle")


def worker_backend_env(addon, directory):
    if not addon:
        return []
    _, name = addon
    settings = [f"PAC_SIM_NODE={Path(directory) / name}",
                "PAC_RUST_GAME=" + os.getenv("PAC_RUST_GAME", "0"),
                "PAC_RUST_COMBAT=" + os.getenv("PAC_RUST_COMBAT", "0"),
                "PAC_RUST_COMBAT_COMPARE=" + os.getenv("PAC_RUST_COMBAT_COMPARE", "0"),
                "PAC_RUST_COMBAT_THREADS=" + os.getenv("PAC_RUST_COMBAT_THREADS", "1")]
    if stats := os.getenv("PAC_RUST_COMBAT_STATS"):
        settings.append("PAC_RUST_COMBAT_STATS=" + stats)
    if audit := os.getenv("PAC_RUST_GAME_VERIFY_DIR"):
        settings.append("PAC_RUST_GAME_VERIFY_DIR=" + audit)
    return settings
