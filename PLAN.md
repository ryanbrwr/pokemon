# AlphaStar-Style RL Plan for Pokémon Auto Chess

## Objective

Build a native Pokémon Auto Chess agent that plays the full solo action space at 1500+ ladder Elo without relying on large-scale human gameplay replays.

## What We Keep vs. Replace

The Rust port is now available in [sim-rs/](sim-rs/), including full-game workers, rollout search, and training utilities. Use it as the first actor candidate and the pinned TypeScript engine as the reference. The Node actor design below is an alternative, not a prerequisite. Inventory the [existing training experiments](full-match/rl/) before building another data collector or learner.

**Keep from the current repository:**
- **Native headless simulation (`full-match/room.ts` + pinned upstream `v6.11.2`)**: Exact 8-player game rules, shared shop pool, simulated room clock, full solo action space (`advance`, `reroll`, `xp`, `buy`, `sell`, `move`, `choice`, `equip`, `combine`, `town`, `lock`, `remove`, `berry`, `catch`, `switch`, `steer`), and legal-action masking.
- **Scripted & search teachers (`full-match/benchmark/practice-policy.json`, `craft-planner.ts`, `economy-search.ts`, `formation.ts`, `combat-lineup.ts`)**: Used to generate diverse warm-start trajectories and serve as fixed league anchors.
- **Evaluation harness (`full-match/compare-checkpoints.py`, `full-match/final-board-sidecar.ts`, `full-match/benchmark/recorded-ranked-winners-256.json`)**: Mirrored-lobby placement tests and the held-out 256 recorded ranked winners combat benchmark. Keep the 256-winner holdout strictly excluded from training and checkpoint selection.

**Replace:**
- **Model (`full-match/reinforcement.ts`)**: Currently a ~10k-parameter pure-TypeScript MLP (24 hidden units, 18–30 scalar summaries, 512 FNV-1a hashed token buckets). It cannot represent board geometry, item holders, synergy trees, or opponent comps.
- **Training loop (`full-match/train-wave.py`, `full-match/merge-gradients.ts`)**: Currently synchronous 128-game wave SGD shipping base64-gzipped JSON gradients over stdout. Replace with an asynchronous CPU-actor / GPU-learner pipeline.

---

## 1. Model Architecture (PyTorch, ~3M–15M Parameters)

### Structured Binary Observation
Replace scalar summaries with a fixed-budget entity tensor serialized directly from `TrainingRoom`:
- **Global state vector**: Stage, phase, HP, gold, streak, level, XP to next level, free rolls, shop lock, alive count, and lobby HP/level/star quantiles.
- **Entity tokens (~80–160 entities)**:
  - **Own board & bench units**: Species embedding, star tier, HP/maxHP, ATK/AP/DEF/SpeDef/PP/range, exact `(x, y)` hex coordinates, held item embeddings, trait tags, bench/field flags.
  - **Shop offers**: Species embedding, gold cost, owned copy count, immediate synergy-tier delta.
  - **Loose items & recipes**: Component/completed item embeddings and eligible craft targets.
  - **Draft, portal, & carousel entities**: Choice options, floating items, portals, and relative avatar coordinates.
  - **Opponent boards (7 rivals)**: Visible fielded units (species, stars, `(x, y)` hex, held items) plus per-rival HP, gold, level, streak, and active synergies so the agent can scout and contest.

### Backbone & Heads
- **Entity Transformer Encoder**: 2–4 pre-norm self-attention layers (`d_model = 128–256`, 4–8 heads) over all entity tokens, fused with the global state vector.
- **Recurrent Core (LSTM/GRU)**: 1–2 layers persisting across preparation actions and stages so the policy tracks economy plans, roll-down state, and scouting history.
- **Autoregressive Pointer Action Head**:
  1. **Action kind**: Categorical distribution over legal action kinds (masked by `room.ts`).
  2. **Source pointer**: Attention over encoded entity/shop/item/choice tokens conditioned on the chosen kind.
  3. **Target pointer**: Attention over the 8×4 board + 8 bench hexes or target units.
  4. **Continuous steering**: 2D diagonal Gaussian `[dx, dy]` for carousel `steer` actions.
- **Critic & Auxiliary Heads**:
  - **Distributional value head**: 8-way categorical placement distribution (used for expected placement value and V-trace/GAE baselines).
  - **Auxiliary supervision heads**: Next-round PvP win probability, next-round HP delta, and opponent board-strength estimate.

---

## 2. Replacing Large-Scale Human Imitation Data

AlphaStar relied on ~1M human replays for cold-start exploration and strategic diversity. We replace both with four mechanisms tailored to Auto Chess:

### A. Diverse Scripted/Search Distillation (BC / DAgger Warm-Start)
- Generate 50k–200k trajectories from `practice-policy.json` and perturbed variants spanning distinct archetypes: early-tempo push, lose-streak economy, fast-8/9 greed, and specific trait verticals.
- Optionally record search-refined decisions from `economy-search.ts` and `formation.ts` as higher-weight targets.
- Pretrain the PyTorch entity model via behavior cloning (action cross-entropy + auxiliary head losses) until it matches `practice-policy.json` in mirrored lobbies. Keep a weak KL anchor to the BC policy early in RL, then anneal it to zero.

### B. End-State `z` Conditioning from Public Ranked Finishes
- Collect a training set of public ranked finish boards (strictly disjoint from the 256-winner holdout).
- Sample target late-game synergy and item-profile vectors `z` as conditioning inputs during early RL, giving a small shaping bonus for building coherent target boards.
- Anneal the `z`-matching bonus to zero during league training so pure placement RL discovers stronger lines unconstrained by static finish templates.

### C. Dense Auxiliary Losses & Annealed Shaping
- Train auxiliary heads (next-round PvP win, HP delta, 8-way placement) continuously on every trajectory to shape Transformer representations far faster than sparse terminal reward alone.
- Add a small per-round HP-delta reward early in training and anneal it to zero so the policy learns intentional lose-streaking and late-game greed.

### D. AlphaStar League (PFSP + Main & League Exploiters)
Replace naive sparring with a managed multi-agent league:
- **Main Agents (1–2)**: Train with **IMPALA (V-trace + UPGO)** against the league using **Prioritized Fictitious Self-Play (PFSP)**, sampling opponents proportional to `(1 - win_rate)^p`. Periodically snapshot weights into the frozen pool.
- **Main Exploiters (1–2)**: Periodically reset to the BC checkpoint, train exclusively to beat the current Main Agent's blind spots (e.g., aggressive mid-game tempo or uncontested carry lines), and freeze into the league once they exceed a target win/top-2 threshold.
- **League Exploiters (1–2)**: Train against the entire frozen league to uncover viable compositions and economies the whole pool under-defends.
- **8-Player Matchmaking**: Populate the 7 opponent seats per game with a PFSP-weighted mix of Main snapshots, Exploiters, and scripted anchors so every training game reflects realistic contested shop pools.

---

## 3. Infrastructure Setup

Decouple **CPU simulation (Node.js)** from **GPU training (PyTorch)** in an asynchronous actor-learner architecture:

```mermaid
flowchart LR
  subgraph Actors["CPU Simulation Workers (Node.js TrainingRoom)"]
    A1["Worker 1..N<br/>16-32 concurrent rooms/worker"]
  end
  subgraph Inference["Policy Inference"]
    I1["Batched ONNX / PyTorch<br/>(Local CPU or Co-located GPU)"]
  end
  subgraph Learner["GPU Learner (PyTorch + AdamW + bf16)"]
    L1["Replay Queue -> V-trace / UPGO<br/>+ Auxiliary Losses"]
  end
  subgraph League["League & Eval Coordinator"]
    M1["PFSP Matchmaker + Elo Table<br/>Async 128-game Mirrors & Holdout"]
  end

  A1 <-->|"Binary obs + mask / actions"| I1
  A1 -->|"Compressed trajectories"| L1
  L1 -->|"Periodic weight snapshots (S3/Redis)"| I1
  M1 -->|"8-seat lobby assignments"| A1
  L1 -->|"Checkpoints"| M1
```

### Core Components
1. **Multiplexed Node.js Simulation Workers**: Each CPU worker runs 16–32 concurrent `TrainingRoom` instances on its event loop, stepping games to their next decision point and batching binary observation/mask buffers.
2. **Central GPU Learner**: Single PyTorch learner (1× L40S/A100/4090 is sufficient for 3M–15M parameters) running `bf16`, AdamW, gradient clipping, V-trace + UPGO, and auxiliary losses from a trajectory replay queue.
3. **League & Evaluation Coordinator**: Lightweight Python service backed by SQLite/Postgres + S3/R2 storing the PFSP payoff matrix, Elo ratings, and lobby assignments. Runs an isolated async evaluation pool for 128-game mirrored matches and the 256-winner holdout (`final-board-sidecar.ts`) so training never blocks on eval.

### Deployment Topologies
- **Topology A — Boat CPU Pool + 1 Central GPU (Starting Path)**:
  - Keep the existing 64-worker Boat pool for simulation.
  - Avoid remote per-step GPU RPCs (network RTT across 400 steps/game bottlenecks throughput). Instead, export the PyTorch policy to **FP16/INT8 ONNX** every ~2 minutes, upload to S3/R2, and run **local batched ONNX Runtime CPU inference** inside each Boat worker.
  - Stream compressed binary trajectories asynchronously to the central GPU learner.
- **Topology B — Co-located CPU + GPU Cluster (Scale-Up Path)**:
  - Move to 1–2 high-core CPU+GPU nodes (128–256 vCPUs + 1–4 GPUs in the same host/AZ) once model size (>10M params) makes CPU ONNX inference the bottleneck.
  - Stream binary observations from Node.js workers over localhost Unix sockets / gRPC to a batched `torch.compile` GPU inference server (1–2 ms per batch of 512 decisions, SEED-RL style).

---

## 4. Phased Implementation Roadmap

### Milestone 0 — Binary Bridge & Batched Actor Harness
- Define the compact binary observation/action-mask schema over `full-match/room.ts`.
- Build a multiplexed Node.js worker running 16–32 concurrent rooms with a local IPC/ONNX hook.
- Verify legal-action parity and determinism against `full-match/rl-actions-check.ts`.

### Milestone 1 — Entity Model & Scripted BC Warm-Start
- Implement the PyTorch Entity Transformer + LSTM + Pointer Head + auxiliary heads.
- Collect 50k–200k trajectories from `practice-policy.json` and perturbed scripted/search archetypes.
- Train the BC checkpoint and export to ONNX.
- **Gate**: BC model reaches ≥45–50% mirrored placement score against `practice-policy.json` over 128 mirrored games.

### Milestone 2 — Async IMPALA (V-trace + UPGO) Loop
- Stand up the central GPU learner (replay queue, V-trace + UPGO, auxiliary losses, periodic ONNX weight publishing to S3/R2).
- Repurpose the Boat worker pool to pull ONNX weights and push compressed trajectories.
- Add annealed HP-delta shaping and optional `z` conditioning.
- **Gate**: Beats both `practice-policy.json` and the prior Wave 41 incumbent (>55% in 128 mirrored games) with rising 256-winner holdout score.

### Milestone 3 — AlphaStar League (PFSP + Exploiters) & Continuous Eval
- Deploy the League Coordinator (PFSP matchmaking, Main Agent, Main Exploiter, League Exploiter lifecycle, Elo tracking).
- Run asynchronous 128-game mirrors and 256-winner holdout sweeps on a dedicated eval pool.
- **Gate**: Exploiters reliably uncover and patch Main Agent weaknesses, Elo climbs monotonically across league generations, and independent ladder calibration confirms target Elo.
