#!/usr/bin/env python3
"""Time one shard's worth of Craft games on a fresh, dedicated Boat worker in four ways, and profile the fastest:

  cold      one process plays 64 games (the old arena path)
  warm      the same 64 games as four 16-game shards, two at a time, on warm simulators (boat_fleet.SIMULATE)
  gc        cold with a larger young generation for the garbage collector
  warm-gc   warm with the same flag

A dedicated worker keeps other sessions' jobs out of the timings. Every variant must produce identical games.
"""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    import sys
    if "--rust" in sys.argv[1:]:
        sys.argv.remove("--rust")
        dispatch_controller("boat-bench-warm")

from pathlib import Path
import json
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory

from boat_fleet import SIMULATE

BENCH = r"""set -eu
sh setup.sh >&2
ln -sfn .upstream .full-upstream
export NODE_PATH="$PWD/.upstream/node_modules"
export PAC_NO_SCHEMA_TRACKING=2
.upstream/node_modules/.bin/esbuild full-match/self-play.ts --bundle --platform=node --format=cjs --packages=external --tsconfig=tsconfig.full.json --outfile=self-play.cjs --log-level=warning >&2
""" + SIMULATE + r"""
SEED=1890000001
now() { date +%s%3N; }
orders() { node -e 'const r = require(process.argv[1]).validation[0].results; process.stdout.write(JSON.stringify(r.map(g => [g.seed, g.order])))' "$1/validation.json"; }
cold() {
  out=$(mktemp -d); start=$(now)
  node self-play.cjs --candidate=craft.json --opponent=craft.json --seed=$SEED --validation-games=64 --workers=16 "--output=$out" >&2
  echo "$1_MS $(( $(now) - start ))"; orders "$out" > "$1.json"
}
warm() {
  start=$(now); dirs=""
  for offset in 0 8 16 24; do
    out=$(mktemp -d); dirs="$dirs $out"
    ( simulate self-play.cjs --candidate=craft.json --opponent=craft.json --seed=$((SEED + offset)) --validation-games=16 --workers=16 "--output=$out" ) &
    [ "$offset" = 8 ] && wait
  done
  wait
  echo "$1_MS $(( $(now) - start ))"
  node -e 'const fs = require("fs"); const all = process.argv.slice(1).flatMap(d => require(d + "/validation.json").validation[0].results.map(g => [g.seed, g.order]));
all.sort((a, b) => a[0] - b[0]); process.stdout.write(JSON.stringify(all))' $dirs > "$1.json"
}
stopwarm() { for slot in 0 1; do kill "$(cut -d' ' -f2 /tmp/pac-eval-$slot.state 2>/dev/null)" 2>/dev/null || true; rm -f /tmp/pac-eval-$slot.*; done; sleep 1; }
cold COLD
warm WARM_FIRST
warm WARM
stopwarm
export NODE_OPTIONS="--max-semi-space-size=64"
cold GC
warm WARM_GC_FIRST
warm WARM_GC
stopwarm
unset NODE_OPTIONS
node -e 'const sort = f => JSON.stringify(require("./" + f).sort((a, b) => a[0] - b[0] || 0));
const base = sort("COLD.json"); for (const f of ["WARM.json", "WARM_FIRST.json", "GC.json", "WARM_GC.json"]) console.log("SAME_GAMES " + f + " " + (sort(f) === base));'
out=$(mktemp -d)
NODE_OPTIONS="--cpu-prof --cpu-prof-dir=$PWD/prof" node self-play.cjs --candidate=craft.json --opponent=craft.json --seed=$SEED --validation-games=16 --workers=16 "--output=$out" >&2
node -e '
const fs = require("fs"), path = require("path");
const group = new Map(), self = new Map(); let total = 0, worker = 0;
const lines = fs.readFileSync("self-play.cjs", "utf8").split("\n");
const origin = line => { for (let i = line; i >= 0 && i > line - 4000; i--) { const m = /^\/\/ (\S+\.(?:ts|js|cjs|mjs))$/.exec(lines[i] || ""); if (m) return m[1]; } return "bundle"; };
for (const file of fs.readdirSync("prof")) {
  const profile = JSON.parse(fs.readFileSync(path.join("prof", file), "utf8"));
  const nodes = new Map(profile.nodes.map(node => [node.id, node]));
  let busy = 0;
  profile.samples.forEach((id, index) => {
    const delta = profile.timeDeltas[index], frame = nodes.get(id).callFrame;
    const inBundle = frame.url.endsWith("self-play.cjs");
    const source = inBundle ? origin(frame.lineNumber) : frame.url.includes("node_modules/") ? "pkg:" + frame.url.split("node_modules/").pop().split("/").slice(0, 2).join("/") : (frame.url || frame.functionName);
    if (source === "(idle)" || source === "(program)") return;
    total += delta; busy += delta;
    group.set(source, (group.get(source) || 0) + delta);
    const name = (frame.functionName || "(anonymous)") + " @ " + source;
    self.set(name, (self.get(name) || 0) + delta);
  });
}
const show = (title, map, count) => { console.log(title); [...map].sort((a, b) => b[1] - a[1]).slice(0, count).forEach(([name, time]) => console.log((100 * time / total).toFixed(1).padStart(5) + "%  " + name)); };
console.log("BUSY_CPU_SECONDS " + (total / 1e6).toFixed(1));
show("BUSY CPU BY SOURCE", group, 20); show("BUSY CPU BY FUNCTION", self, 25);
'
"""


def main():
    wave = runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
    root = wave["ROOT"]
    with TemporaryDirectory(prefix="pac-bench-") as temporary:
        stage = Path(temporary) / "pac-bench"
        wave["remote_bundle"](stage)
        (stage / "craft.json").write_text((root / "full-match/benchmark/practice-policy.json").read_text())
        (stage / "bench.sh").write_text(BENCH)
        response = subprocess.run([str(wave["BOAT"]), "run", "--personal", "--no-env", "--type", "xlarge", "--timeout", "1500",
                                   "--no-update", "--push", str(stage), "--", "sh", "bench.sh"],
                                  cwd=root, env=wave["ENV"], capture_output=True, text=True, timeout=1600)
    output = root / ".full-build/experiments/bench-warm.log"
    output.write_text(response.stdout + "\n" + response.stderr[-4000:])
    print("\n".join(line for line in response.stdout.splitlines() if line.split(" ")[0].endswith("_MS") or
                    line.startswith(("SAME_GAMES", "BUSY", "  ", " ")) or "%" in line))
    if response.returncode:
        print(response.stderr[-3000:])


if __name__ == "__main__":
    main()
