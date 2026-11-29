# Infrastructure Plan (Lean Bootstrap → Scale-Up)

This document outlines the cheapest practical infrastructure to reach measurable gains (beating `practice-policy.json` and Wave 41 in 128-game mirrored lobbies) before investing in always-on distributed training.

## Guiding Principle

Start locally with the [Rust worker](sim-rs/src/bin/pac-worker.rs) before provisioning either topology. Measure seeded lobby throughput, policy inference time, and trajectory size against the TypeScript reference. The rental costs, batch latencies, and time-to-gain figures below are planning estimates, not benchmarks or guarantees.

A 1M–2M parameter Entity Transformer + GRU is small enough that **CPU simulation throughput**, not GPU FLOPs, is the bottleneck. Avoid Ray, Redis, Kubernetes, and always-on clusters in v1—use wave-batched rollouts with a single on-demand consumer GPU that can be shut off between runs.

---

## Option 1: Boat CPU Pool + 1 On-Demand GPU (Cheapest Path)

**Estimated cost to first gains:** ~$5–$15 total (included Boat CPU starts + ~$0.25–$0.50/hr on-demand GPU for BC + 20–50 RL waves + $0 storage on Cloudflare R2 free tier).

### Components
- **CPU Simulation (64-worker Boat pool)**: Reuses the existing warm Boat pool (`capy-boat-wave.sh`). Each worker runs 16–32 multiplexed `TrainingRoom` instances on Node.js with **local batched ONNX Runtime CPU inference** (~1–2 ms per batched step at 1M–2M params). No per-step network RTT.
- **Weight & Trajectory Exchange**:
  - Weights: Export PyTorch policy to **FP16/INT8 ONNX (~2–4 MB)** after each wave and serve over HTTP from the GPU box or Cloudflare R2 (10 GB free, $0 egress).
  - Trajectories: Workers write compressed binary trajectory shards (`.npz` / `.zst`, ~5–15 MB/shard) and `POST` them back to the GPU box at the end of a wave (replacing stdout-chunked JSON gradients).
- **Single On-Demand GPU Box (1× RTX 3090/4090 or L4, 8–16 vCPUs)**:
  - Trains a 1,024-game wave in ~1–2 minutes (2–4 epochs of PPO + auxiliary losses with AdamW and `bf16`).
  - Exports the updated `.onnx` checkpoint and triggers the next Boat wave.
  - Can be stopped between sessions with zero idle burn.

```mermaid
flowchart LR
  GPU["On-Demand GPU Box<br/>(1x 3090/4090, PyTorch PPO + Aux)"] -->|"~3 MB INT8/FP16 ONNX<br/>(HTTP / R2 free tier)"| Boat["64 Warm Boat Workers<br/>(16-32 Node rooms/worker + local ONNX)"]
  Boat -->|"Compressed binary trajectories<br/>(.npz/.zst POST)"| GPU
  GPU -->|"Flat JSON PFSP pool<br/>(8-12 frozen .onnx)"| Boat
```

---

## Option 2: Single High-Core CPU + GPU Box (Simplest Alternative)

**Estimated cost:** ~$0.60–$1.00/hr (~$15–$25 per 24 hours of continuous self-play) on Vast.ai/RunPod.

- Rent **one** machine with **32–64 vCPUs + 1× RTX 4090/L40S**.
- Skip ONNX export, object storage, and HTTP shard transfers completely: Node.js simulation workers stream binary observations over `localhost` Unix sockets directly to a batched PyTorch inference + learner process.
- Best choice if you want the fastest engineering iteration loop without Boat orchestration overhead.

---

## Lean v1 Scope Cuts (Keep Until First Gains Land)

1. **Compact entity budget**: Full entity tokens for your own board, bench, shop, loose items, and choices, plus **7 compact per-opponent summary tokens** (instead of 7×9 individual rival units). Keeps CPU ONNX latency low while preserving board geometry and lobby scouting.
2. **20k–50k BC warm-start games**: Collect from `practice-policy.json` plus 2–3 perturbed scripted archetypes (early tempo, lose-streak econ, fast-8/9). Takes <1 hour on 64 Boat workers and ~15–30 minutes to train on a 4090 (~$0.20).
3. **Flat-file PFSP before full Exploiters**: Keep a local folder of 8–12 frozen `.onnx` snapshots plus `practice-policy.json` and a JSON win-rate table on the GPU box. Sample opponents via `(1 - win_rate)^p`. Add Main/League Exploiters only after the single Main Agent plateaus.
4. **On-demand eval**: Run 128-game mirrored comparisons (`compare-checkpoints.py`) and the 256-winner holdout (`final-board-sidecar.ts`) every 5–10 waves instead of every update.

---

## When to Upgrade to Full Async Infra (`PLAN.md`)

Move from wave-batched v1 to the full async IMPALA + Exploiter League setup in [PLAN.md](PLAN.md) only when one of these becomes the measured bottleneck:
- **CPU ONNX latency > 5 ms/batch** as the model grows past ~5M–10M parameters → switch to co-located GPU inference (Topology B in `PLAN.md`).
- **Wave stragglers waste > 25% of wall-clock time** → switch from wave barriers to an async replay queue with V-trace + UPGO.
- **Single Main Agent plateaus against the rolling PFSP pool** → add dedicated Main and League Exploiters with a persistent League Coordinator.
