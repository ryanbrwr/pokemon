#!/usr/bin/env bash
# Milestone 1 on RunPod: 4,000-episode BC + 1,000-episode DAgger + ONNX export + 128-game gate evals.
set -euo pipefail
cd "$(dirname "$0")/.."

PYTHON="${PYTHON:-$(command -v python3)}"
RAW_CORES=$(nproc --all 2>/dev/null || nproc 2>/dev/null || sysctl -n hw.ncpu)
export OMP_NUM_THREADS=1
export MKL_NUM_THREADS=1
export OPENBLAS_NUM_THREADS=1
CORES=$(( RAW_CORES > 32 ? 32 : RAW_CORES ))
ENVS="${PAC_ENVS:-$(( CORES * 2 > 64 ? 64 : CORES * 2 ))}"
THREADS="${PAC_THREADS:-$CORES}"
BC_GAMES="${PAC_BC_GAMES:-2000}"
DAGGER_GAMES="${PAC_DAGGER_GAMES:-500}"
OUT="${PAC_OUT:-.full-build/runpod-m1}"
mkdir -p "$OUT"

echo "=== RunPod Milestone 1 | envs=$ENVS threads=$THREADS bc=$BC_GAMES dagger=$DAGGER_GAMES out=$OUT ==="

echo "=== [1/6] Collecting $BC_GAMES Craft v11 episodes (pure Rust, all-8-seats, packed CSR .npy) ==="
./sim-rs/target/release/collect_bc \
  --games "$BC_GAMES" --threads "$THREADS" --all-seats \
  --seed 500001 --teacher full-match/benchmark/craft-v11.json --out "$OUT/bc_csr"

echo "=== [2/6] Training EntityPolicy on CUDA (bf16, bucketed bs=1024, 12 epochs) ==="
"$PYTHON" -u full-match/rl/bc_train.py train \
  --data "$OUT/bc_csr" --seq-len 1 --epochs 12 --batch-size 1024 --lr 1.5e-3 \
  --out "$OUT/bc_model.pt"

echo "=== [3/6] Pre-DAgger eval (64 games vs craft-v11.json) ==="
"$PYTHON" -u full-match/rl/bc_train.py eval \
  --checkpoint "$OUT/bc_model.pt" --games 64 --envs "$ENVS" --threads "$THREADS" \
  --seed 900001 --opponent craft-v11.json --stateless --greedy

echo "=== [4/6] Collecting $DAGGER_GAMES DAgger Round 1 episodes (beta=0.25, all-8-seats) ==="
"$PYTHON" -u full-match/rl/bc_train.py collect \
  --games "$DAGGER_GAMES" --envs "$ENVS" --threads "$THREADS" --all-seats \
  --seed 600001 --teacher craft-v11.json --checkpoint "$OUT/bc_model.pt" --beta 0.25 --stateless \
  --out "$OUT/dagger_r1.npz"

echo "=== [5/6] Fine-tuning EntityPolicy on BC + DAgger (8 epochs) ==="
"$PYTHON" -u full-match/rl/bc_train.py train \
  --data "$OUT/bc_csr" "$OUT/dagger_r1.npz" --init-checkpoint "$OUT/bc_model.pt" \
  --seq-len 1 --epochs 8 --batch-size 1024 --lr 5e-4 \
  --out "$OUT/bc_dagger.pt"

echo "=== [6/6] ONNX export & 128-game Milestone 1 gate evals ==="
"$PYTHON" -u full-match/rl/bc_train.py export-onnx \
  --checkpoint "$OUT/bc_dagger.pt" --out "$OUT/bc_dagger.onnx"
"$PYTHON" -u full-match/rl/bc_train.py eval \
  --checkpoint "$OUT/bc_dagger.pt" --games 128 --envs "$ENVS" --threads "$THREADS" \
  --seed 910001 --opponent practice-policy.json --stateless --greedy
"$PYTHON" -u full-match/rl/bc_train.py eval \
  --checkpoint "$OUT/bc_dagger.pt" --games 128 --envs "$ENVS" --threads "$THREADS" \
  --seed 920001 --opponent craft-v11.json --stateless --greedy
