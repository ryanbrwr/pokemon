#!/bin/sh
# Records the game-parity corpus: real headless self-play games (decision logs) for several lab
# policy pairs, then replays every log with the oracle (traces + fidelity check).
# Usage (from the lab root): sh sim-rs/game-parity/record-corpus.sh [workers] [original|expanded]
set -eu
cd "$(dirname "$0")/../.."
workers=${1:-4}
gp=sim-rs/game-parity
suite=${2:-original}
case "$suite" in
  original) data=$gp/data ;;
  expanded) data=$gp/data/expanded ;;
  *) echo "unknown suite: $suite" >&2; exit 2 ;;
esac
scratch=${TMPDIR:-/tmp}/pac-game-parity-selfplay-$suite
mkdir -p $gp/.build $data/logs $data/traces
esbuild=.full-upstream/node_modules/.bin/esbuild
for entry in recorder game-oracle; do
  $esbuild $gp/$entry.ts --bundle --platform=node --format=cjs --packages=external \
    --tsconfig=tsconfig.full.json --outfile=$gp/.build/$entry.cjs --log-level=warning
done
export NODE_PATH="$PWD/.full-upstream/node_modules"
run() { # label seed games candidate [opponent]
  label=$1 seed=$2 games=$3 candidate=$4 opponent=${5:-}
  echo "== $label: $candidate vs ${opponent:-baseline}, seed $seed, $games games"
  PAC_GAME_LOG_DIR=$data/logs PAC_GAME_RUN="{\"label\":\"$label\",\"candidate\":\"$candidate\",\"opponent\":\"${opponent:-baseline}\"}" \
    node $gp/.build/recorder.cjs --candidate=$candidate ${opponent:+--opponent=$opponent} --seed=$seed \
    --validation-games=$games --workers=$workers --output=$scratch/$label
}
if [ "$suite" = expanded ]; then
  run v6-v5 2010000000 12 full-match/benchmark/craft-v6.json full-match/benchmark/craft-v5.json
  run v5-v6 2020000000 12 full-match/benchmark/craft-v5.json full-match/benchmark/craft-v6.json
  run v5-v5 2030000000 12 full-match/benchmark/craft-v5.json full-match/benchmark/craft-v5.json
  run v6-v6 2040000000 12 full-match/benchmark/craft-v6.json full-match/benchmark/craft-v6.json
else
  run v6-v5 1910000000 8 full-match/benchmark/craft-v6.json full-match/benchmark/craft-v5.json
  run v5-base 1920000000 8 full-match/benchmark/craft-v5.json
  run v4-v3 1930000000 8 full-match/benchmark/craft-v4.json full-match/benchmark/craft-v3.json
  run practice-trained 1940000000 8 full-match/benchmark/practice-policy.json full-match/benchmark/trained-policy.json
  run v6-trained 1950000000 4 full-match/benchmark/craft-v6.json full-match/benchmark/trained-policy.json
fi
node $gp/.build/game-oracle.cjs $data/logs --out=$data/traces
