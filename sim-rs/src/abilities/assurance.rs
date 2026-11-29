//! port of core/abilities/assurance.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct AssuranceStrategy;

impl AbilityStrategy for AssuranceStrategy {
    // port of assurance.ts:AssuranceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let d = if sim[pokemon].hp / sim[pokemon].max_hp < 0.5 { damage * 2.0 } else { damage };
        target.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ASSURANCE, AssuranceStrategy);
}
