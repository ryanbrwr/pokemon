//! port of core/abilities/magic-powder.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct MagicPowderStrategy;

impl AbilityStrategy for MagicPowderStrategy {
    // port of magic-powder.ts:MagicPowderStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let shield = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let silence_duration = by_stars(&[2000.0, 3000.0, 4000.0, 8000.0], sim[pokemon].stars, 8000.0);
        pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    status::trigger_silence(sim, v, silence_duration, Some(pokemon));
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAGIC_POWDER, MagicPowderStrategy);
}
