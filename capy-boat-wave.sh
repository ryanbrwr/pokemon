#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
if (( $# != 3 )); then
  echo "Usage: bash capy-boat-wave.sh WAVE_NUMBER INCUMBENT_CHECKPOINT FIRST_SEED" >&2
  exit 2
fi
wave=$1
parent=$(realpath "$2")
seed=$3
[[ "$wave" =~ ^[1-9][0-9]*$ && "$seed" =~ ^[1-9][0-9]*$ && -s "$parent" ]]
[[ "$(node -p 'process.versions.node.split(".")[0]')" -ge 24 ]]
export PYTHONDONTWRITEBYTECODE=1
boat_bin=$(realpath "${PAC_BOAT_BIN:-$(command -v boat)}")
dist="$PWD/.full-build/distributed-rl"
mkdir -p "$dist" .full-build/boat
if [[ "$boat_bin" != "$PWD/.full-build/boat/boat" ]]; then
  ln -sfn "$boat_bin" .full-build/boat/boat
fi
[[ -e .full-upstream ]] || ln -s .upstream .full-upstream
sh setup.sh
: "${PAC_BOAT_POOL:?Set the registry path for a dedicated warm Boat pool.}"
: "${PAC_BOAT_POOL_WAVE:?Set the wave number that owns the pool.}"
test_pool=$(realpath "$PAC_BOAT_POOL")
python3 - "$test_pool" <<'CHECK_POOL'
import json
import sys

with open(sys.argv[1]) as file:
    pool = json.load(file)
if len(set(pool["workers"].values())) < 64:
    raise SystemExit("This run requires 64 distinct warm Boat workers.")
CHECK_POOL
boat_args=(--boat --boat-only --boat-inline-weights --share-boat-pool --reuse-boat-wave "$PAC_BOAT_POOL_WAVE" --boat-pool "$test_pool")
candidate="$dist/checkpoint-$wave.json"
run="$dist/wave-$wave"
if [[ ! -s "$candidate" ]]; then
  python3 full-match/train-wave.py "$wave" "$parent" "$parent" "$seed" \
    --parallel-shards 64 --workers-per-shard 2 --decision-trace .995 \
    --sparring-best-within-kind --scripted-opponent full-match/benchmark/practice-policy.json "${boat_args[@]}"
fi
if [[ ! -s "$run/overnight-mirrors/report.json" ]]; then
  python3 full-match/compare-checkpoints.py "$candidate" "$parent" "$run/overnight-mirrors" \
    --label "Wave $wave" --first-seed "$((seed+10000000))" --games 128 --shards 64 \
    --workers-per-shard 2 --best-within-kind --control-best-within-kind --boat-only --boat-pool "$test_pool"
fi
holdout="$run/winner-holdout"
if [[ ! -s "$holdout/finish-diagnostics.json" ]]; then
  python3 full-match/capture-winner-boards-boat.py "$candidate" "$test_pool" "$holdout" --wave "$wave"
fi
if [[ ! -s "$holdout/score.json" ]]; then
  .upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/final-board-sidecar.ts \
    full-match/benchmark/recorded-ranked-winners-256.json --min-elo=1350 --max-elo=1507 \
    --winners-only --workers=8 --output="$holdout/score.json" "$holdout"/validation-*.json
fi
