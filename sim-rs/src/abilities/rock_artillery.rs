//! port of core/abilities/rock-artillery.ts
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

pub struct RockArtilleryStrategy;

impl AbilityStrategy for RockArtilleryStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of rock-artillery.ts:RockArtilleryStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let number_of_rocks = by_stars(&[10.0, 15.0, 25.0, 50.0], sim[pokemon].stars, 50.0) as i32;
        let damage = by_stars(&[20.0, 30.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|v| sim[*v].team != team).collect();
        for i in 0..number_of_rocks {
            let random_enemy = sim.pick_random_in(&enemies);
            if let Some(re) = random_enemy {
                let adjacent_cells = sim.board.get_adjacent_cells(sim[re].position_x, sim[re].position_y, true);
                let target_cell = sim.pick_random_in(&adjacent_cells).unwrap();
                let cmd = SimulationCommand::delayed(
                    move |sim: &mut Simulation| {
                        if let Some(v) = target_cell.value {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    },
                    i as f64 * 100.0,
                );
                sim[pokemon].commands.push(cmd);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROCK_ARTILLERY, RockArtilleryStrategy);
}
