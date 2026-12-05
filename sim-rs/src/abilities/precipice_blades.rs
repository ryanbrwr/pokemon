//! port of core/abilities/precipice-blades.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Orientation};
use crate::js::by_stars;

pub struct PrecipiceBladesStrategy;

impl AbilityStrategy for PrecipiceBladesStrategy {
    // port of precipice-blades.ts:PrecipiceBladesStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[25.0, 50.0, 100.0, 120.0, 200.0], sim[pokemon].stars, 200.0);
        let position_x = sim[pokemon].position_x;
        let position_y = sim[pokemon].position_y;
        let orientation = sim[pokemon].orientation;
        let diagonal = [Orientation::UPLEFT, Orientation::UPRIGHT, Orientation::DOWNLEFT, Orientation::DOWNRIGHT].contains(&orientation);
        // board.forEach reads the cells live
        let (rows, cols) = (sim.board.rows, sim.board.columns);
        for y in 0..rows {
            for x in 0..cols {
                let Some(tg) = sim.board.get_entity_on_cell(x, y) else { continue };
                if sim[pokemon].team == sim[tg].team {
                    continue;
                }
                let dx = x - position_x;
                let dy = y - position_y;
                let in_cross = if diagonal { dx.abs() == dy.abs() } else { dx == 0 || dy == 0 };
                if in_cross {
                    tg.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PRECIPICE_BLADES, PrecipiceBladesStrategy);
}
