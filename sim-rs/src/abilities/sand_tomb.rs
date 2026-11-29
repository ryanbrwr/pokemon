//! port of core/abilities/sand-tomb.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct SandTombStrategy;

impl AbilityStrategy for SandTombStrategy {
    // port of sand-tomb.ts:SandTombStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let status_duration = by_stars(&[3000.0, 5000.0, 8000.0, 16000.0], sim[pokemon].stars, 16000.0);
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        status::trigger_paralysis(sim, target, status_duration, Some(pokemon), false);
        status::trigger_silence(sim, target, status_duration, Some(pokemon));
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SAND_TOMB, SandTombStrategy);
}
