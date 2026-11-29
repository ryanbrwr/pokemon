//! port of core/abilities/dire-claw.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct DireClawStrategy;

impl AbilityStrategy for DireClawStrategy {
    // port of dire-claw.ts:DireClawStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        match sim.pick_random_in(&["poison", "sleep", "paralysis"]) {
            Some("poison") => status::trigger_poison(sim, target, 3000.0, Some(pokemon)),
            Some("sleep") => status::trigger_sleep(sim, target, 3000.0),
            Some("paralysis") => status::trigger_paralysis(sim, target, 3000.0, Some(pokemon), false),
            _ => {}
        }
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DIRE_CLAW, DireClawStrategy);
}
