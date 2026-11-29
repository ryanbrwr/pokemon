//! port of core/abilities/nuzzle.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct NuzzleStrategy;

impl AbilityStrategy for NuzzleStrategy {
    // port of nuzzle.ts:NuzzleStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let destination = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        let target = destination.map(|d| d.target).or(target);
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let duration = by_stars(&[3000.0, 3000.0, 3000.0, 6000.0], sim[pokemon].stars, 6000.0);
        if let Some(d) = destination {
            pokemon.set_target(sim, Some(d.target));
            pokemon.move_to(sim, d.x, d.y, false);
        }
        status::trigger_paralysis(sim, target, duration, Some(pokemon), false);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::NUZZLE, NuzzleStrategy);
}
