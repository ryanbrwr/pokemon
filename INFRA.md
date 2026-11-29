# Infrastructure Plan (RunPod Single-Box → Scale-Up)

This document defines the active training infrastructure for the AlphaStar-style Pokémon Auto Chess RL stack (`PLAN.md`), optimized for fast iteration and lowest cost per measurable Elo gain.

## Primary Setup: Single RunPod High-Core CPU + 1× GPU Box

**Target pod spec:** 1× **RTX 4090** (or L40S), **16–64 vCPUs**, **32–64 GB RAM**, RunPod PyTorch 2.x CUDA template (~$0.50–$1.00/hr on-demand; stop the pod between runs for zero idle burn).

### Why single-box RunPod wins right now
- **Zero network / serialization overhead:** The multi-threaded Rust `BatchEnv` (`sim-rs/src/worker/batch_env.rs`) runs inside the same Python process via C ABI (`sim-rs/cabi/libpac_sim_cabi.so`), writing packed binary tensors straight into contiguous NumPy/PyTorch buffers.
- **8-seat lobby amortization:** `--all-seats` records all 8 seats per simulated lobby (~4.8 ep/s on 14 Apple Silicon threads; scales linearly with vCPUs to ~15–30 ep/s on a 32–64 vCPU RunPod pod).
- **Packed CSR (ragged) trajectories:** Variable-length entities and legal actions (average ~35 actions vs. 384 max) are stored in flat CSR arrays instead of dense padded tensors, cutting RAM ~10× (e.g., 740k decisions in ~4–6 GB instead of 34+ GB).
- **Fast CUDA `bf16` training:** Action-length bucketed batching (`bs=1024`) + `torch.amp.autocast("cuda", dtype=torch.bfloat16)` trains a 615k–3M parameter `EntityPolicy` in seconds per epoch on an RTX 4090.

```mermaid
flowchart LR
  subgraph RunPod["Single RunPod Pod (1x RTX 4090/L40S + 16-64 vCPUs)"]
    Rust["Rust BatchEnv (C ABI)<br/>32-64 concurrent rooms, all-8-seats"] <-->|"Zero-copy f32/i32 pointers"| Py["PyTorch EntityPolicy<br/>CUDA bf16 + Bucketed CSR"]
    Py -->|"Checkpoints (.pt / .onnx)<br/>+ PFSP pool"| Disk["/workspace persistent volume"]
  end
```

### Quick Start on a Fresh RunPod Pod

```bash
git clone https://github.com/ryanbrwr/pokemon.git /workspace/pokemon
cd /workspace/pokemon

# 1. Install Rust + Python deps, build libpac_sim_cabi.so, verify CUDA + BatchEnv throughput
bash scripts/runpod-setup.sh

# 2. Run Milestone 1: 4,000-ep BC + 1,000-ep DAgger + ONNX export + 128-game gate evals
bash scripts/runpod-m1.sh 2>&1 | tee .full-build/runpod-m1/run.log
```

Override defaults with environment variables as needed:
- `PAC_BC_GAMES=4000 PAC_DAGGER_GAMES=1000 PAC_ENVS=64 PAC_THREADS=32 bash scripts/runpod-m1.sh`

---

## Optional Scale-Up: Hybrid Boat CPU Pool + RunPod GPU (Milestone 2–3)

Only add external CPU workers once single-pod simulation throughput becomes the bottleneck during large-scale self-play or Exploiter League training (`PLAN.md` Milestone 3):
- Export `EntityPolicy` to **ONNX** (`full-match/rl/bc_train.py export-onnx`, ~2.4 MB, verified `<1e-5` max abs diff vs. PyTorch).
- Run local batched ONNX Runtime inference on the 64-worker Boat pool (`capy-boat-wave.sh` pattern) and stream compressed CSR trajectory shards back to the RunPod GPU learner.

## Upgrade Triggers
- **CPU simulation saturates all pod vCPUs during Milestone 2 PPO:** Move to a 64-vCPU RunPod instance or attach the 64-worker Boat pool for trajectory generation.
- **Model grows past ~5M–10M parameters (`d_model >= 256`, 4+ Transformer layers):** Enable `--compile` (`torch.compile`) on CUDA and scale batch size to `2048–4096`.
- **Single Main Agent plateaus against the flat-file PFSP pool:** Add dedicated Main and League Exploiters with a persistent League Coordinator (`PLAN.md` Milestone 3).
