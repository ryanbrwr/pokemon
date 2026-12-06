# game-parity: the whole-game oracle

Reference side for porting the entire Pokémon Auto Chess game loop (shop, pool, economy, phases,
matchmaking, carousel, prompts, combat) to Rust bit-exactly. Combat alone is covered by
`../parity/` (see `../PORTING.md`); this directory covers everything around it.

* `recorder.ts` is bundled with `full-match/self-play.ts`. During real headless self-play games it writes one
  **decision log** per game: the seed plus every external input applied to the room.
* `game-oracle.ts` rebuilds the same headless room from the seed and replays a log through the pinned upstream
  engine (rev `1afd1890`, v7.0.1 ranked, `.full-upstream/`; earlier corpora: `040c04ce` (v7 ranked), `f3dd93df` (v7 beta), `5fb68163` (6.11.2)) **without any lab policy code**. It writes a **game trace**: a canonical
  snapshot of the whole game state after every command and every phase transition. It also checks the replay
  against the live game at every command.
* `game-compare.py` streams two traces (for example oracle vs. Rust) and reports the first divergence per game: the
  step, the event, and the path of the field that differs.
* `profile-split.py` splits a `--cpu-prof` profile of the oracle into combat vs. non-combat time.
* `record-corpus.sh` rebuilds the corpus in `data/`.
* `check-worker.py` compares standalone Rust self-play with the TypeScript room using its native combat planner. It checks complete training receipts, mirrored craft and learned-policy validations, gold and round accounting, decompressed value-state labels, and scripted foundation training. Run `python3 sim-rs/game-parity/check-worker.py` from the lab after building the release worker and Node addon. Use `--output=DIR` to retain both runs.
* `common.ts` holds the parts both sides share: the determinism harness, the snapshot, the diff, and the event codec.

Everything here is self-contained. No lab or `sim-rs` file is modified.

## Commands (from the lab root)

```sh
# esbuild --bundle --packages=external, plus node_modules path imports kept external (see sim-rs/tools/bundle.mjs)
node sim-rs/tools/bundle.mjs sim-rs/game-parity/recorder.ts    sim-rs/game-parity/.build/recorder.cjs
node sim-rs/tools/bundle.mjs sim-rs/game-parity/game-oracle.ts sim-rs/game-parity/.build/game-oracle.cjs
export NODE_PATH=$PWD/.full-upstream/node_modules

# record (any self-play run; --validation-games plays N games = N/2 seeds x 2 mirrored seatings)
PAC_GAME_LOG_DIR=sim-rs/game-parity/data/logs node sim-rs/game-parity/.build/recorder.cjs \
  --candidate=full-match/benchmark/craft-v6.json --opponent=full-match/benchmark/craft-v5.json \
  --seed=1910000000 --validation-games=8 --workers=6 --output=/tmp/sp
#   optional: PAC_GAME_HASH=phase  (checkpoint hashes at phase transitions only; default "all": after every command)
#             PAC_GAME_RUN='{"label":...}'  (free-form run description copied into each log header)

# replay: traces + fidelity check (exit 1 on any divergence)
node sim-rs/game-parity/.build/game-oracle.cjs sim-rs/game-parity/data/logs --out=sim-rs/game-parity/data/traces
#   --no-trace     only check the replay against the logs
#   --no-check     skip the per-command hash checks (the counters and the final state are still checked)
#   --reverse      replay the files in reverse order;  --repeat=N  replay everything N times in one process
node --cpu-prof --cpu-prof-dir=/tmp/prof sim-rs/game-parity/.build/game-oracle.cjs <logs> --no-trace --no-check
python3 sim-rs/game-parity/profile-split.py /tmp/prof/*.cpuprofile

# compare two traces, or two directories of traces matched by game name
python3 sim-rs/game-parity/game-compare.py sim-rs/game-parity/data/traces <actual traces> [--all] [--json]
```

All of `data/` can be rebuilt with `sh sim-rs/game-parity/record-corpus.sh [workers]`.

## The boundary: what a decision log records

A decision log records every **top-level entry into the engine** made on the live room, in order. "Top-level"
means the call did not come from inside another recorded call; nested calls are re-derived by the replay.

| event | live call | replay |
|---|---|---|
| `["U", dt]` | `room.dispatcher.dispatch(new OnUpdateCommand(), {deltaTime: dt})` | same |
| `["D", Command, payload]` | `room.dispatcher.dispatch(new Command(), payload)`. These are all player commands: buy, sell, reroll, level up, move or switch (`OnDragDropPokemonCommand`), equip (`OnDragDropItemCommand`), combine, lock, remove from shop, pick berry, catch, and so on. A fake client is encoded as `{"$client": uid}`. | same, with the class looked up by its export name in `game-commands.ts` |
| `["P", playerId, choiceId, index, bypass]` | `GameRoom.prototype.pickChoice(...)`: item, portal, regional, proposition and legendary prompts. The lab calls the room method, not a command. v7 dropped the `bypassLackOfSpace` parameter, so `bypass` is always `false` and ignored. | `pickChoice(playerId, choiceId, index)` |
| `["A", playerId, nodeId]` | v7 Atlas: `TrainingRoom.unlockAtlasNode(playerId, nodeId)`, identical to GameRoom's `Transfer.ATLAS_NODE` message handler: if `!gameFinished && stageLevel >= STAGE_ATLAS_UNLOCKED (20)` and the player exists, `player.atlasManager.unlockNode(nodeId, player, room)` (which itself checks life, Emera and connectivity). | same |
| `["G", playerId, changes]` | Direct self-play headroom grant (life, items, level, gold, free rolls and XP) | same |
| `["V", playerId, x, y]` | `room.miniGame.applyVector(...)`: carousel steering | same |
| `["K", dt]` | `room.clock.tick()` after the simulated clock advanced by `dt`. Self-play's `advanceSimulationClock` runs this before every update and inside `resolvePreparationTimers`. Room timers (wanderers, delayed rewards, transformations, `setTimeout` redirected to the clock) fire here. | `simTime += dt; room.clock.tick()` |
| `["T", value]` | `state.time` written outside the engine: `TrainingRoom.tick`'s advance sets `-1`, and `resolvePreparationTimers` subtracts its delays | `state.time = value` |

Bookkeeping events (no engine call):

| event | meaning |
|---|---|
| `["S", rng, uuid]` | Lab code moved the counters between two engine entries. The lobby `Math.random` stream is at call `rng` and the uuid counter at `uuid` before the next event. The replay draws and discards values up to `rng`, then sets the uuid counter. It is an error if the replay is already past either value. |
| `["R", [v...]]` | The next event ran while `Math.random` was **not** the lobby stream (for example a search/branch mode that swapped streams). Its draws are recorded as literal values and the replay serves exactly those. |
| `["X", [[ordinal, [[args]...]]...]]` | Inside the next event, an upstream auto-pick called `room.pickChoice`, and the lab's `SelfPlayRoom.pickChoice` override turned call number `ordinal` into these `GameRoom.prototype.pickChoice` calls (possibly none) instead of passing it through. |
| `["H", hash, rng, uuid]` | Checkpoint written after the previous event: the live state hash (sha1 of the canonical snapshot, 16 hex digits) and the counters. Written after every D/P/V event and every phase transition. The replay verifies it. |
| `["*", n, [e1, e2?]]` | Run-length compression: the block of one or two events is repeated `n` times. A fight is mostly `["*", 2484, [["K",16],["U",16]]]`. |

**Why this boundary.** It is the narrowest one that covers everything self-play does to a room:

* Every lab action ends up as one of these calls. `performBoardAction` dispatches commands, the "choice" action
  calls `pickChoice`, and carousel moves call `applyVector`.
* The engine's own time flow is just as explicit. `TrainingRoom.tick` dispatches `OnUpdateCommand` and the simulated
  clock is ticked on its own, so the decisions of the lab driver loop (tempo, `requestedAdvance`, `townTicks`,
  preparation-timer resolution) are fully captured by the U/K/T sequence. The replay never runs `TrainingRoom.tick`,
  `prepareOpponents`, `driveOpponents`, `legalActions` or any policy.
* The replay room is a plain `TrainingRoom` (headless, no agents). `SelfPlayRoom`'s only override that upstream calls
  back into is `pickChoice`, which is handled by `X`.
* Policy code never needs to run on replay: the counters it moves are restored by `S`.

**Measured policy consumption** (every corpus game): lab policies drew **0** values from the lobby `Math.random`
stream between engine entries. Their randomness is all on private streams: per-seat `seeded(seed ^ salt)` actors, and
`engine.ts` fights that swap `Math.random` to their own seed and restore it. They do consume the uuid counter heavily,
about 90k to 130k ids per game, by creating `Pokemon` and fight entities in their own evaluations. No event needed `R`
or `X`. The machinery exists for search, spending-branch and control-swap modes, which swap streams or override picks.
Those modes were not recorded.

## The determinism harness (`common.ts installHarness`, identical in recorder and replayer)

* **`Math.random`** becomes an accessor property. An assignment selects a stream and a read returns a counting
  wrapper of that stream, so `const r = Math.random; ...; Math.random = r` round-trips. The **lobby stream** is the
  function selected when the room is created: self-play's `seeded(match.seed)`, a mulberry32 variant identical to
  `engine.ts seededRandom`. `rng` in logs and traces is its call count.
* **`crypto.randomUUID`** returns `"u" + counter` padded to 5 digits, the same shape as the combat oracle. The
  counter is reset to 0 when a match message reaches the worker, so the room key is `u00001`. Ids reach six digits
  late in a game; nothing upstream depends on the id text, except double-up partner ordering, which self-play does
  not use.
* **`Date.now`** returns `1_800_000_000_000 + (room.clock.currentTime − room clock at the last Simulation.start of
  the lobby)`. That is the combat oracle's `BASE + elapsed fight time`, for all four interleaved fights at once.
  Without it, Tadbulb's supercharge (`Date.now() - lastSuperchargeTime < 3000`) uses the machine's wall clock. A 3 s
  wall-clock window spans whole fights in headless play, so a game with Tadbulb depends on machine speed and
  disagrees with the combat port. This also keeps `TrainingRoom`'s 60 s idle check (`Date.now() - lastActionTime > 300000`) from ever
  disconnecting a slow game. Before the room's clock exists, `Date.now` is the constant base.
* **`setTimeout`** is redirected to `room.clock.setTimeout` after creation, as self-play does, so timers follow
  simulated time.
* **No macrotask turns during a game.** The self-play loop only awaits `Promise.resolve()` (microtasks), so real-time
  intervals never run mid-game: colyseus `patchRate`/`broadcastPatch`, colyseus stats, the ws transport, and pm2
  metrics. The replayer reads the whole log up front and never awaits between events. An earlier `readline` reader
  that yielded diverged a few thousand events in, at a point that moved with replay speed. Background timer code
  had drawn from the lobby `Math.random` stream. Microtask-only yields and encoding a state patch after every
  command were both tested and change nothing.

## Decision log format (`data/logs/<seed>-<seats>.log.jsonl.gz`, `pac-game-log/1`)

The file is gzipped JSON lines. `<seats>` is the first letter of each seat's entrant in room order
(`c`=challenger/candidate, `i`=incumbent/opponent, `b`=baseline).

1. Header object: `format`, `upstream`, `seed`, `run` (label, candidate and opponent policy files), `seats`
   (`[{id, entrant, policy (sha1 prefix of the policy JSON), learner}]` in room order: `local-player`, `seat-0`..`seat-6`),
   `hashMode`, `env.PAC_NO_SCHEMA_TRACKING` (the replay must run with the same value), `match` (scalar match flags), and
   `ready`: `{rng, uuid, time, hash, state}`. `ready` holds the counters and full canonical state right after the room
   was created, when self-play cleared the simulation interval, before any event.
2. One event per line (the arrays above).
3. Footer object: `end`, `incomplete` (null for a finished game), `events` (the engine-event count after expansion),
   `stage`, `phase`, `rng`, `uuid`, `placements` (`[id, rank, alive, life]` per seat), `hash` and `state` (the
   recorder's own end-of-game snapshot), `stats` (policy draws and uuids, skips, literal draws, time writes, nested-pick
   deviations, hashes, wall/engine/policy ms) and `commands` (counts by kind).

Room creation on replay mirrors `play()`: `Math.random = seeded(seed)`, one `crypto.randomUUID()` for the room key,
`matchMaker.createRoom` (`TrainingRoom.onCreate`: 8 players, `assignShop`, miniGame init and so on), then clearing
the simulation interval, `clock.now = () => simTime` with `simTime = clock.currentTime`, and the `setTimeout`
redirect. The replay then checks `ready.rng`, `ready.uuid`, `ready.time` and `ready.hash`. A Rust port must reproduce
`onCreate`'s RNG consumption. `ready.state` is the expected result.

## Lab Atlas policy (v7)

Upstream bots never use the Atlas, so every lab seat (all self-play policies, every seat in a `SelfPlayRoom`) uses one
fixed rule, independent of its policy file: in `TrainingRoom.prepareOpponents()` (the start of each PICK phase, after
self-play headroom grants and before any shop/board action), for each alive seat in `state.players` order, while
`stageLevel >= 20` and some node is unlockable, unlock the **first node in `AtlasTree.nodes` declaration order**
(`root` is always already unlocked) for which `player.atlasManager.canUnlockNode(nodeId, player)` is true. Each unlock
is one `["A", playerId, nodeId]` event. In practice a seat spends all of its Emera every round, walking
`croagunk, wobbuffet, lapras, condition_dusknoir, dusknoir, makuhita, ...` subject to connectivity and conditions.
Prompts the unlock creates are answered later by the seat's ordinary choice handling (`P` events). The Rust replay
only needs to execute `A` events; a Rust self-play driver that wants the same lab behaviour must implement this exact
rule (`room.ts atlasChoice`). The native-game host (`PAC_RUST_GAME=1`) skips it.

## Game trace format (`data/traces/<name>.trace.jsonl.gz`, `pac-game-trace/1`)

The file is gzipped JSON lines:

1. `{format, game, seed, seats}`
2. `{step: 0, ev: -1, kind: "init", stage, phase, rng, uuid, state: <full snapshot>}`
3. One line per step, written after every D/P/V event and after any event that changed the phase, the stage or
   `gameFinished`: `{step, ev, kind, stage, phase, rng, uuid, d: [ops]}`. `ev` is the 0-based index of the engine
   event (bookkeeping events excluded, `*` blocks expanded). `kind` is the command class name, `P`, `V`, or `phase`
   for a transition caused by a U/K event. `rng` and `uuid` are the counters after the event. Ops are
   `["s", path, value]` (set, or append a new key at the end of an object) and `["d", path]`. An object whose key
   order changed is replaced whole. An array whose length changed is replaced whole, and so is a small primitive
   array (8 elements or fewer) that changed. An actual trace may put a full `state` in a step instead of `d`.
4. `{end: true, events, rng, uuid, placements, ok, errors}`

**Snapshot** (`common.ts snapshot`): `{state, shop, players, simulations, miniGame}`.

* `state`: every `GameState` field except players, simulations, the bot manager, the shop, wall-clock start/end
  times and lobby metadata. It includes `time`, `roundTime`, `phase`, `stageLevel`, `updatePhaseNeeded`,
  `simulationPaused`, `gameFinished`, weather, light, `townEncounter(s)`, `additionalPokemons`, the
  avatars/floatingItems/portals/symbols maps and the PvE rewards.
* `shop`: the five shared pools as order-preserving run-length lists `[[pkm, run], ...]`. Pool order matters
  because picks index into it and releases append.
* `players`: a generic walk of every `Player` field (schema fields plus plain own properties). That covers the
  board (bench and field units with every `Pokemon` field: stats, items, dishes, types, positions, stars,
  evolution rule, stacks), shop, `shopLocked`, `shopFreeRolls`, money, life, experience, streak, interest,
  synergies, effects, choices, history, opponent fields, rank, alive, wanderers, `gameStats`, berry trees, flower
  pots, ground holes, buried items, tms, weather rocks, regional pools, titles, `pokemonsPlayed`, and more.
* `simulations`: per fight, the players, `started`, `finished`, `winnerId`, weather and ghost flag, plus
  `[id, name, hp, shield, pp, x, y]` per entity. Combat internals are covered by `../parity/`.
* `miniGame`: `timeElapsed`, center, rotation, `symbolsByPortal`, alive players, and per matter.js body
  `[x, y, vx, vy, angle, angularVelocity, mask]`.

Maps become JSON objects in insertion order, and insertion order is part of the state. Sets and arrays become
arrays. Non-finite numbers and `-0` become the strings `"NaN"`, `"Inf"`, `"-Inf"` and `"-0"`. All other numbers are
exact doubles; nothing is rounded.

## Verification

The `game-oracle` exit status covers the per-command hash checkpoints, the counters, the event count, the final
snapshot and the placements. On top of that:

* `--repeat=2` replays all games twice in one process.
* `--reverse` replays them in reverse order in a separate process, and the traces are byte-identical.
* Re-recording a run reproduces the same logs.

The results and the corpus statistics are in `data/manifest.json` and in the report of the session that built this.

## Caveats

* v7 (schema 5): collection subclasses whose class name does not end in `Schema` are snapshotted as arrays by
  `instanceof` (`player.effects`, an `Effects extends SetSchema`, is now the list of active effects; before it came
  out as `{"deletedItems": {}}`). A Rust snapshot must emit `effects` as that array.

* The replayer depends on `full-match/room.ts` (`TrainingRoom.onCreate` and its module-level Astral Barrage patch)
  as well as upstream. Other lab files change often. A log is only valid for the lab and upstream revision that
  recorded it, so re-record after `room.ts` changes.
* With `PAC_NO_SCHEMA_TRACKING=1|2` the replay must use the same setting; the replayer enforces this. The corpus was
  recorded with it unset.
* An `OnPokemonCatchCommand` on an Unown wanderer awaits Mongo; only user metadata depends on that, not the game
  state.

## Rust CLI and expanded corpus

From the lab directory, `sh sim-rs/game-parity/record-corpus.sh 6 expanded` records 48 separate craft-v5 and craft-v6 games into `game-parity/data/expanded`. The original 36 logs stay available in `game-parity/data/logs`. Both suites use the pinned TypeScript oracle.

From the crate directory, run `target/release/game-replay game-parity/data/expanded/logs --out=/tmp/pac-expanded-rust` followed by `python3 game-parity/game-compare.py game-parity/data/expanded/traces /tmp/pac-expanded-rust`. Check both exit codes. For throughput measurements, `--summary` writes one JSON row per game and checks the initialization, counters, final hash, placements and unsupported markers. The strict trace run also verifies intermediate state hashes and emits the observations for the comparator.

Run `python3 sim-rs/game-parity/check-calibration-capture.py` from the lab directory to compare the seven-opponent practice capture against the TypeScript room on seeds 92511 and 92512. The reference installs deterministic UUIDs and resets their counter at room creation. The comparison checks the entire serialized file, including IDs allocated between live actions by planning simulations.
