//! port of core/abilities/disarming-voice.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct DisarmingVoiceStrategy;



impl AbilityStrategy for DisarmingVoiceStrategy {
    // port of disarming-voice.ts:DisarmingVoiceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let radius = by_stars(&[1.0, 2.0, 3.0, 4.0], sim[pokemon].stars, 4.0);
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, radius, false);
        let charm_duration = by_stars(&[1000.0, 1000.0, 1000.0, 2000.0], sim[pokemon].stars, 2000.0);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    crate::models::status::trigger_charm_on(sim, v, target, charm_duration, Some(pokemon), true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DISARMING_VOICE, DisarmingVoiceStrategy);
}
