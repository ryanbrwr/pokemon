//! port of core/abilities/soul-trap.ts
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

pub struct SoulTrapStrategy;

impl AbilityStrategy for SoulTrapStrategy {
    // port of soul-trap.ts:SoulTrapStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let stars = sim[pokemon].stars;
        let shield_amount = by_stars(&[25.0, 50.0, 108.0, 108.0], stars, 108.0);
        let pp_loss = by_stars(&[10.0, 10.0, 10.0, 50.0], stars, 50.0);
        let fatigue_duration = js::round(
            by_stars(&[2000.0, 2000.0, 2000.0, 5000.0], stars, 5000.0) * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 },
        );
        pokemon.add_shield(sim, shield_amount, pokemon, 0.0, false);
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim
            .board
            .get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 2.0, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team != team)
            .collect();
        for enemy in enemies {
            enemy.add_pp(sim, -pp_loss, pokemon, 1.0, crit);
            status::trigger_fatigue(sim, enemy, fatigue_duration, Some(pokemon), false);
            enemy.set_target(sim, Some(pokemon));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SOUL_TRAP, SoulTrapStrategy);
}
