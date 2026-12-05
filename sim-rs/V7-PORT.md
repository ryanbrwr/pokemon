# v7 port (6.11.2 → upstream prod f3dd93df)

The pinned upstream moved from `5fb68163` (6.11.2) to the `prod` branch head `f3dd93df`
(package.json `7.0.0-beta`, live ranked since 2026-11-29). The last 6.11.2 build is the branch
`sim/v6.11.2`; build v6 evals from there.

## State after the data step (`capy/v7-data`)

* `setup.sh` and `Start Full Match.command` pin `f3dd93df`. `data/*.json` were re-exported
  (`parity/export-data.ts`, `parity/export-game-data.ts`) and `src/enums.rs` regenerated.
* Removed upstream keys (EVIOLITE, SACRED_ASH, ABSORB_BULB, GOLD_BOTTLE_CAP, NULLIFY_BANDANNA,
  AQUA_VEIL, the `*_NEXT_ATTACK` effects, `ShinyItems`) were deleted from the port.
* Logic that changed upstream and is not ported yet is either still the 6.11.2 code (it shows up
  as a parity mismatch) or calls `sim.unsupported("…:v7…")` / `g.world.unsupported(...)`.

## Setup on a fresh machine

```sh
git fetch origin capy/v7-data && git checkout -b <your-branch> origin/capy/v7-data
sh sim-rs/tools/setup-full-upstream.sh        # .upstream + .full-upstream at f3dd93df, node_modules
```

Old/new upstream side by side: `git -C .upstream fetch --filter=blob:none origin 5fb68163dcc19f1d43dbcc711ad5b88f694c1560`, then
`git -C .upstream diff 5fb68163dcc19f1d43dbcc711ad5b88f694c1560 HEAD -- app/core/abilities/<file>.ts`.

## Combat parity loop (v7 corpus)

```sh
T=.full-upstream/node_modules/.bin/tsx
$T --tsconfig tsconfig.full.json sim-rs/parity/gen-cases.ts /tmp/v7/cases.jsonl          # 2039 cases
$T --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts /tmp/v7/cases.jsonl /tmp/v7/oracle.jsonl
cd sim-rs && cargo build --release && ./target/release/trace /tmp/v7/cases.jsonl /tmp/v7/rust.jsonl
python3 parity/explained.py /tmp/v7/oracle.jsonl /tmp/v7/rust.jsonl --show=20
python3 parity/compare.py   /tmp/v7/oracle.jsonl /tmp/v7/rust.jsonl --show=20
```

Baseline right after the data step: 0 identical, 26 explained by unsupported, 2013 real mismatches.
Most fail at tick 0 with 2 to 5 fewer RNG calls in Rust, which points at simulation start and core changes.

PORTING.md and GAME.md still apply unchanged: port, don't redesign; one `Math.random()` is one draw.
