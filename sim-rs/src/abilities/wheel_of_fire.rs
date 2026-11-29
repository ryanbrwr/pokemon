//! port of core/abilities/wheel-of-fire.ts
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

pub struct WheelOfFireStrategy;

impl AbilityStrategy for WheelOfFireStrategy {
    // port of wheel-of-fire.ts:WheelOfFireStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let farthest_target = crate::core::pokemon_state::get_farthest_target(sim, pokemon, None).or(target);
        default_process(sim, pokemon, farthest_target, crit, prevent);
        let Some(farthest_target) = farthest_target else { return };
        let mut targets_hit: Vec<Eid> = vec![];
        let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[farthest_target].position_x, sim[farthest_target].position_y);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                    targets_hit.push(v);
                }
            }
        }
        if targets_hit.is_empty() {
            let Some(target) = target else { return };
            targets_hit.push(target); // guarantee at least the target is hit
        }
        for enemy in targets_hit {
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            let cmd = SimulationCommand::delayed(
                move |sim: &mut Simulation| {
                    enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                },
                500.0,
            );
            sim[enemy].commands.push(cmd);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WHEEL_OF_FIRE, WheelOfFireStrategy);
}
