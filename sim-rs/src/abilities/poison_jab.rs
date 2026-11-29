//! port of core/abilities/poison-jab.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct PoisonJabStrategy;

impl AbilityStrategy for PoisonJabStrategy {
    // port of poison-jab.ts:PoisonJabStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_poison(sim, target, 3000.0, Some(pokemon));
        status::trigger_poison(sim, pokemon, 3000.0, Some(pokemon));
        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        pokemon.move_to(sim, tx, ty, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::POISON_JAB, PoisonJabStrategy);
}
