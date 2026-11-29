# sim-rs porting contract

This crate is a bit-exact Rust port of the Pokémon Auto Chess combat simulator (upstream rev
`5fb68163`, read-only copy in `../.upstream/app`). The oracle (`parity/oracle.ts`) runs the real
TypeScript; every Rust trace must equal it field by field, tick by tick, including the number of
`Math.random()` calls. This document is the contract for porting abilities, item effects,
passives, synergy effects and dishes in parallel.

## 1. Ground rules

* **Port, don't redesign.** Keep upstream structure, names (snake_case) and statement order so a
  reviewer can diff the Rust against the TS. Start every ported function with
  `// port of <file>:<function>`.
* **Numbers are `f64`, always.** Use `crate::js` for anything whose semantics differ from Rust:
  `js::round` (Math.round, half up, keeps -0), `js::pow` (Math.pow — never `powf`/`libm::pow`),
  `js::floor/ceil/abs/sign/min/max` (min/max propagate NaN like JS), `js::cos/sin/atan2`.
  Upstream `min(x)(v)` is a LOWER bound = `js::at_least(x, v)`; `max(x)(v)` is an UPPER bound =
  `js::at_most(x, v)`; `clamp(v, lo, hi)` = `js::clamp`.
  `[a, b, c, d][pokemon.stars - 1] ?? d` = `js::by_stars(&[a, b, c, d], sim[pokemon].stars, d)`
  (pass `f64::NAN` as default when upstream has no `??`).
  Positions (`position_x/y`, `target_x/y`) are `i32`; `range`, `stars` and all stats are `f64`.
* **RNG.** Every upstream `Math.random()` is exactly one `sim.rng.next()`, in the same order.
  Use the helpers, which consume exactly what upstream does:
  `sim.chance(p, Some(pokemon))` (`chance(p, pokemon)`; returns false WITHOUT a draw when p == 0),
  `sim.chance_cap(p, Some(pokemon), cap)`, `sim.random_between(min, max)`,
  `sim.pick_random_in(&list)` (draws even for an empty list → `None`),
  `sim.shuffle_array(&mut v)`, `utils::random::pick_n_random_in(&mut sim.rng, &v, n)`,
  `utils::random::random_weighted(...)`. Evaluate RNG in the same order as JS (argument
  evaluation is left to right; `a && chance(..)` short-circuits; keep that).
* **Iteration order.** Board scans are row-major (`sim.board.for_each_cell()`, `sim.board.entities()`,
  `sim.board.cells`). Team maps / Sets / effect sets iterate in insertion order. If upstream mutates
  a collection while iterating (`forEach` on a Map/Set), use the slot-cursor pattern:
  `let mut i = 0; while i < set.slot_count() { if let Some(x) = set.slot(i) { ... } i += 1; }`
  (deleted entries are skipped, appended ones are visited — JS semantics). Arrays iterated with
  `forEach` in JS are snapshots of length: iterate a cloned `Vec`.
  JS `sort` is stable: use `sort_by`/`sort_by_key` (stable) with the same comparator.
* **Drop visuals only.** `broadcastAbility`, `room.broadcast`, `broadcastToSpectators`, DPS meters,
  animations: drop them — but keep any RNG or state change hidden in their arguments.
* **Never panic, never silently diverge.** Anything you cannot port yet calls
  `sim.unsupported("<kind>:<NAME>[:detail]")` at the point the upstream logic would run, then
  behaves as a no-op. Kinds: `ability:`, `item:`, `passive:`, `synergy:`, `dish:`, `effect:`,
  `core:`, `hook:`. The runner writes `"unsupported"` (+ `"unsupportedTicks"`) into the trace so
  compare scripts treat the case as "not yet ported" instead of a mismatch.

## 2. Core API cheat sheet

Everything lives in `Simulation` (`src/core/simulation.rs`); every function takes `sim: &mut Simulation`
(`board` arguments of upstream are always `sim.board` and are omitted).

| upstream | Rust |
|---|---|
| `pokemon.atk`, `pokemon.status.burn` | `sim[pokemon].atk`, `sim[pokemon].status.burn` (`pokemon: Eid`, Copy) |
| `pokemon.id === other.id` | `pokemon == other` |
| `pokemon.refToBoardPokemon.x` | `sim[sim[pokemon].ref_to_board_pokemon].x` (a `Pid` into `sim.pokemons`) |
| `pokemon.player` | `pokemon.player(sim) -> Option<usize>`; then `sim.players[p]` |
| `count(pokemon.player.items, X)` / `player?.items.includes(X)` | `pokemon.player_item_count(sim, X)` / `pokemon.player_has_item(sim, X)` |
| `player.synergies.get(t) ?? 0` | `sim.players[p].synergy(t)` |
| `pokemon.effects.has(E)` / `.add` / `.delete` | `sim[pokemon].effects.has(E)` … (`OrderedSet<EffectEnum>`) |
| `pokemon.items.has(I)` | `sim[pokemon].items.has(I)` |
| `pokemon.types.has(S)` | `sim[pokemon].types.has(S)` |
| `handleDamage({damage, board, attackType, attacker, shouldTargetGainMana, isRetaliation})` | `t.handle_damage(sim, damage, AttackType::X, Some(attacker), should_gain_mana, is_retaliation)` → `DamageResult { death, taken_damage }` |
| `handleSpecialDamage(damage, board, type, attacker, crit, apBoost = true)` | `t.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true)` |
| `handleHeal(heal, caster, apBoost, crit)` | `t.handle_heal(sim, heal, caster, ap_boost, crit)` → `HealResult` |
| `addShield/addPP(v, caster, apBoost, crit)` | `t.add_shield(sim, v, caster, ap, crit)`, `t.add_pp(...)` |
| `addAttack/addDefense/addSpecialDefense/addSpeed/addLuck(v, caster, ap, crit, permanent = false)` | `t.add_attack(sim, v, caster, ap, crit, permanent)` … (caster: `Eid` or `Caster::Environment`) |
| `addAbilityPower/addMaxHP(v, caster, ap, crit, permanent = false)` | `t.add_ability_power(...)`, `t.add_max_hp(...)` |
| `addCritChance/addCritPower/addDodgeChance(v, caster, ap, crit)` | `t.add_crit_chance(...)` … |
| `x.status.triggerBurn(d, x, origin)` | `status::trigger_burn(sim, x, d, Some(origin))` (owner first; same for every `trigger_*`, `clear_negative_status(sim, x, origin)`, `add_electric_field(sim, x)` …) |
| `pokemon.moveTo(x, y, board, forced)` | `pokemon.move_to(sim, x, y, forced)` |
| `pokemon.setTarget(t)` | `pokemon.set_target(sim, Some(t))` |
| `pokemon.toMovingState()` etc | `pokemon.to_moving_state(sim)`; state is `sim[p].state: StateKind` |
| `pokemon.getEffects(OnHitEffect)` | `pokemon.get_effects(sim, HookKind::OnHit)` (snapshot, sorted by priority desc) |
| `pokemon.getEffects(FlyingProtectionEffect)` | `pokemon.get_effects_class(sim, "FlyingProtectionEffect")` |
| `pokemon.effectsSet.add(e)` / `.delete(e)` | `sim[p].effects_set.add(e)` / `.delete(&e)` (identity = `Rc::ptr_eq`) |
| `pokemon.commands.push(new DelayedCommand(fn, ms))` | `sim[p].commands.push(SimulationCommand::delayed(move \|sim\| { ... }, ms))` |
| `simulation.commands.push(...)` | `sim.commands.push(...)` |
| `room.clock.setTimeout(fn, ms)` / `setTimeout` | `sim.set_timeout(ms, move \|sim\| ...)` (fires at the start of a tick, before `update`) |
| `room.state.time` | `sim.room_time` (45000 at start, minus tickMs before each update) |
| `simulation.blueTeam.forEach` | `for e in sim.team_values(Team::BLUE_TEAM)` (snapshot) or the slot cursor on `sim.blue_team` |
| `simulation.addPokemon(pkm, x, y, team, isSpawn)` | `sim.add_pokemon(pid, x, y, team, is_spawn, skip_synergy_effects)` |
| `PokemonFactory.createPokemonFromName(name)` | `models::pokemon_factory::create_pokemon_from_name(sim, name) -> Pid` (allocates a uuid!) |
| `simulation.getClosestFreeCellToPokemonEntity(p)` | `sim.get_closest_free_cell_to_pokemon_entity(p, None)` |
| `pokemon.state.getNearestTargetAtRange(pokemon, board)` | `pokemon_state::get_nearest_target_at_range(sim, pokemon)` (all `PokemonState` helpers are free fns there) |
| `board.getAdjacentCells(x, y)` | `sim.board.get_adjacent_cells(x, y, false) -> Vec<Cell{x,y,value}>` |
| `board.getCellsInRadius/InRange/Between/InRow/OuterRangeCells` | same names on `sim.board` (pure, return snapshots) |
| `board.swapCells`, `setEntityOnCell`, `addBoardEffect`, `clearBoardEffect`, `orientation`, `getCellsInFront`, `getFlyAwayCell`, `getFarthestTargetCoordinateAvailablePlace` | free fns `board::xxx(sim, ...)` (they touch entities or RNG) |
| `effectInLine(board, p, t, cb)` / `effectInOrientation` | `board::effect_in_line(sim, p, t, \|sim, cell\| ...)` / `board::effect_in_orientation(sim, p, Ok(t) or Err(orientation), max_range, cb)` |
| `board.getClosestEnemy/Ally/Enemies` | `sim.board_get_closest_enemy(...)` … |
| `castAbility(AbilityStrategies[a], p, board, t)` | `abilities::cast::cast_ability(sim, a, p, t, can_crit, prevent_anim)` |
| `AbilityStrategies[a].process(p, board, t, crit)` | `abilities::process(sim, a, p, t, crit, false)` — ALWAYS through this (it writes the cast log) |
| `AbilityStrategies[a].canCritByDefault` | `abilities::strategy(a).can_crit_by_default()` |
| `getPokemonData(name)`, `ItemStats`, `SynergyTiers[...]`, config lists | `data::get_pokemon_data`, `data::item_stats`, `data::synergy_tiers/thresholds`, `data::config_at(module, name, i)` |
| enum lists/maps (`Berries`, `SynergyGivenByItem`, ...) | `crate::enums::*` (generated: `BERRIES`, `synergy_given_by_item(i)`, …) |

Player-side helpers (src/models/player.rs): `player::transform_pokemon(sim, player, pid, Pkm)`,
`player::try_evolve(sim, player, pid, money)` (stack/money rules; other rules record
`core:tryEvolve.rule`), `player::update_synergies(sim, player)` (full port incl. inventory updaters),
`player::add_money(sim, player, v, count, origin)`, `player::get_pokemon_at`, board-model item helpers
`add_item_board` / `remove_item_board`. Combat-relevant special game rules (BLOOD_MONEY,
FAMILY_OUTING, DITTO_PARTY, SLAMINGO) are in core; read the rule via `sim.room.special_game_rule`.

## 3. Porting an ability

One upstream file `core/abilities/<kebab>.ts` → one Rust file `src/abilities/<snake>.rs`.
`build.rs` scans `src/abilities/` and calls every file's `register`; you never edit a shared file.
Use absolute `crate::` paths in these files (they are compiled inside a generated module).
Until a file registers an ability, it routes to `StubStrategy`, which has the right
`requiresTarget`/`canCritByDefault` (from `data/abilities.json`), records `ability:NAME`, and
runs the base process. A unit test asserts your flags match upstream: override
`requires_target()` / `can_crit_by_default()` exactly when the TS class sets them.
Inline strategies of `abilities.ts` (Assist, Encore, KnowledgeThief, Metronome, Mimic,
SkillSwap) are ported the same way (e.g. `src/abilities/metronome.rs`). A class registered under
several keys registers each key.

Worked example — `core/abilities/tri-attack.ts`:

```ts
export class TriAttackStrategy extends AbilityStrategy {
  process(pokemon, board, target, crit) {
    super.process(pokemon, board, target, crit)
    const effect = randomBetween(1, 3)
    switch (effect) {
      case 1: target.status.triggerFreeze(3000, target, pokemon); break
      case 2: target.status.triggerBurn(5000, target, pokemon); break
      case 3: target.status.triggerParalysis(7000, target, pokemon); break
    }
    const damage = [60, 120, 250, 500][pokemon.stars - 1] ?? 500
    target.handleSpecialDamage(damage, board, AttackType.SPECIAL, pokemon, crit)
  }
}
```

`src/abilities/tri_attack.rs`:

```rust
//! port of core/abilities/tri-attack.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct TriAttackStrategy;

impl AbilityStrategy for TriAttackStrategy {
    // port of tri-attack.ts:TriAttackStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent); // super.process(...)
        let Some(target) = target else { return };
        let effect = sim.random_between(1.0, 3.0);
        match effect as i32 {
            1 => status::trigger_freeze(sim, target, 3000.0, Some(pokemon)),
            2 => status::trigger_burn(sim, target, 5000.0, Some(pokemon)),
            3 => status::trigger_paralysis(sim, target, 7000.0, Some(pokemon), false),
            _ => {}
        }
        let damage = by_stars(&[60.0, 120.0, 250.0, 500.0], sim[pokemon].stars, 500.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TRI_ATTACK, TriAttackStrategy);
}
```

Notes: `target` is `Option<Eid>` (null when the strategy `requiresTarget = false` or for
inanimate casts); where upstream dereferences `target` unconditionally, `let Some(..) else return`
is fine because upstream would have thrown. If upstream calls `super.process` AFTER some logic
(e.g. snipe-shot computes the farthest target first), keep that order. If the ability calls
another strategy's `process`, use `abilities::process(sim, Ability::OTHER, ...)` so the cast log
records it like the oracle does. Strategy-level state must go in entity fields/effects (strategies
are shared, stateless `Sync` values).

Reference ports already in tree: `soft_boiled, snipe_shot, teleport, tri_attack, fairy_wind,
judgement, multi_attack, thunder_shock, meteor_mash, hydro_pump` (+ `entrainment`, which only
implements the engine.ts target-less patch).

## 4. Porting an item / passive / dish effect table entry

Upstream `ItemEffects[item]` / `PassiveEffects[passive]` / `DishEffects[dish]` are lists whose
entries are either a shared effect **instance** or a **factory function** returning a fresh
(stateful) instance. Port one key per file:
`src/effects/items/<item_snake>.rs`, `src/effects/passives/<passive_snake>.rs`,
`src/effects/dishes/<dish_snake>.rs`, each with `pub fn register(r: &mut XRegistry)`.
The registered fn returns the full entry list, in upstream order:

* instance → `EffectDecl::Instance(sim.singleton("item:NAME/<index>", || ...))` — the singleton
  makes every holder in the fight share one `Rc` (identity matters for `effectsSet.delete`).
* factory (`() => new XEffect()`) → `EffectDecl::factory(|_sim| Rc::new(XEffect { .. }))`;
  give the struct a unique `class_name()` (= the JS class name): removal deletes by class.

Unregistered keys get stubs generated from `data/effect-index.json` with the right hook kind,
class name, origin and identity semantics, recording `item:NAME` when a hook fires
(`OnItemGainedEffect` entries fire immediately at fight start, so most item stubs show up at tick 0).
`OnItemDropped/OnStageStart/OnChangePosition/OnEvolution/OnGroundDigging` entries never run in a
fight: use `effects::InertEffect` (or omit their behaviour) but keep them in the list.

Effect building blocks (`src/effects/mod.rs`):

* closure-backed base classes (`new OnHitEffect(fn, origin)`): `OnSpawnEffect::new(origin, |sim, entity, player, is_spawn| ..)`,
  `OnItemGainedEffect`, `OnItemRemovedEffect`, `OnSimulationStartEffect`, `OnKillEffect`, `OnDeathEffect`,
  `OnResurrectingEffect`, `OnResurrectionEffect`, `OnHitEffect`, `OnAttackEffect`, `OnAbilityCastEffect`,
  `OnDamageReceivedEffect`, `OnAttackReceivedEffect`, `OnDamageDealtEffect`, `OnMoveEffect`,
  `OnShieldDepletedEffect`, `OnDishConsumedEffect`, `OnBenchedDuringFightEffect` — each returns `Rc<dyn Effect>`;
  args structs mirror the TS objects (`OnHitArgs { attacker, target, total_taken_damage, .. }`).
* `PeriodicEffect::new(origin, interval_ms, |sim, entity, this| ..)` (timer/count in `Cell`s).
* custom classes: a struct implementing `Effect` (`kind`, `class_name`, `origin`, `priority`,
  `as_any`, and the one hook). Mutable state in `Cell`/`RefCell`. `instanceof SubClass` checks
  use `effects::downcast::<T>(&e)` or `class_name()`.

Worked example — item (`items.ts`):

```ts
[Item.SAFETY_GOGGLES]: [
  new OnItemGainedEffect((pokemon) => { pokemon.status.triggerRuneProtect(60000, pokemon, pokemon) }),
  new OnItemRemovedEffect((pokemon) => { pokemon.status.runeProtectCooldown = 0 })
],
```

`src/effects/items/safety_goggles.rs`:

```rust
//! port of core/effects/items.ts:ItemEffects[Item.SAFETY_GOGGLES]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemRemovedEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SAFETY_GOGGLES, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:SAFETY_GOGGLES/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                status::trigger_rune_protect(sim, pokemon, 60000.0, Some(pokemon));
            })
        })),
        EffectDecl::Instance(sim.singleton("item:SAFETY_GOGGLES/1", || {
            OnItemRemovedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].status.rune_protect_cooldown = 0.0;
            })
        })),
    ]
}
```

Worked example — passive (`passives.ts`):

```ts
[Passive.SPOT_PANDA]: [
  new OnSpawnEffect((entity) => {
    entity.status.confusion = false
    entity.effects.add(EffectEnum.IMMUNITY_CONFUSION)
  })
],
```

`src/effects/passives/spot_panda.rs`:

```rust
pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SPOT_PANDA, decls);
}
fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:SPOT_PANDA/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            sim[entity].status.confusion = false;
            sim[entity].effects.add(EffectEnum::IMMUNITY_CONFUSION);
        })
    }))]
}
```

Shared instances that several passives reuse (`treeEffect`, `inanimateObjectEffect`, ...) must be
the same singleton key everywhere (e.g. `"passives:treeEffect"`), exactly like the module
constant upstream. Passive helpers the core calls (`drum_beat`, `stench_jump`, `parting_shot`,
`transform_to_ice_face`, `transform_to_noice`) live in `src/effects/passives.rs` with final
signatures and stub bodies — replace the bodies.

## 5. Porting a synergy effect

`src/effects/synergies.rs` holds one constructor per upstream class/instance with its final
signature (`fire_hit_effect(sim, tier)`, `flying_protection_effect`, `fighting_knockback_effect`,
`ground_hole_effect`, `monster_kill_effect`, `on_field_death_effect`, `electric_triple_attack_effect`,
`normal_shield_effect`, `on_flower_mon_death`, `pounce_wand_effect`, `wild_berserk_effect`,
`fighting_training_effect_apply`, helpers `apply_wand_effects`, `clone_bugs`, `reset_on_resurrect`,
`reset_flying_protection`). Replace a stub body with the real effect; keep kind/class/origin/priority.
`reset_on_resurrect(effect)` must reset MonsterKillEffect `hpBoosted/count`, FireHitEffect `count`,
FlyingProtectionEffect `flyingProtection` (downcast to your struct). `SoundCryEffect` and
`humanHealEffect` are already ported (worked example):

```ts
export const humanHealEffect = new OnDamageDealtEffect(({ pokemon, target, damage, isRetaliation }) => {
  if (isRetaliation) return
  if (target.id === pokemon.id) return
  let lifesteal = 0
  if (pokemon.effects.has(EffectEnum.MEDITATE)) lifesteal = 0.25
  else if (pokemon.effects.has(EffectEnum.FOCUS_ENERGY)) lifesteal = 0.35
  else if (pokemon.effects.has(EffectEnum.CALM_MIND)) lifesteal = 0.5
  pokemon.handleHeal(Math.ceil(lifesteal * damage), pokemon, 0, false)
}, EffectEnum.MEDITATE)
```

```rust
pub fn human_heal_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("synergies:humanHealEffect", || {
        OnDamageDealtEffect::new(Some(Origin::Effect(EffectEnum::MEDITATE)), |sim, args| {
            if args.is_retaliation { return; }
            if args.target == args.pokemon { return; }
            let pokemon = args.pokemon;
            let e = &sim[pokemon].effects;
            let lifesteal = if e.has(EffectEnum::MEDITATE) { 0.25 }
                else if e.has(EffectEnum::FOCUS_ENERGY) { 0.35 }
                else if e.has(EffectEnum::CALM_MIND) { 0.5 } else { 0.0 };
            pokemon.handle_heal(sim, js::ceil(lifesteal * args.damage), pokemon, 0.0, false);
        })
    })
}
```

## 6. Running parity

```sh
cd sim-rs
~/.cargo/bin/cargo build --release && ~/.cargo/bin/cargo test --release
# full corpus (~3 s on 18 threads)
./target/release/trace parity/data/cases.jsonl parity/data/rust.traces.jsonl
python3 parity/explained.py parity/data/oracle.traces.jsonl parity/data/rust.traces.jsonl --show=20
```

`explained.py` (streams, low memory) prints: ticks matched, identical cases, cases explained by an
unsupported feature hit at or before the first divergence, and **REAL-MISMATCH** cases (must stay 0
— a real mismatch is a bug in your port or in the core). It also ranks the first unsupported
feature hit per case (what to port next). `compare.py` is the original whole-file diff (loads both
files in memory).

Subset for one feature (cases whose Rust trace hit it; `--first` = it was the first blocker):

```sh
python3 parity/subset.py ability:POWDER /tmp/powder --first
./target/release/trace /tmp/powder.cases.jsonl /tmp/powder.rust.jsonl
python3 parity/explained.py /tmp/powder.oracle.jsonl /tmp/powder.rust.jsonl --show=20
python3 parity/compare.py /tmp/powder.oracle.jsonl /tmp/powder.rust.jsonl --show=20
```

`trace --filter=SUBSTR` runs only case lines containing SUBSTR (e.g. a unit name). Your port is
done when its feature no longer appears in `unsupported` and REAL-MISMATCH stays 0. If you need
more oracle detail (e.g. an RNG call log), write a separate debug variant of `oracle.ts` under
`parity/`; never change the main trace format.

## 7. Regenerating data / enums

* `tools/gen_enums.py` → `src/enums.rs` from `data/enums.json` (extend its tables, never hand-edit).
* `parity/export-data.ts` → `data/*.json` (units, config, enums, abilities flags, effect index,
  sprite delays, precomputed data): `.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json sim-rs/parity/export-data.ts`.
* Registries are generated by `build.rs` from the directory listings (no manual step).

## 8. Bindings (Node / Python)

* Core entry points: `pac_sim::trace::run_fight_json(case_json, with_trace) -> FightSummary` and
  `run_fights_json(&[String], threads, with_trace)` (FightCase JSON as in parity/oracle.ts).
* Node addon (napi-rs, crate `node/`): `sh node/build.sh` → `node/pac_sim.node`.
  `node/engine-rs.ts` is a drop-in for engine.ts `fightSummary` (+ `fightSummaries` batch,
  `runFight`/`runFights` on raw FightCases). Check: `tsx --tsconfig tsconfig.full.json sim-rs/node/verify.ts 4148 cases.jsonl`.
* Python (ctypes C ABI, crate `cabi/`): `sh cabi/build.sh`, then `sys.path.insert(0, "sim-rs/cabi"); import pac_sim; pac_sim.run_fights([case_dict, ...], threads)`.
* Every summary carries `unsupported`: non-empty means the fight touched unported logic.
