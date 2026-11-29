//! port of core/abilities/bitter-blade.ts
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

pub struct BitterBladeStrategy;

impl AbilityStrategy for BitterBladeStrategy {

    // port of bitter-blade.ts:BitterBladeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let damage = by_stars(&[50.0, 60.0, 70.0, 140.0], sim[pokemon].stars, 140.0);
        let adjacent_cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        let mut nb_enemies_hit = 0.0;
        for cell in adjacent_cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    nb_enemies_hit += 1.0;
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
        let heal = sim[pokemon].max_hp * 0.1 * nb_enemies_hit;
        pokemon.handle_heal(sim, heal, pokemon, 0.0, false);
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BITTER_BLADE, BitterBladeStrategy);
}
