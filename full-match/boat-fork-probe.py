#!/usr/bin/env python3
"""Probe whether a warm Node process can be forked on a Boat worker, as a route to mid-game snapshots."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("boat-fork-probe")

from pathlib import Path
import runpy
import subprocess
from tempfile import TemporaryDirectory

speed = __import__("boat-speed")
SCRIPT = speed.FORK.replace("node --single-threaded probe.cjs", r"""for flags in "--single-threaded" "--single-threaded --jitless" ""; do
  rm -f branch-*.json
  echo "FLAGS [$flags]"
  node $flags probe.cjs 2>&1 | tail -12 || true
done
""")


def main():
    wave = runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
    with TemporaryDirectory(prefix="pac-fork-") as temporary:
        stage = Path(temporary) / "pac-fork"
        stage.mkdir()
        (stage / "job.sh").write_text(SCRIPT)
        response = subprocess.run([str(wave["BOAT"]), "run", "--personal", "--no-env", "--type", "xlarge", "--timeout", "300",
                                   "--no-update", "--push", str(stage), "--", "sh", "job.sh"],
                                  cwd=wave["ROOT"], env=wave["ENV"], capture_output=True, text=True, timeout=360)
    print(response.stdout[-4000:])
    print(response.stderr[-1500:])


if __name__ == "__main__":
    main()
