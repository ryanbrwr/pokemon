//! port of core/pokemon-entity.ts
//!
//! Entities live in an arena inside [`Simulation`]; an [`Eid`] is a cheap copyable handle.
//! Field access: `sim[e].atk`. Methods mirror upstream: `pokemon.addAttack(5, pokemon, 0, false)`
//! becomes `pokemon.add_attack(sim, 5.0, pokemon, 0.0, false, false)` (optional TS params are explicit).

use crate::core::board::{self, Cell};
use crate::core::pokemon_state::{self, DamageResult, HealResult};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::data::{self, synergy_tiers};
use crate::effects::{self, Effect, EffectDecl, EffectSet, HookKind};
use crate::enums::*;
use crate::js::{self, at_least, at_most, clamp, OrderedSet, RoundMode};
use crate::models::count::Count;
use crate::models::pokemon::Pid;
use crate::models::status::{self, Status};
use crate::utils::distance::{distance_c, distance_m};
use std::rc::Rc;

/// Combat checks effect membership every tick. Keep the ordered JS slots for
/// iteration, and index membership separately for constant-time reads.
#[derive(Clone, Debug, Default)]
pub struct EntityEffects {
    ordered: OrderedSet<EffectEnum>,
    members: [u64; EffectEnum::ALL.len().div_ceil(64)],
}

impl EntityEffects {
    pub fn has(&self, effect: EffectEnum) -> bool {
        let index = effect as usize;
        self.members[index / 64] & (1 << (index % 64)) != 0
    }

    pub fn add(&mut self, effect: EffectEnum) {
        if !self.has(effect) {
            self.ordered.add(effect);
            let index = effect as usize;
            self.members[index / 64] |= 1 << (index % 64);
        }
    }

    pub fn delete(&mut self, effect: EffectEnum) -> bool {
        if !self.has(effect) {
            return false;
        }
        self.ordered.delete(effect);
        let index = effect as usize;
        self.members[index / 64] &= !(1 << (index % 64));
        true
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

impl std::ops::Deref for EntityEffects {
    type Target = OrderedSet<EffectEnum>;

    fn deref(&self) -> &Self::Target {
        &self.ordered
    }
}

/// Handle to a [`PokemonEntity`] in the simulation arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Eid(pub u32);

/// upstream `Team` enum (numeric in the trace).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Team {
    BLUE_TEAM = 0,
    RED_TEAM = 1,
}

/// `IPokemonEntity | "environment"` caster argument of the stat helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caster {
    Entity(Eid),
    Environment,
}

impl From<Eid> for Caster {
    fn from(e: Eid) -> Caster {
        Caster::Entity(e)
    }
}

/// The three `PokemonState` subclasses (they hold no data besides their name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateKind {
    Moving,
    Attacking,
    Idle,
}

impl StateKind {
    pub fn name(self) -> &'static str {
        match self {
            StateKind::Moving => "moving",
            StateKind::Attacking => "attacking",
            StateKind::Idle => "idle",
        }
    }
}

/// `Item | EffectEnum` member of upstream `itemStatsStolen`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StolenStat {
    Item(Item),
    Effect(EffectEnum),
}

pub struct PokemonEntity {
    pub position_x: i32,
    pub position_y: i32,
    pub index: &'static str,
    pub id: String,
    pub orientation: Orientation,
    pub max_hp: f64,
    pub hp: f64,
    pub shield: f64,
    pub max_pp: f64,
    pub pp: f64,
    pub atk: f64,
    pub def: f64,
    pub spe_def: f64,
    pub ap: f64,
    pub luck: f64,
    pub crit_chance: f64,
    pub crit_power: f64,
    pub team: Team,
    pub range: f64,
    pub speed: f64,
    pub target_entity_id: Option<Eid>,
    pub target_x: i32,
    pub target_y: i32,
    pub rarity: Rarity,
    pub name: Pkm,
    pub effects: EntityEffects,
    pub items: OrderedSet<Item>,
    pub types: OrderedSet<Synergy>,
    pub stars: f64,
    pub skill: Ability,
    pub tm: Ability,
    pub passive: Passive,
    pub status: Status,
    pub count: Count,
    pub heal_done: f64,
    pub shiny: bool,
    pub stacks: f64,
    pub stacks_required: f64,
    pub cooldown: f64,
    pub one_second_cooldown: f64,
    pub state: StateKind,
    pub base_team: Team,
    pub base_atk: f64,
    pub base_def: f64,
    pub base_spe_def: f64,
    pub base_range: f64,
    pub base_hp: f64,
    pub dodge: f64,
    pub physical_damage: f64,
    pub special_damage: f64,
    pub true_damage: f64,
    pub physical_damage_reduced: f64,
    pub special_damage_reduced: f64,
    pub shield_damage_taken: f64,
    pub shield_done: f64,
    pub grass_heal_cooldown: f64,
    pub sandstorm_damage_timer: f64,
    pub fairy_split_cooldown_unused: f64,
    pub fairy_splash_cooldown: f64,
    pub is_spawn: bool,
    pub ref_to_board_pokemon: Pid,
    pub commands: Vec<Rc<SimulationCommand>>,
    pub effects_set: EffectSet,
    /// player index; used to distinguish entities from double up partners joining the board
    pub source_player: Option<usize>,
    /// held items whose stats Spectral Thief took
    pub item_stats_stolen: OrderedSet<StolenStat>, // held items and buffs (Stone Edge) whose stats Spectral Thief took
    /// action state is client-side only, except where logic reads it (kept for completeness)
    pub action: &'static str,
}

impl Eid {
    // port of pokemon-entity.ts:constructor
    pub fn new_entity(sim: &mut Simulation, pokemon: Pid, position_x: i32, position_y: i32, team: Team) -> Eid {
        let p = &sim.pokemons[pokemon.0 as usize];
        let items: OrderedSet<Item> = p.items.values().into_iter().collect();
        let status = Status::new(sim.room_time);
        let id = sim.next_uuid();
        let p = &sim.pokemons[pokemon.0 as usize];
        let entity = PokemonEntity {
            position_x,
            position_y,
            index: p.index,
            id,
            orientation: Orientation::DOWNLEFT,
            max_hp: p.max_hp,
            hp: p.hp,
            shield: 0.0,
            max_pp: p.max_pp,
            pp: 0.0,
            atk: p.atk,
            def: p.def,
            spe_def: p.spe_def,
            ap: p.ap,
            luck: p.luck,
            crit_chance: 10.0,
            crit_power: 2.0,
            team,
            range: p.range,
            speed: p.speed,
            target_entity_id: None,
            target_x: -1,
            target_y: -1,
            rarity: p.rarity,
            name: p.name,
            effects: EntityEffects::default(),
            items,
            types: p.types.values().into_iter().collect(),
            stars: p.stars,
            skill: p.skill,
            tm: p.tm,
            passive: Passive::NONE,
            status,
            count: Count::default(),
            heal_done: 0.0,
            shiny: p.shiny,
            stacks: p.stacks,
            stacks_required: p.stacks_required,
            cooldown: 500.0,
            one_second_cooldown: 1000.0,
            state: StateKind::Moving,
            base_team: team,
            base_atk: p.atk,
            base_def: p.def,
            base_spe_def: p.spe_def,
            base_range: p.range,
            base_hp: p.hp,
            dodge: 0.0,
            physical_damage: 0.0,
            special_damage: 0.0,
            true_damage: 0.0,
            physical_damage_reduced: 0.0,
            special_damage_reduced: 0.0,
            shield_damage_taken: 0.0,
            shield_done: 0.0,
            grass_heal_cooldown: crate::data::synergy_cfg("GRASS", "healIntervalSeconds") * 1000.0,
            sandstorm_damage_timer: 0.0,
            fairy_split_cooldown_unused: 0.0,
            fairy_splash_cooldown: 0.0,
            is_spawn: false,
            ref_to_board_pokemon: pokemon,
            commands: Vec::new(),
            effects_set: EffectSet::default(),
            source_player: None,
            item_stats_stolen: OrderedSet::default(),
            action: "WALK",
        };
        let passive = p.passive;
        sim.entities.push(entity);
        let e = Eid((sim.entities.len() - 1) as u32);
        if e.has_synergy(sim, Synergy::DARK) && sim[e].range == 1.0 {
            sim[e].cooldown = 300.0; // ensure dark assassins move first
        } else {
            e.reset_cooldown(sim, 500.0, None);
        }
        sim[e].passive = Passive::NONE;
        e.change_passive(sim, passive);
        e
    }

    // port of pokemon-entity.ts:update
    pub fn update(self, sim: &mut Simulation, dt: f64, player: Option<usize>) {
        match sim[self].state {
            StateKind::Moving => crate::core::moving_state::update(sim, self, dt, player),
            StateKind::Attacking => crate::core::attacking_state::update(sim, self, dt, player),
            StateKind::Idle => crate::core::idle_state::update(sim, self, dt, player),
        }
    }

    // port of pokemon-entity.ts:canMove
    pub fn can_move(self, sim: &Simulation) -> bool {
        let p = &sim[self];
        let s = &p.status;
        !s.freeze && !(s.sleep && p.passive != Passive::COMATOSE) && !s.resurrecting && !s.locked && !s.tree
    }

    // port of pokemon-entity.ts:canAttack
    pub fn can_attack(self, sim: &Simulation) -> bool {
        let p = &sim[self];
        let s = &p.status;
        !s.freeze && !(s.sleep && p.passive != Passive::COMATOSE) && !s.resurrecting && !s.skydiving && !s.tree
    }

    // port of pokemon-entity.ts:canCast
    pub fn can_cast(self, sim: &Simulation) -> bool {
        let p = &sim[self];
        !p.status.silence && !p.effects.has(EffectEnum::TELEPORT_NEXT_ATTACK)
    }

    // port of pokemon-entity.ts:canBeMoved
    pub fn can_be_moved(self, sim: &Simulation) -> bool {
        let p = &sim[self];
        !p.status.skydiving && !p.status.locked && !p.items.has(Item::HEAVY_DUTY_BOOTS)
    }

    // port of pokemon-entity.ts:canBeCopied
    pub fn can_be_copied(self, sim: &Simulation) -> bool {
        let p = sim[self].passive;
        p != Passive::INANIMATE && p != Passive::DESTRUCTION && p != Passive::COCOON_OF_DESTRUCTION
    }

    // port of pokemon-entity.ts:isGhostOpponent
    pub fn is_ghost_opponent(self, sim: &Simulation) -> bool {
        sim.is_ghost_battle && sim[self].base_team == Team::RED_TEAM
    }

    // port of pokemon-entity.ts:isTargettableBy
    pub fn is_targettable_by(self, sim: &Simulation, attacker: Eid, target_enemies: bool, target_allies: bool) -> bool {
        let p = &sim[self];
        let a = &sim[attacker];
        !p.status.untargettable
            && ((target_allies && p.team == a.team)
                || (target_enemies && p.team != a.team)
                || (a.effects.has(EffectEnum::MERCILESS) && attacker != self && p.hp <= crate::data::effect_cfg("MERCILESS", "allyHpThreshold")))
    }

    /// `isTargettableBy(attacker)` with default arguments (enemies only).
    pub fn is_targettable(self, sim: &Simulation, attacker: Eid) -> bool {
        self.is_targettable_by(sim, attacker, true, false)
    }

    // port of pokemon-entity.ts:player (getter); returns an index into `sim.players`
    pub fn player(self, sim: &Simulation) -> Option<usize> {
        if let Some(p) = sim[self].source_player {
            return Some(p);
        }
        if sim[self].base_team == Team::BLUE_TEAM { sim.blue_player } else { sim.red_player }
    }

    /// `this.player ? count(this.player.items, item) : 0`
    pub fn player_item_count(self, sim: &Simulation, item: Item) -> f64 {
        self.player(sim).map(|p| sim.players[p].items.iter().filter(|i| **i == item).count() as f64).unwrap_or(0.0)
    }

    /// `this.player?.items.includes(item)`
    pub fn player_has_item(self, sim: &Simulation, item: Item) -> bool {
        self.player(sim).map(|p| sim.players[p].items.contains(&item)).unwrap_or(false)
    }

    // port of pokemon-entity.ts:inSpotlight
    pub fn in_spotlight(self, sim: &Simulation) -> bool {
        let Some(player) = self.player(sim) else { return false };
        let pl = &sim.players[player];
        let r = &sim.pokemons[sim[self].ref_to_board_pokemon.0 as usize];
        (r.position_x == pl.light_x && r.position_y == pl.light_y)
            || (sim[self].passive == Passive::CONVERSION && self.has_synergy(sim, Synergy::LIGHT) && !sim[self].items.has(Item::LIGHT_BALL))
    }

    // port of pokemon-entity.ts:hasSynergy (core/synergies.ts:hasSynergy: STELLAR counts as every synergy)
    pub fn has_synergy(self, sim: &Simulation, synergy: Synergy) -> bool {
        let t = &sim[self].types;
        t.has(synergy) || t.has(Synergy::STELLAR)
    }

    // port of pokemon-entity.ts:hasSynergyEffect
    pub fn has_synergy_effect(self, sim: &Simulation, synergy: Synergy) -> bool {
        synergy_tiers(synergy).iter().any(|e| sim[self].effects.has(*e))
    }

    // port of pokemon-entity.ts:resetCooldown (speed defaults to this.speed)
    pub fn reset_cooldown(self, sim: &mut Simulation, base_duration: f64, speed: Option<f64>) {
        let speed = speed.unwrap_or(sim[self].speed);
        sim[self].cooldown = js::round(base_duration / (0.4 + speed * 0.007));
    }

    // port of pokemon-entity.ts:setTarget
    pub fn set_target(self, sim: &mut Simulation, target: Option<Eid>) {
        match target {
            Some(t) => {
                let (x, y) = (sim[t].position_x, sim[t].position_y);
                let p = &mut sim[self];
                p.target_entity_id = Some(t);
                p.target_x = x;
                p.target_y = y;
            }
            None => {
                let p = &mut sim[self];
                p.target_entity_id = None;
                p.target_x = -1;
                p.target_y = -1;
            }
        }
    }

    // port of pokemon-entity.ts:handleDamage
    pub fn handle_damage(self, sim: &mut Simulation, damage: f64, attack_type: AttackType, attacker: Option<Eid>, should_target_gain_mana: bool, is_retaliation: bool) -> DamageResult {
        pokemon_state::handle_damage(sim, self, damage, attack_type, attacker, should_target_gain_mana, is_retaliation)
    }

    // port of pokemon-entity.ts:handleSpecialDamage (apBoost defaults to true upstream)
    pub fn handle_special_damage(self, sim: &mut Simulation, damage: f64, attack_type: AttackType, attacker: Option<Eid>, crit: bool, ap_boost: bool) -> DamageResult {
        if sim[self].status.protect || sim[self].status.skydiving || sim[self].status.magic_bounce {
            sim[self].count.spell_blocked_count += 1.0;
            if let Some(attacker) = attacker {
                if sim[self].status.magic_bounce && attack_type == AttackType::SPECIAL && damage > 0.0 && !sim[attacker].items.has(Item::PROTECTIVE_PADS) {
                    let this = self;
                    let cmd = SimulationCommand::delayed(
                        move |sim: &mut Simulation| {
                            let bounce_crit = crit || (sim[this].effects.has(EffectEnum::ABILITY_CRIT) && sim.chance(sim[this].crit_chance / 100.0, Some(this)));
                            let bounce_damage = js::round(
                                js::by_stars(&[0.5, 1.0, 2.0, 4.0], sim[this].stars, 4.0)
                                    * damage
                                    * (1.0 + sim[this].ap / 100.0)
                                    * if bounce_crit { sim[this].crit_power } else { 1.0 },
                            );
                            attacker.handle_damage(sim, bounce_damage, AttackType::SPECIAL, Some(this), true, true);
                        },
                        500.0,
                    );
                    sim[self].commands.push(cmd);
                }
            }
            return DamageResult { death: false, taken_damage: 0.0 };
        }
        let ap = match attacker {
            Some(a) if ap_boost => sim[a].ap,
            _ => 0.0,
        };
        let mut special_damage = damage + (damage * ap) / 100.0;
        if (sim[self].effects.has(EffectEnum::STRANGE_STEAM) || attacker.map(|a| sim[a].effects.has(EffectEnum::STRANGE_STEAM)).unwrap_or(false))
            && attack_type == AttackType::SPECIAL
        {
            special_damage *= 1.0 + crate::data::effect_cfg("STRANGE_STEAM", "damageBonusPercent") / 100.0;
        }
        if let (true, Some(a)) = (crit, attacker) {
            let mut crit_reduction_factor = 1.0;
            let has_crit_negation = sim[self].items.has(Item::ROCKY_HELMET) && attack_type != AttackType::TRUE;
            if has_crit_negation {
                crit_reduction_factor = 0.0;
            } else {
                sim[self].count.crit += 1.0;
            }
            if attack_type != AttackType::TRUE {
                let nb_black_augurite = self.player_item_count(sim, Item::BLACK_AUGURITE);
                crit_reduction_factor -= 0.1 * nb_black_augurite;
            }
            crit_reduction_factor = at_least(0.0, crit_reduction_factor);
            special_damage *= 1.0 + (sim[a].crit_power - 1.0) * crit_reduction_factor;
        }

        let damage_result = pokemon_state::handle_damage(sim, self, special_damage, attack_type, attacker, true, false);

        if let Some(a) = attacker {
            if sim[self].items.has(Item::POWER_LENS) && special_damage >= 1.0 && !sim[a].items.has(Item::PROTECTIVE_PADS) && attack_type == AttackType::SPECIAL {
                let armor_factor = 1.0 - crate::data::status_cfg("ARMOR_BREAK", "effectivenessReductionPercent") / 100.0;
                let spe_def = if sim[self].status.armor_reduction { js::round(sim[self].spe_def * armor_factor) } else { sim[self].spe_def };
                let damage_after_reduction = special_damage / (1.0 + crate::core::ARMOR_FACTOR * spe_def);
                let damage_blocked = at_least(0.0, special_damage - damage_after_reduction);
                a.handle_damage(sim, js::round(damage_blocked), AttackType::SPECIAL, Some(self), true, true);
            }
        }
        damage_result
    }

    // port of pokemon-entity.ts:handleHeal
    pub fn handle_heal(self, sim: &mut Simulation, heal: f64, origin: impl Into<effects::HealOrigin>, ap_boost: f64, crit: bool) -> HealResult {
        pokemon_state::handle_heal(sim, self, heal, origin.into(), ap_boost, crit)
    }

    // port of pokemon-entity.ts:changeState
    pub fn change_state(self, sim: &mut Simulation, state: StateKind) {
        let old = sim[self].state;
        match old {
            StateKind::Moving => crate::core::moving_state::on_exit(sim, self),
            StateKind::Attacking => crate::core::attacking_state::on_exit(sim, self),
            StateKind::Idle => crate::core::idle_state::on_exit(sim, self),
        }
        sim[self].state = state;
        match state {
            StateKind::Moving => crate::core::moving_state::on_enter(sim, self),
            StateKind::Attacking => crate::core::attacking_state::on_enter(sim, self),
            StateKind::Idle => crate::core::idle_state::on_enter(sim, self),
        }
    }

    // port of pokemon-entity.ts:toMovingState
    pub fn to_moving_state(self, sim: &mut Simulation) {
        if sim[self].passive == Passive::INANIMATE || sim[self].status.tree {
            return;
        }
        self.change_state(sim, StateKind::Moving);
    }

    // port of pokemon-entity.ts:toAttackingState
    pub fn to_attacking_state(self, sim: &mut Simulation) {
        if sim[self].passive == Passive::INANIMATE || sim[self].status.tree {
            return;
        }
        self.change_state(sim, StateKind::Attacking);
    }

    // port of pokemon-entity.ts:toIdleState
    pub fn to_idle_state(self, sim: &mut Simulation) {
        self.change_state(sim, StateKind::Idle);
    }

    // port of pokemon-entity.ts:addShield
    pub fn add_shield(self, sim: &mut Simulation, value: f64, caster: Eid, ap_boost: f64, crit: bool) {
        let value = apply_big_eater_belt_stat_buff(sim, self, value, caster.into(), 0);
        pokemon_state::add_shield(sim, self, value, caster, ap_boost, crit);
    }

    // port of pokemon-entity.ts:addPP
    pub fn add_pp(self, sim: &mut Simulation, base_value: f64, caster: Eid, ap_boost: f64, crit: bool) {
        let mut value = js::round(
            base_value
                * (1.0 + (ap_boost * sim[caster].ap) / 100.0)
                * if crit { sim[caster].crit_power } else { 1.0 }
                * if sim[self].status.fatigue && base_value > 0.0 { 0.5 } else { 1.0 },
        );
        value = apply_twist_band_buff(sim, self, value, caster.into());
        let s = &sim[self].status;
        if !(value > 0.0 && s.silence)
            && !(value > 0.0 && s.protect)
            && !(value > 0.0 && sim[self].effects.has(EffectEnum::NO_PP_GAIN))
            && !s.resurrecting
            && !(value < 0.0 && s.tree)
        {
            let p = &mut sim[self];
            p.pp = clamp(p.pp + value, 0.0, p.max_pp * 2.0 - 1.0);
        }
    }

    // port of pokemon-entity.ts:addCritChance
    pub fn add_crit_chance(self, sim: &mut Simulation, value: f64, caster: impl Into<Caster>, ap_boost: f64, crit: bool) {
        let caster = caster.into();
        let mut value = value;
        if let Caster::Entity(c) = caster {
            value = value * (1.0 + (ap_boost * sim[c].ap) / 100.0) * if crit { sim[c].crit_power } else { 1.0 };
        }
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster, 0);
        value = apply_twist_band_buff(sim, self, value, caster);
        sim[self].crit_chance += value;
        // for every 5% crit chance > 100, +10 crit power
        if sim[self].crit_chance > 100.0 {
            let over_crit_chance = js::round(sim[self].crit_chance - 100.0);
            self.add_crit_power(sim, over_crit_chance, self, 0.0, false);
            sim[self].crit_chance = 100.0;
        }
    }

    // port of pokemon-entity.ts:addCritPower
    pub fn add_crit_power(self, sim: &mut Simulation, value: f64, caster: impl Into<Caster>, ap_boost: f64, crit: bool) {
        let caster = caster.into();
        let mut value = value;
        if let Caster::Entity(c) = caster {
            value = (value / 100.0) * (1.0 + (ap_boost * sim[c].ap) / 100.0) * if crit { sim[c].crit_power } else { 1.0 };
        }
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster, 2);
        value = apply_twist_band_buff(sim, self, value, caster);
        let p = &mut sim[self];
        p.crit_power = at_least(1.0, p.crit_power + value);
    }

    // port of pokemon-entity.ts:addMaxHP
    pub fn add_max_hp(self, sim: &mut Simulation, value: f64, caster: Eid, ap_boost: f64, crit: bool, permanent: bool) {
        let previous_hp = sim[self].hp;
        let mut value = js::round(value * (1.0 + (ap_boost * sim[caster].ap) / 100.0) * if crit { sim[caster].crit_power } else { 1.0 });
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster.into(), 0);
        value = apply_twist_band_buff(sim, self, value, caster.into());
        {
            let p = &mut sim[self];
            p.max_hp = at_least(1.0, p.max_hp + value);
            if p.hp > 0.0 {
                // careful to not heal a KO pokemon
                if value > 0.0 {
                    p.hp = clamp(p.hp + value, 1.0, p.max_hp);
                } else {
                    // if maxHP is reduced under current HP, current HP is also reduced to avoid being above maxHP
                    p.hp = at_most(p.max_hp, p.hp);
                }
            }
        }
        if permanent && !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            sim.pokemons[r.0 as usize].add_max_hp(value);
        }
        if sim[self].hp > previous_hp {
            let heal_received = sim[self].hp - previous_hp;
            let args = effects::OnHealReceivedArgs { pokemon: self, heal_received, origin: effects::HealOrigin::Entity(caster) };
            for effect in self.get_effects(sim, HookKind::OnHealReceived) {
                effect.on_heal_received(sim, &args);
            }
        }
    }

    // port of pokemon-entity.ts:addDodgeChance
    pub fn add_dodge_chance(self, sim: &mut Simulation, value: f64, caster: impl Into<Caster>, ap_boost: f64, crit: bool) {
        let caster = caster.into();
        let mut value = value;
        if let Caster::Entity(c) = caster {
            value = value * (1.0 + (ap_boost * sim[c].ap) / 100.0) * if crit { sim[c].crit_power } else { 1.0 };
        }
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster, 3);
        value = apply_twist_band_buff(sim, self, value, caster);
        let p = &mut sim[self];
        p.dodge = at_most(0.9, p.dodge + value);
    }

    // port of pokemon-entity.ts:addAbilityPower
    pub fn add_ability_power(self, sim: &mut Simulation, value: f64, caster: Eid, ap_boost: f64, crit: bool, permanent: bool) {
        let mut value = js::round(value * (1.0 + (ap_boost * sim[caster].ap) / 100.0) * if crit { sim[caster].crit_power } else { 1.0 });
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster.into(), 0);
        value = apply_twist_band_buff(sim, self, value, caster.into());
        let p = &mut sim[self];
        p.ap = at_least(-100.0, p.ap + value);
        if permanent && !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            let bp = &mut sim.pokemons[r.0 as usize];
            bp.ap = at_least(-100.0, bp.ap + value);
        }
    }

    // port of pokemon-entity.ts:addLuck
    pub fn add_luck(self, sim: &mut Simulation, value: f64, caster: impl Into<Caster>, ap_boost: f64, crit: bool, permanent: bool) {
        let caster = caster.into();
        let mut value = value;
        if let Caster::Entity(c) = caster {
            value = value * (1.0 + (ap_boost * sim[c].ap) / 100.0) * if crit { sim[c].crit_power } else { 1.0 };
        }
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster, 0);
        value = apply_twist_band_buff(sim, self, value, caster);
        let p = &mut sim[self];
        p.luck = clamp(p.luck + value, -100.0, 100.0);
        if permanent && !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            let bp = &mut sim.pokemons[r.0 as usize];
            bp.luck = clamp(bp.luck + value, -100.0, 100.0);
        }
    }

    // port of pokemon-entity.ts:addDefense
    pub fn add_defense(self, sim: &mut Simulation, value: f64, caster: impl Into<Caster>, ap_boost: f64, crit: bool, permanent: bool) {
        let caster = caster.into();
        let mut value = value;
        if let Caster::Entity(c) = caster {
            value = js::round(value * (1.0 + (ap_boost * sim[c].ap) / 100.0) * if crit { sim[c].crit_power } else { 1.0 });
        }
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster, 0);
        value = apply_twist_band_buff(sim, self, value, caster);
        let p = &mut sim[self];
        p.def = at_least(0.0, p.def + value);
        if permanent && !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            let bp = &mut sim.pokemons[r.0 as usize];
            bp.def = at_least(0.0, bp.def + value);
        }
    }

    // port of pokemon-entity.ts:addSpecialDefense
    pub fn add_special_defense(self, sim: &mut Simulation, value: f64, caster: impl Into<Caster>, ap_boost: f64, crit: bool, permanent: bool) {
        let caster = caster.into();
        let mut value = value;
        if let Caster::Entity(c) = caster {
            value = js::round(value * (1.0 + (ap_boost * sim[c].ap) / 100.0) * if crit { sim[c].crit_power } else { 1.0 });
        }
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster, 0);
        value = apply_twist_band_buff(sim, self, value, caster);
        let p = &mut sim[self];
        p.spe_def = at_least(0.0, p.spe_def + value);
        if permanent && !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            let bp = &mut sim.pokemons[r.0 as usize];
            bp.spe_def = at_least(0.0, bp.spe_def + value);
        }
    }

    // port of pokemon-entity.ts:addAttack
    pub fn add_attack(self, sim: &mut Simulation, value: f64, caster: impl Into<Caster>, ap_boost: f64, crit: bool, permanent: bool) {
        let caster = caster.into();
        let mut value = value;
        if let Caster::Entity(c) = caster {
            value = js::round(value * (1.0 + (ap_boost * sim[c].ap) / 100.0) * if crit { sim[c].crit_power } else { 1.0 });
        }
        value = apply_big_eater_belt_stat_buff(sim, self, value, caster, 0);
        value = apply_twist_band_buff(sim, self, value, caster);
        let p = &mut sim[self];
        p.atk = at_least(1.0, p.atk + value);
        if permanent && !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            let bp = &mut sim.pokemons[r.0 as usize];
            bp.atk = at_least(1.0, bp.atk + value);
        }
    }

    // port of pokemon-entity.ts:addSpeed
    pub fn add_speed(self, sim: &mut Simulation, value: f64, caster: impl Into<Caster>, ap_boost: f64, crit: bool, permanent: bool) {
        let caster = caster.into();
        let mut value = apply_big_eater_belt_stat_buff(sim, self, value, caster, 0);
        value = apply_twist_band_buff(sim, self, value, caster);
        if sim[self].passive == Passive::MELMETAL {
            self.add_attack(sim, value * 0.5, caster, ap_boost, crit, permanent);
        } else {
            if let Caster::Entity(c) = caster {
                value = value * (1.0 + (ap_boost * sim[c].ap) / 100.0) * if crit { sim[c].crit_power } else { 1.0 };
            }
            let p = &mut sim[self];
            p.speed = clamp(p.speed + value, 0.0, crate::core::MAX_SPEED);
            if permanent && !self.is_ghost_opponent(sim) {
                let r = sim[self].ref_to_board_pokemon;
                let bp = &mut sim.pokemons[r.0 as usize];
                bp.speed = clamp(bp.speed + value, 0.0, crate::core::MAX_SPEED);
            }
        }
    }

    // port of pokemon-entity.ts:addItem
    pub fn add_item(self, sim: &mut Simulation, item: Item, permanent: bool) {
        let ty = synergy_given_by_item(item);
        if ABSORBED_ITEMS.contains(&item) {
            if sim[self].items.values().iter().any(|i| ABSORBED_ITEMS.contains(i)) {
                return; // can only absorb one item
            }
        } else if sim[self].items.size() >= 3 {
            return; // cannot hold more than 3 items
        }
        if SYNERGY_STONES.contains(&item) && ty.map(|t| self.has_synergy(sim, t)).unwrap_or(false) {
            return; // cannot hold a synergy stone of a type already obtained
        }
        let r = sim[self].ref_to_board_pokemon;
        if item == Item::RARE_CANDY && !sim.pokemons[r.0 as usize].has_evolution() {
            return; // handle cases where rare candy cannot be given
        }
        if !sim[self].items.has(item) {
            sim[self].items.add(item);
            self.apply_item_effect(sim, item);
        }
        if permanent && !self.is_ghost_opponent(sim) {
            let bp = &mut sim.pokemons[r.0 as usize];
            if !bp.items.has(item) && bp.items.size() < 3 {
                bp.items.add(item);
            }
        }
        if let Some(t) = ty {
            if !self.has_synergy(sim, t) {
                if t == Synergy::DRAGON {
                    // dragon always go first synergy
                    let mut types = OrderedSet::new();
                    types.add(t);
                    for x in sim[self].types.values() {
                        types.add(x);
                    }
                    sim[self].types = types;
                } else if t == Synergy::STELLAR {
                    // remove native types
                    sim[self].types.clear();
                    for it in sim[self].items.values() {
                        if let Some(g) = synergy_given_by_item(it) {
                            sim[self].types.add(g);
                        }
                    }
                } else {
                    sim[self].types.add(t);
                }
                sim.apply_synergy_effects(self, Some(t));
            }
        }
    }

    // port of pokemon-entity.ts:removeItem (returns false for absorbed items, which cannot be removed)
    pub fn remove_item(self, sim: &mut Simulation, item: Item, permanent: bool) -> bool {
        if ABSORBED_ITEMS.contains(&item) {
            return false;
        }
        sim[self].items.delete(item);
        self.remove_item_effect(sim, item);
        if permanent && !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            sim.pokemons[r.0 as usize].items.delete(item);
        }
        true
    }

    // port of pokemon-entity.ts:applyItemEffect
    pub fn apply_item_effect(self, sim: &mut Simulation, item: Item) {
        for (stat, value) in data::item_stats(item) {
            self.apply_stat(sim, *stat, *value, false);
        }
        for decl in effects::items::item_effects(sim, item) {
            let effect = decl.instantiate(sim);
            match effect.kind() {
                // OnItemGainedEffect from ItemEffects are applied immediately and not added to effectsSet
                HookKind::OnItemGained => effect.on_item_gained(sim, self, item),
                // OnItemLostInCombatEffect from ItemEffects are handled separately in removeItemEffect
                HookKind::OnItemLostInCombat => {}
                _ => sim[self].effects_set.add(effect),
            }
        }
        for effect in self.get_effects(sim, HookKind::OnItemGained) {
            effect.on_item_gained(sim, self, item);
        }
    }

    // port of pokemon-entity.ts:removeItemEffect
    pub fn remove_item_effect(self, sim: &mut Simulation, item: Item) {
        let stolen = sim[self].item_stats_stolen.delete(StolenStat::Item(item));
        for (stat, value) in data::item_stats(item) {
            // Spectral Thief already took these stats from the unit
            if stolen && STATS_STOLEN_BY_SPECTRAL_THIEF.contains(stat) {
                continue;
            }
            self.apply_stat(sim, *stat, -*value, false);
        }
        let ty = synergy_given_by_item(item);
        let native_types = data::get_pokemon_data(sim[self].name).types;
        if let Some(t) = ty {
            let held_elsewhere = sim[self].items.values().iter().any(|h| synergy_given_by_item(*h) == Some(t) && *h != item);
            if !native_types.contains(&t) && !held_elsewhere {
                sim[self].types.delete(t);
                for effect_name in synergy_tiers(t) {
                    sim[self].effects.delete(*effect_name);
                    let mut i = 0;
                    while i < sim[self].effects_set.slot_count() {
                        if let Some(e) = sim[self].effects_set.slot(i) {
                            if e.origin_str() == Some(effect_name.as_str()) {
                                sim[self].effects_set.delete(&e);
                            }
                        }
                        i += 1;
                    }
                }
                if t == Synergy::STELLAR {
                    let mut types = OrderedSet::new();
                    for x in native_types.iter() {
                        types.add(*x);
                    }
                    for x in sim[self].types.values() {
                        types.add(x);
                    }
                    sim[self].types = types;
                }
            }
        }
        for decl in effects::items::item_effects(sim, item) {
            match &decl {
                EffectDecl::Instance(effect) => {
                    if effect.kind() == HookKind::OnItemLostInCombat {
                        effect.on_item_removed(sim, self, item);
                    } else {
                        sim[self].effects_set.delete(effect);
                    }
                }
                EffectDecl::Factory(_) => {
                    let effect = decl.instantiate(sim);
                    if effect.kind() == HookKind::OnItemLostInCombat {
                        effect.on_item_removed(sim, self, item);
                    } else {
                        // delete all effects of the same class
                        sim[self].effects_set.delete_class(effect.class_name());
                    }
                }
            }
        }
        // apply the other OnItemRemovedEffects that could be present from other sources (passives, synergies, ...)
        for effect in self.get_effects(sim, HookKind::OnItemLostInCombat) {
            effect.on_item_removed(sim, self, item);
        }
    }

    // port of pokemon-entity.ts:moveTo
    pub fn move_to(self, sim: &mut Simulation, x: i32, y: i32, forced_displacement: bool) {
        if forced_displacement && !self.can_be_moved(sim) {
            return;
        }
        let target = sim.board.get_entity_on_cell(x, y);
        if let Some(t) = target {
            if forced_displacement && !t.can_be_moved(sim) {
                return;
            }
        }
        self.to_moving_state(sim);
        if let Some(t) = target {
            t.to_moving_state(sim);
        }
        let (px, py) = (sim[self].position_x, sim[self].position_y);
        board::swap_cells(sim, px, py, x, y);
        sim[self].cooldown = 100.0; // for faster retargeting
    }

    // port of pokemon-entity.ts:skydiveTo
    pub fn skydive_to(self, sim: &mut Simulation, x: i32, y: i32) {
        sim[self].status.skydiving = true;
        let (px, py) = (sim[self].position_x, sim[self].position_y);
        board::swap_cells(sim, px, py, x, y);
        if sim[self].state != StateKind::Moving {
            self.to_moving_state(sim);
        }
        sim[self].cooldown = 1500.0;
    }

    // port of pokemon-entity.ts:onAttack — called after every attack, no matter if it's successful or not
    pub fn on_attack(self, sim: &mut Simulation, args: &effects::OnAttackArgs) {
        self.add_pp(sim, crate::core::ON_ATTACK_MANA, self, 0.0, false);
        let target = args.target.expect("onAttack target");
        if sim[target].effects.has(EffectEnum::OBSTRUCT) {
            self.add_defense(sim, -2.0, target, 0.0, false, false);
        }
        for effect in self.get_effects(sim, HookKind::OnAttack) {
            effect.on_attack(sim, args);
        }
        let received = effects::OnAttackReceivedArgs {
            pokemon: target,
            attacker: self,
            physical_damage: args.physical_damage,
            special_damage: args.special_damage,
            true_damage: args.true_damage,
            total_damage: args.total_damage,
            is_triple_attack: args.is_triple_attack,
            attack_type: None,
            crit: args.crit,
        };
        for effect in target.get_effects(sim, HookKind::OnAttackReceived) {
            effect.on_attack_received(sim, &received);
        }
    }

    // port of pokemon-entity.ts:onHit — called after every successful basic attack (not dodged or protected)
    pub fn on_hit(self, sim: &mut Simulation, target: Eid, total_taken_damage: f64, physical_damage: f64, special_damage: f64, true_damage: f64) {
        if sim[self].passive == Passive::BERRY_EATER {
            let mut i = 0;
            while i < sim[target].items.slot_count() {
                if let Some(item) = sim[target].items.slot(i) {
                    if BERRIES.contains(&item) {
                        self.eat_berry(sim, item, Some(target), false, 0.0, false);
                    }
                }
                i += 1;
            }
        }
        if sim[target].passive == Passive::PSYDUCK && sim.chance(0.1, Some(target)) {
            status::trigger_confusion(sim, target, 3000.0, Some(target), false);
        }
        if sim[self].name == Pkm::MINIOR {
            self.add_speed(sim, 5.0, self, 1.0, false, false);
        }
        if sim[self].passive == Passive::DREAM_CATCHER && sim[target].status.sleep {
            let team = sim[self].team;
            let mut allies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].team == team && *p != self).collect();
            let (tx, ty) = (sim[self].target_x, sim[self].target_y);
            allies.sort_by_key(|a| distance_m(sim[*a].position_x, sim[*a].position_y, tx, ty));
            for ally in allies.into_iter().take(2) {
                ally.add_shield(sim, 10.0, ally, 1.0, false);
            }
        }
        let hit_args = effects::OnHitArgs { attacker: self, target, total_taken_damage, physical_damage, special_damage, true_damage };
        for effect in self.get_effects(sim, HookKind::OnHit) {
            effect.on_hit(sim, &hit_args);
        }

        if self.has_synergy_effect(sim, Synergy::ICE) && self.has_synergy(sim, Synergy::ICE) {
            let freeze_chance = data::synergy_cfg_value("ICE", &["freezeChance", "value"]);
            let freeze_duration_seconds = data::synergy_cfg("ICE", "freezeDurationSeconds");
            let nb_icy_rocks = if self.player(sim).is_some() && sim.weather == Weather::SNOW { self.player_item_count(sim, Item::ICY_ROCK) } else { 0.0 };
            let chance_to_freeze = freeze_chance / 100.0 + nb_icy_rocks * 0.05;
            if sim.chance(chance_to_freeze, Some(self)) {
                status::trigger_freeze(sim, target, freeze_duration_seconds * 1000.0, Some(self));
            }
        }
        if self.has_synergy_effect(sim, Synergy::FIRE) {
            let burn_chance = data::effect_cfg_value("FLAME_BODY", &["burnChance", "value"]);
            let burn_duration_seconds = data::effect_cfg("FLAME_BODY", "burnDurationSeconds");
            if sim.chance(burn_chance / 100.0, Some(self)) {
                status::trigger_burn(sim, target, burn_duration_seconds * 1000.0, Some(self));
            }
        }
        if self.has_synergy_effect(sim, Synergy::GHOST) {
            let effect_chance = data::synergy_cfg_value("GHOST", &["effectChance", "value"]);
            let silence_duration_seconds = data::synergy_cfg("GHOST", "silenceDurationSeconds");
            if sim.chance(effect_chance / 100.0, Some(self)) {
                status::trigger_silence(sim, target, silence_duration_seconds * 1000.0, Some(self));
            }
        }
        if self.has_synergy_effect(sim, Synergy::POISON) {
            let mut poison_chance = 0.0;
            if sim[self].effects.has(EffectEnum::POISONOUS) {
                poison_chance = data::effect_cfg_value("POISONOUS", &["poisonChance", "value"]) / 100.0;
            }
            if sim[self].effects.has(EffectEnum::VENOMOUS) {
                poison_chance = data::effect_cfg_value("VENOMOUS", &["poisonChance", "value"]) / 100.0;
            }
            if sim[self].effects.has(EffectEnum::TOXIC) {
                poison_chance = data::effect_cfg_value("TOXIC", &["poisonChance", "value"]) / 100.0;
            }
            if sim.weather == Weather::SMOG && target.player(sim).is_some() {
                let nb_smelly_clays = target.player_item_count(sim, Item::SMELLY_CLAY);
                poison_chance -= nb_smelly_clays * 0.15;
            }
            if poison_chance > 0.0 && sim.chance(poison_chance, Some(self)) {
                let d = data::synergy_cfg("POISON", "poisonDurationSeconds");
                status::trigger_poison(sim, target, d * 1000.0, Some(self));
            }
        }
        if self.has_synergy_effect(sim, Synergy::WILD) {
            let wound_chance = data::synergy_cfg_value("WILD", &["woundChance", "value"]);
            let wound_duration_seconds = data::synergy_cfg("WILD", "woundDurationSeconds");
            if sim.chance(wound_chance / 100.0, Some(self)) {
                status::trigger_wound(sim, target, wound_duration_seconds * 1000.0, Some(self));
            }
        }
        if sim.weather == Weather::ZENITH && self.player(sim).is_some() {
            let nb_sun_stones = self.player_item_count(sim, Item::SUN_STONE);
            let burn_chance = nb_sun_stones * 0.05;
            if sim.chance(burn_chance, Some(self)) {
                status::trigger_burn(sim, target, 3000.0, Some(self));
            }
        }

        // Ability effects on hit
        if sim[target].status.spike_armor
            && distance_c(sim[self].position_x, sim[self].position_y, sim[target].position_x, sim[target].position_y) == 1
            && !sim[self].items.has(Item::PROTECTIVE_PADS)
        {
            let crit = sim[target].effects.has(EffectEnum::ABILITY_CRIT) && sim.chance(sim[target].crit_chance / 100.0, Some(target));
            let def_factor = js::by_stars(&[0.6, 0.8, 1.0, 2.0], sim[target].stars, 2.0);
            let damage = js::round(sim[target].def * def_factor * (1.0 + sim[target].ap / 100.0) * if crit { sim[target].crit_power } else { 1.0 });
            status::trigger_wound(sim, self, 2000.0, Some(target));
            self.handle_damage(sim, damage, AttackType::SPECIAL, Some(target), true, true);
        }

        if sim[target].effects.has(EffectEnum::SHELL_TRAP) && physical_damage > 0.0 {
            let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, false);
            let crit = sim[target].effects.has(EffectEnum::ABILITY_CRIT) && sim.chance(sim[target].crit_chance / 100.0, Some(target));
            sim[target].effects.delete(EffectEnum::SHELL_TRAP);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[target].team {
                        v.handle_special_damage(sim, 100.0, AttackType::SPECIAL, Some(target), crit, true);
                    }
                }
            }
        }
    }

    // port of pokemon-entity.ts:onDamageDealt — called whenever the unit deals damage, by basic attack or ability
    pub fn on_damage_dealt(self, sim: &mut Simulation, target: Eid, damage: f64, attack_type: AttackType, is_retaliation: bool) {
        let args = effects::OnDamageDealtArgs { pokemon: self, target, damage, attack_type: Some(attack_type), is_retaliation };
        for effect in self.get_effects(sim, HookKind::OnDamageDealt) {
            effect.on_damage_dealt(sim, &args);
        }
        if sim.weather == Weather::BLOODMOON && sim[target].status.wound && self.player_has_item(sim, Item::BLOOD_STONE) {
            let nb_blood_stones = self.player_item_count(sim, Item::BLOOD_STONE);
            if nb_blood_stones > 0.0 {
                self.handle_heal(sim, js::ceil(0.2 * nb_blood_stones * damage), self, 0.0, false);
            }
        }
    }

    // port of pokemon-entity.ts:onDamageReceived
    pub fn on_damage_received(self, sim: &mut Simulation, attacker: Option<Eid>, damage: f64, damage_before_reduction: f64, attack_type: AttackType, is_retaliation: bool) {
        sim[self].count.damage_received_count += 1.0;
        // Berries trigger
        let berry = sim[self].items.values().into_iter().find(|i| BERRIES.contains(i));
        if let Some(berry) = berry {
            if sim[self].hp > 0.0 && sim[self].hp < 0.5 * sim[self].max_hp {
                self.eat_berry(sim, berry, None, false, 0.0, false);
            }
        }
        // Reduce sleep duration
        if sim[self].status.sleep_cooldown > 0.0 {
            sim[self].status.sleep_cooldown -= data::status_cfg("SLEEP", "damageDurationReductionMs");
        }
        // Reduce charm duration
        if sim[self].status.charm_cooldown > 0.0 && attacker == sim[self].status.charm_origin {
            sim[self].status.charm_cooldown -= data::status_cfg("CHARM", "damageDurationReductionMs");
        }
        let args = effects::OnDamageReceivedArgs { pokemon: self, attacker, damage, damage_before_reduction, attack_type: Some(attack_type), is_retaliation };
        for effect in self.get_effects(sim, HookKind::OnDamageReceived) {
            effect.on_damage_received(sim, &args);
        }
    }

    // port of pokemon-entity.ts:onKill — called after killing an opponent (does not proc if resurrection)
    pub fn on_kill(self, sim: &mut Simulation, target: Eid, attack_type: AttackType) {
        if !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            sim.pokemons[r.0 as usize].kill_count += 1.0;
        }
        let args = effects::OnKillArgs { attacker: self, target, attack_type };
        for effect in self.get_effects(sim, HookKind::OnKill) {
            effect.on_kill(sim, &args);
        }
        // cannot be moved to passive effects because it needs to work on any kill from any unit, spawn included
        for i in 0..sim.board.cells.len() {
            if let Some(v) = sim.board.cells[i] {
                if sim[v].passive == Passive::MOXIE && sim[v].team == sim[self].team {
                    let stars = sim[target].stars;
                    v.add_attack(sim, stars, v, 0.0, false, false);
                }
            }
        }
        if let Some(player) = self.player(sim) {
            if sim.room.special_game_rule == Some(SpecialGameRule::BLOOD_MONEY) && !sim[target].is_spawn {
                crate::models::player::add_money(sim, player, 1.0, true, Some(self));
                sim[self].count.money_count += 1.0;
            }
        }
        if sim[target].name == Pkm::MAGIKARP && sim[target].shiny && sim.stage_level == 1.0 {
            if let Some(player) = self.player(sim) {
                crate::models::player::add_money(sim, player, 10.0, true, Some(self));
                sim[self].count.money_count += 10.0;
            }
        }
    }

    // port of pokemon-entity.ts:onDeath
    pub fn on_death(self, sim: &mut Simulation, attacker: Option<Eid>) {
        if !self.is_ghost_opponent(sim) {
            let r = sim[self].ref_to_board_pokemon;
            sim.pokemons[r.0 as usize].death_count += 1.0;
        }
        let args = effects::OnDeathArgs { pokemon: self, attacker };
        for effect in self.get_effects(sim, HookKind::OnDeath) {
            effect.on_death(sim, &args);
        }
        let team = sim[self].team;
        if sim[self].status.curse_vulnerability {
            sim.apply_curse(EffectEnum::CURSE_OF_VULNERABILITY, team);
        }
        if sim[self].status.curse_weakness {
            sim.apply_curse(EffectEnum::CURSE_OF_WEAKNESS, team);
        }
        if sim[self].status.curse_torment {
            sim.apply_curse(EffectEnum::CURSE_OF_TORMENT, team);
        }
        if sim[self].status.curse_fate {
            sim.apply_curse(EffectEnum::CURSE_OF_FATE, team);
        }
        // Trigger Last Respects for adjacent allies
        let cells = sim.board.get_adjacent_cells(sim[self].position_x, sim[self].position_y, false);
        let team = sim[self].team;
        let list: Vec<Eid> = cells.iter().filter_map(|c| c.value).filter(|v| sim[*v].passive == Passive::LAST_RESPECTS && sim[*v].team == team).collect();
        for p in list {
            let amount = sim[p].max_pp - sim[p].pp;
            p.add_pp(sim, amount, p, 0.0, false);
        }
    }

    // port of pokemon-entity.ts:flyAway (shouldSkydive/shouldDodge default from effects when None)
    pub fn fly_away(self, sim: &mut Simulation, should_skydive: Option<bool>, should_dodge: Option<bool>) -> Option<board::FlyAwayCell> {
        let should_skydive = should_skydive.unwrap_or_else(|| sim[self].effects.has(EffectEnum::SKYDIVE));
        let should_dodge = should_dodge.unwrap_or_else(|| {
            let e = &sim[self].effects;
            e.has(EffectEnum::FEATHER_DANCE) || e.has(EffectEnum::SKYDIVE) || e.has(EffectEnum::MAX_AIRSTREAM)
        });
        let fly_away_cell = board::get_fly_away_cell(sim, self);

        if let Some(c) = &fly_away_cell {
            if sim[self].passive == Passive::GALE_WINGS {
                let cells = sim.board.get_cells_between(sim[self].position_x, sim[self].position_y, c.x, c.y);
                for cell in cells {
                    board::add_board_effect(sim, cell.x, cell.y, EffectEnum::EMBER);
                }
            }
        }
        if should_dodge {
            let flyaway_dodge_duration_seconds = data::effect_cfg("FEATHER_DANCE", "flyawayDodgeDurationSeconds");
            status::trigger_flyaway_dodge(sim, self, flyaway_dodge_duration_seconds * 1000.0);
        }
        match &fly_away_cell {
            Some(c) if should_skydive => {
                let c = c.clone();
                self.skydive_to(sim, c.x, c.y);
                self.set_target(sim, Some(c.target));
                // 500ms DelayedCommand only broadcasts FLYING_SKYDIVE (visual) — kept so command counts match
                sim[self].commands.push(SimulationCommand::delayed(|_| {}, 500.0));
                let this = self;
                let target = c.target;
                sim[self].commands.push(SimulationCommand::delayed(
                    move |sim: &mut Simulation| {
                        if sim[target].hp > 0.0 {
                            let crit = sim.chance(sim[this].crit_chance / 100.0, Some(this));
                            let atk = sim[this].atk;
                            let landing = data::effect_cfg("SKYDIVE", "landingDamagePercent") / 100.0;
                            target.handle_special_damage(sim, landing * atk, AttackType::PHYSICAL, Some(this), crit, false);
                        }
                    },
                    1000.0,
                ));
            }
            Some(c) => {
                let c = c.clone();
                self.move_to(sim, c.x, c.y, false);
            }
            None => {}
        }
        // make enemies lose aggro after target flies away
        let chasers: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].hp > 0.0 && sim[*e].target_entity_id == Some(self)).collect();
        for e in chasers {
            e.set_target(sim, None);
        }
        fly_away_cell
    }

    // port of pokemon-entity.ts:applyStat
    pub fn apply_stat(self, sim: &mut Simulation, stat: Stat, value: f64, permanent: bool) {
        match stat {
            Stat::ATK => self.add_attack(sim, value, self, 0.0, false, permanent),
            Stat::DEF => self.add_defense(sim, value, self, 0.0, false, permanent),
            Stat::SPE_DEF => self.add_special_defense(sim, value, self, 0.0, false, permanent),
            Stat::AP => self.add_ability_power(sim, value, self, 0.0, false, permanent),
            Stat::PP => self.add_pp(sim, value, self, 0.0, false),
            Stat::SPEED => self.add_speed(sim, value, self, 0.0, false, permanent),
            Stat::CRIT_CHANCE => self.add_crit_chance(sim, value, self, 0.0, false),
            Stat::CRIT_POWER => self.add_crit_power(sim, value, self, 0.0, false),
            Stat::SHIELD => self.add_shield(sim, value, self, 0.0, false),
            Stat::HP => self.add_max_hp(sim, value, self, 0.0, false, permanent),
            Stat::LUCK => self.add_luck(sim, value, self, 0.0, false, permanent),
            Stat::RANGE => {
                let p = &mut sim[self];
                p.range = at_least(1.0, p.range + value);
            }
            _ => {}
        }
    }

    // port of pokemon-entity.ts:resurrect
    pub fn resurrect(self, sim: &mut Simulation) {
        sim[self].item_stats_stolen.clear();
        // Recalculate stats as it was at the start of the battle
        let r = sim[self].ref_to_board_pokemon;
        let (rx, ry) = (sim.pokemons[r.0 as usize].position_x, sim.pokemons[r.0 as usize].position_y);
        let team = sim[self].team;
        let cy = if team == Team::BLUE_TEAM { ry - 1 } else { 5 - (ry - 1) };
        let clone = Eid::new_entity(sim, r, rx, cy, team);
        sim.apply_synergy_effects(clone, None);
        // Get the items from the actual Pokemon entity to avoid Wonder Box rerolls after resurrecting
        // (`cloneReference.items = this.items` shares the set: mirror mutations back below)
        sim[clone].items = sim[self].items.clone();
        sim.apply_items_effects(clone);
        sim[self].items = sim[clone].items.clone();
        let player = self.player(sim);
        let is_spawn = sim[self].is_spawn;
        for effect in clone.get_effects(sim, HookKind::OnSpawn) {
            effect.on_spawn(sim, clone, player, is_spawn);
        }
        sim[self].items = sim[clone].items.clone();
        {
            let c = &sim[clone];
            let (max_hp, atk, def, spe_def, ap, speed, crit_chance, crit_power, dodge, range, luck) =
                (c.max_hp, c.atk, c.def, c.spe_def, c.ap, c.speed, c.crit_chance, c.crit_power, c.dodge, c.range, c.luck);
            let p = &mut sim[self];
            p.max_hp = max_hp;
            p.atk = atk;
            p.def = def;
            p.spe_def = spe_def;
            p.ap = ap;
            p.speed = speed;
            p.crit_chance = crit_chance;
            p.crit_power = crit_power;
            p.dodge = dodge;
            p.range = range;
            p.luck = luck;
            // Reset stacking items and effects counts
            p.count.mach_ribbon_count = 0.0;
            p.count.muscle_band_count = 0.0;
            p.count.soul_dew_count = 0.0;
            p.count.upgrade_count = 0.0;
            p.count.sound_cry_count = 0.0;
        }

        for item in [Item::DYNAMAX_BAND, Item::MAX_REVIVE] {
            if sim[self].items.has(item) {
                self.remove_item(sim, item, false);
            }
        }

        let mut i = 0;
        while i < sim[self].effects_set.slot_count() {
            if let Some(effect) = sim[self].effects_set.slot(i) {
                crate::effects::synergies::reset_on_resurrect(&effect);
            }
            i += 1;
        }

        if sim[self].skill == Ability::VOLT_SURGE {
            sim[self].count.ult = 0.0;
        }

        status::clear_all_status(sim, self);
        // copy statuses applied from item effects
        let cs = sim[clone].status.clone();
        {
            let s = &mut sim[self].status;
            s.safeguard = cs.safeguard; // from safety goggles
            s.safeguard_cooldown = cs.safeguard_cooldown;
            s.burn = cs.burn; // from flame orb
            s.burn_cooldown = cs.burn_cooldown;
        }
        let p = &mut sim[self];
        p.hp = p.max_hp;
        p.pp = 0.0;
        p.shield = 0.0;

        let args = effects::OnResurrectionArgs { pokemon: self };
        for effect in self.get_effects(sim, HookKind::OnResurrection) {
            effect.on_resurrection(sim, &args);
        }
    }

    // port of pokemon-entity.ts:eatBerry
    pub fn eat_berry(self, sim: &mut Simulation, berry: Item, stealed_from: Option<Eid>, heal_to_shield: bool, ap_scaling: f64, crit: bool) {
        let heal = |sim: &mut Simulation, val: f64| {
            if heal_to_shield {
                self.add_shield(sim, val, self, ap_scaling, crit);
            } else {
                self.handle_heal(sim, val, self, ap_scaling, crit);
            }
        };
        match berry {
            Item::AGUAV_BERRY => {
                { let v = at_least(50.0, 0.5 * sim[self].max_hp); heal(sim, v); }
                status::trigger_confusion(sim, self, 3000.0, Some(self), false);
            }
            Item::APICOT_BERRY => {
                heal(sim, 50.0);
                self.add_special_defense(sim, 20.0, self, 0.0, false, false);
            }
            Item::ASPEAR_BERRY => {
                sim[self].status.freeze = false;
                sim[self].status.freeze_cooldown = 0.0;
                sim[self].effects.add(EffectEnum::IMMUNITY_FREEZE);
                heal(sim, 50.0);
                self.add_speed(sim, 15.0, self, 0.0, false, false);
            }
            Item::CHERI_BERRY => {
                status::heal_paralysis(sim, self);
                sim[self].effects.add(EffectEnum::IMMUNITY_PARALYSIS);
                heal(sim, 50.0);
                self.add_attack(sim, 10.0, self, 0.0, false, false);
            }
            Item::CHESTO_BERRY => {
                sim[self].status.sleep_cooldown = 0.0;
                sim[self].effects.add(EffectEnum::IMMUNITY_SLEEP);
                heal(sim, 50.0);
                self.add_ability_power(sim, 50.0, self, 0.0, false, false);
            }
            Item::GANLON_BERRY => {
                heal(sim, 50.0);
                self.add_defense(sim, 20.0, self, 0.0, false, false);
            }
            Item::JABOCA_BERRY => {
                heal(sim, 50.0);
                status::trigger_spike_armor(sim, self, 10000.0);
            }
            Item::LANSAT_BERRY => {
                heal(sim, 50.0);
                self.add_crit_chance(sim, 50.0, self, 0.0, false);
            }
            Item::LEPPA_BERRY => {
                heal(sim, 50.0);
                self.add_pp(sim, 50.0, self, 0.0, false);
            }
            Item::LIECHI_BERRY => {
                heal(sim, 50.0);
                self.add_attack(sim, 15.0, self, 0.0, false, false);
            }
            Item::LUM_BERRY => {
                heal(sim, 50.0);
                status::clear_negative_status(sim, self, Some(self));
                status::trigger_safeguard(sim, self, 5000.0, Some(self));
            }
            Item::ORAN_BERRY => {
                heal(sim, 50.0);
                self.add_shield(sim, 80.0, self, 0.0, false);
            }
            Item::PECHA_BERRY => {
                heal(sim, 100.0);
                let s = &mut sim[self].status;
                s.poison_origin = None;
                s.poison_stacks = 0.0;
                s.poison_damage_cooldown = 0.0;
                sim[self].effects.add(EffectEnum::IMMUNITY_POISON);
            }
            Item::PERSIM_BERRY => {
                sim[self].status.confusion = false;
                sim[self].status.confusion_cooldown = 0.0;
                sim[self].effects.add(EffectEnum::IMMUNITY_CONFUSION);
                heal(sim, 50.0);
                self.add_special_defense(sim, 10.0, self, 0.0, false, false);
            }
            Item::PETAYA_BERRY => {
                heal(sim, 50.0);
                self.add_ability_power(sim, 80.0, self, 0.0, false, false);
            }
            Item::ROWAP_BERRY => {
                heal(sim, 50.0);
                status::trigger_magic_bounce(sim, self, 10000.0);
            }
            Item::RAWST_BERRY => {
                status::heal_burn(sim, self);
                sim[self].effects.add(EffectEnum::IMMUNITY_BURN);
                heal(sim, 50.0);
                self.add_defense(sim, 10.0, self, 0.0, false, false);
            }
            Item::SALAC_BERRY => {
                heal(sim, 50.0);
                self.add_speed(sim, 50.0, self, 0.0, false, false);
            }
            Item::SITRUS_BERRY => {
                sim[self].effects.add(EffectEnum::BUFF_HEAL_RECEIVED);
                heal(sim, 100.0);
            }
            Item::BERRY_JUICE => {
                let v = sim[self].max_hp - sim[self].hp;
                heal(sim, v);
            }
            Item::BABIRI_BERRY => {
                heal(sim, 50.0);
                status::trigger_protect(sim, self, 2000.0);
            }
            Item::NANAB_BERRY => {
                heal(sim, 50.0);
                if let Some(player) = self.player(sim) {
                    if !sim.is_ghost_battle {
                        crate::models::player::add_money(sim, player, 1.0, true, Some(self));
                        sim[self].count.money_count += 1.0;
                    }
                }
            }
            Item::GOLDEN_NANAB_BERRY => {
                { let v = at_least(50.0, 0.5 * sim[self].max_hp); heal(sim, v); }
                if let Some(player) = self.player(sim) {
                    if !sim.is_ghost_battle {
                        crate::models::player::add_money(sim, player, 5.0, true, Some(self));
                        sim[self].count.money_count += 5.0;
                    }
                }
            }
            Item::GOLDEN_RAZZ_BERRY => {
                { let v = at_least(50.0, 0.5 * sim[self].max_hp); heal(sim, v); }
                if let Some(player) = self.player(sim) {
                    if !sim.is_ghost_battle {
                        sim.players[player].shop_free_rolls += 6.0;
                    }
                }
            }
            Item::GOLDEN_PINAP_BERRY => {
                { let v = at_least(50.0, 0.5 * sim[self].max_hp); heal(sim, v); }
                if let Some(player) = self.player(sim) {
                    if !sim.is_ghost_battle {
                        let sweets = crate::utils::random::pick_n_random_in(&mut sim.rng, &SWEETS, 3);
                        sim.players[player].items.extend(sweets);
                    }
                }
            }
            _ => {}
        }

        if let Some(from) = stealed_from {
            from.remove_item(sim, berry, true);
        } else {
            self.remove_item(sim, berry, true);
        }

        if sim[self].passive == Passive::GLUTTON {
            self.apply_stat(sim, Stat::HP, 10.0, true);
            if !self.is_ghost_opponent(sim) && sim[sim[self].ref_to_board_pokemon].hp > 750.0 {
                if let Some(player) = self.player(sim) {
                    crate::effects::passives::add_title(sim, player, "GLUTTON");
                }
            }
        }
        if sim[self].effects.has(EffectEnum::BERRY_JUICE) {
            self.add_shield(sim, 100.0, self, 0.0, false);
        }
        if sim[self].effects.has(EffectEnum::OVERGROW) {
            self.add_ability_power(sim, data::effect_cfg("OVERGROW", "abilityPower"), self, 0.0, false, false);
        }
    }

    // port of pokemon-entity.ts:changePassive
    pub fn change_passive(self, sim: &mut Simulation, new_passive: Passive) {
        if sim[self].passive == new_passive {
            return;
        }
        // remove old passive effects
        let old = sim[self].passive;
        {
            // `if (this.passive)`: passives are non-empty strings, so this always runs
            for decl in effects::passives::passive_effects(sim, old) {
                match &decl {
                    EffectDecl::Instance(e) => {
                        sim[self].effects_set.delete(e);
                    }
                    EffectDecl::Factory(_) => {
                        let e = decl.instantiate(sim);
                        sim[self].effects_set.delete_class(e.class_name());
                    }
                }
            }
        }
        sim[self].passive = new_passive;
        for decl in effects::passives::passive_effects(sim, new_passive) {
            let e = decl.instantiate(sim);
            sim[self].effects_set.add(e);
        }
    }

    /// port of pokemon-entity.ts:getEffects(EffectClass) for a hook base class: a snapshot of
    /// `effectsSet` filtered by hook kind, stable-sorted by priority (descending).
    pub fn get_effects(self, sim: &Simulation, kind: HookKind) -> Vec<Rc<dyn Effect>> {
        let mut v: Vec<Rc<dyn Effect>> = sim[self].effects_set.values().into_iter().filter(|e| e.kind() == kind).collect();
        v.sort_by(|a, b| b.priority().partial_cmp(&a.priority()).unwrap_or(std::cmp::Ordering::Equal));
        v
    }

    /// port of pokemon-entity.ts:getEffects(SpecificClass) for a concrete subclass (by JS constructor name).
    pub fn get_effects_class(self, sim: &Simulation, class_name: &str) -> Vec<Rc<dyn Effect>> {
        let mut v: Vec<Rc<dyn Effect>> = sim[self].effects_set.values().into_iter().filter(|e| e.class_name() == class_name).collect();
        v.sort_by(|a, b| b.priority().partial_cmp(&a.priority()).unwrap_or(std::cmp::Ordering::Equal));
        v
    }

    // port of pokemon-entity.ts:addStack
    pub fn add_stack(self, sim: &mut Simulation, amount: f64) {
        if self.player(sim).is_none() {
            return;
        }
        let r = sim[self].ref_to_board_pokemon;
        sim.pokemons[r.0 as usize].stacks += amount;
        sim[self].stacks = sim.pokemons[r.0 as usize].stacks;
        if sim.pokemons[r.0 as usize].evolution_rule == "stack" && sim[self].stacks_required > 0.0 && sim[self].stacks == sim[self].stacks_required {
            let player = self.player(sim).unwrap();
            if let Some(evolved) = crate::models::player::try_evolve(sim, player, r, None) {
                // evolve mid-fight ; does not gain immediately the new stats
                let (index, name) = (sim.pokemons[evolved.0 as usize].index, sim.pokemons[evolved.0 as usize].name);
                sim[self].index = index;
                sim[self].name = name;
                sim[self].ref_to_board_pokemon = evolved;
            }
        }
    }

    /// Convenience: the cells adjacent to this entity.
    pub fn adjacent_cells(self, sim: &Simulation) -> Vec<Cell> {
        sim.board.get_adjacent_cells(sim[self].position_x, sim[self].position_y, false)
    }
}

// the stats Spectral Thief takes, see spectral-thief.ts
pub const STATS_STOLEN_BY_SPECTRAL_THIEF: [Stat; 9] =
    [Stat::ATK, Stat::SPEED, Stat::DEF, Stat::SPE_DEF, Stat::AP, Stat::HP, Stat::CRIT_CHANCE, Stat::CRIT_POWER, Stat::LUCK];

// port of pokemon-entity.ts:applyBigEaterBeltStatBuff
pub fn apply_big_eater_belt_stat_buff(sim: &Simulation, pokemon: Eid, value: f64, caster: Caster, nb_digits: i32) -> f64 {
    let is_buff_or_buff_lost = value > 0.0
        || (value < 0.0
            && match caster {
                Caster::Entity(c) => sim[c].team == sim[pokemon].team,
                Caster::Environment => false,
            });
    if is_buff_or_buff_lost && sim[pokemon].items.has(Item::BIG_EATER_BELT) {
        // round the size of the change down, so a buff and its removal stay equal
        return js::sign(value) * js::round_to_n_digits_mode(js::abs(value) * 1.25, nb_digits, RoundMode::Down);
    }
    value
}

// port of pokemon-entity.ts:applyTwistBandBuff
pub fn apply_twist_band_buff(sim: &Simulation, pokemon: Eid, value: f64, caster: Caster) -> f64 {
    let enemy_or_env = match caster {
        Caster::Environment => true,
        Caster::Entity(c) => sim[c].team != sim[pokemon].team,
    };
    if value < 0.0 && sim[pokemon].items.has(Item::TWIST_BAND) && enemy_or_env {
        return -value; // twist band turn debuffs into buffs
    }
    value
}

#[cfg(test)]
mod effect_membership_tests {
    use super::*;

    #[test]
    fn membership_and_js_slots_agree_after_mutation() {
        let mut effects = EntityEffects::default();
        for effect in EffectEnum::ALL {
            effects.add(effect);
            effects.add(effect);
        }
        for effect in EffectEnum::ALL.into_iter().step_by(2) {
            assert!(effects.delete(effect));
            assert!(!effects.delete(effect));
        }
        for (index, effect) in EffectEnum::ALL.into_iter().enumerate() {
            assert_eq!(effects.has(effect), index % 2 == 1);
            assert_eq!(effects.slot(index), (index % 2 == 1).then_some(effect));
        }
        let mut clone = effects.clone();
        for effect in EffectEnum::ALL.into_iter().step_by(2) {
            clone.add(effect);
        }
        let expected: Vec<_> = EffectEnum::ALL.into_iter().skip(1).step_by(2)
            .chain(EffectEnum::ALL.into_iter().step_by(2)).collect();
        assert_eq!(clone.values(), expected);
        clone.clear();
        assert!(clone.is_empty());
        assert!(EffectEnum::ALL.into_iter().all(|effect| !clone.has(effect)));
    }
}
