//! port of core/abilities/revelation-dance.ts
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

pub struct RevelationDanceStrategy;

impl AbilityStrategy for RevelationDanceStrategy {
    // port of revelation-dance.ts:RevelationDanceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let stars = sim[pokemon].stars;
        let speed_buff = by_stars(&[3.0, 6.0, 10.0, 15.0], stars, 15.0);
        let spe_def_buff = by_stars(&[2.0, 4.0, 6.0, 10.0], stars, 10.0);
        let atk_buff = by_stars(&[2.0, 4.0, 6.0, 10.0], stars, 10.0);
        let shield_buff = by_stars(&[10.0, 20.0, 40.0, 80.0], stars, 80.0);
        let damage = by_stars(&[15.0, 30.0, 50.0, 80.0], stars, 80.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            let Some(v) = cell.value else { continue };
            if sim[v].team == sim[pokemon].team {
                match sim[pokemon].name {
                    Pkm::ORICORIO_BAILE => v.add_speed(sim, speed_buff, pokemon, 1.0, crit, false),
                    Pkm::ORICORIO_PA_U => v.add_special_defense(sim, spe_def_buff, pokemon, 1.0, crit, false),
                    Pkm::ORICORIO_POMPOM => v.add_attack(sim, atk_buff, pokemon, 1.0, crit, false),
                    Pkm::ORICORIO_SENSU => v.add_shield(sim, shield_buff, pokemon, 1.0, crit),
                    _ => {}
                }
            } else {
                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::REVELATION_DANCE, RevelationDanceStrategy);
}
