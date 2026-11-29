//! port of core/abilities/air-slash.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct AirSlashStrategy;

impl AbilityStrategy for AirSlashStrategy {
    // port of air-slash.ts:AirSlashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        status::trigger_flinch(sim, target, 7000.0, Some(pokemon));
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AIR_SLASH, AirSlashStrategy);
}
