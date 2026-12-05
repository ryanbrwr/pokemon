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
$T --tsconfig tsconfig.full.json sim-rs/parity/gen-cases.ts /tmp/v7/cases.jsonl          # 2639 cases (v7 boards added)
$T --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts /tmp/v7/cases.jsonl /tmp/v7/oracle.jsonl
cd sim-rs && cargo build --release && ./target/release/trace /tmp/v7/cases.jsonl /tmp/v7/rust.jsonl
python3 parity/explained.py /tmp/v7/oracle.jsonl /tmp/v7/rust.jsonl --show=20
python3 parity/compare.py   /tmp/v7/oracle.jsonl /tmp/v7/rust.jsonl --show=20
```

Baseline right after the data step: 0 identical, 26 explained by unsupported, 2013 real mismatches.
Most fail at tick 0 with 2 to 5 fewer RNG calls in Rust, which points at simulation start and core changes.

## v7 corpora (harness, `capy/v7-harness`)

All three are reproducible from the repo; `parity/data/*` and `game-parity/data/` are gitignored except
`parity/data/coverage-cases.jsonl`, which is committed.

| corpus | command (lab root, `T=.full-upstream/node_modules/.bin/tsx`) | cases |
|---|---|---|
| main | `$T --tsconfig tsconfig.full.json sim-rs/parity/gen-cases.ts sim-rs/parity/data/cases.jsonl` (seed 20261125; reads the committed `full-match/benchmark/v7-scraped-boards.json`) | 2639: 1229 unit, 410 item, 400 v6 ranked lineups (`real`), 600 v7 boards (`real7`) |
| coverage | `$T --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts --rebaseline` (needs the main corpus at `parity/data/cases.jsonl`; seed 20261126) | 1005, committed; see `parity/COVERAGE.md` |
| live | `node sim-rs/tools/bundle.mjs sim-rs/parity/capture-live.ts sim-rs/parity/.capture.cjs`, then `PAC_CAPTURE_DIR=sim-rs/parity/data/live NODE_PATH=$PWD/.full-upstream/node_modules node sim-rs/parity/.capture.cjs --candidate=full-match/benchmark/craft-v6.json --opponent=full-match/benchmark/craft-v5.json --seed=1900000001 --validation-games=8 --workers=4 --output=/tmp/cap` and `python3 sim-rs/parity/merge-live.py sim-rs/parity/data/live sim-rs/parity/data/live-cases.jsonl` | 1036 real lobby fights (PvE, ghosts, Atlas nodes) |

`v7-scraped-boards.json` is 1000 top-4 boards (seeded sample) of the 12,906 `version: "v7"` rows in the POKE-9 crawl
(`captain-pokemon/handoffs/POKE-9/scraped-all-modes.json.gz`, sha256 c7ae7845…), unknown items dropped.

Fight cases may carry `playerState.atlasUnlockedNodes` (v7 `player.atlasManager.unlockedNodes`); the status bit
that was `runeProtect` is now `safeguard` (same position); PvE fights pass `{ id: "pve", board }` to `Simulation`
as v7 `initializeFightingPhase` does.

PORTING.md and GAME.md still apply unchanged: port, don't redesign; one `Math.random()` is one draw.
