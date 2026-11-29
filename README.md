# Pokémon Auto Chess Engine

Pokémon Auto Chess (`v6.11.2`) simulator, training tools, and practice apps. The Rust worker and its TypeScript reference implementation live together here. The AlphaStar documents describe proposed work, not a deployed GPU service.

| Directory | What lives there |
| --- | --- |
| [sim-rs/](sim-rs/) | Cargo workspace: combat, full games, `pac-worker`, `pac-train`, fleet and arena tools, Node addon, C ABI and Python wrapper. The standalone fitter has its own manifest under `research/`. |
| [sim-rs/game-parity/](sim-rs/game-parity/README.md) | Replay and compare full games against the pinned upstream engine. Combat-specific tools are in `sim-rs/parity/`. |
| [full-match/](full-match/) | TypeScript reference room, Rust integration, match UI, training and evaluation drivers. `rl/` holds Python experiments; `benchmark/` holds reference policies and evaluation data. |
| [apps/coach/](apps/coach/README.md) | Standalone browser-tab coach. The round-only Practice Lab stays at the root with its macOS launchers. |

- **[PLAN.md](PLAN.md)** — Architecture, imitation-free training strategy, infrastructure setup, and phased roadmap for the AlphaStar-style entity RL model and league.
- **[INFRA.md](INFRA.md)** — Lean bootstrap infrastructure (cheapest setup to reach measurable gains) and upgrade triggers.
- **[PRACTICE-LAB.md](PRACTICE-LAB.md)** — Documentation for the Practice Lab, Full Match UI, HTTP/Python agent APIs, and local evaluation benchmarks.

## Quick start

From the repo root, with Rust supporting edition 2024:

```sh
cargo test --locked --workspace --manifest-path sim-rs/Cargo.toml
cargo run --locked --manifest-path sim-rs/Cargo.toml --bin pac-worker -- --capabilities
```

These commands do not need Boat, a GPU, or the upstream checkout. For the TypeScript reference engine, `sh setup.sh` installs the pinned upstream revision. See [PRACTICE-LAB.md](PRACTICE-LAB.md) for the UI launchers and [the fleet guide](sim-rs/fleet/README.md) for native deployments.

The port and matching training code were imported from the local Golf lab at `229f524`. Small reference fixtures and build-time tables belong in Git. Local checkpoints, raw replays, full parity corpora, downloaded dependencies, credentials, and compiled libraries do not. Full-corpus parity and historical training runs require their respective local artifacts; a workspace test pass alone does not establish full parity.
