//! port of core/abilities/accelerock.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct AccelerockStrategy;

impl AbilityStrategy for AccelerockStrategy {

    // port of accelerock.ts:AccelerockStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        let destination = crate::core::board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        let target = destination.map(|d| d.target).or(target);
        default_process(sim, pokemon, target, crit, false);
        if let Some(d) = destination {
            pokemon.move_to(sim, d.x, d.y, false);
            pokemon.set_target(sim, Some(d.target));
        }
        let Some(target) = target else { return };
        let damage_factor = by_stars(&[1.0, 1.25, 2.5], sim[pokemon].stars, 2.5);
        let damage = sim[pokemon].atk * damage_factor;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let p = &sim[pokemon];
        let nb_effects = js::at_most(js::floor(p.def / 2.0), js::round(5.0 * (1.0 + p.ap / 100.0) * if crit { p.crit_power } else { 1.0 }));
        pokemon.add_defense(sim, -2.0 * nb_effects, pokemon, 0.0, false, false);
        pokemon.add_speed(sim, nb_effects * 5.0, pokemon, 0.0, false, false);
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ACCELEROCK, AccelerockStrategy);
}
