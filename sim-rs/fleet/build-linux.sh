#!/bin/sh
# Build the addon against glibc 2.31, then compare against the fleet Node on Linux.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
sim=$(cd "$here/.." && pwd)
lab=$(cd "$sim/.." && pwd)
# Cargo's incremental directory and the published asset set are shared by releases.
# Hold one host-local lock across compilation, parity tests and publication.
mkdir -p "$sim/target-linux"
if [ "${PAC_LINUX_BUILD_LOCKED:-}" != "$sim/target-linux" ]; then
  exec python3 - "$0" "$sim/target-linux" <<'PYTHON'
import fcntl, os, sys
script, directory = sys.argv[1:]
fd = os.open(os.path.join(directory, ".release.lock"), os.O_RDWR | os.O_CREAT, 0o600)
fcntl.flock(fd, fcntl.LOCK_EX)
os.set_inheritable(fd, True)
os.environ["PAC_LINUX_BUILD_LOCKED"] = directory
os.execv("/bin/sh", ["sh", script])
PYTHON
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/pac-linux.XXXXXX")
trap 'rm -rf "$work"' EXIT
# The Rust library, both bindings and their validators must use one revision even
# when a port is being updated while the container compiles the workspace.
source="$work/source"
mkdir -p "$source" "$sim/target-linux"
(cd "$sim" && rsync -a --exclude='*.node' --exclude='*.dylib' --exclude='*.so' --exclude='__pycache__' \
  --exclude='/game-parity/data' --exclude='/game-parity/.build' \
  Cargo.toml Cargo.lock build.rs src data examples tests node cabi arena game-parity "$source/")
mkdir -p "$source/parity" "$source/game-parity/data" "$source/target-linux" "$source/fleet/fixtures"
cp -R "$sim/parity/math" "$source/parity/"
mkdir -p "$source/research"
cp "$sim/research/Cargo.toml" "$sim/research/Cargo.lock" "$source/research/"
cp -R "$sim/research/src" "$source/research/"
cp "$here/Cargo.toml" "$source/fleet/"
cp -R "$here/src" "$source/fleet/"
# The path inside Docker is the same for all snapshots. An older snapshot can
# finish compiling after a replacement source was edited. Fingerprint contents
# before relying on Cargo's timestamp-based incremental checks.
python3 - "$source" "$sim/target-linux/.snapshot-times.json" "$lab" <<'PYTHON'
import hashlib, json, os, pathlib, sys, time
source, manifest, lab = map(pathlib.Path, sys.argv[1:])
previous = json.loads(manifest.read_text()) if manifest.exists() else {}
current = {}
now = time.time_ns()

def stamp(path, key, digest):
    old = previous.get(key)
    modified = old[1] if old and old[0] == digest else now
    os.utime(path, ns=(modified, modified))
    current[key] = [digest, modified]

for path in sorted(source.rglob("*")):
    key = str(path.relative_to(source))
    if path.is_dir():
        stamp(path, key + "/", sorted(child.name for child in path.iterdir()))
    elif path.is_file():
        digest = hashlib.sha256(path.read_bytes())
        if key == "fleet/src/runtime_bench.rs":
            digest.update((lab / "full-match/node-fork-probe.sh").read_bytes())
        stamp(path, key, digest.hexdigest())

# Record the inputs Cargo is about to see, including builds that fail verification.
temporary = manifest.with_suffix(".tmp")
temporary.write_text(json.dumps(current))
os.replace(temporary, manifest)
PYTHON
ln -s "$lab/.full-upstream" "$work/.full-upstream"
cp "$here/fixture-calendar.cjs" "$work/fixture-calendar.cjs"
cp "$here/fixture-uuid.cjs" "$work/fixture-uuid.cjs"
# Reset the deterministic provider at the same seeded room boundary as Rust.
(cd "$lab/full-match" && sed 's/Math.random = rng(seed)$/Math.random = rng(seed); process._resetPracticeUUID()/' calibrate.ts |
  "$lab/.upstream/node_modules/.bin/esbuild" --loader=ts --sourcefile=calibrate.ts --bundle --platform=node --format=cjs \
    --packages=external --tsconfig="$lab/tsconfig.full.json" --outfile="$work/calibration.cjs" --log-level=warning)
"$lab/.upstream/node_modules/.bin/esbuild" "$lab/full-match/self-play.ts" --bundle --platform=node --format=cjs \
  --packages=external --tsconfig="$lab/tsconfig.full.json" --outfile="$work/self-play.cjs" --log-level=warning
build=pac-sim-build:bullseye
runtime=pac-sim-test:node24.22.1
docker build -q --platform linux/amd64 -t "$build" -f "$here/Dockerfile.build" "$here" >/dev/null
docker build -q --platform linux/amd64 -t "$runtime" -f "$here/Dockerfile.test" "$here" >/dev/null
# A git worktree links .upstream, parity data and the like to the main checkout (setup-worktree.sh). Those links
# dangle inside the container, so mount each link's target at the link's own path.
set --
for link in .upstream .full-upstream node_modules sim-rs/parity/data sim-rs/node/fixtures; do
  if [ -L "$lab/$link" ]; then
    set -- "$@" -v "$(cd "$lab/$link" && pwd -P):/lab/$link:ro"
  fi
done
linked=$*
container() {
  # shellcheck disable=SC2086
  docker run --rm --platform linux/amd64 $linked -v "$lab:/lab:ro" -v "$source:/lab/sim-rs:ro" \
    -v "$sim/parity:/lab/sim-rs/parity:ro" -v "$source/parity/math:/lab/sim-rs/parity/math:ro" -v "$sim/game-parity/data:/lab/sim-rs/game-parity/data:ro" \
    -v "$here/fixtures:/lab/sim-rs/fleet/fixtures:ro" -v "$sim/target-linux:/lab/sim-rs/target-linux" -v "$work:/check" \
    -v pac-cargo-registry:/usr/local/cargo/registry -e CARGO_TARGET_DIR=/lab/sim-rs/target-linux \
    -e NODE_PATH=/lab/.upstream/node_modules -w /lab/sim-rs "$@"
}
container "$build" sh -ec '
  cargo build --locked --release -p pac_sim -p pac_sim_node -p pac_sim_cabi -p pac-fleet -p pac-arena \
    --lib --example v8_math_check --bin game-replay --bin pac-worker --bin pac-train --bin pac-fleet --bin pac-arena
  cargo build --locked --release --manifest-path research/Cargo.toml
  objcopy --strip-debug target-linux/release/pac-arena /check/pac-arena
  objcopy --strip-debug target-linux/release/pac-fit /check/pac-fit
  objcopy --strip-debug target-linux/release/pac-fleet /check/pac-fleet
  objcopy --strip-debug target-linux/release/pac-worker /check/pac-worker
  objcopy --strip-debug target-linux/release/pac-train /check/pac-train
  objcopy --strip-debug target-linux/release/libpac_sim_node.so /check/pac_sim.node
  objcopy --strip-debug target-linux/release/libpac_sim_cabi.so /check/libpac_sim_cabi.so
  objcopy --strip-debug target-linux/release/game-replay /check/game-replay
  cp cabi/pac_sim.py cabi/pac_game.h /check/'
verify_math_and_rust() {
container "$runtime" sh -ec '
  node - <<JS
const fs = require("node:fs")
const sample = fs.readFileSync("parity/data/pow-sample.bin")
const overrides = []
for (let i = 0; i < sample.length; i += 24) {
  const original = sample.readBigUInt64LE(i + 16)
  sample.writeDoubleLE(Math.pow(sample.readDoubleLE(i), sample.readDoubleLE(i + 8)), i + 16)
  const bits = sample.readBigUInt64LE(i + 16)
  if (bits !== original) overrides.push((i / 24) + " " + bits.toString(16).padStart(16, "0"))
}
if (overrides.join("\n") + "\n" !== fs.readFileSync("parity/math/linux-x64-pow-overrides.txt", "utf8"))
  throw Error("Worker pow observations differ from the checked Linux fixture")
fs.writeFileSync("/check/worker-pow.bin", sample)
JS
  mkdir /check/matter
  (cd /lab && node sim-rs/game-parity/matter/body-oracle.cjs /check/matter/bodies.json &&
    node sim-rs/game-parity/matter/engine-oracle.cjs /check/matter/engine.json)
  cmp game-parity/matter/bodies.json /check/matter/bodies.json
  cmp game-parity/matter/linux-x64/engine.json /check/matter/engine.json
  node parity/math/sample.cjs /check/math.bin
  target-linux/release/examples/v8_math_check /check/math.bin
  node node/verify-lineup.cjs /check/pac_sim.node
  node -e "const m = require(\"/check/pac_sim.node\"); if (typeof m.runFightsSync !== \"function\" || typeof m.chooseFormation !== \"function\") process.exit(1)"'
container "$build" env PAC_V8_POW_SAMPLE=/check/worker-pow.bin PAC_MATTER_FIXTURES=/check/matter \
  cargo test --locked --release -p pac_sim --lib --test live_board_effects
}
verify_calibration() {
container "$runtime" sh -ec '
  cd /lab
  PAC_RUST_GAME=0 PAC_RUST_COMBAT=0 PAC_FULL_POLICY=full-match/benchmark/craft-v6.json node -r /check/fixture-uuid.cjs /check/calibration.cjs --seed=92512 --finish-history=full-match/benchmark/elite-coach-lineups.json --finish-stages=24,28 --collect-file=/check/calibration-js.json
  PAC_RUST_COMBAT=0 /check/pac-worker --calibration-capture --policy=full-match/benchmark/craft-v6.json --seed=92512 --collect-file=/check/calibration-rs.json
  cmp /check/calibration-js.json /check/calibration-rs.json
  echo "Linux full calibration captures matched byte-for-byte"'
}
verify_game_and_bindings() {
# Run the pinned upstream oracle on the same worker runtime, retaining JS package imports.
"$lab/.upstream/node_modules/.bin/esbuild" "$sim/parity/oracle.ts" --bundle --platform=node --format=cjs \
  --packages=external --tsconfig="$lab/tsconfig.full.json" --outfile="$work/oracle.cjs" --log-level=warning
awk 'NR % 34 == 1' "$sim/parity/data/cases.jsonl" > "$work/sample.jsonl"
container "$runtime" sh -ec '
  node /check/oracle.cjs /check/sample.jsonl /check/oracle.jsonl
  node - <<JS
const fs = require("node:fs")
const addon = require("/check/pac_sim.node")
const output = fs.openSync("/check/rust.jsonl", "w")
for (const line of fs.readFileSync("/check/sample.jsonl", "utf8").trimEnd().split("\n")) {
  const result = JSON.parse(addon.runFight(line, true))
  if (result.error || result.unsupported.length || !result.trace) throw Error(JSON.stringify(result))
  fs.writeSync(output, JSON.stringify(result.trace) + "\n")
}
fs.closeSync(output)
JS
  python3 - <<PY
import json, sys
sys.path.insert(0,"parity")
from compare import first_divergence
from itertools import zip_longest
with open("/check/sample.jsonl") as cases, open("/check/oracle.jsonl") as oracle, open("/check/rust.jsonl") as rust:
    for count, rows in enumerate(zip_longest(cases, oracle, rust), 1):
        case, expected, actual = map(json.loads, rows)
        if expected.get("error") or actual.get("unsupported") or case["id"] != expected["id"] or expected["id"] != actual["id"]:
            raise SystemExit(f"Invalid or unsupported trace at row {count}")
        difference = first_divergence(expected, actual)
        if difference:
            raise SystemExit(f"Row {count}: {difference}")
print(f"{count} Linux combat traces matched")
PY'
container "$runtime" python3 -c '
import json, sys
sys.path.insert(0,"/check")
import pac_sim
case = json.loads(open("/check/sample.jsonl").readline())
summary = pac_sim.run_fight(case)
assert summary["id"] == case["id"] and not summary["unsupported"]
with pac_sim.GameHandle({"seed": 42}) as game:
    assert game.snapshot() and game.status()
assert pac_sim.run_game({"seed": 42}, []) == []
print("Linux C ABI combat and game bindings passed")'
"$lab/.upstream/node_modules/.bin/esbuild" "$source/game-parity/room/policy-bindings.ts" --bundle --platform=node \
  --format=cjs --packages=external --tsconfig="$lab/tsconfig.full.json" --outfile="$work/policy-bindings.cjs" --log-level=warning
container "$runtime" env PAC_SIM_NODE=/check/pac_sim.node PAC_SIM_LIB=/check/libpac_sim_cabi.so \
  PAC_POLICY_BINDINGS_JS=/check/policy-bindings.cjs python3 game-parity/room/bindings-check.py
"$lab/.upstream/node_modules/.bin/esbuild" "$sim/game-parity/game-oracle.ts" --bundle --platform=node \
  --format=cjs --packages=external --tsconfig="$lab/tsconfig.full.json" --outfile="$work/game-oracle.cjs" --log-level=warning
container "$runtime" sh -ec '
  set -- fleet/fixtures/*.log.jsonl.gz
  log=$1
  export PAC_FULL_RATING_FILE=/check/fixture-rating.json
  python3 - "$log" "$PAC_FULL_RATING_FILE" <<PY
import gzip, json, sys
with gzip.open(sys.argv[1], "rt") as stream:
    elo = json.loads(stream.readline())["ready"]["state"]["players"]["local-player"]["elo"]
with open(sys.argv[2], "w") as out:
    json.dump({"rating": elo, "games": 0, "last": None, "settled": []}, out)
PY
  node --require /check/fixture-calendar.cjs /check/game-oracle.cjs "$log" --out=/check/game-oracle-traces &
  oracle_pid=$!
  name=$(basename "$log" .log.jsonl.gz)
  /check/game-replay "$log" --summary &
  summary_pid=$!
  /check/game-replay "$log" --out=/check/game-trace &
  trace_pid=$!
  failed=0
  wait "$oracle_pid" || failed=1
  wait "$summary_pid" || failed=1
  wait "$trace_pid" || failed=1
  test "$failed" -eq 0
  python3 game-parity/game-compare.py "/check/game-oracle-traces/$name.trace.jsonl.gz" "/check/game-trace/$name.trace.jsonl.gz"'
container "$runtime" sh -ec '
  cd /lab
  export PAC_RUST_GAME=1 PAC_RUST_COMBAT=1 PAC_SIM_NODE=/check/pac_sim.node
  export PAC_RUST_GAME_VERIFY_DIR=/lab/sim-rs/fleet/fixtures PAC_FULL_RATING_FILE=/check/fixture-rating.json
  node /check/self-play.cjs --candidate=full-match/benchmark/craft-v6.json --opponent=full-match/benchmark/craft-v5.json \
    --seed=1911000000 --validation-games=2 --workers=2 --output=/check/live-room'
container "$runtime" sh -ec '
  cd /lab
  /check/pac-worker --capabilities
  /check/pac-fleet shard-games 2048 32
  /check/pac-arena --help
  /check/pac-worker --candidate=full-match/benchmark/craft-v6.json --opponent=full-match/benchmark/craft-v5.json \
    --seed=1911000000 --validation-games=2 --workers=2 --output=/check/pure-room
  cmp /check/live-room/validation.json /check/pure-room/validation.json
  if test -f .full-build/experiments/ladder/manifest.json; then
    mkdir -p /check/campaigns/ladder
    for entry in manifest.json gold price search final; do
      ln -s "/lab/.full-build/experiments/ladder/$entry" "/check/campaigns/ladder/$entry"
    done
    PAC_ARENA_LOCAL=1 PAC_EXPERIMENT_DIR=/check/campaigns /check/pac-arena ladder --report-only > /check/ladder-stdout
    python3 - <<PY
import json
from pathlib import Path
old, new = Path(".full-build/experiments/ladder"), Path("/check/campaigns/ladder")
def report(directory):
    value = json.loads((directory / "report.json").read_bytes())
    return {k:v for k,v in value.items() if k not in {"seconds","stepOneSeconds"}}
assert report(old) == report(new)
for policy in new.glob("finalist-*.json"):
    assert json.loads(policy.read_bytes()) == json.loads((old / policy.name).read_bytes())
print("Linux policy search, all archived observations and three finalists matched")
PY
  fi
  archived=.full-build/experiments/board-model/context-effects-v6/no-attention-96x3/board-model.json
  if test -f "$archived"; then
    /check/pac-fit board-export "$archived" /check/board-export.json
    python3 -c "import json; assert json.load(open(\"/check/board-export.json\")) == json.load(open(\"full-match/benchmark/board-model-1.json\"))"
  fi'
}
# The suites write separate fixtures. Wait for both before publishing any asset.
verify_math_and_rust &
math_pid=$!
verify_game_and_bindings &
game_pid=$!
verify_calibration &
calibration_pid=$!
failed=0
wait "$math_pid" || failed=1
wait "$game_pid" || failed=1
wait "$calibration_pid" || failed=1
test "$failed" -eq 0
out="$here/dist/linux-x64"
mkdir -p "$out"
for asset in pac-fleet pac-fit pac-arena pac-worker pac-train pac_sim.node libpac_sim_cabi.so pac_sim.py pac_game.h game-replay; do
  cp "$work/$asset" "$out/$asset.$$"
  mv "$out/$asset.$$" "$out/$asset"
done
(cd "$out" && shasum -a 256 pac-fleet pac-fit pac-arena pac-worker pac-train pac_sim.node libpac_sim_cabi.so pac_sim.py pac_game.h game-replay > "SHA256SUMS.$$" &&
  mv "SHA256SUMS.$$" SHA256SUMS)
echo "Verified $out/pac_sim.node, $out/libpac_sim_cabi.so and $out/game-replay"
