#!/bin/bash
# Offline privileged-critic check: s2_v2 self-play rollouts (all 8 seats) with hindsight features, compacted per chunk.
#   CHUNKS=32 MODEL=path/to/s2_v2_snap120.pacnet full-match/rl/priv_critic/collect.sh
#   python3 full-match/rl/priv_critic/analyze.py "" ridge,hgb
set -e
cd "$(dirname "$0")/../../.."
OUT=${PRIV_CHECK_DIR:-.full-build/priv-critic}
mkdir -p "$OUT"
for c in $(seq 0 $((${CHUNKS:-32} - 1))); do
  [ -f "$OUT/feat_c$c.npz" ] && continue
  PAC_MACRO_ONLY=2 PAC_META_DEPLOY=1 PAC_PRIV_STAGES=4 sim-rs/target/release/rollout_net --mode rollout \
    --model "$MODEL" --all-seats --games 64 --threads "${THREADS:-4}" --seed $((${SEED:-600001} + c * 1000)) \
    --out "$OUT/c$c" --elite-boards full-match/benchmark/public-elite-boards.json --board-quality-bonus 1.0 | grep RUST_ROLLOUT
  python3 full-match/rl/priv_critic/extract.py "$OUT/c$c" "$OUT/feat_c$c.npz" "$c"
  rm -rf "$OUT/c$c"
done
