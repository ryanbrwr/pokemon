#!/usr/bin/env bash
# Milestone 2 (Pure-Rust Rollouts + L40 GPU Learner):
# 100% Rust multi-threaded rollouts & 128-game evals (zero Python/GIL in simulation),
# overlapped with the batched CUDA bf16 PPO + UPGO + decaying KL-to-BC update.
set -euo pipefail
cd "$(dirname "$0")/.."

PYTHON="${PYTHON:-$(command -v python3)}"
RAW_CORES=$(nproc --all 2>/dev/null || nproc 2>/dev/null || sysctl -n hw.ncpu)
export OMP_NUM_THREADS=1
export MKL_NUM_THREADS=1
export OPENBLAS_NUM_THREADS=1

# Containers often expose every host core through nproc but enforce a much smaller CFS quota.
QUOTA_CPUS=$RAW_CORES
if [ -r /sys/fs/cgroup/cpu/cpu.cfs_quota_us ] && [ "$(cat /sys/fs/cgroup/cpu/cpu.cfs_quota_us)" -gt 0 ]; then
  QUOTA_CPUS=$(( $(cat /sys/fs/cgroup/cpu/cpu.cfs_quota_us) / $(cat /sys/fs/cgroup/cpu/cpu.cfs_period_us) ))
elif [ -r /sys/fs/cgroup/cpu.max ] && [ "$(cut -d' ' -f1 /sys/fs/cgroup/cpu.max)" != "max" ]; then
  QUOTA_CPUS=$(( $(cut -d' ' -f1 /sys/fs/cgroup/cpu.max) / $(cut -d' ' -f2 /sys/fs/cgroup/cpu.max) ))
fi
THREADS="${PAC_THREADS:-$(( QUOTA_CPUS < RAW_CORES ? QUOTA_CPUS : RAW_CORES ))}"
UPDATES="${PAC_UPDATES:-40}"
SELFPLAY_GAMES="${PAC_SELFPLAY_GAMES:-128}"
CRAFT_GAMES="${PAC_CRAFT_GAMES:-32}"
INIT_CKPT="${PAC_INIT_CKPT:-.full-build/runpod-m1/bc_dagger.pt}"
BC_REF="${PAC_BC_REF:-.full-build/runpod-m1/bc_dagger.pt}"
OUT="${PAC_OUT:-.full-build/runpod-m2-rust}"
RESUME_FLAG=""
if [ "${PAC_RESUME:-0}" = "1" ]; then
  RESUME_FLAG="--resume"
fi
GPU_INFER_FLAGS=""
if [ -n "${PAC_GPU_INFER_DEVICES:-}" ]; then
  GPU_INFER_FLAGS="--gpu-infer-devices ${PAC_GPU_INFER_DEVICES} --envs-per-thread ${PAC_ENVS_PER_THREAD:-8} --max-batch ${PAC_MAX_BATCH:-512}"
fi
COMPILE_FLAG=""
if [ "${PAC_COMPILE:-0}" = "1" ]; then
  COMPILE_FLAG="--compile"
fi
STATELESS_FLAG="--stateless"
if [ "${PAC_STATELESS:-1}" = "0" ]; then
  STATELESS_FLAG=""
fi
SEQ_LEN="${PAC_SEQ_LEN:-1}"
mkdir -p "$OUT"

echo "=== Building pure-Rust rollout_net with -C target-cpu=native ==="
RUSTFLAGS="-C target-cpu=native" cargo build --release --manifest-path sim-rs/Cargo.toml --bin rollout_net

echo "=== RunPod Milestone 2 (Pure-Rust Actors) | threads=$THREADS (cpu quota=$QUOTA_CPUS) updates=$UPDATES selfplay=$SELFPLAY_GAMES craft=$CRAFT_GAMES ==="
"$PYTHON" -u full-match/rl/rl_train_rust.py \
  --init-checkpoint "$INIT_CKPT" \
  --bc-ref-checkpoint "$BC_REF" \
  $RESUME_FLAG \
  $GPU_INFER_FLAGS \
  $COMPILE_FLAG \
  --out-dir "$OUT" \
  --updates "$UPDATES" \
  --selfplay-games "$SELFPLAY_GAMES" \
  --craft-games "$CRAFT_GAMES" \
  --threads "$THREADS" \
  --ppo-epochs "${PAC_EPOCHS:-2}" \
  --batch-size "${PAC_BATCH:-1024}" \
  --lr "${PAC_LR:-8e-5}" \
  --gamma "${PAC_GAMMA:-1.0}" \
  --gae-lambda "${PAC_GAE_LAMBDA:-0.992}" \
  --step-penalty "${PAC_STEP_PENALTY:-0.0005}" \
  --kl-start "${PAC_KL_START:-0.04}" \
  --kl-end "${PAC_KL_END:-0.01}" \
  --shape-start "${PAC_SHAPE_START:-0.15}" \
  --shape-end "${PAC_SHAPE_END:-0.0}" \
  --upgo-coef 0.25 \
  --ent-coef "${PAC_ENT:-0.0005}" \
  --temperature "${PAC_TEMP:-1.0}" \
  $STATELESS_FLAG \
  --seq-len "$SEQ_LEN" \
  --eval-every 5 \
  --eval-games 128
