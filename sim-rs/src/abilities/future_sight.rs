//! port of core/abilities/future-sight.ts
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
use crate::utils::distance::distance_m;

pub struct FutureSightStrategy;

impl AbilityStrategy for FutureSightStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of future-sight.ts:FutureSightStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[20.0, 30.0, 50.0, 80.0, 150.0], sim[pokemon].stars, 150.0);
        let count = by_stars(&[3.0, 4.0, 5.0, 6.0, 7.0], sim[pokemon].stars, 7.0) as usize;
        let enemy_team = if sim[pokemon].team == Team::RED_TEAM { Team::BLUE_TEAM } else { Team::RED_TEAM };
        let enemies = sim.board_get_closest_enemies(sim[pokemon].position_x, sim[pokemon].position_y, enemy_team);
        let targets: Vec<Eid> = enemies.into_iter().take(count).collect();
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                for &tg in &targets {
                    if sim[tg].hp > 0.0 {
                        tg.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        let cells = sim.board.get_adjacent_cells(sim[tg].position_x, sim[tg].position_y, false);
                        for cell in cells {
                            if let Some(v) = cell.value {
                                if sim[v].team != sim[pokemon].team {
                                    v.handle_special_damage(sim, js::round(damage * 0.2), AttackType::SPECIAL, Some(pokemon), crit, true);
                                }
                            }
                        }
                    }
                }
            },
            2000.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FUTURE_SIGHT, FutureSightStrategy);
}
