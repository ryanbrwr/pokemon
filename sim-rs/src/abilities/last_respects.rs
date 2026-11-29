//! port of core/abilities/last-respects.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;

pub struct LastRespectsStrategy;

impl AbilityStrategy for LastRespectsStrategy {
    // port of last-respects.ts:LastRespectsStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        // Reduction factor for curse delay based on AP and crit
        let factor = 0.2;
        let damage = by_stars(&[30.0, 60.0, 90.0, 180.0], sim[pokemon].stars, 180.0);
        let curse_delay = at_least(
            0.0,
            by_stars(&[10000.0, 8000.0, 6000.0, 4000.0], sim[pokemon].stars, 4000.0)
                * (1.0 - (factor * sim[pokemon].ap) / 100.0)
                * if crit { 1.0 - (sim[pokemon].crit_power - 1.0) * factor } else { 1.0 },
        );
        let target_team = sim[target].team;
        // Find all adjacent enemies that aren't already cursed
        let cells: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team == target_team && !sim[*v].status.curse)
            .collect();
        // Pick a random uncursed ally to curse, fallback to original target
        let curse_target = sim.pick_random_in(&cells);
        let damage_target = curse_target.unwrap_or(target);
        damage_target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        // Apply curse status that will KO after the calculated delay
        if let Some(ct) = curse_target {
            status::trigger_curse(sim, ct, curse_delay);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LAST_RESPECTS, LastRespectsStrategy);
}
