//! port of core/abilities/taunt.ts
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

pub struct TauntStrategy;

impl AbilityStrategy for TauntStrategy {

    // port of taunt.ts:TauntStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let flat_shield_percent = by_stars(&[0.125, 0.125, 0.125, 0.25], sim[pokemon].stars, 0.25);
        let flat_shield = flat_shield_percent * sim[pokemon].max_hp;
        let shield_with_ap = flat_shield * (2.0 + sim[pokemon].ap / 100.0);
        pokemon.add_shield(sim, shield_with_ap, pokemon, 0.0, crit);
        let team = sim[pokemon].team;
        let d = crate::utils::distance::distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y) as f64;
        let enemies_taunted: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != team && d <= sim[*e].range).collect();
        for enemy in enemies_taunted {
            enemy.set_target(sim, Some(pokemon));
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TAUNT, TauntStrategy);
}
