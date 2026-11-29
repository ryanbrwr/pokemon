#!/usr/bin/env bash
# Milestone 2 on RunPod: Online AlphaStar RL (PPO + UPGO + KL-to-BC + Annealed Shaping)
# Warm-starts from Milestone 1 bc_dagger.pt and trains against both practice-policy & craft-v11.
set -euo pipefail
cd "$(dirname "$0")/.."

PYTHON="${PYTHON:-$(command -v python3)}"
RAW_CORES=$(nproc --all 2>/dev/null || nproc 2>/dev/null || sysctl -n hw.ncpu)
export OMP_NUM_THREADS=1
export MKL_NUM_THREADS=1
export OPENBLAS_NUM_THREADS=1
THREADS="${PAC_THREADS:-$(( RAW_CORES > 32 ? 32 : RAW_CORES ))}"
ENVS="${PAC_ENVS:-64}"
UPDATES="${PAC_UPDATES:-150}"
HORIZON="${PAC_HORIZON:-128}"
INIT_CKPT="${PAC_INIT_CKPT:-.full-build/runpod-m1/bc_dagger.pt}"
OUT="${PAC_OUT:-.full-build/runpod-m2}"
mkdir -p "$OUT"

echo "=== RunPod Milestone 2 | envs=$ENVS threads=$THREADS horizon=$HORIZON updates=$UPDATES init=$INIT_CKPT ==="
"$PYTHON" -u full-match/rl/rl_train.py \
  --init-checkpoint "$INIT_CKPT" \
  --out-dir "$OUT" \
  --envs "$ENVS" \
  --threads "$THREADS" \
  --horizon "$HORIZON" \
  --updates "$UPDATES" \
  --ppo-epochs 3 \
  --minibatch-size 512 \
  --lr 3e-5 \
  --gamma 0.999 \
  --clip-eps 0.15 \
  --kl-coef 0.25 \
  --upgo-coef 0.25 \
  --ent-coef 0.001 \
  --critic-warmup 15 \
  --temperature 0.7 \
  --eval-every 25 \
  --eval-games 64 \
  --final-eval-games 128

echo "=== Exporting best Milestone 2 checkpoint to ONNX ==="
"$PYTHON" -u full-match/rl/bc_train.py export-onnx \
  --checkpoint "$OUT/best_rl.pt" --out "$OUT/best_rl.onnx"
