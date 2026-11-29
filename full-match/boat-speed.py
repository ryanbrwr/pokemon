#!/usr/bin/env python3
"""Time simulator speed variants on Boat workers and check that every variant plays identical games."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    import sys
    if "--rust" in sys.argv[1:]:
        sys.argv.remove("--rust")
        dispatch_controller("boat-speed")

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import runpy
import subprocess
from tempfile import TemporaryDirectory

BENCH = r"""set -eu
sh setup.sh >&2
ln -sfn .upstream .full-upstream
export NODE_PATH="$PWD/.upstream/node_modules"
.upstream/node_modules/.bin/esbuild full-match/self-play.ts --bundle --platform=node --format=cjs --packages=external --tsconfig=tsconfig.full.json --outfile=.native-bundle.cjs --log-level=warning >&2
node full-match/build-native-cached.cjs cached.cjs >&2
play() {  # label bundle shards games-per-shard
  label=$1; bundle=$2; shards=$3; games=$4
  rm -rf "out-$label"; start=$(date +%s%3N)
  for index in $(seq 0 $((shards - 1))); do
    node "$bundle" --candidate=craft.json --opponent=craft.json --seed=$((1900000001 + index * games / 2)) \
      --validation-games=$games --workers=16 --output="out-$label/$index" >&2
  done
  elapsed=$(( $(date +%s%3N) - start ))
  digest=$(node -e '
const fs = require("fs"), crypto = require("crypto"); const [dir, shards] = [process.argv[1], Number(process.argv[2])];
const orders = []; for (let i = 0; i < shards; i++) for (const game of JSON.parse(fs.readFileSync(dir + "/" + i + "/validation.json")).validation[0].results) orders.push([game.seed, game.order]);
console.log(crypto.createHash("sha256").update(JSON.stringify(orders)).digest("hex").slice(0, 16) + " " + orders.length)' "out-$label" "$shards")
  echo "RESULT $label $elapsed $digest"
}
play cached-64 cached.cjs 1 64
PAC_NO_SCHEMA_TRACKING=1 play cached-notrack-64 cached.cjs 1 64
PAC_NO_SCHEMA_TRACKING=2 play cached-lean-64 cached.cjs 1 64
PAC_NO_SCHEMA_TRACKING=2 play cached-lean-128 cached.cjs 1 128
"""
FORK = Path(__file__).with_name("node-fork-probe.sh").read_text()


def main():
    wave = runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
    root = wave["ROOT"]

    def job(script):
        with TemporaryDirectory(prefix="pac-speed-") as temporary:
            stage = Path(temporary) / "pac-speed"
            wave["remote_bundle"](stage)
            (stage / "craft.json").write_text((root / "full-match/benchmark/practice-policy.json").read_text())
            (stage / "job.sh").write_text(script)
            response = subprocess.run([str(wave["BOAT"]), "run", "--personal", "--no-env", "--type", "xlarge", "--timeout", "840",
                                       "--no-update", "--push", str(stage), "--", "sh", "job.sh"],
                                      cwd=root, env=wave["ENV"], capture_output=True, text=True, timeout=900)
        return response

    with ThreadPoolExecutor(max_workers=3) as pool:
        first, second = pool.map(job, (BENCH, BENCH))
    for name, response in (("worker 1", first), ("worker 2", second)):
        print("==", name, "exit", response.returncode)
        lines = [line for line in response.stdout.splitlines() if line.startswith(("RESULT", "FORK_OK"))]
        print("\n".join(lines) or (response.stdout[-600:] + response.stderr[-1200:]))


if __name__ == "__main__":
    main()
