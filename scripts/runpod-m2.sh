#!/usr/bin/env bash
# Milestone 2 on RunPod: Online AlphaStar RL (PPO + UPGO + KL-to-BC + Annealed Shaping)
# Warm-starts from Milestone 1 bc_dagger.pt (or resumes from latest_rl.pt with PAC_RESUME=1).
set -euo pipefail
cd "$(dirname "$0")/.."

PYTHON="${PYTHON:-$(command -v python3)}"
RAW_CORES=$(nproc --all 2>/dev/null || nproc 2>/dev/null || sysctl -n hw.ncpu)
export OMP_NUM_THREADS=1
export MKL_NUM_THREADS=1
export OPENBLAS_NUM_THREADS=1

THREADS="${PAC_THREADS:-$(( RAW_CORES > 32 ? 32 : RAW_CORES ))}"
ENVS="${PAC_ENVS:-128}"
UPDATES="${PAC_UPDATES:-150}"
HORIZON="${PAC_HORIZON:-64}"
BC_CKPT="${PAC_INIT_CKPT:-.full-build/runpod-m1/bc_dagger.pt}"
OUT="${PAC_OUT:-.full-build/runpod-m2}"
mkdir -p "$OUT"

INIT_CKPT="$BC_CKPT"
START_UPDATE=1
CRITIC_WARMUP=15
if [ "${PAC_RESUME:-0}" = "1" ] && [ -f "$OUT/latest_rl.pt" ]; then
  INIT_CKPT="$OUT/latest_rl.pt"
  START_UPDATE=$("$PYTHON" -c "import torch; c=torch.load('$OUT/latest_rl.pt', map_location='cpu', weights_only=False); print(int(c.get('update', 0)) + 1)")
  CRITIC_WARMUP=0
fi

echo "=== RunPod Milestone 2 | envs=$ENVS threads=$THREADS horizon=$HORIZON updates=$START_UPDATE..$UPDATES init=$INIT_CKPT ref=$BC_CKPT ==="
"$PYTHON" -u full-match/rl/rl_train.py \
  --init-checkpoint "$INIT_CKPT" \
  --bc-ref-checkpoint "$BC_CKPT" \
  --start-update "$START_UPDATE" \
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
  --critic-warmup "$CRITIC_WARMUP" \
  --temperature 0.7 \
  --eval-every 50 \
  --eval-games 64 \
  --final-eval-games 128

echo "=== Exporting best Milestone 2 checkpoint to ONNX ==="
"$PYTHON" -u full-match/rl/bc_train.py export-onnx \
  --checkpoint "$OUT/best_rl.pt" --out "$OUT/best_rl.onnx"
