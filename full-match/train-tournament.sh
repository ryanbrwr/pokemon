#!/bin/sh
# Run four controlled training branches from the protected checkpoint.
set -eu
if [ "${PAC_FLEET_REFERENCE:-}" != 1 ]; then
  fleet=${PAC_FLEET_BIN:-sim-rs/target/release/pac-fleet}
  if [ -x "$fleet" ]; then exec "$fleet" train-tournament "$@"; fi
  cargo=$(command -v cargo || echo "$HOME/.cargo/bin/cargo")
  exec "$cargo" run --quiet --release --manifest-path sim-rs/fleet/Cargo.toml -- train-tournament "$@"
fi
d=.full-build/distributed-rl
first="$1"
prior="$2"
seed="$3"
shared_pool="${4:-}"
registry="$d/incumbent.json"
until [ -s "$d/checkpoint-$prior.json" ]; do sleep 2; done
base=$(jq -r .checkpoint "$registry")
base_wave=$(jq -r .wave "$registry")
out="$d/tournament-$first"
mkdir -p "$out"

run_branch() {
  wave="$1"
  shift
  folder="$d/wave-$wave"
  mkdir -p "$folder"
  printf '{"label":"Wave %s"}\n' "$base_wave" >"$folder/previous.json"
  python3 full-match/train-wave.py "$wave" "$base" "$d/checkpoint-16.json" "$seed" \
    --boat --boat-only --parallel-shards 32 --require-incumbent "$registry" "$@"
  python3 full-match/compare-checkpoints.py "$d/checkpoint-$wave.json" "$base" "$out/wave-$wave" \
    --label "Wave $base_wave" --first-seed 68919811 --games 128 --shards 32 \
    --boat-pool "$folder/active-boat.json" --best-within-kind --control-best-within-kind
  python3 - "$out/wave-$wave/report.json" "$folder/previous.json" <<'PY'
from pathlib import Path
import sys
source, target = map(Path, sys.argv[1:])
pending = target.with_suffix(".tmp")
pending.write_bytes(source.read_bytes())
pending.replace(target)
PY
}

if [ -n "$shared_pool" ]; then
  run_branch "$first" --reuse-boat-wave "$prior" --share-boat-pool --boat-pool "$shared_pool" \
    --sparring-best-within-kind >>"$out/$first.log" 2>&1 &
else
  run_branch "$first" --reuse-boat-wave "$prior" --sparring-best-within-kind >>"$out/$first.log" 2>&1 &
fi
one=$!
if [ -z "$shared_pool" ]; then
  until [ -s "$d/wave-$first/active-boat.json" ]; do
    kill -0 "$one"
    sleep 2
  done
  shared_pool="$d/wave-$first/active-boat.json"
fi
second=$((first+1))
third=$((first+2))
fourth=$((first+3))
run_branch "$second" --reuse-boat-wave "$first" --share-boat-pool --boat-pool "$shared_pool" --sparring-best-within-kind --actor-scale 3 >>"$out/$second.log" 2>&1 &
two=$!
run_branch "$third" --reuse-boat-wave "$first" --share-boat-pool --boat-pool "$shared_pool" --sparring-best-within-kind --placement-trace .94 >>"$out/$third.log" 2>&1 &
three=$!
run_branch "$fourth" --reuse-boat-wave "$first" --share-boat-pool --boat-pool "$shared_pool" >>"$out/$fourth.log" 2>&1 &
four=$!

score_ladder() {
  for wave in "$first" "$second" "$third" "$fourth"; do
    while [ ! -s "$d/checkpoint-$wave.json" ]; do sleep 2; done
    capture=$((wave+11))
    sh "$d/capture-winner-lobbies.sh" "$capture" "$d/checkpoint-$wave.json" "$wave" "Wave $wave · 1,024-game checkpoint"
    sh "$d/score-winners-frozen.sh" "$capture" 2 8
  done
}
score_ladder >"$out/winners.log" 2>&1 &
winners=$!

failed=0
for child in "$one" "$two" "$three" "$four"; do
  wait "$child" || failed=1
done
[ "$failed" = 0 ] || exit 1

finalist=$(python3 - "$out" <<'PY'
from pathlib import Path
import json, sys
directory = Path(sys.argv[1])
trials = [(json.loads(path.read_text()), int(path.parent.name.split("-")[-1]))
          for path in directory.glob("wave-*/report.json")]
eligible = [(result["score"], wave) for result, wave in trials if result["interval95"][0] > .5]
print(max(eligible)[1] if eligible else "")
PY
)
if [ -n "$finalist" ]; then
  python3 full-match/compare-checkpoints.py "$d/checkpoint-$finalist.json" "$base" "$out/confirmation" \
    --label "Wave $base_wave" --first-seed 69019811 --games 128 --shards 32 \
    --boat-pool "$d/wave-$finalist/active-boat.json" --best-within-kind --control-best-within-kind
  python3 full-match/checkpoint-incumbent.py "$registry" "$d/checkpoint-$finalist.json" \
    --wave "$finalist" --report "$out/confirmation/report.json" >"$out/promotion.json"
else
  printf '{"promoted":false,"incumbentWave":%s}\n' "$base_wave" >"$out/promotion.json"
fi
wait "$winners"
