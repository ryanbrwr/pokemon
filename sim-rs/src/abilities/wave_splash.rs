//! port of core/abilities/wave-splash.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct WaveSplashStrategy;

impl AbilityStrategy for WaveSplashStrategy {
    // port of wave-splash.ts:WaveSplashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let shield_percent = by_stars(&[0.2, 0.2, 0.2, 0.5], sim[pokemon].stars, 0.5);
        let shield_amount = js::round(sim[pokemon].max_hp * shield_percent);
        pokemon.add_shield(sim, shield_amount, pokemon, 1.0, crit);
        let damage = js::round(sim[pokemon].max_hp * shield_percent);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WAVE_SPLASH, WaveSplashStrategy);
}
