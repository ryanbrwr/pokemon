//! port of models/colyseus-models/status.ts
//!
//! Upstream calls look like `target.status.triggerBurn(3000, target, origin)`: the status object
//! belongs to the entity passed as `pkm`. In Rust these are free functions taking the owning
//! entity first: `status::trigger_burn(sim, target, 3000.0, Some(origin))`.

use crate::core::pokemon_entity::{Caster, Eid, Team};
use crate::core::simulation::Simulation;
use crate::enums::*;
use crate::js::{self, at_least, at_most};
use crate::data::{effect_cfg, status_cfg, weather_cfg};

pub const CC_COOLDOWN: f64 = 1500.0;
pub const FIGHTING_PHASE_DURATION: f64 = 45000.0;

#[derive(Clone, Debug)]
pub struct Status {
    pub burn: bool,
    pub silence: bool,
    pub fatigue: bool,
    pub poison_stacks: f64,
    pub freeze: bool,
    pub protect: bool,
    pub flyaway_dodge: bool,
    pub sleep: bool,
    pub confusion: bool,
    pub wound: bool,
    pub resurrection: bool,
    pub resurrecting: bool,
    pub paralysis: bool,
    pub pokerus: bool,
    pub possessed: bool,
    pub locked: bool,
    pub blinded: bool,
    pub armor_reduction: bool,
    pub safeguard: bool,
    pub charm: bool,
    pub flinch: bool,
    pub electric_field: bool,
    pub psychic_field: bool,
    pub grass_field: bool,
    pub fairy_field: bool,
    pub spike_armor: bool,
    pub magic_bounce: bool,
    pub reflect: bool,
    pub light: bool,
    pub curse: bool,
    pub curse_vulnerability: bool,
    pub curse_weakness: bool,
    pub curse_torment: bool,
    pub curse_fate: bool,
    pub enraged: bool,
    pub skydiving: bool,
    pub tree: bool,
    pub burn_origin: Option<Eid>,
    pub poison_origin: Option<Eid>,
    pub silence_origin: Option<Eid>,
    pub wound_origin: Option<Eid>,
    pub charm_origin: Option<Eid>,
    pub possessed_origin: Option<Eid>,
    pub burn_cooldown: f64,
    pub burn_damage_cooldown: f64,
    pub silence_cooldown: f64,
    pub fatigue_cooldown: f64,
    pub poison_cooldown: f64,
    pub poison_damage_cooldown: f64,
    pub freeze_cooldown: f64,
    pub protect_cooldown: f64,
    pub flyaway_dodge_cooldown: f64,
    pub sleep_cooldown: f64,
    pub confusion_cooldown: f64,
    pub wound_cooldown: f64,
    pub paralysis_cooldown: f64,
    pub armor_reduction_cooldown: f64,
    pub safeguard_cooldown: f64,
    pub charm_cooldown: f64,
    pub flinch_cooldown: f64,
    pub enrage_cooldown: f64,
    pub spike_armor_cooldown: f64,
    pub magic_bounce_cooldown: f64,
    pub reflect_cooldown: f64,
    pub resurrecting_cooldown: f64,
    pub curse_cooldown: f64,
    pub pokerus_cooldown: f64,
    pub possessed_cooldown: f64,
    pub locked_cooldown: f64,
    pub blind_cooldown: f64,
    pub enrage_delay: f64,
    pub cc_cooldown: f64,
    pub untargettable: bool,
}

impl Status {
    // port of status.ts:constructor
    pub fn new(room_time: f64) -> Status {
        let elapsed_time = FIGHTING_PHASE_DURATION - room_time;
        Status {
            burn: false,
            silence: false,
            fatigue: false,
            poison_stacks: 0.0,
            freeze: false,
            protect: false,
            flyaway_dodge: false,
            sleep: false,
            confusion: false,
            wound: false,
            resurrection: false,
            resurrecting: false,
            paralysis: false,
            pokerus: false,
            possessed: false,
            locked: false,
            blinded: false,
            armor_reduction: false,
            safeguard: false,
            charm: false,
            flinch: false,
            electric_field: false,
            psychic_field: false,
            grass_field: false,
            fairy_field: false,
            spike_armor: false,
            magic_bounce: false,
            reflect: false,
            light: false,
            curse: false,
            curse_vulnerability: false,
            curse_weakness: false,
            curse_torment: false,
            curse_fate: false,
            enraged: false,
            skydiving: false,
            tree: false,
            burn_origin: None,
            poison_origin: None,
            silence_origin: None,
            wound_origin: None,
            charm_origin: None,
            possessed_origin: None,
            burn_cooldown: 0.0,
            burn_damage_cooldown: status_cfg("BURN", "intervalSeconds") * 1000.0,
            silence_cooldown: 0.0,
            fatigue_cooldown: 0.0,
            poison_cooldown: 0.0,
            poison_damage_cooldown: status_cfg("POISONED", "intervalSeconds") * 1000.0,
            freeze_cooldown: 0.0,
            protect_cooldown: 0.0,
            flyaway_dodge_cooldown: 0.0,
            sleep_cooldown: 0.0,
            confusion_cooldown: 0.0,
            wound_cooldown: 0.0,
            paralysis_cooldown: 0.0,
            armor_reduction_cooldown: 0.0,
            safeguard_cooldown: 0.0,
            charm_cooldown: 0.0,
            flinch_cooldown: 0.0,
            enrage_cooldown: 0.0,
            spike_armor_cooldown: 0.0,
            magic_bounce_cooldown: 0.0,
            reflect_cooldown: 0.0,
            resurrecting_cooldown: 0.0,
            curse_cooldown: 0.0,
            pokerus_cooldown: status_cfg("POKERUS", "intervalSeconds") * 1000.0,
            possessed_cooldown: 0.0,
            locked_cooldown: 0.0,
            blind_cooldown: 0.0,
            enrage_delay: status_cfg("RAGE", "automaticDelaySeconds") * 1000.0 - elapsed_time,
            cc_cooldown: 0.0,
            untargettable: false,
        }
    }

    // port of status.ts:hasNegativeStatus
    pub fn has_negative_status(&self) -> bool {
        self.burn
            || self.silence
            || self.fatigue
            || self.poison_stacks > 0.0
            || self.freeze
            || self.sleep
            || self.confusion
            || self.wound
            || self.paralysis
            || self.charm
            || self.flinch
            || self.armor_reduction
            || self.curse
            || self.locked
            || self.blinded
            || self.possessed
            || self.curse_vulnerability
            || self.curse_weakness
            || self.curse_torment
            || self.curse_fate
    }

    /// The trace's status bit field (same order as oracle.ts STATUS_BITS).
    pub fn trace_bits(&self) -> f64 {
        let flags = [
            self.burn,
            self.silence,
            self.fatigue,
            self.freeze,
            self.protect,
            self.sleep,
            self.confusion,
            self.wound,
            self.resurrection,
            self.resurrecting,
            self.paralysis,
            self.pokerus,
            self.possessed,
            self.locked,
            self.blinded,
            self.armor_reduction,
            self.safeguard,
            self.charm,
            self.flinch,
            self.electric_field,
            self.psychic_field,
            self.grass_field,
            self.fairy_field,
            self.spike_armor,
            self.magic_bounce,
            self.reflect,
            self.light,
            self.curse,
            self.enraged,
            self.skydiving,
            self.tree,
            self.flyaway_dodge,
        ];
        let mut bits = 0u64;
        for (i, f) in flags.iter().enumerate() {
            if *f {
                bits += 1 << i;
            }
        }
        bits as f64
    }
}

fn st(sim: &mut Simulation, e: Eid) -> &mut Status {
    &mut sim[e].status
}

// port of status.ts:clearAllStatus
pub fn clear_all_status(sim: &mut Simulation, entity: Eid) {
    clear_negative_status(sim, entity, None);
    clear_positive_status(sim, entity);
}

// port of status.ts:clearPositiveStatus
pub fn clear_positive_status(sim: &mut Simulation, entity: Eid) {
    let s = st(sim, entity);
    s.cc_cooldown = 0.0;
    s.protect_cooldown = 0.0;
    s.flyaway_dodge = false;
    s.flyaway_dodge_cooldown = 0.0;
    s.safeguard_cooldown = 0.0;
    s.enrage_cooldown = 0.0;
    s.spike_armor_cooldown = 0.0;
    s.magic_bounce_cooldown = 0.0;
    s.reflect_cooldown = 0.0;
    s.pokerus_cooldown = 0.0;
    s.resurrection = false;
    remove_electric_field(sim, entity);
    remove_psychic_field(sim, entity);
    remove_grass_field(sim, entity);
    remove_fairy_field(sim, entity);
}

// port of status.ts:clearNegativeStatus
pub fn clear_negative_status(sim: &mut Simulation, entity: Eid, origin: Option<Eid>) {
    let same_team_origin = origin.map(|o| sim[o].team == sim[entity].team).unwrap_or(false);
    let s = st(sim, entity);
    s.burn_cooldown = 0.0;
    s.silence_cooldown = 0.0;
    s.fatigue_cooldown = 0.0;
    s.poison_cooldown = 0.0;
    s.freeze_cooldown = 0.0;
    s.sleep_cooldown = 0.0;
    s.confusion_cooldown = 0.0;
    s.wound_cooldown = 0.0;
    s.paralysis_cooldown = 0.0;
    s.charm_cooldown = 0.0;
    s.flinch_cooldown = 0.0;
    s.armor_reduction_cooldown = 0.0;
    if s.curse && s.curse_cooldown > 0.0 {
        s.curse_cooldown += status_cfg("CURSE", "cleanseDelayMs"); // do not clear curseCooldown on purpose
    }
    s.curse = false;
    if s.possessed && origin.is_some() && same_team_origin {
        // Posession should not be considered negative status if by being possessed it comes to your team
    } else {
        s.possessed_cooldown = 0.0;
    }
    s.locked_cooldown = 0.0;
    s.blind_cooldown = 0.0;
}

// port of status.ts:transferNegativeStatus
pub fn transfer_negative_status(sim: &mut Simulation, from: Eid, to: Eid) {
    let s = sim[from].status.clone();
    if s.burn {
        trigger_burn(sim, to, s.burn_cooldown, Some(from));
    }
    if s.silence {
        trigger_silence(sim, to, s.silence_cooldown, Some(from));
    }
    if s.fatigue {
        trigger_fatigue(sim, to, s.fatigue_cooldown, Some(from), false);
    }
    if s.poison_stacks > 0.0 {
        trigger_poison(sim, to, s.poison_cooldown, Some(from));
    }
    if s.freeze {
        trigger_freeze(sim, to, s.freeze_cooldown, Some(from));
    }
    if s.sleep {
        trigger_sleep(sim, to, s.sleep_cooldown);
    }
    if s.confusion {
        trigger_confusion(sim, to, s.confusion_cooldown, Some(from), false);
    }
    if s.wound {
        trigger_wound(sim, to, s.wound_cooldown, Some(from));
    }
    if s.paralysis {
        trigger_paralysis(sim, to, s.paralysis_cooldown, Some(from), false);
    }
    if s.charm {
        trigger_charm(sim, to, s.charm_cooldown, Some(from), false);
    }
    if s.flinch {
        trigger_flinch(sim, to, s.flinch_cooldown, Some(from));
    }
    if s.armor_reduction {
        trigger_armor_reduction(sim, to, s.armor_reduction_cooldown);
    }
    if s.curse {
        trigger_curse(sim, to, s.curse_cooldown);
    }
    if s.locked {
        trigger_locked(sim, to, s.locked_cooldown);
    }
    if s.blinded {
        trigger_blinded(sim, to, s.blind_cooldown, Some(from), false);
    }
    if s.possessed {
        trigger_possessed(sim, to, s.possessed_cooldown, from);
    }
}

// port of status.ts:updateAllStatus
pub fn update_all_status(sim: &mut Simulation, dt: f64, pokemon: Eid) {
    let immune = |sim: &Simulation| sim[pokemon].effects.has(EffectEnum::IMMUNITY_BOARD_EFFECTS);
    if sim[pokemon].effects.has(EffectEnum::POISON_GAS) && sim[pokemon].status.poison_stacks == 0.0 && !immune(sim) && !pokemon.has_synergy(sim, Synergy::POISON) {
        let duration = effect_cfg("POISON_GAS", "durationSeconds") * 1000.0;
        trigger_poison(sim, pokemon, duration, None);
    }
    if sim[pokemon].effects.has(EffectEnum::SMOKE) && !sim[pokemon].status.blinded && !immune(sim) {
        let duration = effect_cfg("SMOKE", "durationSeconds") * 1000.0;
        trigger_blinded(sim, pokemon, duration, None, false);
    }
    if sim[pokemon].effects.has(EffectEnum::STICKY_WEB) && !sim[pokemon].status.paralysis && !immune(sim) {
        let duration = effect_cfg("STICKY_WEB", "durationSeconds") * 1000.0;
        trigger_paralysis(sim, pokemon, duration, None, false);
    }
    if sim[pokemon].effects.has(EffectEnum::COTTON_BALL) && !sim[pokemon].status.sleep && !immune(sim) {
        let duration = effect_cfg("COTTON_BALL", "durationSeconds") * 1000.0;
        trigger_sleep(sim, pokemon, duration);
        sim[pokemon].effects.delete(EffectEnum::COTTON_BALL);
    }
    if sim[pokemon].status.safeguard {
        update_safeguard(sim, pokemon, dt);
    }
    if sim[pokemon].status.burn {
        update_burn(sim, dt, pokemon);
    }
    if sim[pokemon].status.poison_stacks > 0.0 {
        update_poison(sim, dt, pokemon);
    }
    if sim[pokemon].status.sleep {
        update_sleep(sim, dt, pokemon);
    }
    if sim[pokemon].status.silence {
        update_silence(sim, pokemon, dt);
    }
    if sim[pokemon].status.fatigue {
        update_fatigue(sim, pokemon, dt);
    }
    if sim[pokemon].status.protect {
        update_protect(sim, pokemon, dt);
    }

    if sim[pokemon].status.flyaway_dodge {
        update_flyaway_dodge(sim, pokemon, dt);
    }
    if sim[pokemon].status.freeze {
        update_freeze(sim, pokemon, dt);
    }
    if sim[pokemon].status.confusion {
        update_confusion(sim, dt, pokemon);
    }
    if sim[pokemon].status.wound {
        update_wound(sim, pokemon, dt);
    }
    if sim[pokemon].status.paralysis {
        update_paralysis(sim, dt, pokemon);
    }
    if sim[pokemon].status.locked {
        update_locked(sim, dt, pokemon);
    }
    if sim[pokemon].status.possessed {
        update_possessed(sim, dt, pokemon);
    }
    if sim[pokemon].status.blinded {
        update_blinded(sim, pokemon, dt);
    }
    if sim[pokemon].status.pokerus {
        update_pokerus(sim, dt, pokemon);
    }
    if sim[pokemon].status.armor_reduction {
        update_armor_reduction(sim, pokemon, dt);
    }
    if sim[pokemon].status.charm {
        update_charm(sim, dt, pokemon);
    }
    if sim[pokemon].status.flinch {
        update_flinch(sim, pokemon, dt);
    }
    if sim[pokemon].status.spike_armor {
        update_spike_armor(sim, pokemon, dt);
    }
    if sim[pokemon].status.magic_bounce {
        update_magic_bounce(sim, pokemon, dt);
    }
    if sim[pokemon].status.reflect {
        update_reflect(sim, pokemon, dt);
    }
    if sim[pokemon].status.resurrecting {
        update_resurrecting(sim, dt, pokemon);
    }
    if sim[pokemon].status.curse {
        update_curse(sim, dt, pokemon);
    }
    update_rage(sim, dt, pokemon);
    if sim[pokemon].status.cc_cooldown > 0.0 {
        let s = st(sim, pokemon);
        s.cc_cooldown = at_least(0.0, s.cc_cooldown - dt);
    }
    if sim[pokemon].status.curse_vulnerability && !sim[pokemon].status.flinch {
        trigger_flinch(sim, pokemon, 30000.0, None);
    }
    if sim[pokemon].status.curse_weakness && !sim[pokemon].status.paralysis {
        trigger_paralysis(sim, pokemon, 30000.0, None, false);
    }
    if sim[pokemon].status.curse_torment && !sim[pokemon].status.fatigue {
        trigger_fatigue(sim, pokemon, 30000.0, None, false);
    }
    if sim[pokemon].status.curse_fate && !sim[pokemon].status.curse {
        trigger_curse(sim, pokemon, 8100.0); // +100 ms to trigger just after tidal wave
    }
}

// port of status.ts:triggerArmorReduction
pub fn trigger_armor_reduction(sim: &mut Simulation, pkm: Eid, duration: f64) {
    if !sim[pkm].status.safeguard {
        sim[pkm].status.armor_reduction = true;
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, pkm);
        if duration > s.armor_reduction_cooldown {
            s.armor_reduction_cooldown = js::round(duration);
        }
    }
}

// port of status.ts:updateArmorReduction
pub fn update_armor_reduction(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.armor_reduction_cooldown - dt <= 0.0 {
        s.armor_reduction = false;
    } else {
        s.armor_reduction_cooldown -= dt;
    }
}

// port of status.ts:triggerRage
pub fn trigger_rage(sim: &mut Simulation, pokemon: Eid, duration: f64) {
    if !sim[pokemon].status.enraged {
        sim[pokemon].status.enraged = true;
        sim[pokemon].status.protect = false;
        let speed_bonus = status_cfg("RAGE", "speedBonus");
        let reduction_percent = status_cfg("RAGE", "reductionPercent");
        pokemon.add_speed(sim, speed_bonus, pokemon, 0.0, false, false);
        let s = st(sim, pokemon);
        s.enrage_cooldown = duration;
        let duration_factor = 1.0 - reduction_percent / 100.0;
        s.sleep_cooldown = js::floor(s.sleep_cooldown * duration_factor);
        s.freeze_cooldown = js::floor(s.freeze_cooldown * duration_factor);
    } else if duration > sim[pokemon].status.enrage_cooldown {
        sim[pokemon].status.enrage_cooldown = duration;
    }
}

// port of status.ts:updateRage
pub fn update_rage(sim: &mut Simulation, dt: f64, pokemon: Eid) {
    let finished = sim.finished;
    let s = &sim[pokemon].status;
    if !s.enraged && s.enrage_delay - dt <= 0.0 && !finished {
        trigger_rage(sim, pokemon, 0.0);
    } else if s.enraged && s.enrage_cooldown - dt <= 0.0 && s.enrage_delay - dt > 0.0 {
        sim[pokemon].status.enraged = false;
        pokemon.add_speed(sim, -1.0 * status_cfg("RAGE", "speedBonus"), pokemon, 0.0, false, false);
    }
    let s = st(sim, pokemon);
    s.enrage_delay -= dt;
    s.enrage_cooldown -= dt;
}

// port of status.ts:triggerBurn
pub fn trigger_burn(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Option<Eid>) {
    let already_burning = sim[pkm].status.burn;
    if !sim[pkm].effects.has(EffectEnum::IMMUNITY_BURN) && !sim[pkm].status.safeguard && sim[pkm].passive != Passive::WATER_BUBBLE {
        sim[pkm].status.burn = true;
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, pkm);
        if duration > s.burn_cooldown {
            s.burn_cooldown = duration;
            s.burn_origin = origin;
        }
        if sim[pkm].passive == Passive::GUTS && !sim[pkm].effects.has(EffectEnum::GUTS_PASSIVE) {
            sim[pkm].effects.add(EffectEnum::GUTS_PASSIVE);
            pkm.add_attack(sim, 5.0, pkm, 0.0, false, false);
        }
        if sim[pkm].passive == Passive::WELL_BAKED && !already_burning {
            pkm.add_defense(sim, 20.0, pkm, 0.0, false, false);
        }
        if sim[pkm].items.has(Item::MAGMARIZER) && !already_burning {
            pkm.add_speed(sim, 30.0, pkm, 0.0, false, false);
        }
        if sim[pkm].items.has(Item::RAWST_BERRY) {
            pkm.eat_berry(sim, Item::RAWST_BERRY, None, false, 0.0, false);
        }
    }
}

// port of status.ts:updateBurn
pub fn update_burn(sim: &mut Simulation, dt: f64, pkm: Eid) {
    if sim[pkm].status.burn_damage_cooldown - dt <= 0.0 {
        let max_hp_damage_percent = status_cfg("BURN", "maxHpDamagePercent");
        let interval_seconds = status_cfg("BURN", "intervalSeconds");
        let mut burn_damage = sim[pkm].max_hp * (max_hp_damage_percent / 100.0);
        let mut burn_damage_resistance = 0.0;
        if sim.weather == Weather::DROUGHT {
            burn_damage *= 1.0 + weather_cfg("DROUGHT", "burnDamageBonusPercent") / 100.0;
            let nb_heat_rocks = pkm.player_item_count(sim, Item::HEAT_ROCK);
            if nb_heat_rocks > 0.0 {
                burn_damage_resistance += 0.2 * nb_heat_rocks;
            }
        } else if sim.weather == Weather::RAIN {
            burn_damage_resistance += weather_cfg("RAIN", "damageReductionPercent") / 100.0;
        }
        if sim[pkm].items.has(Item::ASSAULT_VEST) {
            burn_damage_resistance += 0.5;
        }
        if pkm.has_synergy(sim, Synergy::FIRE) {
            burn_damage_resistance += 0.5;
        }
        let e = &sim[pkm].effects;
        if e.has(EffectEnum::SWIFT_SWIM) {
            burn_damage_resistance += effect_cfg("SWIFT_SWIM", "statusReductionPercent") / 100.0;
        } else if e.has(EffectEnum::HYDRATION) {
            burn_damage_resistance += effect_cfg("HYDRATION", "statusReductionPercent") / 100.0;
        } else if e.has(EffectEnum::WATER_VEIL) || e.has(EffectEnum::SURGE_SURFER) {
            burn_damage_resistance += effect_cfg("WATER_VEIL", "statusReductionPercent") / 100.0;
        }
        if sim[pkm].passive == Passive::WELL_BAKED || sim[pkm].items.has(Item::MAGMARIZER) {
            burn_damage = 0.0;
        }
        if sim[pkm].items.has(Item::COOKING_POT) {
            pkm.add_speed(sim, 10.0, pkm, 0.0, false, false);
        }
        burn_damage = js::round(burn_damage * (1.0 - at_most(1.0, burn_damage_resistance)));
        if burn_damage > 0.0 {
            let origin = sim[pkm].status.burn_origin;
            let effect = if origin.is_none() && sim[pkm].effects.has(EffectEnum::EMBER) { Some(EffectEnum::EMBER) } else { None };
            crate::core::pokemon_state::handle_damage_effect(sim, pkm, burn_damage, AttackType::TRUE, origin, effect, true, false);
        }
        sim[pkm].status.burn_damage_cooldown = interval_seconds * 1000.0;
    } else {
        sim[pkm].status.burn_damage_cooldown -= dt;
    }

    if sim[pkm].status.burn_cooldown - dt <= 0.0 {
        heal_burn(sim, pkm);
    } else {
        sim[pkm].status.burn_cooldown -= dt;
    }
}

// port of status.ts:healBurn
pub fn heal_burn(sim: &mut Simulation, pkm: Eid) {
    if !sim[pkm].status.burn {
        return;
    }
    let s = st(sim, pkm);
    s.burn = false;
    s.burn_origin = None;
    s.burn_damage_cooldown = status_cfg("BURN", "intervalSeconds") * 1000.0;
    if sim[pkm].passive == Passive::GUTS && sim[pkm].status.poison_stacks == 0.0 {
        sim[pkm].effects.delete(EffectEnum::GUTS_PASSIVE);
        pkm.add_attack(sim, -5.0, pkm, 0.0, false, false);
    }
    if sim[pkm].passive == Passive::WELL_BAKED {
        pkm.add_defense(sim, -20.0, pkm, 0.0, false, false);
    }
    if sim[pkm].items.has(Item::MAGMARIZER) {
        pkm.add_speed(sim, -30.0, pkm, 0.0, false, false);
    }
}

// port of status.ts:triggerSilence
pub fn trigger_silence(sim: &mut Simulation, pkm: Eid, mut duration: f64, origin: Option<Eid>) {
    if !sim[pkm].status.safeguard && !sim[pkm].status.tree {
        if sim.weather == Weather::MURKY {
            duration *= 1.0 + weather_cfg("MURKY", "silenceDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, pkm);
        s.silence = true;
        if duration > s.silence_cooldown {
            s.silence_cooldown = duration;
            if origin.is_some() {
                s.silence_origin = origin;
            }
        }
    }
}

// port of status.ts:updateSilence
pub fn update_silence(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.silence_cooldown - dt <= 0.0 {
        s.silence = false;
        s.silence_origin = None;
    } else {
        s.silence_cooldown -= dt;
    }
}

// port of status.ts:triggerFatigue
pub fn trigger_fatigue(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[pkm].status.safeguard {
        let duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, pkm);
        s.fatigue = true;
        if duration > s.fatigue_cooldown {
            s.fatigue_cooldown = js::round(duration);
        }
    }
}

// port of status.ts:updateFatigue
pub fn update_fatigue(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.fatigue_cooldown - dt <= 0.0 {
        s.fatigue = false;
    } else {
        s.fatigue_cooldown -= dt;
    }
}

// port of status.ts:triggerPoison (nbStacks = 1)
pub fn trigger_poison(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Option<Eid>) {
    trigger_poison_on_stacks(sim, pkm, pkm, duration, origin, 1.0);
}

// port of status.ts:triggerPoison
pub fn trigger_poison_stacks(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Option<Eid>, nb_stacks: f64) {
    trigger_poison_on_stacks(sim, pkm, pkm, duration, origin, nb_stacks);
}

// port of status.ts:updatePoison
pub fn update_poison(sim: &mut Simulation, dt: f64, pkm: Eid) {
    if sim[pkm].status.poison_damage_cooldown - dt <= 0.0 {
        let damage_factor = status_cfg("POISONED", "maxHpDamagePercent") / 100.0;
        let stacks = sim[pkm].status.poison_stacks;
        let mut poison_damage = sim[pkm].max_hp * damage_factor * stacks;
        if sim[pkm].passive == Passive::GLISCOR {
            poison_damage = sim[pkm].max_hp * damage_factor * (stacks - 2.0);
        }
        if sim.weather == Weather::RAIN {
            poison_damage *= 1.0 - weather_cfg("RAIN", "damageReductionPercent") / 100.0;
        }
        if sim[pkm].items.has(Item::ASSAULT_VEST) {
            poison_damage *= 0.5;
        }
        if sim[pkm].passive == Passive::TOXIC_BOOST {
            poison_damage *= 0.5;
        }
        let e = &sim[pkm].effects;
        if e.has(EffectEnum::SWIFT_SWIM) {
            poison_damage *= (100.0 - effect_cfg("SWIFT_SWIM", "statusReductionPercent")) / 100.0;
        } else if e.has(EffectEnum::HYDRATION) {
            poison_damage *= (100.0 - effect_cfg("HYDRATION", "statusReductionPercent")) / 100.0;
        } else if e.has(EffectEnum::WATER_VEIL) || e.has(EffectEnum::SURGE_SURFER) {
            poison_damage *= (100.0 - effect_cfg("WATER_VEIL", "statusReductionPercent")) / 100.0;
        }
        poison_damage = js::round(poison_damage);

        if poison_damage < 0.0 {
            pkm.handle_heal(sim, js::round(-poison_damage), pkm, 0.0, false);
        } else if poison_damage > 0.0 {
            let origin = sim[pkm].status.poison_origin;
            let effect = if origin.is_none() {
                if sim[pkm].effects.has(EffectEnum::POISON_GAS) {
                    Some(EffectEnum::POISON_GAS)
                } else if sim[pkm].effects.has(EffectEnum::TOXIC_SPIKES) {
                    Some(EffectEnum::TOXIC_SPIKES)
                } else {
                    None
                }
            } else {
                None
            };
            crate::core::pokemon_state::handle_damage_effect(sim, pkm, at_least(1.0, js::round(poison_damage)), AttackType::TRUE, origin, effect, false, false);
        }

        if sim[pkm].effects.has(EffectEnum::POISON_GAS) && !sim[pkm].effects.has(EffectEnum::IMMUNITY_BOARD_EFFECTS) && !pkm.has_synergy(sim, Synergy::POISON) {
            // reapply poison stack on every poison tick if in poison gas
            let duration = effect_cfg("POISON_GAS", "durationSeconds") * 1000.0;
            trigger_poison(sim, pkm, duration, None);
        }
        sim[pkm].status.poison_damage_cooldown = status_cfg("POISONED", "intervalSeconds") * 1000.0;
    } else {
        sim[pkm].status.poison_damage_cooldown -= dt;
    }

    if sim[pkm].status.poison_cooldown - dt <= 0.0 {
        let s = st(sim, pkm);
        s.poison_stacks = 0.0;
        s.poison_origin = None;
        s.poison_damage_cooldown = status_cfg("POISONED", "intervalSeconds") * 1000.0;
        if sim[pkm].passive == Passive::GUTS && !sim[pkm].status.burn {
            sim[pkm].effects.delete(EffectEnum::GUTS_PASSIVE);
            pkm.add_attack(sim, -5.0, pkm, 0.0, false, false);
        }
        if sim[pkm].passive == Passive::TOXIC_BOOST {
            sim[pkm].effects.delete(EffectEnum::TOXIC_BOOST);
            pkm.add_attack(sim, -10.0, pkm, 0.0, false, false);
        }
    } else {
        sim[pkm].status.poison_cooldown -= dt;
    }
}

// port of status.ts:triggerFreeze
pub fn trigger_freeze(sim: &mut Simulation, pkm: Eid, mut duration: f64, origin: Option<Eid>) {
    let s = &sim[pkm].status;
    if !s.freeze && !s.safeguard && !s.skydiving && !sim[pkm].effects.has(EffectEnum::IMMUNITY_FREEZE) && s.cc_cooldown <= 0.0 {
        if sim.weather == Weather::SNOW {
            duration *= 1.0 + weather_cfg("SNOW", "freezeDurationBonusPercent") / 100.0;
            let nb_icy_rocks = pkm.player_item_count(sim, Item::ICY_ROCK);
            if nb_icy_rocks > 0.0 {
                duration *= 1.0 - 0.2 * nb_icy_rocks;
            }
        } else if sim.weather == Weather::DROUGHT {
            duration *= 1.0 - weather_cfg("DROUGHT", "freezeDurationReductionPercent") / 100.0;
        }
        if sim[pkm].status.enraged {
            duration *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[pkm].status.freeze = true;
        sim[pkm].status.freeze_cooldown = js::round(duration);
        if sim[pkm].items.has(Item::ASPEAR_BERRY) {
            pkm.eat_berry(sim, Item::ASPEAR_BERRY, None, false, 0.0, false);
        }
        if sim[pkm].passive == Passive::EISCUE_NOICE {
            crate::effects::passives::transform_to_ice_face(sim, pkm, false);
        }
        if let Some(o) = origin {
            if sim[o].passive == Passive::EISCUE_NOICE {
                crate::effects::passives::transform_to_ice_face(sim, o, false);
            }
        }
    }
}

// port of status.ts:updateFreeze
pub fn update_freeze(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.freeze_cooldown - dt <= 0.0 {
        s.freeze = false;
        s.cc_cooldown = js::max(s.cc_cooldown, CC_COOLDOWN);
    } else {
        let burn_factor = 1.0 / (1.0 - status_cfg("BURN", "reductionPercent") / 100.0);
        s.freeze_cooldown -= dt * if s.burn { burn_factor } else { 1.0 }; // burn makes freeze wear off faster
    }
}

// port of status.ts:triggerProtect
pub fn trigger_protect(sim: &mut Simulation, pkm: Eid, duration: f64) {
    let s = st(sim, pkm);
    if s.protect && duration > s.protect_cooldown {
        s.protect_cooldown = duration;
    } else if !s.enraged && !s.protect {
        s.protect = true;
        s.protect_cooldown = duration;
    }
}

// port of status.ts:updateProtect
pub fn update_protect(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.protect_cooldown - dt <= 0.0 {
        s.protect = false;
    } else {
        s.protect_cooldown -= dt;
    }
}

// port of status.ts:triggerFlyawayDodge
pub fn trigger_flyaway_dodge(sim: &mut Simulation, pkm: Eid, duration: f64) {
    let s = st(sim, pkm);
    if s.flyaway_dodge && duration > s.flyaway_dodge_cooldown {
        s.flyaway_dodge_cooldown = duration;
    } else if !s.enraged && !s.flyaway_dodge {
        s.flyaway_dodge = true;
        s.flyaway_dodge_cooldown = duration;
    }
}

// port of status.ts:updateFlyawayDodge
pub fn update_flyaway_dodge(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.flyaway_dodge_cooldown - dt <= 0.0 {
        s.flyaway_dodge = false;
    } else {
        s.flyaway_dodge_cooldown -= dt;
    }
}

// port of status.ts:triggerSleep
pub fn trigger_sleep(sim: &mut Simulation, pkm: Eid, mut duration: f64) {
    let s = &sim[pkm].status;
    if !s.sleep && !s.safeguard && !s.skydiving && !sim[pkm].effects.has(EffectEnum::IMMUNITY_SLEEP) && s.cc_cooldown <= 0.0 {
        if sim.weather == Weather::NIGHT {
            duration *= 1.0 + weather_cfg("NIGHT", "sleepDurationBonusPercent") / 100.0;
        } else if sim.weather == Weather::ZENITH {
            duration *= 1.0 - weather_cfg("ZENITH", "sleepDurationReductionPercent") / 100.0;
        }
        if sim[pkm].status.enraged {
            duration *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[pkm].status.sleep = true;
        sim[pkm].status.sleep_cooldown = js::round(duration);
        if sim[pkm].items.has(Item::CHESTO_BERRY) {
            pkm.eat_berry(sim, Item::CHESTO_BERRY, None, false, 0.0, false);
        }
    }
}

// port of status.ts:updateSleep
pub fn update_sleep(sim: &mut Simulation, dt: f64, pkm: Eid) {
    if sim[pkm].passive == Passive::COMATOSE {
        sim[pkm].status.sleep = true;
        sim[pkm].status.sleep_cooldown = 1000.0;
        return;
    }
    if sim[pkm].status.sleep_cooldown - dt <= 0.0 {
        let s = st(sim, pkm);
        s.sleep = false;
        s.cc_cooldown = js::max(s.cc_cooldown, CC_COOLDOWN);
        if sim[pkm].passive == Passive::SLAKING {
            trigger_rage(sim, pkm, 3000.0);
        }
    } else {
        sim[pkm].status.sleep_cooldown -= dt;
    }
}

// port of status.ts:triggerConfusion
pub fn trigger_confusion(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[pkm].status.confusion && !sim[pkm].status.safeguard && !sim[pkm].effects.has(EffectEnum::IMMUNITY_CONFUSION) {
        let mut duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        if sim.weather == Weather::SANDSTORM {
            duration *= 1.0 + weather_cfg("SANDSTORM", "confusionDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[pkm].status.confusion = true;
        sim[pkm].status.confusion_cooldown = js::round(duration);
        if sim[pkm].items.has(Item::PERSIM_BERRY) {
            pkm.eat_berry(sim, Item::PERSIM_BERRY, None, false, 0.0, false);
        }
        if sim[pkm].passive == Passive::PSYDUCK {
            pkm.add_ability_power(sim, 100.0, pkm, 0.0, false, false);
        }
    }
}

// port of status.ts:updateConfusion
pub fn update_confusion(sim: &mut Simulation, dt: f64, pkm: Eid) {
    if sim[pkm].status.confusion_cooldown - dt <= 0.0 {
        sim[pkm].status.confusion = false;
        pkm.set_target(sim, None); // Clear target when confusion ends
    } else {
        sim[pkm].status.confusion_cooldown -= dt;
    }
}

// port of status.ts:triggerCharm
pub fn trigger_charm(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[pkm].status.charm && !sim[pkm].status.safeguard {
        let mut duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        if sim.weather == Weather::MISTY {
            duration *= 1.0 + weather_cfg("MISTY", "charmDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, pkm);
        s.charm = true;
        s.charm_cooldown = duration;
        s.charm_origin = origin;
        pkm.set_target(sim, origin);
    }
}

// port of status.ts:updateCharm
pub fn update_charm(sim: &mut Simulation, dt: f64, pkm: Eid) {
    if sim[pkm].status.charm_cooldown - dt <= 0.0 {
        sim[pkm].status.charm = false;
        sim[pkm].status.charm_origin = None;
        pkm.set_target(sim, None); // force retargeting
    } else {
        sim[pkm].status.charm_cooldown -= dt;
    }
}

// port of status.ts:triggerWound
pub fn trigger_wound(sim: &mut Simulation, pkm: Eid, mut duration: f64, origin: Option<Eid>) {
    if !sim[pkm].status.safeguard {
        sim[pkm].status.wound = true;
        if sim.weather == Weather::BLOODMOON {
            duration *= 1.0 + weather_cfg("BLOODMOON", "woundDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, pkm);
        if duration > s.wound_cooldown {
            s.wound_cooldown = duration;
            if origin.is_some() {
                s.wound_origin = origin;
            }
        }
    }
}

// port of status.ts:updateWound
pub fn update_wound(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.wound_cooldown - dt <= 0.0 {
        s.wound = false;
        s.wound_origin = None;
    } else {
        s.wound_cooldown -= dt;
    }
}

// port of status.ts:triggerParalysis
pub fn trigger_paralysis(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[pkm].status.safeguard && !sim[pkm].effects.has(EffectEnum::IMMUNITY_PARALYSIS) {
        if !sim[pkm].status.paralysis {
            sim[pkm].status.paralysis = true;
        }
        let mut duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        if sim.weather == Weather::STORM {
            duration *= 1.0 + weather_cfg("STORM", "paralysisDurationBonusPercent") / 100.0;
            let nb_electric_quartz = pkm.player_item_count(sim, Item::ELECTRIC_QUARTZ);
            if nb_electric_quartz > 0.0 {
                duration *= 1.0 - 0.2 * nb_electric_quartz;
            }
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, pkm);
        if duration > s.paralysis_cooldown {
            s.paralysis_cooldown = js::round(duration);
        }
        if sim[pkm].items.has(Item::CHERI_BERRY) {
            pkm.eat_berry(sim, Item::CHERI_BERRY, None, false, 0.0, false);
        }
    }
}

// port of status.ts:updateParalysis
pub fn update_paralysis(sim: &mut Simulation, dt: f64, pkm: Eid) {
    if sim[pkm].status.paralysis_cooldown - dt <= 0.0 {
        heal_paralysis(sim, pkm);
    } else {
        sim[pkm].status.paralysis_cooldown -= dt;
    }
}

// port of status.ts:healParalysis
pub fn heal_paralysis(sim: &mut Simulation, pkm: Eid) {
    let s = st(sim, pkm);
    if s.paralysis {
        s.paralysis = false;
        s.paralysis_cooldown = 0.0;
    }
}

// port of status.ts:triggerSafeguard
pub fn trigger_safeguard(sim: &mut Simulation, pokemon: Eid, timer: f64, origin: Option<Eid>) {
    sim[pokemon].status.safeguard = true;
    clear_negative_status(sim, pokemon, origin);
    let s = st(sim, pokemon);
    if timer > s.safeguard_cooldown {
        s.safeguard_cooldown = timer;
    }
}

// port of status.ts:updateSafeguard
pub fn update_safeguard(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.safeguard_cooldown - dt <= 0.0 {
        s.safeguard = false;
    } else {
        s.safeguard_cooldown -= dt;
    }
}

// port of status.ts:triggerFlinch
pub fn trigger_flinch(sim: &mut Simulation, pkm: Eid, duration: f64, _origin: Option<Eid>) {
    if !sim[pkm].status.safeguard {
        sim[pkm].status.flinch = true;
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, pkm);
        if duration > s.flinch_cooldown {
            s.flinch_cooldown = js::round(duration);
        }
    }
}

// port of status.ts:updateFlinch
pub fn update_flinch(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.flinch_cooldown - dt <= 0.0 {
        s.flinch = false;
    } else {
        s.flinch_cooldown -= dt;
    }
}

// port of status.ts:triggerSpikeArmor
pub fn trigger_spike_armor(sim: &mut Simulation, pkm: Eid, timer: f64) {
    let s = st(sim, pkm);
    s.spike_armor = true;
    if timer > s.spike_armor_cooldown {
        s.spike_armor_cooldown = timer;
    }
}

// port of status.ts:updateSpikeArmor
pub fn update_spike_armor(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.spike_armor_cooldown - dt <= 0.0 {
        s.spike_armor = false;
    } else {
        s.spike_armor_cooldown -= dt;
    }
}

// port of status.ts:triggerMagicBounce
pub fn trigger_magic_bounce(sim: &mut Simulation, pkm: Eid, timer: f64) {
    let s = st(sim, pkm);
    s.magic_bounce = true;
    if timer > s.magic_bounce_cooldown {
        s.magic_bounce_cooldown = timer;
    }
}

// port of status.ts:updateMagicBounce
pub fn update_magic_bounce(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.magic_bounce_cooldown - dt <= 0.0 {
        s.magic_bounce = false;
    } else {
        s.magic_bounce_cooldown -= dt;
    }
}

// port of status.ts:triggerReflect
pub fn trigger_reflect(sim: &mut Simulation, pkm: Eid, timer: f64) {
    let s = st(sim, pkm);
    s.reflect = true;
    if timer > s.reflect_cooldown {
        s.reflect_cooldown = timer;
    }
}

// port of status.ts:updateReflect
pub fn update_reflect(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.reflect_cooldown - dt <= 0.0 {
        s.reflect = false;
    } else {
        s.reflect_cooldown -= dt;
    }
}

// port of status.ts:addResurrection
pub fn add_resurrection(sim: &mut Simulation, pokemon: Eid) {
    if sim[pokemon].passive == Passive::INANIMATE {
        return; // Inanimate objects cannot be resurrected
    }
    sim[pokemon].status.resurrection = true;
}

// port of status.ts:triggerResurrection
pub fn trigger_resurrection(sim: &mut Simulation, pokemon: Eid) {
    let s = st(sim, pokemon);
    s.resurrection = false;
    s.resurrecting = true;
    s.resurrecting_cooldown = status_cfg("RESURRECTING", "delayMs");
    s.untargettable = true;
    clear_negative_status(sim, pokemon, None);
}

// port of status.ts:updateResurrecting
pub fn update_resurrecting(sim: &mut Simulation, dt: f64, pokemon: Eid) {
    if sim[pokemon].status.resurrecting_cooldown - dt <= 0.0 {
        sim[pokemon].status.resurrecting = false;
        sim[pokemon].status.untargettable = false;
        pokemon.resurrect(sim);
        pokemon.to_moving_state(sim);
        sim[pokemon].cooldown = 0.0;
    } else {
        sim[pokemon].status.resurrecting_cooldown -= dt;
    }
}

// port of status.ts:triggerCurse
pub fn trigger_curse(sim: &mut Simulation, pokemon: Eid, mut timer: f64) {
    if !sim[pokemon].status.safeguard {
        if sim[pokemon].status.curse {
            sim[pokemon].status.curse_cooldown = 0.0; // apply curse immediately if already cursed
        } else {
            sim[pokemon].status.curse = true;
            if sim[pokemon].status.curse_cooldown > 0.0 {
                // if status has been cleared, take the remaining time
                timer = js::min(sim[pokemon].status.curse_cooldown, timer);
            } else if sim.weather == Weather::MURKY {
                let nb_odd_stones = pokemon.player_item_count(sim, Item::ODD_KEYSTONE);
                timer += nb_odd_stones * 1000.0;
            }
            sim[pokemon].status.curse_cooldown = timer;
        }
    }
}

// port of status.ts:updateCurse
pub fn update_curse(sim: &mut Simulation, dt: f64, pokemon: Eid) {
    sim[pokemon].status.curse_cooldown -= dt;
    if sim[pokemon].status.curse_cooldown <= 0.0 {
        sim[pokemon].status.curse = false;
        crate::core::pokemon_state::handle_damage_effect(sim, pokemon, 9999.0, AttackType::TRUE, None, Some(EffectEnum::CURSE), false, false);
        // room.broadcast(CURSE_EFFECT) dropped (visual)
    }
}

// port of status.ts:triggerPokerus
pub fn trigger_pokerus(sim: &mut Simulation, pokemon: Eid) {
    if sim[pokemon].passive == Passive::INANIMATE {
        return; // Inanimate objects cannot get Pokerus
    }
    if !sim[pokemon].status.pokerus {
        sim[pokemon].status.pokerus = true;
    }
}

// port of status.ts:updatePokerus
pub fn update_pokerus(sim: &mut Simulation, dt: f64, pokemon: Eid) {
    if sim[pokemon].status.pokerus_cooldown - dt <= 0.0 {
        let attack_gain = status_cfg("POKERUS", "attackGain");
        let ability_power_gain = status_cfg("POKERUS", "abilityPowerGain");
        let adjacent_allies = status_cfg("POKERUS", "adjacentAllies");
        let interval_seconds = status_cfg("POKERUS", "intervalSeconds");
        pokemon.add_attack(sim, attack_gain, pokemon, 0.0, false, false);
        pokemon.add_ability_power(sim, ability_power_gain, pokemon, 0.0, false, false);
        let mut infect_count = 0.0;
        let (x, y) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let cells = sim.board.get_adjacent_cells(x, y, false);
        for cell in cells {
            if infect_count < adjacent_allies {
                if let Some(v) = cell.value {
                    if sim[v].team == sim[pokemon].team && !sim[v].status.pokerus {
                        trigger_pokerus(sim, v);
                        infect_count += 1.0;
                    }
                }
            }
        }
        sim[pokemon].status.pokerus_cooldown = interval_seconds * 1000.0;
    } else {
        sim[pokemon].status.pokerus_cooldown -= dt;
    }
}

// port of status.ts:triggerLocked
pub fn trigger_locked(sim: &mut Simulation, pkm: Eid, mut duration: f64) {
    let s = &sim[pkm].status;
    if !s.locked && !s.skydiving && !s.safeguard && !sim[pkm].effects.has(EffectEnum::IMMUNITY_LOCKED) && s.cc_cooldown <= 0.0 {
        if sim[pkm].status.enraged {
            duration *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[pkm].status.locked = true;
        sim[pkm].status.locked_cooldown = js::round(duration);
        let range = status_cfg("LOCKED", "range");
        if sim[pkm].range != range {
            pkm.to_moving_state(sim); // force retargetting if the current range is different
        }
        sim[pkm].range = range;
    }
}

// port of status.ts:updateLocked
pub fn update_locked(sim: &mut Simulation, dt: f64, pokemon: Eid) {
    if sim[pokemon].status.locked_cooldown - dt <= 0.0 {
        sim[pokemon].status.locked = false;
        let mut range = sim[pokemon].base_range;
        if sim[pokemon].items.has(Item::WIDE_LENS) {
            range += crate::data::item_stats(Item::WIDE_LENS).iter().find(|(s, _)| *s == Stat::RANGE).map(|(_, v)| *v).unwrap_or(0.0);
        }
        if pokemon.player_has_item(sim, Item::LONG_WAND) && pokemon.has_synergy(sim, Synergy::FAIRY) && sim[pokemon].base_range > 1.0 {
            range += 1.0;
        }
        sim[pokemon].range = range;
        let s = st(sim, pokemon);
        s.cc_cooldown = js::max(s.cc_cooldown, CC_COOLDOWN);
    } else {
        sim[pokemon].status.locked_cooldown -= dt;
    }
}

// port of status.ts:triggerPossessed
pub fn trigger_possessed(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Eid) {
    if !sim[pkm].status.safeguard {
        let team = sim[pkm].team;
        let members = sim.team_values(team);
        if members.iter().any(|p| *p != pkm && !sim[*p].status.possessed) {
            if !sim[pkm].status.possessed {
                sim[pkm].team = if team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
            }
            sim[pkm].status.possessed = true;
            let duration = apply_status_duration_reductions(sim, duration, pkm);
            pkm.set_target(sim, None); // force retargetting
            origin.set_target(sim, None); // force retargetting
            let s = st(sim, pkm);
            s.possessed_cooldown = js::max(js::round(duration), s.possessed_cooldown);
            s.possessed_origin = Some(origin);
        } else {
            trigger_charm(sim, pkm, duration, Some(origin), false);
        }
    }
}

// port of status.ts:updatePossessed
pub fn update_possessed(sim: &mut Simulation, dt: f64, pkm: Eid) {
    let other_team = if sim[pkm].team == Team::RED_TEAM { Team::BLUE_TEAM } else { Team::RED_TEAM };
    let others = sim.team_values(other_team);
    let possessed_count = others.iter().filter(|p| sim[**p].status.possessed).count();
    let last_alive_are_possessed = possessed_count == others.len();

    sim[pkm].status.possessed_cooldown -= dt;

    if sim[pkm].status.possessed_cooldown <= 0.0 || last_alive_are_possessed {
        sim[pkm].status.possessed = false;
        sim[pkm].team = sim[pkm].base_team;
        let cd = sim[pkm].status.possessed_cooldown;
        if last_alive_are_possessed && cd > 0.0 {
            if let Some(o) = sim[pkm].status.possessed_origin {
                trigger_charm(sim, pkm, cd, Some(o), false);
            }
        }
        pkm.set_target(sim, None); // force retargeting
    }
}

// port of status.ts:triggerBlinded
pub fn trigger_blinded(sim: &mut Simulation, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[pkm].status.blinded && !sim[pkm].status.safeguard {
        let mut duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        if sim[pkm].status.enraged {
            duration *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[pkm].status.blinded = true;
        sim[pkm].status.blind_cooldown = js::round(duration);
    }
}

// port of status.ts:updateBlinded
pub fn update_blinded(sim: &mut Simulation, pkm: Eid, dt: f64) {
    let s = st(sim, pkm);
    if s.blind_cooldown - dt <= 0.0 {
        s.blinded = false;
    } else {
        s.blind_cooldown -= dt;
    }
}

// port of status.ts:applyStatusDurationReductions
pub fn apply_status_duration_reductions(sim: &Simulation, duration: f64, pkm: Eid) -> f64 {
    let mut reduction_percentage = 0.0;
    let e = &sim[pkm].effects;
    if e.has(EffectEnum::SWIFT_SWIM) {
        reduction_percentage += effect_cfg("SWIFT_SWIM", "statusReductionPercent");
    } else if e.has(EffectEnum::HYDRATION) {
        reduction_percentage += effect_cfg("HYDRATION", "statusReductionPercent");
    } else if e.has(EffectEnum::WATER_VEIL) || e.has(EffectEnum::SURGE_SURFER) {
        reduction_percentage += effect_cfg("WATER_VEIL", "statusReductionPercent");
    }
    if e.has(EffectEnum::RAINBOW_BEAN_AQUATIC) {
        reduction_percentage += effect_cfg("RAINBOW_BEAN_AQUATIC", "statusReductionPercent");
    }
    let nb_odd_stones = if sim.weather == Weather::MURKY { pkm.player_item_count(sim, Item::ODD_KEYSTONE) } else { 0.0 };
    if nb_odd_stones > 0.0 {
        reduction_percentage += 10.0 * nb_odd_stones;
    }
    js::round(duration * (1.0 - at_most(1.0, reduction_percentage / 100.0)))
}

// port of status.ts:addPsychicField
pub fn add_psychic_field(sim: &mut Simulation, entity: Eid) {
    if sim[entity].status.psychic_field {
        return;
    }
    sim[entity].status.psychic_field = true;
    if sim[entity].passive == Passive::SURGE_SURFER {
        entity.add_speed(sim, 30.0, entity, 0.0, false, false);
    }
}

// port of status.ts:removePsychicField
pub fn remove_psychic_field(sim: &mut Simulation, entity: Eid) {
    if !sim[entity].status.psychic_field {
        return;
    }
    sim[entity].status.psychic_field = false;
    if sim[entity].passive == Passive::SURGE_SURFER {
        entity.add_speed(sim, -30.0, entity, 0.0, false, false);
    }
}

// port of status.ts:addElectricField
pub fn add_electric_field(sim: &mut Simulation, entity: Eid) {
    if sim[entity].status.electric_field {
        return;
    }
    sim[entity].status.electric_field = true;
    if sim[entity].passive == Passive::SURGE_SURFER {
        entity.add_speed(sim, 30.0, entity, 0.0, false, false);
    }
}

// port of status.ts:removeElectricField
pub fn remove_electric_field(sim: &mut Simulation, entity: Eid) {
    if !sim[entity].status.electric_field {
        return;
    }
    sim[entity].status.electric_field = false;
    if sim[entity].passive == Passive::SURGE_SURFER {
        entity.add_speed(sim, -30.0, entity, 0.0, false, false);
    }
}

// port of status.ts:addFairyField
pub fn add_fairy_field(sim: &mut Simulation, entity: Eid) {
    sim[entity].status.fairy_field = true;
}

// port of status.ts:removeFairyField
pub fn remove_fairy_field(sim: &mut Simulation, entity: Eid) {
    sim[entity].status.fairy_field = false;
}

// port of status.ts:addGrassField
pub fn add_grass_field(sim: &mut Simulation, entity: Eid) {
    sim[entity].status.grass_field = true;
}

// port of status.ts:removeGrassField
pub fn remove_grass_field(sim: &mut Simulation, entity: Eid) {
    sim[entity].status.grass_field = false;
}

#[allow(dead_code)]
fn _caster_unused(_: Caster) {}

// ---------------------------------------------------------------------------------------------
// `(owner, pkm)` variants: upstream sometimes calls a trigger on one entity's Status but passes a
// different `pkm` (e.g. `target.status.triggerFlinch(3000, pokemon)`). `owner` is the entity whose
// Status (`this`) is mutated; `pkm` is the TS `pkm` parameter (effects, items, passive, player and
// stat changes are read from / applied to it). With `owner == pkm` these equal the functions above.

// port of status.ts:triggerArmorReduction (this = owner.status)
pub fn trigger_armor_reduction_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64) {
    if !sim[owner].status.safeguard {
        sim[owner].status.armor_reduction = true;
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        if duration > s.armor_reduction_cooldown {
            s.armor_reduction_cooldown = js::round(duration);
        }
    }
}

// port of status.ts:triggerBurn (this = owner.status)
pub fn trigger_burn_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64, origin: Option<Eid>) {
    let already_burning = sim[owner].status.burn;
    if !sim[pkm].effects.has(EffectEnum::IMMUNITY_BURN) && !sim[owner].status.safeguard && sim[pkm].passive != Passive::WATER_BUBBLE {
        sim[owner].status.burn = true;
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        if duration > s.burn_cooldown {
            s.burn_cooldown = duration;
            s.burn_origin = origin;
        }
        if sim[pkm].passive == Passive::GUTS && !sim[pkm].effects.has(EffectEnum::GUTS_PASSIVE) {
            sim[pkm].effects.add(EffectEnum::GUTS_PASSIVE);
            pkm.add_attack(sim, 5.0, pkm, 0.0, false, false);
        }
        if sim[pkm].passive == Passive::WELL_BAKED && !already_burning {
            pkm.add_defense(sim, 20.0, pkm, 0.0, false, false);
        }
        if sim[pkm].items.has(Item::MAGMARIZER) && !already_burning {
            pkm.add_speed(sim, 30.0, pkm, 0.0, false, false);
        }
        if sim[pkm].items.has(Item::RAWST_BERRY) {
            pkm.eat_berry(sim, Item::RAWST_BERRY, None, false, 0.0, false);
        }
    }
}

// port of status.ts:triggerSilence (this = owner.status)
pub fn trigger_silence_on(sim: &mut Simulation, owner: Eid, pkm: Eid, mut duration: f64, origin: Option<Eid>) {
    if !sim[owner].status.safeguard && !sim[owner].status.tree {
        if sim.weather == Weather::MURKY {
            duration *= 1.0 + weather_cfg("MURKY", "silenceDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        s.silence = true;
        if duration > s.silence_cooldown {
            s.silence_cooldown = duration;
            if origin.is_some() {
                s.silence_origin = origin;
            }
        }
    }
}

// port of status.ts:triggerFatigue (this = owner.status)
pub fn trigger_fatigue_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[owner].status.safeguard {
        let duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        s.fatigue = true;
        if duration > s.fatigue_cooldown {
            s.fatigue_cooldown = js::round(duration);
        }
    }
}

// port of status.ts:triggerPoison (this = owner.status)
pub fn trigger_poison_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64, origin: Option<Eid>) {
    trigger_poison_on_stacks(sim, owner, pkm, duration, origin, 1.0);
}

// port of status.ts:triggerPoison (this = owner.status)
pub fn trigger_poison_on_stacks(sim: &mut Simulation, owner: Eid, pkm: Eid, mut duration: f64, origin: Option<Eid>, nb_stacks: f64) {
    if !sim[pkm].effects.has(EffectEnum::IMMUNITY_POISON) && !sim[owner].status.safeguard {
        let mut max_stacks = status_cfg("POISONED", "maxStacks");
        sim[owner].status.poison_origin = origin;
        if let Some(o) = origin {
            if sim[o].effects.has(EffectEnum::VENOMOUS) {
                max_stacks += effect_cfg("VENOMOUS", "maxStacksBonus");
            }
            if sim[o].effects.has(EffectEnum::TOXIC) {
                max_stacks = status_cfg("POISONED", "maxStacks") + effect_cfg("TOXIC", "maxStacksBonus");
            }
        }
        let s = st(sim, owner);
        s.poison_stacks = at_most(max_stacks, s.poison_stacks + nb_stacks);
        if sim.weather == Weather::SMOG {
            duration *= 1.0 + weather_cfg("SMOG", "poisonDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        if duration > s.poison_cooldown {
            s.poison_cooldown = duration;
        }
        if sim[pkm].passive == Passive::GUTS && !sim[pkm].effects.has(EffectEnum::GUTS_PASSIVE) {
            sim[pkm].effects.add(EffectEnum::GUTS_PASSIVE);
            pkm.add_attack(sim, 5.0, pkm, 0.0, false, false);
        }
        if sim[pkm].passive == Passive::TOXIC_BOOST && !sim[pkm].effects.has(EffectEnum::TOXIC_BOOST) {
            sim[pkm].effects.add(EffectEnum::TOXIC_BOOST);
            pkm.add_attack(sim, 10.0, pkm, 0.0, false, false);
        }
        if sim[pkm].items.has(Item::PECHA_BERRY) {
            pkm.eat_berry(sim, Item::PECHA_BERRY, None, false, 0.0, false);
        }
    }
}

// port of status.ts:triggerFreeze (this = owner.status; `pkm.status.enraged` reads pkm's status)
pub fn trigger_freeze_on(sim: &mut Simulation, owner: Eid, pkm: Eid, mut duration: f64, origin: Option<Eid>) {
    let s = &sim[owner].status;
    if !s.freeze && !s.safeguard && !s.skydiving && !sim[pkm].effects.has(EffectEnum::IMMUNITY_FREEZE) && s.cc_cooldown <= 0.0 {
        if sim.weather == Weather::SNOW {
            duration *= 1.0 + weather_cfg("SNOW", "freezeDurationBonusPercent") / 100.0;
            let nb = pkm.player_item_count(sim, Item::ICY_ROCK);
            if nb > 0.0 {
                duration *= 1.0 - 0.2 * nb;
            }
        } else if sim.weather == Weather::DROUGHT {
            duration *= 1.0 - weather_cfg("DROUGHT", "freezeDurationReductionPercent") / 100.0;
        }
        if sim[pkm].status.enraged {
            duration *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[owner].status.freeze = true;
        sim[owner].status.freeze_cooldown = js::round(duration);
        if sim[pkm].items.has(Item::ASPEAR_BERRY) {
            pkm.eat_berry(sim, Item::ASPEAR_BERRY, None, false, 0.0, false);
        }
        if sim[pkm].passive == Passive::EISCUE_NOICE {
            crate::effects::passives::transform_to_ice_face(sim, pkm, false);
        }
        if let Some(o) = origin {
            if sim[o].passive == Passive::EISCUE_NOICE {
                crate::effects::passives::transform_to_ice_face(sim, o, false);
            }
        }
    }
}

// port of status.ts:triggerSleep (this = owner.status)
pub fn trigger_sleep_on(sim: &mut Simulation, owner: Eid, pkm: Eid, mut duration: f64) {
    let s = &sim[owner].status;
    if !s.sleep && !s.safeguard && !s.skydiving && !sim[pkm].effects.has(EffectEnum::IMMUNITY_SLEEP) && s.cc_cooldown <= 0.0 {
        if sim.weather == Weather::NIGHT {
            duration *= 1.0 + weather_cfg("NIGHT", "sleepDurationBonusPercent") / 100.0;
        } else if sim.weather == Weather::ZENITH {
            duration *= 1.0 - weather_cfg("ZENITH", "sleepDurationReductionPercent") / 100.0;
        }
        if sim[pkm].status.enraged {
            duration *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[owner].status.sleep = true;
        sim[owner].status.sleep_cooldown = js::round(duration);
        if sim[pkm].items.has(Item::CHESTO_BERRY) {
            pkm.eat_berry(sim, Item::CHESTO_BERRY, None, false, 0.0, false);
        }
    }
}

// port of status.ts:triggerConfusion (this = owner.status)
pub fn trigger_confusion_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[owner].status.confusion && !sim[owner].status.safeguard && !sim[pkm].effects.has(EffectEnum::IMMUNITY_CONFUSION) {
        let mut duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        if sim.weather == Weather::SANDSTORM {
            duration *= 1.0 + weather_cfg("SANDSTORM", "confusionDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[owner].status.confusion = true;
        sim[owner].status.confusion_cooldown = js::round(duration);
        if sim[pkm].items.has(Item::PERSIM_BERRY) {
            pkm.eat_berry(sim, Item::PERSIM_BERRY, None, false, 0.0, false);
        }
        if sim[pkm].passive == Passive::PSYDUCK {
            pkm.add_ability_power(sim, 100.0, pkm, 0.0, false, false);
        }
    }
}

// port of status.ts:triggerCharm (this = owner.status)
pub fn trigger_charm_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[owner].status.charm && !sim[owner].status.safeguard {
        let mut duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        if sim.weather == Weather::MISTY {
            duration *= 1.0 + weather_cfg("MISTY", "charmDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        s.charm = true;
        s.charm_cooldown = duration;
        s.charm_origin = origin;
        pkm.set_target(sim, origin);
    }
}

// port of status.ts:triggerWound (this = owner.status)
pub fn trigger_wound_on(sim: &mut Simulation, owner: Eid, pkm: Eid, mut duration: f64, origin: Option<Eid>) {
    if !sim[owner].status.safeguard {
        sim[owner].status.wound = true;
        if sim.weather == Weather::BLOODMOON {
            duration *= 1.0 + weather_cfg("BLOODMOON", "woundDurationBonusPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        if duration > s.wound_cooldown {
            s.wound_cooldown = duration;
            if origin.is_some() {
                s.wound_origin = origin;
            }
        }
    }
}

// port of status.ts:triggerParalysis (this = owner.status)
pub fn trigger_paralysis_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[owner].status.safeguard && !sim[pkm].effects.has(EffectEnum::IMMUNITY_PARALYSIS) {
        if !sim[owner].status.paralysis {
            sim[owner].status.paralysis = true;
        }
        let mut duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        if sim.weather == Weather::STORM {
            duration *= 1.0 + weather_cfg("STORM", "paralysisDurationBonusPercent") / 100.0;
            let nb = pkm.player_item_count(sim, Item::ELECTRIC_QUARTZ);
            if nb > 0.0 {
                duration *= 1.0 - 0.2 * nb;
            }
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        if duration > s.paralysis_cooldown {
            s.paralysis_cooldown = js::round(duration);
        }
        if sim[pkm].items.has(Item::CHERI_BERRY) {
            pkm.eat_berry(sim, Item::CHERI_BERRY, None, false, 0.0, false);
        }
    }
}

// port of status.ts:triggerSafeguard (this = owner.status; clearNegativeStatus on owner's status with `pokemon`)
pub fn trigger_safeguard_on(sim: &mut Simulation, owner: Eid, pokemon: Eid, timer: f64, origin: Option<Eid>) {
    sim[owner].status.safeguard = true;
    clear_negative_status_on(sim, owner, pokemon, origin);
    let s = st(sim, owner);
    if timer > s.safeguard_cooldown {
        s.safeguard_cooldown = timer;
    }
}

// port of status.ts:clearNegativeStatus (this = owner.status, entity = TS `entity`)
pub fn clear_negative_status_on(sim: &mut Simulation, owner: Eid, entity: Eid, origin: Option<Eid>) {
    if owner == entity {
        return clear_negative_status(sim, owner, origin);
    }
    let same_team_origin = origin.map(|o| sim[o].team == sim[entity].team).unwrap_or(false);
    let possessed = sim[owner].status.possessed;
    let keep_possessed = possessed && origin.is_some() && same_team_origin;
    let saved = sim[owner].status.possessed_cooldown;
    clear_negative_status(sim, owner, None);
    if keep_possessed {
        sim[owner].status.possessed_cooldown = saved;
    }
}

// port of status.ts:triggerFlinch (this = owner.status)
pub fn trigger_flinch_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64, _origin: Option<Eid>) {
    if !sim[owner].status.safeguard {
        sim[owner].status.flinch = true;
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        let s = st(sim, owner);
        if duration > s.flinch_cooldown {
            s.flinch_cooldown = js::round(duration);
        }
    }
}

// port of status.ts:triggerCurse (this = owner.status)
pub fn trigger_curse_on(sim: &mut Simulation, owner: Eid, pokemon: Eid, mut timer: f64) {
    if !sim[owner].status.safeguard {
        if sim[owner].status.curse {
            sim[owner].status.curse_cooldown = 0.0;
        } else {
            sim[owner].status.curse = true;
            if sim[owner].status.curse_cooldown > 0.0 {
                timer = js::min(sim[owner].status.curse_cooldown, timer);
            } else if sim.weather == Weather::MURKY {
                timer += pokemon.player_item_count(sim, Item::ODD_KEYSTONE) * 1000.0;
            }
            sim[owner].status.curse_cooldown = timer;
        }
    }
}

// port of status.ts:triggerLocked (this = owner.status)
pub fn trigger_locked_on(sim: &mut Simulation, owner: Eid, pkm: Eid, mut duration: f64) {
    let s = &sim[owner].status;
    if !s.locked && !s.skydiving && !s.safeguard && !sim[pkm].effects.has(EffectEnum::IMMUNITY_LOCKED) && s.cc_cooldown <= 0.0 {
        if sim[pkm].status.enraged {
            duration *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[owner].status.locked = true;
        sim[owner].status.locked_cooldown = js::round(duration);
        let range = status_cfg("LOCKED", "range");
        if sim[pkm].range != range {
            pkm.to_moving_state(sim);
        }
        sim[pkm].range = range;
    }
}

// port of status.ts:triggerBlinded (this = owner.status)
pub fn trigger_blinded_on(sim: &mut Simulation, owner: Eid, pkm: Eid, duration: f64, origin: Option<Eid>, ap_boost: bool) {
    if !sim[owner].status.blinded && !sim[owner].status.safeguard {
        let mut duration = match origin {
            Some(o) if ap_boost => duration * (1.0 + sim[o].ap / 100.0),
            _ => duration,
        };
        if sim[pkm].status.enraged {
            duration *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        let duration = apply_status_duration_reductions(sim, duration, pkm);
        sim[owner].status.blinded = true;
        sim[owner].status.blind_cooldown = js::round(duration);
    }
}
