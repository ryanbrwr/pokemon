//! port of core/abilities/shell-side-arm.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct ShellSideArmStrategy;

impl AbilityStrategy for ShellSideArmStrategy {
    // port of shell-side-arm.ts:ShellSideArmStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let poison_duration = by_stars(&[2000.0, 3000.0, 4000.0, 6000.0], sim[pokemon].stars, 6000.0)
            * (1.0 + sim[pokemon].ap / 100.0)
            * (if crit { sim[pokemon].crit_power } else { 1.0 });
        let ap_boost = by_stars(&[10.0, 20.0, 30.0, 50.0], sim[pokemon].stars, 50.0);
        let mut visited: Vec<Eid> = vec![];
        let mut current_target: Option<Eid> = target;
        for _ in 0..4 {
            if let Some(ct) = current_target {
                visited.push(ct);
                if sim[ct].team == sim[pokemon].team {
                    ct.add_ability_power(sim, ap_boost, pokemon, 0.0, false, false);
                } else {
                    status::trigger_poison(sim, ct, poison_duration, Some(pokemon));
                }
            }
            let mut candidates: Vec<Eid> = sim.board.entities().into_iter().filter(|c| !visited.contains(c)).collect();
            candidates.sort_by(|a, b| (sim[*b].hp - sim[*a].hp).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
            current_target = candidates.first().copied();
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHELL_SIDE_ARM, ShellSideArmStrategy);
}
