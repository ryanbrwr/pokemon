#!/usr/bin/env bash
# Bootstrap a fresh RunPod PyTorch/CUDA pod for Pokémon Auto Chess AlphaStar RL.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "=== [1/4] System & GPU check ==="
RAW_CORES=$(nproc 2>/dev/null || sysctl -n hw.ncpu)
THREADS="${PAC_THREADS:-$(( RAW_CORES > 32 ? 32 : RAW_CORES ))}"
echo "CPU cores: $RAW_CORES (using $THREADS threads)"
nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader 2>/dev/null || echo "No NVIDIA GPU detected (using CPU/MPS)"

echo "=== [2/4] Rust toolchain (edition 2024) ==="
export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v cargo >/dev/null 2>&1; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
  export PATH="$HOME/.cargo/bin:$PATH"
fi
rustc --version
cargo --version

echo "=== [3/4] Python dependencies ==="
PYTHON="${PYTHON:-$(command -v python3)}"
export PIP_BREAK_SYSTEM_PACKAGES=1
"$PYTHON" -m pip install -q --upgrade pip
"$PYTHON" -m pip install -q numpy onnx onnxruntime
"$PYTHON" -c "import torch, numpy, onnxruntime; print('torch:', torch.__version__, 'cuda:', torch.cuda.is_available(), torch.cuda.get_device_name(0) if torch.cuda.is_available() else 'none', 'ort:', onnxruntime.__version__)"

echo "=== [4/4] Building Rust C ABI (libpac_sim_cabi.so) & collect_bc binary ==="
sh sim-rs/cabi/build.sh
cargo build --release --manifest-path sim-rs/Cargo.toml --bin collect_bc
"$PYTHON" full-match/rl/batch_env.py --envs 16 --threads "$THREADS" --games 16
echo "RunPod setup complete."
