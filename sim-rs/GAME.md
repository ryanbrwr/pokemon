# sim-rs whole-game port (`pac_sim::game`)

Combat is a bit-exact Rust port (PORTING.md). This document is the contract for porting
everything around it — the headless `GameRoom` that full-match/self-play.ts drives — so that
the Rust game, fed the same decision log as the TS oracle in `sim-rs/game-parity/`, produces
the same per-step state snapshots, including every `Math.random()` and `crypto.randomUUID()`.

Everything in PORTING.md §1 applies unchanged (port don't redesign, f64, `crate::js` helpers,
one `Math.random()` = one `rng.next()` in order, insertion-ordered maps, slot-cursor iteration,
drop visuals/broadcasts but keep hidden state changes, never panic). This file adds the
game-level rules. Upstream is `.upstream/app` (rev 5fb68163, identical to `.full-upstream/app`).

## Verified implementation

The release build reproduces 36 original games and 48 additional craft-v5/v6 games on the recording platform. The two corpora cover 10,735,797 events and 220,791 recorded steps. Per-command and phase-transition comparisons, final placements, RNG and UUID counters pass. The Rust combat engine also matches the upstream traces on 5,066 recorded and generated fights with zero unsupported markers.

The standalone `pac-worker` runs room creation, combat, economy, matchmaking, town physics, timers, self-play policies and the online learner. The Rust `pac-fleet` controller schedules shards and publishes checkpoints. The separate TypeScript oracle and historical mixed-language workers support differential verification. [Worker setup](fleet/README.md) and [benchmark results](PERF.md) describe the entry points and measured workloads.

Two additional training recordings exercised cases beyond the original corpora. A stage-21 Spiky Shield cast moved its caster midway through a row, which changed the remaining cells hit by the ability. That match now reproduces all 124,882 events and all 4,113 saved steps. The combined foundation/draft recording also matches all 2,538 saved steps.

## 1. Survey: what self-play reaches

`sim-rs/game-parity-survey.json` (regenerate: header of `game-survey/survey-entry.ts`).
Method: the real self-play entry (`full-match/self-play.ts`, craft-v6 vs craft-v6 and craft-v5 vs
craft-v6, 10 lobbies, 2 runs) bundled with a hook that counts dispatched commands; exact call
counts from V8 precise coverage (`NODE_V8_COVERAGE`), CPU from `--cpu-prof`, both mapped back to
upstream files through the esbuild source map (`game-survey/analyze.mjs`). Client, DB, lobby,
tournament, transport code is excluded. The JSON lists every reached function (file, line, bytes,
calls, self/inclusive ms), per-file and per-subsystem totals, command counts and the matter-js
functions the town reaches.

Per 10 lobbies: 603k OnUpdateCommand (468k in FIGHT, 135k in TOWN, 310 in PICK), 701 phase
changes, 1322 fights (554 PvE, 738 PvP, 30 ghost) = 1.29M `Simulation.update`; player commands:
DragDropPokemon 9962, ShopReroll 4577, BuyPokemon 3897, SellPokemon 2030, LevelUp 1430,
DragDropItem 1001, DragDropCombine 524, `room.pickChoice` 731. Not reached: Catch, PickBerry,
RemoveFromShop, Lock, UseItem, DOUBLE_UP, bots from DB, dojo/expeditions.

CPU (563 s busy over all processes): lab policy code 248 s (44%), `@colyseus/schema` change
tracking 233 s (41%; `PAC_NO_SCHEMA_TRACKING=2` removes most of it), upstream app 34.6 s (6%) of
which combat 15.3 s and non-combat 19.3 s, matter-js 6.5 s, GC 7.5 s. Non-combat self time by
subsystem: Pokemon models (constructors, getters) 6.9 s, `getPokemonData` 3.9 s, shop/pool 3.7 s,
mini-game 0.8 s, matchmaking 0.6 s, alt forms 0.6 s, player 0.5 s, game-commands 0.4 s,
synergies 0.4 s, factory 0.3 s. Biggest reached non-combat files: pokemon.ts (hooks, 34 KB of
overrides), game-commands.ts (58 KB reached of 80 KB), mini-game.ts (29 KB), player.ts (27 KB),
game-room.ts (25 KB), shop.ts (22 KB), matter-js (96 functions, 82 KB incl. comments).

## 2. Layout and ownership

`src/game/` (enable with `pub mod game;` in src/lib.rs — the only shared-file change).

| file | owner | upstream |
|---|---|---|
| `mod.rs`, `state.rs`, `enums.rs`, `clock.rs`, `lockstep.rs`, `commands/mod.rs`, `io/decision.rs`, `tests.rs` | integrator (FROZEN) | framework |
| `shop.rs`, `precomputed.rs`, `data.rs` (+ `parity/export-game-data.ts`, `data/game.json`) | shop | models/shop.ts, precomputed/*, config constants |
| `room.rs`, `utils.rs`, `io/snapshot.rs`, `driver.rs` (+ node/cabi additions) | room | game-room.ts, game-state.ts, utils/board.ts |
| `models/*` | player | player.ts (game half), synergies.ts, experience-manager, customs, titles |
| `commands/update.rs`, `fight.rs` | phase | game-commands.ts phase machine, simulation.ts onFinish/stop game half |
| `commands/actions.rs` | actions | game-commands.ts player commands |
| `evolution/*`, `pokemon/hooks.rs`, `pokemon/mod.rs` | evolution | evolution-logic/*, pokemon.ts onAcquired/afterSell/divergentEvolution |
| `pokemon/factory.rs`, `pokemon/regions.rs`, `pokemon/effects.rs` | pokemon | pokemon-factory.ts, config/game/pokemons.ts, isInRegion, game-time item/passive effects |
| `matchmaking.rs`, `pve.rs`, `side/*` | matchmaking | matchmaking.ts, pve-stages.ts, eggs, flower pots, scribbles, bots |
| `mini_game/mod.rs` | town | mini-game.ts, avatar/portal/floating-item models |
| `mini_game/matter/*` | matter | matter-js 0.20.0 subset |

Rules: a batch edits only its files; public signatures are final (add private helpers and private
struct fields freely; a new public fn in your own file is fine). Need a frozen-file change (a
`GameState` field, a `Command` variant, a decision-log step)? Ask the integrator; until then work
around nothing — mark `g.unsupported(..)`. Every stub body is `g.unsupported("game:<file>:<fn>")`
followed by a neutral return; replace the body, keep the `// port of <file>:<fn>` header.

## 3. Architecture

### 3.1 The `Game`

```rust
pub struct Game {
    pub world: Simulation,  // rng, uuid_counter, players (core Player), pokemons (arena), singletons, unsupported
    pub state: GameState,   // room.state minus what world holds (state.rs)
    pub clock: Clock,       // room.clock (colyseus ClockTimer semantics)
    pub fights: Vec<Fight>, // state.simulations, insertion order
    pub room: RoomFields,   // additional pick pools, MiniGame
}
```

Every game function takes `g: &mut Game` (the `sim: &mut Simulation` of PORTING.md).

* **Seats.** A player is a `Seat` (usize): `g.world.players[seat]` is the core `Player`
  (combat-relevant fields: money, life, streak, level, items, board, synergies, effects,
  inventories…), `g.state.players[seat]` is the `GamePlayer` (shop, xp, history, choices,
  opponents, wanderers, regional pools…). The seat order is `state.players` MapSchema order.
  **Single source of truth**: a field that exists in the core `Player` is never duplicated
  (`experienceManager.level` = core `level`, `gameStats.totalMoneyEarned` = core
  `total_money_earned`). `world.players` may hold PvE pseudo players after the seats during a
  fight round (`fight::pve_pseudo_player`, truncated when `state.simulations` is cleared).
* **Board Pokemon** are `Pid`s into `g.world.pokemons` (never compacted: fights also allocate
  models there). `player.board` is the core `OrderedMap<Pid, ()>` (MapSchema semantics: `set` of an
  existing key keeps its slot, delete + set moves it to the end).
* **Reuse the core** for everything it already ports, called on `g.world`: `Player::new`
  (replays the constructor's draws), `add_money`, `update_synergies` (with all inventory
  updaters and `Effects.update`), `transform_pokemon`, `carry_over_permanent_stats`,
  `apply_stat_board`, `create_pokemon_from_name(_custom)`, `get_weather`, `data::*`.
* **Ids.** `crypto.randomUUID()` = `g.next_uuid()` ("u00001"…, the same counter fights use). The
  game-parity oracle must mock it identically (`oracle.ts` does: `"u" + padStart(5)`).
* **Time.** `Date.now()` = `1.8e12 + clock.current_time` (fights get `sim.elapsed =
  clock.current_time`); `state.time` is the phase countdown OnUpdateCommand decrements.
* **Data.** Game tables come from `data/game.json` (`game::data::game_data()`), exported by
  `parity/export-game-data.ts` (batch shop, first task). Pure-function tables are better exported
  than ported (isInRegion per (Pkm, DungeonPMDO), getPokemonBaseline, alt forms, PVEStages
  boards, shop lists, prices).
* **Schema numbers** (`uint8` money etc.) are plain JS numbers at runtime (no coercion headless);
  port them as f64 without clamping unless upstream clamps explicitly.

### 3.2 Commands and the phase machine

`commands::dispatch(g, Command)` = colyseus `Dispatcher.dispatch`: run `execute`, then dispatch
the child commands it returns, in order (OnUpdateCommand returns `[OnUpdatePhaseCommand]`).
`OnUpdateCommand` and `OnUpdatePhaseCommand` are ported (commands/update.rs) as reference:

```
on_update(dt): time -= dt; roundTime; if time < 0 → updatePhaseNeeded
               else FIGHT → lockstep::update_fights(dt) (+ DOUBLE_UP reinforcements), all finished → time = 3000
               else TOWN  → mini_game::update(dt)
               updatePhaseNeeded && time < 0 → [UpdatePhase]
on_update_phase: phase unset (null) → initializeTownPhase (v7: start_game dispatches this)
                 TOWN → stopTownPhase, stage 0→1, initializePickingPhase
                 PICK → stopPickingPhase, checkForLazyTeam, initializeFightingPhase
                 FIGHT → stopFightingPhase, carousel stage ? initializeTownPhase : initializePickingPhase
```

Async commands (`OnPokemonCatchCommand`, `OnJoinCommand`) run synchronously up to their first
`await`; port the synchronous prefix in place and the continuation where it resolves.

### 3.3 Fights: lockstep on one shared RNG (implemented, `lockstep.rs`)

In the live room the four fights of a round are `Simulation`s sharing the process: one
`Math.random` stream, one uuid counter, the same `Player` objects, module-level effect singletons
and `room.clock`; OnUpdateCommand updates them one after another in `state.simulations` order,
tick by tick. The core `Simulation` owns those things by value, so the game keeps the one true
copy in `g.world` and **swaps** them into the fight for every call and back afterwards:

```rust
pub fn swap_shared(world: &mut Simulation, fight: &mut Simulation) // rng, uuid_counter, players,
                                                                   // pokemons, singletons, unsupported
pub fn with_fight<R>(g: &mut Game, idx: usize, f: impl FnOnce(&mut Simulation) -> R) -> R
    // sets sim.elapsed = clock ms, sim.room_time = state.time, swaps in, runs f, swaps out,
    // then moves sim.timers into the game clock (same order, same remaining delay)
pub fn update_fights(g: &mut Game, dt: f64) -> bool  // the FIGHT branch of OnUpdateCommand
```

`std::mem::swap` of six fields is O(1): no copies, no core change, and every draw lands on the
shared stream exactly where upstream draws it. `fight::create_fight` builds the fight
(`Simulation::blank` + core `construct` under `with_fight`), `fight::start` runs `sim.start()`
(PvP rounds: from a 2500 ms game-clock timer, as upstream), `fight::finish`/`stop` cover
stopFightingPhase. Verified: one fight through the lockstep path is draw-for-draw identical to the
standalone runner (`trace::run_case`) on **4148/4148** parity cases (ticks, winner, rng count), and
four interleaved fights are deterministic (`game::tests`). The test also showed that fight code
reads `room_time` at construction: `state.time` must be FIGHTING_PHASE_DURATION before the
constructors run (initializeFightingPhase does it in that order).

Fight timers: upstream fights call `setTimeout`/`room.clock.setTimeout`, i.e. the room clock
(self-play patches the global `setTimeout` to it). The game clock (`clock.rs`) ports colyseus
`ClockTimer`: `tick` walks timers **last to first**, so same-tick timers fire in reverse
registration order (the standalone combat runner fires forward — fine for single fights, wrong
for rooms); finished timeouts are removed on the next tick; timers added during a tick wait for
the next one; intervals fire at most once per tick.

The rest of `simulation.onFinish` that the combat core skips (addBattleResult, streak,
LEADERS_CREST transfer, totalPlayerDamageDealt + MISSION_ORDER_RED, weather rock collection,
DOUBLE_UP life rule, `room.rankPlayers()`) is `fight::battle_results`, run right after the update
in which `finished` flipped. None of it draws, so this is equivalent, except the MISSION_ORDER_RED
completion (its wanderer takes a uuid) — fixed by R3 below.

**Core requests** (additive; nothing blocks wave 1; the alternative "Simulation takes `&mut Rng`
per update" was rejected: the core reads `sim.rng` in hundreds of places and the swap already
gives exact sharing):

* **R1 room callbacks.** `pub trait RoomHooks` (text in `game/fight.rs`; move it to e.g.
  `src/core/room_hooks.rs`) and `pub hooks: Option<Rc<dyn RoomHooks>>` on `Simulation`, `None` =
  the oracle's mock room (no-op / `null`). Call sites: abilities `order-up.ts:29`
  (spawnOnBench), `hidden-power.ts:125,130,432` (pickFish, spawnOnBench,
  checkEvolutionsAfterPokemonAcquired), `magnet-pull.ts:11` (shop.magnetPull), `time-travel.ts:29`
  (partner lookup); `items.ts:502-503` (fishing rod: pickFish + spawnOnBench), `items.ts:1197`
  (DOUBLE_UP partner); `synergies.ts:506` (bug nest spawnOnBench). The game installs its
  implementation for the duration of `update_fights` (game moved into `Rc<RefCell<Game>>`, each
  callback swaps the fight's shared fields back into `world`, runs the game function, swaps again).
* **R2 game mode.** `Room.game_mode` (DOUBLE_UP branches of onFinish, computeRoundDamage, items).
* **R3 end of onFinish.** Call `hooks.after_on_finish(sim)` at the end of `on_finish` (and apply
  the DOUBLE_UP no-life-loss rule there), so battle results and `rankPlayers` run at the upstream
  point inside `update`.
* **R4** `Simulation::stop()` (clear teams, weather NEUTRAL, winnerId "") — or confirm the game may
  do it on the pub fields.
* **R5** `Player::pseudo(sim, id, board)`: the PvE `{ id: "pve", board }` object without the
  constructor's draws (the game can build the struct literal meanwhile; it breaks loudly when
  `Player` gains fields).
* **R6** guarantee that `sim.singletons` only holds module-level instances (the game shares them
  across fights and rounds, like the JS module does); anything per-fight must live elsewhere.
* **R7** keep `models::player::{on_acquired, try_evolve}` as the fight-time subset; out-of-fight
  evolutions/acquisitions use `game::evolution` / `game::pokemon::hooks` (via R1 from fights).
* **R8** `update_fairy_wands` creates `PlayerChoice`s upstream; the core only counts them
  (`wand_choices`) and burns the uuid. Record the created ids and the cancelled count (e.g.
  `pending_wand_choice_ids: Vec<String>`) so `game::models::player::update_synergies` can
  materialize/cancel the exact `PlayerChoice` objects.

### 3.4 Town mini-game and matter-js

`mini_game` ports mini-game.ts on `mini_game::matter`, a bit-exact port of the matter-js 0.20.0
functions the survey lists. `Events.on(engine, "beforeUpdate" | "collisionStart")` closures are
the `TownEvents` implementation of `matter::engine::EngineEvents`, called by
`matter::engine::update` at the upstream trigger points (beforeUpdate before integration,
collisionStart after Pairs.update and before the resolver). Bodies/constraints are indices into
the engine; `Composite` order = vector order with `removed` tombstones.

## 4. Inputs and outputs (shared with sim-rs/game-parity)

### 4.1 Decision log (`io/decision.rs`, JSONL)

The log records everything the harness does to the room, at the dispatcher boundary, so neither
side replays policy code:

```
{"t":"tick","dt":16}        one TrainingRoom.tick loop iteration: advanceSimulationClock(dt) + OnUpdateCommand
                            (dt 0 too: clock.tick(0) fires due timers, room.tick(0) is common in self-play)
{"t":"clock","dt":250}      advanceSimulationClock alone (SelfPlayRoom.resolvePreparationTimers)
{"t":"time","value":-1}     state.time = value (requestedAdvance, timer resolution)
{"t":"cmd","cmd":"OnBuyPokemonCommand","player":"seat-0","payload":{"index":2}}   TS payload keys
{"t":"choice","player":"seat-0","choiceId":"u00123","index":1}   room.pickChoice
{"t":"vector","player":"seat-0","x":3,"y":-2}                    miniGame.applyVector (town steering)
{"t":"atlas","player":"seat-0","node":"lapras"}                  Transfer.ATLAS_NODE / TrainingRoom.unlockAtlasNode
                            (ignored unless !gameFinished && stageLevel >= 20; engine event ["A",player,node])
{"t":"rng","n":3}           Math.random draws harness code takes from the lobby stream
{"t":"snapshot","label":"stage 4 PICK"}
```

Room creation is a `GameConfig` (driver.rs): lobby seed, uuid counter at creation, game mode,
special rule, seats (id, name, elo, avatar, isBot, rank, role), matter `Common._nextId/_seed`.
Self-play notes for the oracle: policies temporarily replace `Math.random` with their own seeded
functions and restore the lobby one — those draws are not on the lobby stream; any harness draw
that is must be logged as `rng`. `globalThis.setTimeout` is the room clock in self-play.

For a Mongo-backed opponent, set `isBot: true` in its seat configuration. When the host's
bot lookup resolves, send the stored `steps` once through the same game handle. Deliver the
event at lookup completion to preserve the order of the bot's four wand draws and board IDs.

```json
{"t":"botScenario","player":"bot-id","steps":[{"roundsRequired":0,"board":[{"name":"ABRA","x":3,"y":1,"shiny":true,"emotion":"Happy","items":["TM_COUNTER"]}]},{"roundsRequired":2,"board":[{"name":"KADABRA","x":3,"y":1}]}]}
```

The initial board appears immediately. After each fight, registered bots advance their progress
and load the next board when its `roundsRequired` is reached. If the lookup finds no scenario,
the host sends no event and the bot keeps its existing board.

v7 room start: `start_game` dispatches `OnUpdatePhaseCommand` with `phase` null (snapshot writes
`"phase": null` until then), which runs `initializeTownPhase`, exactly like GameRoom.startGame.

### 4.2 Snapshot (`io/snapshot.rs`)

`snapshot(g, label) -> serde_json::Value`: schema field names (camelCase), MapSchemas as arrays in
insertion order, plus `rng` (draw count), `uuid` (counter) and `unsupported` (markers hit so
far — a divergence after a marker is "not ported yet", before it is a bug). Batch room aligns the
field set with the oracle's state walk (game-parity/explore.ts) and never reorders keys.

## 5. Determinism hazards (check these first when a snapshot diverges)

1. Same-tick timer order (reverse, §3.3) and timer delays measured from registration.
2. `state.time` / `room_time` at fight construction (§3.3).
3. One `Math.random` stream: game, all fights, Player constructors, shop, matchmaking, carousel.
4. Process-global counters: uuid counter, matter `Common._nextId` (body ids → pair ids → pair
   order) and `Common._seed`. Workers play several matches per process, so the oracle should run
   one lobby per process or record the counters in the GameConfig.
5. MapSchema semantics (delete during forEach, re-set keeps slot) and ArraySchema splice/push order.
6. JS sort stability and comparator NaN behaviour (rankPlayers, matchmaking, shop candidates).

## 6. Whole-game bindings

Build the Node addon with `sh node/build.sh`. It exports `runGame(configJson, logJsonl)`,
which returns a JSON array of observations for an explicit Step sequence or a `pac-game-log/1`
recording. Recorded games validate the creation, intermediate checkpoints and footer.
For interactive play, `new GameHandle(configJson)` creates the room. `step(lineJson)` returns
an observation as JSON or `null`. `snapshot()` and `status()` return JSON strings. Status
includes the RNG and UUID counters, completion and unsupported features. For a long recording
whose observation array would exceed Node’s `buffer.constants.MAX_STRING_LENGTH`, consume
observations with `GameHandle` as the policy makes decisions.

Build the C library with `sh cabi/build.sh`. `cabi/pac_game.h` declares the entry points and
ownership rules. In Python, add `cabi` to `PYTHONPATH`, then import `GameHandle` and `run_game`
from `pac_sim`. Use `with GameHandle(config) as game` to release the handle automatically.
`game.step(event)`, `game.snapshot()` and `game.status()` return Python values. `run_game(config,
log)` accepts a JSONL string or an iterable of steps and returns the observation list.

Policy code can use `game.random()` as its match-level `Math.random` and `game.nextUuid()`
as its deterministic UUID source. Both advance the room counters immediately. If external
code already allocated IDs, `game.syncUuid(counter)` advances to that absolute count and
rejects attempts to rewind it. A search or spending policy that replaces `Math.random` can use `stepWithRandom` to run a
native step against its alternate mulberry32 stream. The operation returns the observation
and updated stream state, including the separate states used by phase-aligned searches.
The fleet bridge performs this handoff automatically and rejects unregistered replacements.

`game.policyObservation()` returns a JSON object containing room state and players in seat
order. Pass a player ID to read one seat's board. Each board model includes the live
`final`, `canBePlaced`, `canBeCloned`, `canEat`, `hasEvolution` and `doesCountForTeamSize`
getters. The projection skips simulations, shared shop pools and Matter bodies. For
synchronous live commands, pass a Step object serialized to JSON to `game.step`, then read
the decision fields with `policyObservation`. Python exposes `random`, `next_uuid`,
`sync_uuid` and `policy_observation` on the same handle.

Live games choose the seasonal Deerling from the local calendar. Supply `seasonalDeerling`
to override it. `matterNextId` and `matterSeed` initialize an isolated Matter engine for
independent replay. When omitted, handles share the process counters as upstream rooms do.

### Mixed-language self-play verification

Set `PAC_RUST_GAME=1` for the headless worker to run its game simulation through the native
handle. The worker keeps the JavaScript policy implementation, including preparation, shop,
formation, carousel and clock decisions. Its board and seat views refresh synchronously
after native commands. `PAC_RUST_COMBAT` independently selects the backend for policy-side
hypothetical combat. Use `PAC_SIM_NODE` to point to the built addon when running a bundled
worker outside the checkout.

To check decisions against reference games, set `PAC_RUST_GAME_VERIFY_DIR` to the directory
of matching TS decision logs. The worker compares all policy commands, choices and town
vectors and recorded headroom grants while playing. It validates the ready and final
state hashes and counter totals. For example,
from the lab root, after building the addon and the self-play bundle:

```sh
NODE_PATH="$PWD/.full-upstream/node_modules" PAC_RUST_GAME=1 \
  PAC_RUST_GAME_VERIFY_DIR="$PWD/sim-rs/game-parity/data/expanded/logs" \
  node "$SELF_PLAY_BUNDLE" --candidate=full-match/benchmark/craft-v6.json \
  --opponent=full-match/benchmark/craft-v5.json --seed=2010000000 \
  --validation-games=2 --workers=1 --output="$RESULT_JSON"
```

## 7. Work breakdown

`game-batches.json` (sizes = upstream bytes, CPU from the survey). Wave 1 (independent): shop
(data export first), room, player, evolution, matchmaking, matter. Wave 2: phase, actions,
pokemon, town. Milestones: lobby creation snapshot → first PICK → PvE stages 1-3 → first item
carousel → PvP rounds through lockstep fights → whole games.

## 8. Workflow

Sandbox rules of `parity/PARALLEL.md` apply (own sandbox, never build in MAIN, copy back only your
files, re-sync core first). In the sandbox add `pub mod game;` to src/lib.rs. Check:

```sh
~/.cargo/bin/cargo build --release && ~/.cargo/bin/cargo test --release --lib game::
```

Parity: replay a game-parity log with `game::driver::run_log` and compare snapshots with the
oracle's; the first divergent snapshot that is not preceded by an `unsupported` marker is a bug.

A headless policy host may send a `fleetTick` step after preparation actions and town steering. Supply `dt`, `fastFight`, `requestedAdvance` and the current `townTicks` budget. Rust advances the game clock and dispatches updates until the batch ends, a phase changes, or the room pauses. The returned object contains `phase`, `stage`, `time`, `paused`, `gameFinished`, `transition` and the remaining `townTicks`. An ordinary `tick` still runs one update.
