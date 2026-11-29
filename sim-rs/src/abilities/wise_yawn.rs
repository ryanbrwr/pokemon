//! port of core/abilities/wise-yawn.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct WiseYawnStrategy;

impl AbilityStrategy for WiseYawnStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of wise-yawn.ts:WiseYawnStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let team = sim[pokemon].team;
        let mut allies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|c| sim[*c].team == team).collect();
        allies.sort_by(|a, b| (sim[*a].hp - sim[*b].hp).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
        if let Some(lowest) = allies.first().copied() {
            let lteam = sim[lowest].team;
            let opponents: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != lteam && sim[*e].target_entity_id == Some(lowest)).collect();
            for opponent in opponents {
                status::trigger_fatigue(sim, opponent, 3000.0, Some(pokemon), false);
                opponent.add_ability_power(sim, -20.0, pokemon, 0.0, false, false);
            }
            let shield = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
            lowest.add_shield(sim, shield, pokemon, 1.0, crit);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WISE_YAWN, WiseYawnStrategy);
}
