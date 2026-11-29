//! port of core/abilities/echo.ts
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

pub struct EchoStrategy;

impl AbilityStrategy for EchoStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of echo.ts:EchoStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let damage = by_stars(&[3.0, 6.0, 9.0, 12.0], sim[pokemon].stars, 12.0);
        let range = 2.0 + sim[pokemon].count.ult;
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, range, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    let d = sim[pokemon].count.ult * damage;
                    v.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ECHO, EchoStrategy);
}
