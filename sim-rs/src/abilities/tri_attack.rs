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
        default_process(sim, pokemon, target, crit, prevent);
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
