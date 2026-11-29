#!/usr/bin/env python3
"""Profile one Craft shard on a Boat worker and print where simulator CPU time goes."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    import sys
    if "--rust" in sys.argv[1:]:
        sys.argv.remove("--rust")
        dispatch_controller("boat-profile")

from pathlib import Path
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory

PROFILE = r"""set -eu
sh setup.sh >&2
ln -sfn .upstream .full-upstream
export NODE_PATH="$PWD/.upstream/node_modules"
.upstream/node_modules/.bin/esbuild full-match/self-play.ts --bundle --platform=node --format=cjs --packages=external --tsconfig=tsconfig.full.json --outfile=.native-bundle.cjs --log-level=warning >&2
start=$(date +%s%3N)
NODE_OPTIONS="--cpu-prof --cpu-prof-dir=$PWD/prof" node .native-bundle.cjs --candidate=craft.json --opponent=craft.json \
  --seed=1900000001 --validation-games=16 --workers=16 --output=out "$@" >&2
echo "WALL_MS $(( $(date +%s%3N) - start ))"
node -e '
const fs = require("fs"), path = require("path");
const self = new Map(), group = new Map(); let total = 0;
const lines = fs.readFileSync(".native-bundle.cjs", "utf8").split("\n");
const origin = line => { for (let i = line; i >= 0 && i > line - 4000; i--) { const m = /^\/\/ (\S+\.(?:ts|js|cjs|mjs))$/.exec(lines[i] || ""); if (m) return m[1]; } return "bundle"; };
for (const file of fs.readdirSync("prof")) {
  const profile = JSON.parse(fs.readFileSync(path.join("prof", file), "utf8"));
  const nodes = new Map(profile.nodes.map(node => [node.id, node]));
  profile.samples.forEach((id, index) => {
    const delta = profile.timeDeltas[index]; const frame = nodes.get(id).callFrame; total += delta;
    const inBundle = frame.url.endsWith(".native-bundle.cjs");
    const source = inBundle ? origin(frame.lineNumber) : frame.url.includes("node_modules/") ? "pkg:" + frame.url.split("node_modules/").pop().split("/").slice(0, 2).join("/") : (frame.url || frame.functionName);
    const name = (frame.functionName || "(anonymous)") + " @ " + source + (inBundle ? ":" + frame.lineNumber : "");
    self.set(name, (self.get(name) || 0) + delta); group.set(source, (group.get(source) || 0) + delta);
  });
}
const show = (title, map, count) => { console.log(title); [...map].sort((a, b) => b[1] - a[1]).slice(0, count).forEach(([name, time]) => console.log((100 * time / total).toFixed(1).padStart(5) + "%  " + name)); };
console.log("CPU_SECONDS " + (total / 1e6).toFixed(1));
show("BY SOURCE", group, 28); show("BY FUNCTION", self, 40);
'
"""


def main():
    wave = runpy.run_path(str(Path(__file__).with_name("train-wave.py")))
    root = wave["ROOT"]
    with TemporaryDirectory(prefix="pac-profile-") as temporary:
        stage = Path(temporary) / "pac-profile"
        wave["remote_bundle"](stage)
        (stage / "craft.json").write_text((root / "full-match/benchmark/practice-policy.json").read_text())
        (stage / "profile.sh").write_text(PROFILE)
        response = subprocess.run([str(wave["BOAT"]), "run", "--personal", "--no-env", "--type", "xlarge", "--timeout", "900",
                                   "--no-update", "--push", str(stage), "--", "sh", "profile.sh", *sys.argv[1:]],
                                  cwd=root, env=wave["ENV"], capture_output=True, text=True, timeout=1000)
    print(response.stdout[-9000:])
    if response.returncode:
        print(response.stderr[-3000:])


if __name__ == "__main__":
    main()
