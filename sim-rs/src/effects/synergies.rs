//! port of core/effects/synergies.ts — synergy effect classes/instances and helpers the core
//! wires up in `Simulation::apply_effect` and friends.

use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state::{self, DamageResult};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::data::{config_at, data, effect_cfg, effect_cfg_value, synergy_cfg, synergy_tiers};
use crate::effects::{
    BeforeTakingDamageArgs, BeforeTakingDamageReturn, Effect, HookKind, OnAttackArgs, OnAttackReceivedArgs, OnAttackReceivedEffect, OnAttackEffect, OnDamageReceivedArgs, OnDamageReceivedEffect, OnDeathArgs, OnDeathEffect,
    OnKillArgs, OnSimulationStartArgs, OnSimulationStartEffect, Origin,
};
use crate::enums::*;
use crate::js;
use crate::models::pokemon::Pid;
use crate::models::status;
use crate::utils::distance::distance_c;
use crate::utils::is_on_bench;
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

const BOARD_WIDTH: i32 = 8;
const BOARD_HEIGHT: i32 = 6;

/// `SynergyTiers[synergy].indexOf(tier) + 1`
fn synergy_tier_index(synergy: Synergy, tier: EffectEnum) -> f64 {
    synergy_tiers(synergy).iter().position(|e| *e == tier).map(|i| i as f64).unwrap_or(-1.0) + 1.0
}

/// `LIST[index]` without `?? 0` (undefined -> NaN)
fn config_at_nan(module: &str, name: &str, index: f64) -> f64 {
    let l = crate::data::config_list(module, name);
    if index >= 0.0 && index.fract() == 0.0 && (index as usize) < l.len() {
        l[index as usize]
    } else {
        f64::NAN
    }
}

// ---- classes (fresh instance per call, like `new XEffect(tier)`)

/// port of synergies.ts:FireHitEffect (OnAttackEffect, origin = tier)
pub struct FireHitEffect {
    pub origin: EffectEnum,
    pub count: Cell<f64>,
    pub synergy_tier: f64,
}

// port of synergies.ts:FireHitEffect.constructor
pub fn fire_hit_effect(_sim: &mut Simulation, tier: EffectEnum) -> Rc<dyn Effect> {
    Rc::new(FireHitEffect { origin: tier, count: Cell::new(0.0), synergy_tier: synergy_tier_index(Synergy::FIRE, tier) })
}

impl Effect for FireHitEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnAttack
    }
    fn class_name(&self) -> &'static str {
        "FireHitEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Effect(self.origin))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of synergies.ts:FireHitEffect.apply
    fn on_attack(&self, sim: &mut Simulation, args: &OnAttackArgs) {
        let pokemon = args.pokemon;
        let atk_buff = config_at_nan("synergies", "FIRE_ATK_BUFF_PER_SYNERGY_TIER", self.synergy_tier);
        if atk_buff != 0.0 && !atk_buff.is_nan() {
            pokemon.add_attack(sim, atk_buff, pokemon, 0.0, false, false);
        }
        self.count.set(self.count.get() + 1.0);
    }
}

/// port of synergies.ts:FightingKnockbackEffect (OnDamageReceivedEffect, origin = effect)
pub struct FightingKnockbackEffect {
    pub origin: EffectEnum,
}

// port of synergies.ts:FightingKnockbackEffect.constructor
pub fn fighting_knockback_effect(_sim: &mut Simulation, tier: EffectEnum) -> Rc<dyn Effect> {
    Rc::new(FightingKnockbackEffect { origin: tier })
}

impl Effect for FightingKnockbackEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnDamageReceived
    }
    fn class_name(&self) -> &'static str {
        "FightingKnockbackEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Effect(self.origin))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of synergies.ts:FightingKnockbackEffect.apply
    fn on_damage_received(&self, sim: &mut Simulation, args: &OnDamageReceivedArgs) {
        let pokemon = args.pokemon;
        let knockback_hit_count = synergy_cfg("FIGHTING", "knockbackHitCount");
        let block = sim[pokemon].count.fighting_block_count;
        // Fighting knockback for Pikachu Libre
        if sim[pokemon].passive == Passive::PIKACHU_LIBRE && block > 0.0 && block % knockback_hit_count == 0.0 {
            status::trigger_rage(sim, pokemon, 2000.0);
        }

        // Fighting knockback
        let block = sim[pokemon].count.fighting_block_count;
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[pokemon].target_x, sim[pokemon].target_y);
        if block > 0.0 && block % knockback_hit_count == 0.0 && !args.is_retaliation && distance_c(px, py, tx, ty) == 1 {
            let target_at_contact = sim.board.get_entity_on_cell(tx, ty);
            let Some(target_at_contact) = target_at_contact else { return };
            if sim[target_at_contact].range > 1.0 || distance_c(tx, ty, px, py) > 1 {
                // no target or not at contact
                return;
            }
            let destination = sim.board.get_safe_place_away_from(tx, ty, Some(sim[target_at_contact].team), None);
            if let Some(destination) = destination {
                if !sim[target_at_contact].items.has(Item::PROTECTIVE_PADS) {
                    sim[target_at_contact].shield = 0.0;
                    let atk = sim[pokemon].atk;
                    target_at_contact.handle_damage(sim, atk, AttackType::PHYSICAL, Some(pokemon), true, true);
                    target_at_contact.move_to(sim, destination.x, destination.y, true);
                }
            }
        }
    }
}

/// port of synergies.ts:FlyingProtectionEffect (BeforeTakingDamageEffect, priority 1)
pub struct FlyingProtectionEffect {
    pub origin: EffectEnum,
    pub flying_protection: Cell<f64>,
}

// port of synergies.ts:FlyingProtectionEffect.constructor
pub fn flying_protection_effect(_sim: &mut Simulation, tier: EffectEnum) -> Rc<dyn Effect> {
    let fp = if tier == EffectEnum::FEATHER_DANCE || tier == EffectEnum::TAILWIND {
        1.0
    } else if tier == EffectEnum::MAX_AIRSTREAM || tier == EffectEnum::SKYDIVE {
        2.0
    } else {
        0.0
    };
    Rc::new(FlyingProtectionEffect { origin: tier, flying_protection: Cell::new(fp) })
}

impl Effect for FlyingProtectionEffect {
    fn kind(&self) -> HookKind {
        HookKind::BeforeTakingDamage
    }
    fn class_name(&self) -> &'static str {
        "FlyingProtectionEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Effect(self.origin))
    }
    fn priority(&self) -> f64 {
        1.0
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of synergies.ts:FlyingProtectionEffect.apply
    fn before_taking_damage(&self, sim: &mut Simulation, args: &BeforeTakingDamageArgs) -> BeforeTakingDamageReturn {
        let pokemon = args.pokemon;
        let residual_damage = args.residual_damage;
        let fp = self.flying_protection.get();
        // Flying protection
        if fp > 0.0 && residual_damage > 0.0 && sim[pokemon].hp > 0.0 && pokemon.can_move(sim) && !sim[pokemon].status.paralysis {
            let hp_ratio_after_damage = (sim[pokemon].hp - residual_damage) / sim[pokemon].max_hp;
            let should_proc_at_50 = sim[pokemon].effects.has(EffectEnum::MAX_AIRSTREAM) || sim[pokemon].effects.has(EffectEnum::SKYDIVE);
            let last_hp_threshold = if should_proc_at_50 {
                effect_cfg("MAX_AIRSTREAM", "secondHpThresholdPercent") / 100.0
            } else {
                effect_cfg("TAILWIND", "hpThresholdPercent") / 100.0
            };
            let first_hp_threshold = effect_cfg("MAX_AIRSTREAM", "firstHpThresholdPercent") / 100.0;
            if (fp == 1.0 && hp_ratio_after_damage < last_hp_threshold) || (should_proc_at_50 && fp == 2.0 && hp_ratio_after_damage < first_hp_threshold) {
                self.flying_protection.set(fp - 1.0);
                pokemon.fly_away(sim, None, None);
                let is_attack = args.attack_type == Some(AttackType::PHYSICAL) || args.attack_type == Some(AttackType::TRUE);
                let cannot_miss = is_attack
                    && (args.attacker.map(|a| sim[a].items.has(Item::XRAY_VISION) || sim[a].effects.has(EffectEnum::LOCK_ON)).unwrap_or(false)
                        || sim[pokemon].effects.has(EffectEnum::VICTINI_PASSIVE));
                if cannot_miss {
                    return BeforeTakingDamageReturn::default(); // triggers the fly away but doesn't dodge the damage because of X-ray vision
                }
                sim[pokemon].count.dodge_count += 1.0;
                return BeforeTakingDamageReturn { new_death: Some(false), new_taken_damage: Some(0.0), new_residual_damage: Some(0.0) };
            }
        }
        BeforeTakingDamageReturn::default()
    }
}

/// port of synergies.ts:GroundHoleEffect (OnSpawnEffect, no origin)
pub struct GroundHoleEffect {
    pub synergy_tier: f64,
}

// port of synergies.ts:GroundHoleEffect.constructor
pub fn ground_hole_effect(_sim: &mut Simulation, tier: EffectEnum) -> Rc<dyn Effect> {
    Rc::new(GroundHoleEffect { synergy_tier: synergy_tier_index(Synergy::GROUND, tier) })
}

impl Effect for GroundHoleEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnSpawn
    }
    fn class_name(&self) -> &'static str {
        "GroundHoleEffect"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of synergies.ts:GroundHoleEffect (constructor callback)
    fn on_spawn(&self, sim: &mut Simulation, pokemon: Eid, player: Option<usize>, _is_spawn: bool) {
        let synergy_tier = self.synergy_tier;
        let is_red = sim[pokemon].team == Team::RED_TEAM;
        let y = if is_red { BOARD_HEIGHT - 1 - sim[pokemon].position_y } else { sim[pokemon].position_y };
        let index = y * BOARD_WIDTH + sim[pokemon].position_x;
        let hole_level = player
            .and_then(|p| if index >= 0 { sim.players[p].ground_holes.get(index as usize).copied() } else { None })
            .unwrap_or(0.0);
        let mut def_buff = hole_level * config_at_nan("synergies", "GROUND_DEF_BUFF_PER_SYNERGY_TIER", synergy_tier);
        let max_depth = synergy_cfg("GROUND", "maxDepth");
        let mut atk_buff = if hole_level == max_depth { config_at_nan("synergies", "GROUND_ATK_BUFF_PER_SYNERGY_TIER", synergy_tier) } else { 0.0 };
        if synergy_tier == 4.0 {
            let mut nb_fully_dug_rows = 0.0;
            for start_idx in [0usize, 8, 16] {
                // `row.every(hole => hole === 5)` (an empty row is vacuously true)
                let full = match player {
                    Some(p) => {
                        let holes = &sim.players[p].ground_holes;
                        let end = (start_idx + 8).min(holes.len());
                        let start = start_idx.min(end);
                        holes[start..end].iter().all(|h| *h == max_depth)
                    }
                    None => true,
                };
                if full {
                    nb_fully_dug_rows += 1.0;
                }
            }
            def_buff += nb_fully_dug_rows * effect_cfg("DEEP_MINER", "defensePerFullRow");
            if nb_fully_dug_rows == 3.0 {
                atk_buff += effect_cfg("DEEP_MINER", "attackAtFullBoard");
                if let Some(p) = player {
                    let t = &mut sim.players[p].titles;
                    if !t.iter().any(|x| x == "MOLE") {
                        t.push("MOLE".to_string());
                    }
                }
            }
        }
        pokemon.add_attack(sim, atk_buff, pokemon, 0.0, false, false);
        pokemon.add_defense(sim, def_buff, pokemon, 0.0, false, false);
        pokemon.add_special_defense(sim, def_buff, pokemon, 0.0, false, false);
    }
}

/// port of synergies.ts:MonsterKillEffect (OnKillEffect, origin = tier)
pub struct MonsterKillEffect {
    pub origin: EffectEnum,
    pub hp_boosted: Cell<f64>,
    pub count: Cell<f64>,
    pub synergy_tier: f64,
}

// port of synergies.ts:MonsterKillEffect.constructor
pub fn monster_kill_effect(_sim: &mut Simulation, tier: EffectEnum) -> Rc<dyn Effect> {
    Rc::new(MonsterKillEffect { origin: tier, hp_boosted: Cell::new(0.0), count: Cell::new(0.0), synergy_tier: synergy_tier_index(Synergy::MONSTER, tier) })
}

impl Effect for MonsterKillEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnKill
    }
    fn class_name(&self) -> &'static str {
        "MonsterKillEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Effect(self.origin))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of synergies.ts:MonsterKillEffect.apply
    fn on_kill(&self, sim: &mut Simulation, args: &OnKillArgs) {
        let (attacker, target) = (args.attacker, args.target);
        let attack_boost = config_at("synergies", "MONSTER_ATTACK_BUFF_PER_SYNERGY_TIER", self.synergy_tier);
        let ap_boost = config_at("synergies", "MONSTER_AP_BUFF_PER_SYNERGY_TIER", self.synergy_tier);
        let hp_gain = config_at("synergies", "MONSTER_MAX_HP_BUFF_FACTOR_PER_SYNERGY_TIER", self.synergy_tier);
        let life_boost = hp_gain * sim[target].max_hp;
        attacker.add_attack(sim, attack_boost, attacker, 0.0, false, false);
        attacker.add_ability_power(sim, ap_boost, attacker, 0.0, false, false);
        attacker.add_max_hp(sim, life_boost, attacker, 0.0, false, false);
        self.hp_boosted.set(self.hp_boosted.get() + life_boost);
        self.count.set(self.count.get() + 1.0);
        if sim[attacker].items.has(Item::BERSERK_GENE) {
            status::trigger_confusion(sim, attacker, 1000.0, Some(attacker), false);
        }
        if !attacker.is_ghost_opponent(sim)
            && self.origin == EffectEnum::MERCILESS
            && sim.board.cells.iter().all(|c| match c {
                None => true,
                Some(p) => sim[*p].team == sim[attacker].team || (sim[*p].hp == 0.0 && !sim[*p].status.resurrecting),
            })
        {
            attacker.add_attack(sim, 3.0, attacker, 0.0, false, true);
            attacker.add_ability_power(sim, 10.0, attacker, 0.0, false, true);
            attacker.add_max_hp(sim, 10.0, attacker, 0.0, false, true);
            attacker.handle_heal(sim, 10.0, attacker, 0.0, false);
        }
    }
}

// port of synergies.ts:monsterFlinchOnAttackEffect (one shared OnAttackEffect per origin)
pub fn monster_flinch_on_attack_effect(sim: &mut Simulation, origin: EffectEnum) -> Rc<dyn Effect> {
    let key = format!("synergies:monsterFlinchOnAttackEffect:{}", origin.as_str());
    sim.singleton(&key, || {
        OnAttackEffect::new(Some(Origin::Effect(origin)), |sim, args| {
            let flinch_chance = effect_cfg_value("PURSUIT", &["flinchChance", "value"]) / 100.0;
            let flinch_duration_seconds = synergy_cfg("MONSTER", "flinchDurationSeconds");
            if let Some(target) = args.target {
                if sim.chance(flinch_chance, Some(args.pokemon)) {
                    status::trigger_flinch(sim, target, flinch_duration_seconds * 1000.0, Some(args.pokemon));
                }
            }
        })
    })
}

/// port of synergies.ts:OnFieldDeathEffect (OnDeathEffect, origin = tier)
pub struct OnFieldDeathEffect {
    pub origin: EffectEnum,
}

// port of synergies.ts:OnFieldDeathEffect.constructor
pub fn on_field_death_effect(_sim: &mut Simulation, tier: EffectEnum) -> Rc<dyn Effect> {
    Rc::new(OnFieldDeathEffect { origin: tier })
}

impl Effect for OnFieldDeathEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnDeath
    }
    fn class_name(&self) -> &'static str {
        "OnFieldDeathEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Effect(self.origin))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of synergies.ts:OnFieldDeathEffect (constructor callback)
    fn on_death(&self, sim: &mut Simulation, args: &OnDeathArgs) {
        let pokemon = args.pokemon;
        let synergy_tier = synergy_tier_index(Synergy::FIELD, self.origin);
        let heal = config_at("synergies", "FIELD_HEAL_PER_SYNERGY_TIER", synergy_tier);
        let speed_boost = config_at("synergies", "FIELD_SPEED_BUFF_PER_SYNERGY_TIER", synergy_tier);
        sim.set_timeout(16.0, move |sim| {
            for cell in sim.board.for_each_cell() {
                let Some(value) = cell.value else { continue };
                if sim[value].team == sim[pokemon].team && value.has_synergy(sim, Synergy::FIELD) {
                    sim[value].count.field_count += 1.0;
                    value.handle_heal(sim, heal, pokemon, 0.0, false);
                    value.add_speed(sim, speed_boost, value, 0.0, false, false);
                }
            }
        }); // delay to next tick, targeting 60 ticks per second
    }
}

/// port of synergies.ts:SoundCryEffect (OnAbilityCastEffect)
pub struct SoundCryEffect {
    pub origin: Option<EffectEnum>,
    pub synergy_tier: f64,
}

// port of synergies.ts:SoundCryEffect.constructor (`new SoundCryEffect(tier?)`)
pub fn sound_cry_effect(_sim: &mut Simulation, tier: Option<EffectEnum>) -> Rc<dyn Effect> {
    let synergy_tier = match tier {
        Some(t) => synergy_tier_index(Synergy::SOUND, t),
        None => 0.0,
    };
    Rc::new(SoundCryEffect { origin: tier, synergy_tier })
}

impl Effect for SoundCryEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnAbilityCast
    }
    fn class_name(&self) -> &'static str {
        "SoundCryEffect"
    }
    fn origin(&self) -> Option<Origin> {
        self.origin.map(Origin::Effect)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of synergies.ts:SoundCryEffect.apply
    fn on_ability_cast(&self, sim: &mut Simulation, pokemon: Eid, _target: Option<Eid>, _crit: bool) {
        let attack_buff = config_at("synergies", "SOUND_ATK_BUFF_PER_SYNERGY_TIER", self.synergy_tier);
        let speed_buff = config_at("synergies", "SOUND_SPEED_BUFF_PER_SYNERGY_TIER", self.synergy_tier);
        let pp_gain = config_at("synergies", "SOUND_PP_GAIN_PER_SYNERGY_TIER", self.synergy_tier);
        let chimecho = pokemon.adjacent_cells(sim).into_iter().filter_map(|c| c.value).find(|e| sim[*e].passive == Passive::CHIMECHO && sim[*e].team == sim[pokemon].team);
        if let Some(c) = chimecho {
            c.add_pp(sim, 3.0, pokemon, 0.0, false);
        }
        let scale = if sim[pokemon].passive == Passive::MEGA_LAUNCHER { 3.0 } else { 1.0 };
        for ally in sim.board.cells.clone().into_iter().flatten() {
            if sim[ally].team == sim[pokemon].team {
                if sim[ally].passive == Passive::COMATOSE && sim[ally].status.sleep {
                    ally.add_ability_power(sim, 5.0, pokemon, 0.0, false, false);
                } else {
                    sim[ally].status.sleep_cooldown = 0.0;
                }
                ally.add_attack(sim, attack_buff * scale, pokemon, 0.0, false, false);
                ally.add_speed(sim, speed_buff * scale, pokemon, 0.0, false, false);
                ally.add_pp(sim, pp_gain * scale, pokemon, 0.0, false);
                sim[ally].count.sound_cry_count += scale;
            }
        }
    }
}

// ---- shared instances (module constants upstream -> per-simulation singletons)

// port of synergies.ts:electricTripleAttackEffect (shared OnAttackEffect)
pub fn electric_triple_attack_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("synergies:electricTripleAttackEffect", || {
        OnAttackEffect::new(None, |sim, args| {
            if args.is_triple_attack {
                return; // ignore the effect of the 2nd and 3d attacks of triple attacks
            }
            let (pokemon, target) = (args.pokemon, args.target);
            let mut should_trigger_triple_attack = false;
            let mut is_supercharged = false;
            let attack_count = sim[pokemon].count.attack_count;
            if sim[pokemon].effects.has(EffectEnum::RISING_VOLTAGE) {
                should_trigger_triple_attack = attack_count % effect_cfg("RISING_VOLTAGE", "attackInterval") == 0.0;
            } else if sim[pokemon].effects.has(EffectEnum::POWER_SURGE) {
                should_trigger_triple_attack = attack_count % effect_cfg("POWER_SURGE", "attackInterval") == 0.0;
            } else if sim[pokemon].effects.has(EffectEnum::SUPERCHARGED) {
                should_trigger_triple_attack = attack_count % effect_cfg("POWER_SURGE", "attackInterval") == 0.0;
                is_supercharged = true;
            }
            if should_trigger_triple_attack {
                sim[pokemon].count.triple_attack_count += 1.0;
                if sim[pokemon].name == Pkm::MORPEKO {
                    if let Some(t) = target {
                        status::trigger_paralysis(sim, t, 2000.0, Some(pokemon), false);
                    }
                }
                if sim[pokemon].name == Pkm::MORPEKO_HANGRY {
                    if let Some(t) = target {
                        status::trigger_wound(sim, t, 4000.0, Some(pokemon));
                    }
                }
                if sim[pokemon].effects.has(EffectEnum::RAINBOW_BEAN_ELECTRIC) {
                    pokemon.add_speed(sim, 5.0, pokemon, 0.0, false, false);
                }
                let team = sim[pokemon].team;
                let has_drum_partner = sim.board.cells.iter().flatten().any(|e| {
                    sim[*e].team == team && sim[*e].passive != Passive::DRUMMER && sim[*e].passive != Passive::INANIMATE
                });
                if sim[pokemon].passive == Passive::DRUMMER && has_drum_partner {
                    crate::effects::passives::drum_beat(sim, pokemon);
                    crate::effects::passives::drum_beat(sim, pokemon);
                } else {
                    pokemon_state::attack(sim, pokemon, target, true);
                    pokemon_state::attack(sim, pokemon, target, true);
                }
                if is_supercharged {
                    if let Some(t) = target {
                        t.add_pp(sim, -effect_cfg("SUPERCHARGED", "ppBurn"), pokemon, 0.0, false);
                        sim[t].count.mana_burn_count += 1.0;
                        if pokemon.player(sim).is_some() && !pokemon.is_ghost_opponent(sim) {
                            let player = pokemon.player(sim).unwrap();
                            crate::models::player::charge_cell_battery(sim, player, effect_cfg("SUPERCHARGED", "batteryChargePercent"));
                        }
                    }
                }
            }
        })
    })
}

// port of synergies.ts:humanHealEffect (shared OnDamageDealtEffect, origin MEDITATE)
pub fn human_heal_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("synergies:humanHealEffect", || {
        crate::effects::OnDamageDealtEffect::new(Some(Origin::Effect(EffectEnum::MEDITATE)), |sim, args| {
            if args.is_retaliation {
                return; // don't lifesteal on retaliation damage from items
            }
            if args.target == args.pokemon {
                return; // prevent healing from self-inflicted damage (e.g. Flame Orb)
            }
            let pokemon = args.pokemon;
            let e = &sim[pokemon].effects;
            let mut lifesteal = if e.has(EffectEnum::MEDITATE) {
                effect_cfg("MEDITATE", "lifestealPercent") / 100.0
            } else if e.has(EffectEnum::FOCUS_ENERGY) {
                effect_cfg("FOCUS_ENERGY", "lifestealPercent") / 100.0
            } else if e.has(EffectEnum::CALM_MIND) {
                effect_cfg("CALM_MIND", "lifestealPercent") / 100.0
            } else {
                0.0
            };
            if e.has(EffectEnum::RAINBOW_BEAN_HUMAN) {
                lifesteal += 0.05;
            }
            pokemon.handle_heal(sim, js::ceil(lifesteal * args.damage), pokemon, 0.0, false);
        })
    })
}
/// `humanHealEffect.apply({ pokemon, target, damage, isRetaliation })` called directly by the core
pub fn human_heal_effect_apply(sim: &mut Simulation, pokemon: Eid, target: Eid, damage: f64, is_retaliation: bool) {
    let e = human_heal_effect(sim);
    e.on_damage_dealt(sim, &crate::effects::OnDamageDealtArgs { pokemon, target, damage, attack_type: None, is_retaliation });
}

// port of synergies.ts:normalShieldEffect (shared OnSimulationStartEffect)
pub fn normal_shield_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("synergies:normalShieldEffect", || {
        OnSimulationStartEffect::new(None, |sim, args: &OnSimulationStartArgs| {
            let entity = args.entity;
            let mut shield_bonus = 0.0;
            if sim[entity].effects.has(EffectEnum::STAMINA) {
                shield_bonus = effect_cfg("STAMINA", "shield");
            }
            if sim[entity].effects.has(EffectEnum::STRENGTH) {
                shield_bonus += effect_cfg("STRENGTH", "shield");
            }
            if sim[entity].effects.has(EffectEnum::ENDURE) {
                shield_bonus += effect_cfg("ENDURE", "shield");
            }
            if sim[entity].effects.has(EffectEnum::PURE_POWER) {
                shield_bonus += effect_cfg("PURE_POWER", "shield");
                if sim[entity].items.values().iter().any(|i| SCARVES.contains(i)) {
                    // All Silk Scarf-made item holders gain 30% base Attack and 30 Ability Power.
                    let base_attack_bonus_percent = effect_cfg("PURE_POWER", "baseAttackBonusPercent");
                    let ability_power = effect_cfg("PURE_POWER", "abilityPower");
                    let v = js::round((base_attack_bonus_percent / 100.0) * sim[entity].base_atk);
                    entity.add_attack(sim, v, entity, 0.0, false, false);
                    entity.add_ability_power(sim, ability_power, entity, 0.0, false, false);
                }
            }
            if shield_bonus >= 0.0 {
                entity.add_shield(sim, shield_bonus, entity, 0.0, false);
                let cells = sim.board.get_adjacent_cells(sim[entity].position_x, sim[entity].position_y, false);
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[entity].team == sim[v].team {
                            v.add_shield(sim, shield_bonus, entity, 0.0, false);
                        }
                    }
                }
            }
        })
    })
}

/// `FlowerMonByPot[pot]`
pub(crate) fn flower_mon_by_pot(pot: FlowerPot) -> &'static [Pkm] {
    match pot {
        FlowerPot::PINK => &[Pkm::HOPPIP, Pkm::SKIPLOOM, Pkm::JUMPLUFF],
        FlowerPot::YELLOW => &[Pkm::BELLSPROUT, Pkm::WEEPINBELL, Pkm::VICTREEBEL],
        FlowerPot::WHITE => &[Pkm::CHIKORITA, Pkm::BAYLEEF, Pkm::MEGANIUM],
        FlowerPot::BLUE => &[Pkm::ODDISH, Pkm::GLOOM, Pkm::VILEPLUME],
        FlowerPot::ORANGE => &[Pkm::BELLOSSOM],
    }
}

// port of flower-pots.ts:getFlowerPotsUnlocked
pub fn get_flower_pots_unlocked(sim: &mut Simulation, player: usize) -> Vec<FlowerPot> {
    let has_all_evolutions = sim.players[player].flower_pots.iter().all(|pot| sim.pokemons[pot.0 as usize].evolution == Pkm::DEFAULT);
    if has_all_evolutions {
        let t = &mut sim.players[player].titles;
        if !t.iter().any(|x| x == "BLOSSOMED") {
            t.push("BLOSSOMED".to_string());
        }
    }
    let fx = &sim.players[player].effects;
    use FlowerPot::*;
    sim.players[player]
        .flower_pots_spawn_order
        .iter()
        .copied()
        .filter(|pot| {
            if fx.has(EffectEnum::COTTONWEED) {
                return *pot == PINK;
            }
            if fx.has(EffectEnum::FLYCATCHER) {
                return [PINK, YELLOW].contains(pot);
            }
            if fx.has(EffectEnum::FRAGRANT) {
                return [PINK, YELLOW, WHITE].contains(pot);
            }
            if fx.has(EffectEnum::FLOWER_POWER) {
                return [PINK, YELLOW, WHITE, BLUE].contains(pot) || (has_all_evolutions && *pot == ORANGE);
            }
            false
        })
        .collect()
}

// port of synergies.ts:onFlowerMonDeath (shared OnDeathEffect)
pub fn on_flower_mon_death(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("synergies:onFlowerMonDeath", || {
        OnDeathEffect::new(None, |sim, args: &OnDeathArgs| {
            let pokemon = args.pokemon;
            let Some(player) = pokemon.player(sim) else { return };
            if !pokemon.is_ghost_opponent(sim) {
                let stars = sim[pokemon].stars;
                crate::core::room_hooks::with_hooks(sim, (), |hooks, sim| hooks.collect_mulch(sim, player, stars));
            }

            let pots_available = get_flower_pots_unlocked(sim, player);
            let next_pot: Option<FlowerPot>;
            if sim[pokemon].team == Team::RED_TEAM {
                next_pot = pots_available.get(sim.red_flower_spawn as usize).copied();
                sim.red_flower_spawn += 1.0;
            } else {
                next_pot = pots_available.get(sim.blue_flower_spawn as usize).copied();
                sim.blue_flower_spawn += 1.0;
            }

            if let Some(next_pot) = next_pot {
                let spawn_spot = board::get_farthest_target_coordinate_available_place(sim, pokemon, true);
                if let Some(spot) = spawn_spot {
                    let mons = flower_mon_by_pot(next_pot);
                    let flower_to_spawn = sim.players[player].flower_pots.iter().copied().find(|p| mons.contains(&sim.pokemons[p.0 as usize].name));
                    let Some(flower_to_spawn) = flower_to_spawn else {
                        return; // console.error("No flower found to spawn for pot ", nextPot)
                    };
                    let team = sim[pokemon].team;
                    let entity = sim.add_pokemon(flower_to_spawn, spot.x, spot.y, team, true, false);
                    sim[entity].action = "BLOSSOM";
                    sim[entity].cooldown = 1000.0;
                    let name = sim.pokemons[flower_to_spawn.0 as usize].name.as_str().to_string();
                    let played = &mut sim.players[player].pokemons_played;
                    if !played.contains(&name) {
                        played.push(name);
                    }
                }
            }
        })
    })
}

// port of synergies.ts:pounceWandEffect (shared OnAttackReceivedEffect)
pub fn pounce_wand_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("synergies:pounceWandEffect", || {
        OnAttackReceivedEffect::new(None, |sim, args: &OnAttackReceivedArgs| {
            let pokemon = args.pokemon;
            let attacker = args.attacker;
            // proc fairy splash damage
            if sim[pokemon].fairy_splash_cooldown == 0.0 && (args.crit || sim.chance(0.1, Some(pokemon))) {
                let shock_damage_factor = 0.3;
                let shock_damage = js::at_least(1.0, js::round(shock_damage_factor * args.total_damage));
                sim[pokemon].count.fairy_crit_count += 1.0;
                sim[pokemon].fairy_splash_cooldown = 250.0;

                let distance = distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[attacker].position_x, sim[attacker].position_y);
                if distance <= 1 {
                    // melee range
                    let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team && !sim[v].items.has(Item::PROTECTIVE_PADS) {
                                v.handle_damage(sim, shock_damage, AttackType::SPECIAL, Some(pokemon), true, true);
                            }
                        }
                    }
                }
            }
        })
    })
}

// port of synergies.ts:wildBerserkEffect (shared OnDamageReceivedEffect)
pub fn wild_berserk_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("synergies:wildBerserkEffect", || {
        OnDamageReceivedEffect::new(None, |sim, args: &OnDamageReceivedArgs| {
            let pokemon = args.pokemon;
            let hp_threshold_percent = effect_cfg("BERSERK", "hpThresholdPercent");
            let shield = effect_cfg("BERSERK", "shield");
            let duration_seconds = effect_cfg("BERSERK", "durationSeconds");
            let speed = effect_cfg("HUSTLE", "speed");
            let base_attack_bonus_percent = effect_cfg("HUSTLE", "baseAttackBonusPercent");
            if sim[pokemon].hp > 0.0 && sim[pokemon].hp < (hp_threshold_percent / 100.0) * sim[pokemon].max_hp {
                pokemon.add_speed(sim, speed, pokemon, 0.0, false, false);
                let v = js::ceil((base_attack_bonus_percent / 100.0) * sim[pokemon].base_atk);
                pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
                pokemon.add_shield(sim, shield, pokemon, 0.0, false);
                // Remove the effect to avoid multiple triggers
                let me = wild_berserk_effect(sim);
                sim[pokemon].effects_set.delete(&me);
                // Remove after 3 seconds
                sim[pokemon].commands.push(SimulationCommand::delayed(
                    move |sim| {
                        pokemon.add_speed(sim, -speed, pokemon, 0.0, false, false);
                        let v = -js::ceil((base_attack_bonus_percent / 100.0) * sim[pokemon].base_atk);
                        pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
                    },
                    duration_seconds * 1000.0,
                ));
            }
        })
    })
}

// port of synergies.ts:fightingTrainingEffect.apply (OnBenchedDuringFightEffect)
pub fn fighting_training_effect_apply(sim: &mut Simulation, pokemon: Pid, player: usize) {
    let px = sim[pokemon].position_x;
    let pillar = sim.players[player].board.keys().into_iter().find(|p| {
        let q = &sim.pokemons[p.0 as usize];
        [Pkm::PILLAR_WOOD, Pkm::PILLAR_IRON, Pkm::PILLAR_CONCRETE].contains(&q.name) && is_on_bench(q) && q.position_x == px - 1
    });
    if pillar.is_some() || (is_on_bench(&sim[pokemon]) && px == 0) {
        sim[pokemon].action = "Training".to_string();
    }
}

// ---- helper functions

// port of synergies.ts:applyWandEffects
pub fn apply_wand_effects(sim: &mut Simulation, pokemon: Eid, target: Eid, crit: bool) -> DamageResult {
    let mut target = target;
    let wands: Vec<Item> = pokemon.player(sim).map(|p| sim.players[p].items.iter().copied().filter(|i| WANDS.contains(i)).collect()).unwrap_or_default();
    if wands.is_empty() {
        return DamageResult { taken_damage: 0.0, death: false };
    }

    let mut special_damage_factor = 0.0;

    for wand in wands.iter().copied() {
        special_damage_factor += 0.2;
        match wand {
            Item::CONFUSE_WAND => {
                if sim.chance(0.05, Some(pokemon)) {
                    status::trigger_confusion(sim, target, 2000.0, Some(pokemon), false);
                    target.add_special_defense(sim, -3.0, pokemon, 0.0, false, false);
                }
            }
            Item::PETRIFY_WAND => {
                if sim.chance(0.05, Some(pokemon)) {
                    status::trigger_locked(sim, target, 2000.0);
                    target.add_defense(sim, -3.0, pokemon, 0.0, false, false);
                }
            }
            Item::SLOW_WAND => {
                if sim.chance(0.05, Some(pokemon)) {
                    status::trigger_paralysis(sim, target, 2000.0, Some(pokemon), false);
                    target.add_speed(sim, -10.0, pokemon, 0.0, false, false);
                }
            }
            Item::SLUMBER_WAND => {
                if sim.chance(0.05, Some(pokemon)) {
                    status::trigger_sleep(sim, target, 2000.0);
                    target.add_attack(sim, -3.0, pokemon, 0.0, false, false);
                }
            }
            Item::BLAST_WAND => {
                if crit {
                    special_damage_factor += 0.3;
                }
            }
            Item::SPIRIT_WAND => {
                special_damage_factor += sim[pokemon].count.ult * 0.05;
                if sim.chance(0.2, Some(pokemon)) {
                    pokemon.add_pp(sim, 5.0, pokemon, 0.0, false);
                }
            }
            Item::GUIDING_WAND => {
                if sim.chance(0.5, Some(pokemon)) {
                    let team = sim[pokemon].team;
                    let mut lowest = target;
                    for cell in sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, false) {
                        if let Some(current) = cell.value {
                            if sim[current].team != team && sim[current].hp / sim[current].max_hp < sim[lowest].hp / sim[lowest].max_hp {
                                lowest = current;
                            }
                        }
                    }
                    target = lowest;
                }
            }
            Item::SURROUND_WAND => {
                let team = sim[pokemon].team;
                let n = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false).into_iter().filter(|c| c.value.map(|v| sim[v].team != team).unwrap_or(false)).count();
                special_damage_factor += 0.05 * n as f64;
            }
            Item::TWO_EDGED_WAND => {
                special_damage_factor += 0.3;
            }
            _ => {}
        }
    }

    let special_damage = special_damage_factor * sim[pokemon].atk;
    let r = target.handle_special_damage(sim, special_damage, AttackType::SPECIAL, Some(pokemon), false, false);
    let mut taken_damage = r.taken_damage;
    let mut death = r.death;

    // effects based on wands special damage, applied after calculation
    for wand in wands.iter().copied() {
        match wand {
            Item::HP_SWAP_WAND => {
                if sim.chance(0.2, Some(pokemon)) {
                    target.add_max_hp(sim, -js::floor(taken_damage), pokemon, 0.0, false, false);
                    if !sim[target].items.has(Item::TWIST_BAND) {
                        pokemon.add_max_hp(sim, js::floor(taken_damage), pokemon, 0.0, false, false);
                    }
                }
            }
            Item::SURROUND_WAND => {
                if sim.chance(0.1, Some(pokemon)) {
                    let team = sim[pokemon].team;
                    let adjacent_enemies: Vec<Eid> = sim
                        .board
                        .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
                        .into_iter()
                        .filter_map(|c| c.value)
                        .filter(|v| sim[*v].team != team && *v != target)
                        .collect();
                    for enemy in adjacent_enemies {
                        if enemy == target {
                            continue;
                        }
                        let r = enemy.handle_special_damage(sim, special_damage, AttackType::SPECIAL, Some(pokemon), false, false);
                        taken_damage += r.taken_damage;
                        if r.death {
                            death = true;
                        }
                    }
                }
            }
            Item::TWO_EDGED_WAND => {
                if !sim.chance(0.8, Some(pokemon)) && !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
                    // self-inflict the same damage
                    let self_damage = special_damage;
                    pokemon.handle_special_damage(sim, self_damage, AttackType::SPECIAL, Some(pokemon), false, false);
                }
            }
            Item::WARP_WAND => {
                if sim.chance(0.05, Some(pokemon)) && sim[target].hp > 0.0 {
                    let cell = sim.board.get_teleportation_cell(sim[target].position_x, sim[target].position_y, Some(sim[target].team));
                    if let Some(cell) = cell {
                        target.move_to(sim, cell.x, cell.y, true);
                    }
                }
            }
            Item::SWITCHER_WAND => {
                if sim.chance(0.05, Some(pokemon)) && sim[target].hp > 0.0 {
                    let farthest = pokemon_state::get_farthest_target(sim, pokemon, None);
                    if let Some(f) = farthest {
                        let (fx, fy) = (sim[f].position_x, sim[f].position_y);
                        target.move_to(sim, fx, fy, true);
                    }
                }
            }
            Item::WHIRLWIND_WAND => {
                if sim.chance(0.05, Some(pokemon)) {
                    let team = sim[pokemon].team;
                    board::effect_in_line(sim, pokemon, target, |sim, cell| {
                        if let Some(v) = cell.value {
                            if sim[v].team != team {
                                let free = sim.board.get_safe_place_away_from(sim[v].position_x, sim[v].position_y, Some(sim[v].team), Some(2.0));
                                if let Some(free) = free {
                                    v.move_to(sim, free.x, free.y, true);
                                }
                            }
                        }
                    });
                }
            }
            Item::TUNNEL_WAND => {
                if sim.chance(0.05, Some(pokemon)) {
                    let team = sim[pokemon].team;
                    board::effect_in_line(sim, pokemon, target, |sim, cell| {
                        if let Some(v) = cell.value {
                            if sim[v].team != team && v != target {
                                let r = v.handle_special_damage(sim, special_damage, AttackType::SPECIAL, Some(pokemon), false, false);
                                taken_damage += r.taken_damage;
                                if r.death {
                                    death = true;
                                }
                            }
                        }
                    });
                }
            }
            _ => {}
        }
    }

    DamageResult { taken_damage, death }
}

/// `getUnitScore(pokemon)` for a board Pokemon (IPokemon)
fn get_unit_score_pid(sim: &Simulation, p: Pid) -> f64 {
    let p = &sim[p];
    100.0 * p.items.size() as f64 + 10.0 * p.stars + data().rarity_cost.get(&p.rarity).copied().unwrap_or(f64::NAN)
}

// port of synergies.ts:cloneBugs
pub fn clone_bugs(sim: &mut Simulation, board_player: usize, team: Team, player: Option<usize>) {
    let effects = sim.team_effects(team).clone();
    let mut bug_team: Vec<Pid> = vec![];
    for pkm in sim.players[board_player].board.keys() {
        if (crate::models::synergies::has_synergy(&sim[pkm].types, Synergy::BUG) || sim[pkm].dishes.has(Item::RAINBOW_BEAN)) && sim[pkm].position_y != 0 {
            bug_team.push(pkm);
        }
    }
    // stable sort, comparator `getUnitScore(b) - getUnitScore(a)`
    bug_team.sort_by(|a, b| {
        let d = get_unit_score_pid(sim, *b) - get_unit_score_pid(sim, *a);
        if d > 0.0 {
            std::cmp::Ordering::Greater
        } else if d < 0.0 {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        }
    });

    let mut number_of_bugs_to_clone = 0usize;
    if effects.has(EffectEnum::COCOON) {
        number_of_bugs_to_clone = effect_cfg("COCOON", "copies") as usize;
    }
    if effects.has(EffectEnum::INFESTATION) {
        number_of_bugs_to_clone = effect_cfg("INFESTATION", "copies") as usize;
    }
    if effects.has(EffectEnum::HORDE) {
        number_of_bugs_to_clone = effect_cfg("HORDE", "copies") as usize;
    }
    if effects.has(EffectEnum::HEART_OF_THE_SWARM) {
        number_of_bugs_to_clone = effect_cfg("HEART_OF_THE_SWARM", "copies") as usize;
    }
    number_of_bugs_to_clone = number_of_bugs_to_clone.min(bug_team.len());

    for pokemon_cloned in bug_team.iter().copied().take(number_of_bugs_to_clone) {
        let mut number_of_clones = 1;
        let mut clone_pkm = sim[pokemon_cloned].name;
        if sim[pokemon_cloned].passive == Passive::VESPIQUEN {
            number_of_clones = 2;
            clone_pkm = Pkm::COMBEE;
        }
        let _ = player; // createPokemonFromName(name, player): player customs only set shiny/emotion
        for _ in 0..number_of_clones {
            let clone = crate::models::pokemon_factory::create_pokemon_from_name(sim, clone_pkm);
            sim[clone].stacks = sim[pokemon_cloned].stacks;

            let coord = sim.get_closest_free_cell_to_pokemon(pokemon_cloned, team);
            if let Some((x, y)) = coord {
                let clone_entity = sim.add_pokemon(clone, x, y, team, true, false);
                if sim[pokemon_cloned].items.has(Item::SHED_SHELL) {
                    let cloned_id = sim[pokemon_cloned].id.clone();
                    let cloned_entity = sim.team_values(team).into_iter().find(|p| sim[sim[*p].ref_to_board_pokemon].id == cloned_id);
                    if let Some(cloned_entity) = cloned_entity {
                        let v = -0.5 * sim[pokemon_cloned].max_hp;
                        cloned_entity.add_max_hp(sim, v, cloned_entity, 0.0, false, false);
                    }
                    let v = -0.5 * sim[clone].max_hp;
                    clone_entity.add_max_hp(sim, v, clone_entity, 0.0, false, false);
                }
            }
        }
    }
}

/// port of synergies.ts:FossilPowerEffect (BeforeTakingDamageEffect, origin = tier)
pub struct FossilPowerEffect {
    pub origin: EffectEnum,
    pub synergy_tier: f64,
}

// port of synergies.ts:FossilPowerEffect.constructor
pub fn fossil_power_effect(_sim: &mut Simulation, tier: EffectEnum) -> Rc<dyn Effect> {
    Rc::new(FossilPowerEffect { origin: tier, synergy_tier: synergy_tier_index(Synergy::FOSSIL, tier) })
}

impl Effect for FossilPowerEffect {
    fn kind(&self) -> HookKind {
        HookKind::BeforeTakingDamage
    }
    fn class_name(&self) -> &'static str {
        "FossilPowerEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Effect(self.origin))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of synergies.ts:FossilPowerEffect.apply
    fn before_taking_damage(&self, sim: &mut Simulation, args: &BeforeTakingDamageArgs) -> BeforeTakingDamageReturn {
        let pokemon = args.pokemon;
        let mut residual_damage = args.residual_damage;
        let mut taken_damage = args.taken_damage;
        if pokemon.has_synergy_effect(sim, Synergy::FOSSIL)
            && sim[pokemon].hp - residual_damage <= (synergy_cfg("FOSSIL", "activationThresholdPercent") / 100.0) * sim[pokemon].max_hp
        {
            let e = &sim[pokemon].effects;
            let (shield_percent, attack_percent) = if e.has(EffectEnum::FORGOTTEN_POWER) {
                (effect_cfg("FORGOTTEN_POWER", "shieldPercent"), effect_cfg("FORGOTTEN_POWER", "attackPercent"))
            } else if e.has(EffectEnum::ELDER_POWER) {
                (effect_cfg("ELDER_POWER", "shieldPercent"), effect_cfg("ELDER_POWER", "attackPercent"))
            } else {
                (effect_cfg("ANCIENT_POWER", "shieldPercent"), effect_cfg("ANCIENT_POWER", "attackPercent"))
            };
            let shield = js::round(sim[pokemon].base_hp * (shield_percent / 100.0));
            let attack_bonus = attack_percent / 100.0;
            pokemon.add_shield(sim, shield, pokemon, 0.0, false);

            //  When the Fossil Synergy effect is triggered, the received shield takes a maximum initial damage equal to 50% of the shield amount
            let damage_on_shield = js::at_most(0.5 * shield, residual_damage);

            sim[pokemon].shield_damage_taken += damage_on_shield;
            taken_damage += damage_on_shield;
            sim[pokemon].shield -= damage_on_shield;
            residual_damage = 0.0;

            let v = sim[pokemon].base_atk * attack_bonus;
            pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
            pokemon.reset_cooldown(sim, 500.0, None);
            for e in synergy_tiers(Synergy::FOSSIL) {
                sim[pokemon].effects.delete(*e);
            }
            let me = sim[pokemon].effects_set.values().into_iter().find(|x| x.as_any().downcast_ref::<FossilPowerEffect>().map(|f| std::ptr::eq(f, self)).unwrap_or(false));
            if let Some(me) = me {
                sim[pokemon].effects_set.delete(&me);
            }

            return BeforeTakingDamageReturn { new_death: None, new_residual_damage: Some(residual_damage), new_taken_damage: Some(taken_damage) };
        }
        BeforeTakingDamageReturn::default()
    }
}

/// `resurrect()` resets: MonsterKillEffect.hpBoosted/count, FireHitEffect.count,
/// FlyingProtectionEffect.flyingProtection.
pub fn reset_on_resurrect(effect: &Rc<dyn Effect>) {
    if let Some(e) = crate::effects::downcast::<MonsterKillEffect>(effect) {
        e.hp_boosted.set(0.0);
        e.count.set(0.0);
    } else if let Some(e) = crate::effects::downcast::<FireHitEffect>(effect) {
        e.count.set(0.0);
    } else if let Some(e) = crate::effects::downcast::<FlyingProtectionEffect>(effect) {
        e.flying_protection.set(0.0); // prevent flying effects twice
    }
}

/// `effect.flyingProtection = 0` on a FlyingProtectionEffect (Sacred Ash spawns).
pub fn reset_flying_protection(effect: &Rc<dyn Effect>) {
    if let Some(e) = crate::effects::downcast::<FlyingProtectionEffect>(effect) {
        e.flying_protection.set(0.0);
    }
}
