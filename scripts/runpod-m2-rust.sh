#!/usr/bin/env bash
# Milestone 2 (Pure-Rust Rollouts + L40 GPU Learner):
# 100% Rust multi-threaded rollouts & 128-game evals (zero Python/GIL in simulation),
# Python only runs the batched CUDA bf16 PPO + UPGO + decaying KL-to-BC update.
set -euo pipefail
cd "$(dirname "$0")/.."

PYTHON="${PYTHON:-$(command -v python3)}"
RAW_CORES=$(nproc --all 2>/dev/null || nproc 2>/dev/null || sysctl -n hw.ncpu)
export OMP_NUM_THREADS=1
export MKL_NUM_THREADS=1
export OPENBLAS_NUM_THREADS=1

THREADS="${PAC_THREADS:-$(( RAW_CORES > 32 ? 32 : RAW_CORES ))}"
UPDATES="${PAC_UPDATES:-40}"
SELFPLAY_GAMES="${PAC_SELFPLAY_GAMES:-128}"
CRAFT_GAMES="${PAC_CRAFT_GAMES:-32}"
INIT_CKPT="${PAC_INIT_CKPT:-.full-build/runpod-m1/bc_dagger.pt}"
OUT="${PAC_OUT:-.full-build/runpod-m2-rust}"
mkdir -p "$OUT"

if [ ! -x sim-rs/target/release/rollout_net ]; then
  echo "=== Building pure-Rust rollout_net with -C target-cpu=native ==="
  RUSTFLAGS="-C target-cpu=native" cargo build --release --manifest-path sim-rs/Cargo.toml --bin rollout_net
fi

echo "=== RunPod Milestone 2 (Pure-Rust Actors) | threads=$THREADS updates=$UPDATES selfplay=$SELFPLAY_GAMES craft=$CRAFT_GAMES ==="
"$PYTHON" -u full-match/rl/rl_train_rust.py \
  --init-checkpoint "$INIT_CKPT" \
  --bc-ref-checkpoint "$INIT_CKPT" \
  --out-dir "$OUT" \
  --updates "$UPDATES" \
  --selfplay-games "$SELFPLAY_GAMES" \
  --craft-games "$CRAFT_GAMES" \
  --threads "$THREADS" \
  --ppo-epochs 2 \
  --batch-size 1024 \
  --lr 6e-5 \
  --kl-start 0.12 \
  --kl-end 0.015 \
  --upgo-coef 0.25 \
  --ent-coef 0.002 \
  --temperature 0.75 \
  --stateless \
  --eval-every 5 \
  --eval-games 128
