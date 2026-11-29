//! port of core/abilities/tail-glow.ts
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

pub struct TailGlowStrategy;

impl AbilityStrategy for TailGlowStrategy {

    // port of tail-glow.ts:TailGlowStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        let damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        pokemon.add_ability_power(sim, 30.0, pokemon, 0.0, false, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TAIL_GLOW, TailGlowStrategy);
}
