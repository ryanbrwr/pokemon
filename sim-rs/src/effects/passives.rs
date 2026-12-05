//! port of core/effects/passives.ts — `PassiveEffects[passive]` and the passive helpers the
//! core calls (drumBeat, stenchJump, partingShot, transformToIceFace, WaterSpringEffect).
//!
//! Port a passive by adding `src/effects/passives/<passive_snake>.rs` with
//! `pub fn register(r: &mut PassiveRegistry) { r.add(Passive::X, decls_fn); }`. Unported
//! passives get stub effects from data/effect-index.json recording `passive:NAME`.
//!
//! Effect classes that other code inspects with `instanceof` (AccelerationEffect,
//! BergmiteOnBackEffect, FalinksFormationEffect, ZygardeCellsEffect) are public structs here so
//! ability ports can `effects::downcast::<T>()` them.

use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::data::{synergy_thresholds, synergy_tiers};
use crate::effects::{stub_decls, Effect, EffectDecl, HookKind, InertEffect, OnAttackArgs, OnDeathArgs, OnKillArgs, OnKillEffect, OnSpawnEffect, Origin};
use crate::enums::*;
use crate::js;
use crate::models::pokemon::Pid;
use crate::models::status;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/passives_registry.rs"));
}

pub type DeclsFn = fn(&mut Simulation) -> Vec<EffectDecl>;

#[derive(Default)]
pub struct PassiveRegistry {
    pub map: HashMap<Passive, DeclsFn>,
}

impl PassiveRegistry {
    pub fn add(&mut self, passive: Passive, f: DeclsFn) {
        assert!(self.map.insert(passive, f).is_none(), "passive {} registered twice", passive.as_str());
    }
}

fn registry() -> &'static HashMap<Passive, DeclsFn> {
    static R: OnceLock<HashMap<Passive, DeclsFn>> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = PassiveRegistry::default();
        generated::register_all(&mut r);
        r.map
    })
}

/// `PassiveEffects[passive] ?? []`
pub fn passive_effects(sim: &mut Simulation, passive: Passive) -> Vec<EffectDecl> {
    if let Some(f) = registry().get(&passive) {
        return f(sim);
    }
    match crate::data::data().passive_effects.get(&passive) {
        Some(entries) if !entries.is_empty() => {
            let key = crate::effects::intern(&format!("passive:{}", passive.as_str()));
            stub_decls(sim, key, key, entries, Some(Origin::Passive(passive)))
        }
        _ => vec![],
    }
}

// ---------------------------------------------------------------- small shared helpers

/// `player.pokemonsPlayed.add(pkm)` (a Set)
pub fn add_pokemon_played(sim: &mut Simulation, player: usize, pkm: Pkm) {
    let name = pkm.as_str().to_string();
    let played = &mut sim.players[player].pokemons_played;
    if !played.contains(&name) {
        played.push(name);
    }
}

/// `player.titles.add(title)` (a Set)
pub fn add_title(sim: &mut Simulation, player: usize, title: &str) {
    let t = &mut sim.players[player].titles;
    if !t.iter().any(|x| x == title) {
        t.push(title.to_string());
    }
}

/// `entity.index = PkmIndex[pkm]; entity.name = pkm`
pub fn set_name_and_index(sim: &mut Simulation, entity: Eid, pkm: Pkm) {
    if let Some(i) = pkm_index(pkm) {
        sim[entity].index = i;
    }
    sim[entity].name = pkm;
}

// port of synergies.ts:getSynergyTier (on `player.synergies`)
pub fn get_synergy_tier(sim: &Simulation, player: usize, t: Synergy) -> f64 {
    let v = sim.players[player].synergy(t);
    synergy_thresholds(t).iter().filter(|n| v >= **n).count() as f64
}

// port of synergies.ts:Synergies.hasSynergyTriggerOrMore
pub fn has_synergy_trigger_or_more(sim: &Simulation, player: usize, t: Synergy, level: usize) -> bool {
    let th = synergy_thresholds(t);
    let need = if level >= 1 && level - 1 < th.len() { th[level - 1] } else { f64::NAN };
    sim.players[player].synergy(t) >= need
}

// port of synergies.ts:Synergies.getTopSynergies
pub fn get_top_synergies(sim: &Simulation, player: usize, amount: Option<usize>) -> Vec<Synergy> {
    let mut sorted: Vec<(Synergy, f64)> = sim.players[player].synergies.entries();
    let steps = |s: Synergy, v: f64| synergy_thresholds(s).iter().filter(|n| **n <= v).count() as f64;
    sorted.sort_by(|(s1, v1), (s2, v2)| {
        let d = if v2 == v1 { steps(*s2, *v2) - steps(*s1, *v1) } else { v2 - v1 };
        if d > 0.0 {
            std::cmp::Ordering::Greater
        } else if d < 0.0 {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        }
    });
    if let Some(a) = amount {
        if a > 0 {
            return sorted.into_iter().take(a).map(|(s, _)| s).collect();
        }
    }
    let Some(top) = sorted.first().map(|(_, v)| *v) else { return vec![] };
    sorted.into_iter().filter(|(_, v)| *v >= top).map(|(s, _)| s).collect()
}

/// `SynergyTiers[synergy]`
pub fn tiers(s: Synergy) -> &'static [EffectEnum] {
    synergy_tiers(s)
}

/// `player.team` (numeric Team enum) as a [`crate::core::pokemon_entity::Team`]
pub fn player_team(sim: &Simulation, player: usize) -> crate::core::pokemon_entity::Team {
    if sim.players[player].team == 1.0 {
        crate::core::pokemon_entity::Team::RED_TEAM
    } else {
        crate::core::pokemon_entity::Team::BLUE_TEAM
    }
}

// ---------------------------------------------------------------- helpers the core calls

// port of passives.ts:drumBeat
pub fn drum_beat(sim: &mut Simulation, pokemon: Eid) {
    let speed_factor = 1.0 - crate::data::status_cfg("PARALYSIS", "speedReductionPercent") / 100.0;
    let speed = if sim[pokemon].status.paralysis { sim[pokemon].speed * speed_factor } else { sim[pokemon].speed };
    pokemon.reset_cooldown(sim, 1000.0, Some(speed)); // use attack state cooldown
    if sim[pokemon].pp >= sim[pokemon].max_pp && pokemon.can_cast(sim) {
        // CAST ABILITY
        let target = pokemon_state::get_nearest_target_at_sight(sim, pokemon).map(|t| t.target);
        if let Some(target) = target {
            let skill = sim[pokemon].skill;
            crate::abilities::cast::cast_ability(sim, skill, pokemon, Some(target), true, false);
        }
        return;
    }

    sim[pokemon].count.attack_count += 1.0;
    sim[pokemon].target_y = -1;
    let pp_gained = js::by_stars(&[2.0, 3.0, 5.0, 7.0], sim[pokemon].stars, 7.0);
    let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
    for cell in cells {
        if let Some(v) = cell.value {
            if sim[v].team == sim[pokemon].team && sim[v].passive != Passive::DRUMMER {
                v.add_pp(sim, pp_gained, pokemon, 0.0, false);
            }
        }
    }
    let args = OnAttackArgs {
        pokemon,
        target: None,
        physical_damage: 0.0,
        special_damage: 0.0,
        true_damage: 0.0,
        total_damage: 0.0,
        total_taken_damage: 0.0,
        crit: false,
        is_attack_successful: false,
        is_triple_attack: false,
        has_attack_killed: false,
    };
    for effect in pokemon.get_effects(sim, HookKind::OnAttack) {
        effect.on_attack(sim, &args);
    }
}

// port of passives.ts:stenchJump
pub fn stench_jump(sim: &mut Simulation, pokemon: Eid, x: i32, y: i32) {
    let cells = sim.board.get_cells_between(x, y, sim[pokemon].position_x, sim[pokemon].position_y);
    for cell in cells {
        if cell.x != x || cell.y != y {
            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::POISON_GAS);
        }
    }
}

// port of passives.ts:partingShot
pub fn parting_shot(sim: &mut Simulation, pokemon: Eid, target: Eid, _x: i32, _y: i32) {
    target.add_ability_power(sim, -20.0, pokemon, 0.0, false, false);
    let v = -0.2 * sim[target].base_atk;
    target.add_attack(sim, v, pokemon, 0.0, false, false);
    sim[target].effects.add(EffectEnum::PARTING_SHOT);
}

// port of passives.ts:transformToIceFace (second argument is upstream `isBattleStart`)
pub fn transform_to_ice_face(sim: &mut Simulation, entity: Eid, is_battle_start: bool) {
    set_name_and_index(sim, entity, Pkm::EISCUE);
    entity.change_passive(sim, Passive::EISCUE_ICE_FACE);
    entity.add_shield(sim, if is_battle_start { 100.0 } else { 50.0 }, entity, 0.0, false);
    if let Some(p) = entity.player(sim) {
        add_pokemon_played(sim, p, Pkm::EISCUE);
    }
}

// port of passives.ts:transformToNoice
pub fn transform_to_noice(sim: &mut Simulation, entity: Eid) {
    set_name_and_index(sim, entity, Pkm::EISCUE_NOICE);
    entity.change_passive(sim, Passive::EISCUE_NOICE);
    sim[entity].shield = 0.0;
}

// port of passives.ts:WaterSpringEffect (shared OnAbilityCastEffect instance)
pub fn water_spring_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("passives:WaterSpringEffect", || {
        crate::effects::OnAbilityCastEffect::new(Some(Origin::Passive(Passive::WATER_SPRING)), |sim, pokemon, _target, _crit| {
            for pkm in sim.board.entities() {
                if sim[pkm].passive == Passive::WATER_SPRING && sim[pkm].team != sim[pokemon].team {
                    pkm.add_pp(sim, 5.0, pkm, 0.0, false);
                }
            }
        })
    })
}

// ---------------------------------------------------------------- shared module-level effects

// port of passives.ts:treeEffect (shared by GALARIAN_DARMANITAN_ZEN, STONJOURNER, WOBBUFFET, SUDOWOODO)
pub fn tree_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("passives:treeEffect", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            sim[entity].status.tree = true;
            entity.to_idle_state(sim);
        })
    })
}

// port of passives.ts:PoipoleOnKillEffect (shared by POIPOLE and NAGANADEL)
pub fn poipole_on_kill_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("passives:PoipoleOnKillEffect", || {
        OnKillEffect::new(Some(Origin::Passive(Passive::POIPOLE)), |sim, args: &OnKillArgs| {
            let attacker = args.attacker;
            let family = pkm_family(sim[attacker].name);
            let team = sim[attacker].team;
            let family_members: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team == team && pkm_family(sim[*e].name) == family).collect();
            for entity in family_members.iter().copied() {
                if attacker.player(sim).is_none() {
                    continue;
                }
                entity.add_stack(sim, 1.0);
                let r = sim[entity].ref_to_board_pokemon;
                if sim[r].stacks % 2.0 == 0.0 {
                    entity.add_attack(sim, 1.0, entity, 0.0, false, true);
                }
            }
            let Some(player) = attacker.player(sim) else { return };
            if family_members.iter().all(|p| sim[*p].is_spawn) {
                let original = sim.players[player].board.keys().into_iter().find(|p| pkm_family(sim[*p].name) == Some(Pkm::POIPOLE));
                if let Some(o) = original {
                    sim[o].stacks += 1.0;
                    if sim[o].stacks % 2.0 == 0.0 {
                        sim[o].add_attack(1.0);
                    }
                }
            }
        })
    })
}

// port of passives.ts:addPrimeapeStack
pub fn add_primeape_stack(sim: &mut Simulation, args: &OnDeathArgs) {
    let pokemon = args.pokemon;
    pokemon.add_attack(sim, 1.0, pokemon, 0.0, false, true);
    pokemon.add_stack(sim, 1.0);
}

// port of passives.ts:transformToBustedMimikyu
pub fn transform_to_busted_mimikyu(sim: &mut Simulation, pokemon: Eid) {
    set_name_and_index(sim, pokemon, Pkm::MIMIKYU_BUSTED);
    pokemon.change_passive(sim, Passive::MIMIKYU_BUSTED);
    pokemon.add_attack(sim, 8.0, pokemon, 0.0, false, false);
    if let Some(p) = pokemon.player(sim) {
        add_pokemon_played(sim, p, Pkm::MIMIKYU_BUSTED);
    }
}

// port of passives.ts:transformToDarmanitanZen
pub fn transform_to_darmanitan_zen(sim: &mut Simulation, pokemon: Eid) {
    set_name_and_index(sim, pokemon, Pkm::DARMANITAN_ZEN);
    pokemon.change_passive(sim, Passive::DARMANITAN_ZEN);
    sim[pokemon].skill = Ability::TRANSE;
    sim[pokemon].pp = 0.0;
    pokemon.add_attack(sim, -10.0, pokemon, 0.0, false, false);
    pokemon.add_speed(sim, -20.0, pokemon, 0.0, false, false);
    pokemon.add_defense(sim, 6.0, pokemon, 0.0, false, false);
    pokemon.add_special_defense(sim, 6.0, pokemon, 0.0, false, false);
    sim[pokemon].range += 4.0;
    sim[pokemon].effects.add(EffectEnum::SPECIAL_ATTACKS);
    pokemon.to_idle_state(sim);
    if let Some(p) = pokemon.player(sim) {
        add_pokemon_played(sim, p, Pkm::DARMANITAN_ZEN);
    }
}

// port of passives.ts:transformToGalarianDarmanitanZen
pub fn transform_to_galarian_darmanitan_zen(sim: &mut Simulation, pokemon: Eid) {
    set_name_and_index(sim, pokemon, Pkm::GALARIAN_DARMANITAN_ZEN);
    pokemon.change_passive(sim, Passive::GALARIAN_DARMANITAN_ZEN);
    sim[pokemon].skill = Ability::TRANSE;
    sim[pokemon].pp = 0.0;
    sim[pokemon].status.tree = true;
    sim[pokemon].status.untargettable = true;
    sim[pokemon].commands.push(SimulationCommand::delayed(
        move |sim| {
            sim[pokemon].status.untargettable = false;
        },
        1500.0,
    ));
    pokemon.to_idle_state(sim);
    pokemon.add_attack(sim, 6.0, pokemon, 0.0, false, false);
    pokemon.add_speed(sim, -60.0, pokemon, 0.0, false, false);
    if let Some(p) = pokemon.player(sim) {
        add_pokemon_played(sim, p, Pkm::GALARIAN_DARMANITAN_ZEN);
    }
}

/// Holder for the `lastSuperchargeTime` expando upstream puts on Tadbulb entities.
struct TadbulbState {
    last_supercharge_time: RefCell<HashMap<Eid, f64>>,
}
impl Effect for TadbulbState {
    fn kind(&self) -> HookKind {
        HookKind::OnItemDropped
    }
    fn class_name(&self) -> &'static str {
        "TadbulbState"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

// port of passives.ts:superchargeTadbulb
pub fn supercharge_tadbulb(sim: &mut Simulation, pokemon: Eid) {
    let state = sim.singleton("passives:tadbulbLastSuperchargeTime", || Rc::new(TadbulbState { last_supercharge_time: RefCell::new(HashMap::new()) }));
    let st = crate::effects::downcast::<TadbulbState>(&state).unwrap();
    let now = sim.now();
    if let Some(last) = st.last_supercharge_time.borrow().get(&pokemon).copied() {
        if last != 0.0 && now - last < 3000.0 {
            return;
        }
    }
    st.last_supercharge_time.borrow_mut().insert(pokemon, now);

    if !sim[pokemon].status.electric_field {
        sim[pokemon].status.electric_field = true;
        let speed_bonus = crate::data::effect_cfg("SUPERCHARGE", "speedBonus");
        let shield = crate::data::effect_cfg("SUPERCHARGE", "shield");
        pokemon.add_speed(sim, speed_bonus, pokemon, 0.0, false, false);
        pokemon.add_shield(sim, shield, pokemon, 0.0, false);
    }
    let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
    for cell in cells {
        let Some(v) = cell.value else { continue };
        if sim[v].team != sim[pokemon].team {
            let (px, py, vx, vy) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[v].position_x, sim[v].position_y);
            let orientation = board::orientation(sim, px, py, vx, vy, pokemon, None);
            let destination = sim.board.get_knock_back_place(vx, vy, orientation);
            if let Some((dx, dy)) = destination {
                v.move_to(sim, dx, dy, true);
                sim[v].cooldown = 500.0;
            }
            v.handle_damage(sim, 10.0, AttackType::SPECIAL, Some(pokemon), true, true);
        }
    }
}

/// An inert entry for hooks that never fire in a fight (OnStageStart, OnChangePosition, ...).
pub fn inert(sim: &mut Simulation, key: &str, kind: HookKind, class_name: &'static str, origin: Option<Origin>) -> EffectDecl {
    EffectDecl::Instance(sim.singleton(key, || Rc::new(InertEffect { kind, class_name, origin })))
}

// ---------------------------------------------------------------- effect classes (instanceof targets)

/// port of passives/acceleration.ts:AccelerationEffect (OnMoveEffect)
pub struct AccelerationEffect {
    pub acceleration_stacks: Cell<f64>,
}
impl Effect for AccelerationEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnMove
    }
    fn class_name(&self) -> &'static str {
        "AccelerationEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Passive(Passive::ACCELERATION))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn on_move(&self, sim: &mut Simulation, pkm: Eid, _old_x: i32, _old_y: i32, _new_x: i32, _new_y: i32) {
        pkm.add_speed(sim, 15.0, pkm, 0.0, false, false);
        self.acceleration_stacks.set(self.acceleration_stacks.get() + 1.0);
    }
}

/// port of passives/bergmite-on-back.ts:BergmiteOnBackEffect (OnSpawnEffect)
pub struct BergmiteOnBackEffect {
    pub stacks: Cell<f64>,
}
impl Effect for BergmiteOnBackEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnSpawn
    }
    fn class_name(&self) -> &'static str {
        "BergmiteOnBackEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Passive(Passive::AVALUGG))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn on_spawn(&self, sim: &mut Simulation, pkm: Eid, _player: Option<usize>, _is_spawn: bool) {
        let Some(player) = pkm.player(sim) else { return };
        let id = sim[pkm].id.clone();
        let n = sim.players[player].board.keys().into_iter().filter(|p| sim[*p].name == Pkm::BERGMITE && sim[*p].position_y == 0 && sim[*p].id != id).count();
        self.stacks.set(n as f64);
    }
}

/// port of passives/falinks-formation.ts:FalinksFormationEffect (OnSpawnEffect)
pub struct FalinksFormationEffect {
    pub stacks: Cell<f64>,
}
impl Effect for FalinksFormationEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnSpawn
    }
    fn class_name(&self) -> &'static str {
        "FalinksFormationEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Passive(Passive::FALINKS))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn on_spawn(&self, sim: &mut Simulation, pkm: Eid, _player: Option<usize>, _is_spawn: bool) {
        let Some(player) = pkm.player(sim) else { return };
        let id = sim[pkm].id.clone();
        let troopers: Vec<Pid> = sim.players[player]
            .board
            .keys()
            .into_iter()
            .filter(|p| sim[*p].name == Pkm::FALINKS_TROOPER && sim[*p].position_y == 0 && sim[*p].id != id && sim[*p].action != "Training")
            .collect();
        self.stacks.set(troopers.len() as f64);
        for trooper in troopers {
            let (atk, def, max_hp) = (sim[trooper].atk, sim[trooper].def, sim[trooper].max_hp);
            pkm.add_attack(sim, atk, pkm, 0.0, false, false);
            pkm.add_defense(sim, def, pkm, 0.0, false, false);
            pkm.add_shield(sim, max_hp, pkm, 0.0, false);
        }
        if self.stacks.get() >= 8.0 {
            if let Some(p) = pkm.player(sim) {
                add_title(sim, p, "LEGIONNAIRE");
            }
        }
    }
}

/// port of passives.ts:ZygardeCellsEffect (PeriodicEffect, 1000 ms)
pub struct ZygardeCellsEffect {
    pub interval_ms: f64,
    pub timer: Cell<f64>,
    pub count: Cell<f64>,
    pub cells_count: Rc<Cell<f64>>,
    pub max_hp_from_cells: Rc<Cell<f64>>,
}

// port of passives.ts:applyZygarde100Stats
fn apply_zygarde_100_stats(sim: &mut Simulation, pokemon: Eid, previous_form: Pkm) {
    if previous_form == Pkm::ZYGARDE_10 {
        pokemon.add_defense(sim, 2.0, pokemon, 0.0, false, false);
        pokemon.add_special_defense(sim, 2.0, pokemon, 0.0, false, false);
        pokemon.add_max_hp(sim, 5.0, pokemon, 0.0, false, false);
        pokemon.add_speed(sim, -12.0, pokemon, 0.0, false, false);
        sim[pokemon].range = js::at_least(1.0, sim[pokemon].range + 1.0);
    } else if previous_form == Pkm::ZYGARDE_50 {
        pokemon.add_attack(sim, 5.0, pokemon, 0.0, false, false);
        pokemon.add_defense(sim, 5.0, pokemon, 0.0, false, false);
        pokemon.add_special_defense(sim, 5.0, pokemon, 0.0, false, false);
        pokemon.add_max_hp(sim, 35.0, pokemon, 0.0, false, false);
        pokemon.add_speed(sim, -5.0, pokemon, 0.0, false, false);
        sim[pokemon].range = js::at_least(1.0, sim[pokemon].range - 1.0);
    }
}

impl Effect for ZygardeCellsEffect {
    fn kind(&self) -> HookKind {
        HookKind::Periodic
    }
    fn class_name(&self) -> &'static str {
        "ZygardeCellsEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Passive(Passive::ZYGARDE))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of effect.ts:PeriodicEffect.update + ZygardeCellsEffect callback
    fn periodic_update(&self, sim: &mut Simulation, dt: f64, pokemon: Eid) {
        self.timer.set(self.timer.get() - dt);
        if self.timer.get() > 0.0 {
            return;
        }
        self.count.set(self.count.get() + 1.0);
        self.apply(sim, pokemon);
        self.timer.set(self.interval_ms);
    }
}
impl ZygardeCellsEffect {
    fn apply(&self, sim: &mut Simulation, pokemon: Eid) {
        let Some(player) = pokemon.player(sim) else { return };
        if self.cells_count.get() >= 95.0 {
            return;
        }
        let mut fully_dug: Vec<usize> = vec![];
        for i in 0..24 {
            if sim.players[player].ground_holes.get(i).copied() == Some(crate::data::synergy_cfg("GROUND", "maxDepth")) {
                fully_dug.push(i);
            }
        }
        let mut cells_spawned = 0.0;
        let delay = 1800.0;
        for _ in fully_dug {
            if self.cells_count.get() < 95.0 {
                self.cells_count.set(self.cells_count.get() + 1.0);
                cells_spawned += 1.0;
            }
        }
        // `pokemon.effectsSet.delete(this)` needs this instance's Rc
        let me_ptr = self as *const ZygardeCellsEffect;
        let me = sim[pokemon].effects_set.values().into_iter().find(|e| std::ptr::addr_eq(Rc::as_ptr(e), me_ptr));
        let cells_count = self.cells_count.clone();
        let max_hp_from_cells_cell = self.max_hp_from_cells.clone();
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[pokemon].name == Pkm::ZYGARDE_100 {
                    return;
                }
                pokemon.add_max_hp(sim, cells_spawned, pokemon, 0.0, false, false);
                max_hp_from_cells_cell.set(max_hp_from_cells_cell.get() + cells_spawned);
                if cells_count.get() >= 95.0 {
                    let h = 0.2 * sim[pokemon].max_hp;
                    pokemon.handle_heal(sim, h, pokemon, 0.0, false);
                    let previous_form = sim[pokemon].name;
                    let max_hp_from_cells = max_hp_from_cells_cell.get();
                    apply_zygarde_100_stats(sim, pokemon, previous_form);
                    let e = crate::effects::OnResurrectionEffect::new(Some(Origin::Passive(Passive::ZYGARDE)), move |sim, args| {
                        let pokemon = args.pokemon;
                        pokemon.add_max_hp(sim, max_hp_from_cells, pokemon, 0.0, false, false);
                        apply_zygarde_100_stats(sim, pokemon, previous_form);
                    });
                    sim[pokemon].effects_set.add(e);
                    set_name_and_index(sim, pokemon, Pkm::ZYGARDE_100);
                    pokemon.change_passive(sim, Passive::NONE);
                    sim[pokemon].skill = Ability::CORE_ENFORCER;
                    if let Some(me) = &me {
                        sim[pokemon].effects_set.delete(me);
                    }
                    if let Some(p) = pokemon.player(sim) {
                        add_pokemon_played(sim, p, Pkm::ZYGARDE_100);
                    }
                }
            },
            delay,
        ));
    }
}

/// A `new PeriodicEffect(fn, origin, interval)` (or subclass) with a given JS class name.
pub fn periodic(class_name: &'static str, origin: Option<Origin>, interval_ms: f64, f: impl Fn(&mut Simulation, Eid, &crate::effects::PeriodicEffect) + 'static) -> Rc<dyn Effect> {
    Rc::new(crate::effects::PeriodicEffect { origin, interval_ms, timer: Cell::new(interval_ms), count: Cell::new(0.0), class_name, f: Box::new(f) })
}

#[allow(dead_code)]
fn _unused(_: Option<status::Status>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::simulation::Room;

    /// every ported `PassiveEffects` entry matches data/effect-index.json (kind, class, origin,
    /// priority, factory-vs-instance, period)
    #[test]
    fn ported_passives_match_effect_index() {
        let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/data/effect-index.json")).unwrap();
        let idx: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let mut sim = Simulation::blank(1, Room { stage_level: 1.0, special_game_rule: None, light_x: 3, light_y: 2 });
        let mut keys: Vec<_> = registry().keys().copied().collect();
        keys.sort_by_key(|p| p.as_str());
        for passive in keys {
            let entries = idx["passives"][passive.as_str()].as_array().unwrap_or_else(|| panic!("{} not in effect index", passive.as_str()));
            let decls = passive_effects(&mut sim, passive);
            assert_eq!(decls.len(), entries.len(), "{}: entry count", passive.as_str());
            for (d, e) in decls.iter().zip(entries) {
                let is_fn = matches!(d, EffectDecl::Factory(_));
                assert_eq!(is_fn, e["fn"].as_bool().unwrap(), "{}: fn", passive.as_str());
                let inst = d.instantiate(&mut sim);
                assert_eq!(inst.class_name(), e["cls"].as_str().unwrap(), "{}: class", passive.as_str());
                assert_eq!(Some(inst.kind()), HookKind::from_base_class(e["base"].as_str().unwrap()), "{}: kind", passive.as_str());
                assert_eq!(inst.origin_str(), e["origin"].as_str(), "{}: origin", passive.as_str());
                assert_eq!(inst.priority(), e["priority"].as_f64().unwrap(), "{}: priority", passive.as_str());
                if let Some(iv) = e["intervalMs"].as_f64() {
                    let got = crate::effects::downcast::<crate::effects::PeriodicEffect>(&inst).map(|p| p.interval_ms).or_else(|| crate::effects::downcast::<ZygardeCellsEffect>(&inst).map(|z| z.interval_ms));
                    assert_eq!(got, Some(iv), "{}: interval", passive.as_str());
                }
            }
        }
        // every passive of the index with in-fight hooks is ported
        for (k, v) in idx["passives"].as_object().unwrap() {
            let p = Passive::parse(k).unwrap();
            let in_fight = v.as_array().unwrap().iter().any(|e| !HookKind::from_base_class(e["base"].as_str().unwrap()).map(|h| h.is_out_of_fight()).unwrap_or(true));
            assert!(!in_fight || registry().contains_key(&p), "{} not ported", k);
        }
    }
}

// port of passives/destruction.ts:transformToCocoon (cross-area: core calls it from handleDamage)
pub fn transform_to_cocoon(sim: &mut Simulation, pokemon: Eid) {
    sim[pokemon].max_pp = 10.0;
    sim[pokemon].pp = 0.0;
    sim[pokemon].skill = Ability::DARK_AURA;
    set_name_and_index(sim, pokemon, Pkm::YVELTAL_COCOON);
    pokemon.change_passive(sim, Passive::COCOON_OF_DESTRUCTION);
    sim[pokemon].status.tree = true;
    pokemon.to_idle_state(sim);
    if let Some(p) = pokemon.player(sim) {
        let name = Pkm::YVELTAL_COCOON.as_str().to_string();
        if !sim.players[p].pokemons_played.contains(&name) {
            sim.players[p].pokemons_played.push(name);
        }
    }
}

// port of passives/destruction.ts:restoreYveltal
pub fn restore_yveltal(sim: &mut Simulation, pokemon: Eid) {
    sim[pokemon].max_pp = 100.0;
    sim[pokemon].pp = 0.0;
    sim[pokemon].skill = Ability::OBLIVION_WING;
    set_name_and_index(sim, pokemon, Pkm::YVELTAL);
    pokemon.change_passive(sim, Passive::DESTRUCTION);
    sim[pokemon].status.tree = false;
    pokemon.to_moving_state(sim);
    sim[pokemon].cooldown = 0.0;
}
