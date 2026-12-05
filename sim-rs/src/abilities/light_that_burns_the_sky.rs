//! port of core/abilities/light-that-burns-the-sky.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use std::rc::Rc;

pub struct LightThatBurnsTheSkyStrategy;

impl AbilityStrategy for LightThatBurnsTheSkyStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of light-that-burns-the-sky.ts:LightThatBurnsTheSkyStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        status::trigger_protect(sim, pokemon, 1000.0);
        sim[pokemon].cooldown = 1200.0;
        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                let damage = by_stars(&[50.0, 100.0, 150.0, 200.0, 300.0], sim[pokemon].stars, 300.0);
                let mut enemies_burn: Vec<Eid> = vec![];
                let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 2.0, false);
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            status::trigger_burn(sim, v, 5000.0, Some(pokemon));
                            enemies_burn.push(v);
                        }
                    }
                }
                let team = sim[pokemon].team;
                let others: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != team && !enemies_burn.contains(e)).collect();
                for enemy in others {
                    status::trigger_blinded(sim, enemy, 5000.0, Some(pokemon), false);
                }
            },
            1000.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LIGHT_THAT_BURNS_THE_SKY, LightThatBurnsTheSkyStrategy);
}
