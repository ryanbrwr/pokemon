//! port of core/abilities/sunsteel-strike.ts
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

pub struct SunsteelStrikeStrategy;

impl AbilityStrategy for SunsteelStrikeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of sunsteel-strike.ts:SunsteelStrikeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let msc = crate::core::pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team);
        if let Some((mx, my)) = msc {
            pokemon.skydive_to(sim, mx, my);
            // broadcastAbility after 500ms dropped (visual), but the command is kept
            sim[pokemon].commands.push(SimulationCommand::delayed(|_sim: &mut Simulation| {}, 500.0));
            let cmd = SimulationCommand::delayed(
                move |sim: &mut Simulation| {
                    let cells = sim.board.get_adjacent_cells(mx, my, false);
                    sim[pokemon].status.skydiving = false; // ensure skydiving status is disabled to allow retalation damage
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team {
                                let d = by_stars(&[40.0, 60.0, 80.0, 150.0], sim[pokemon].stars, 150.0);
                                v.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    }
                },
                1000.0,
            );
            sim[pokemon].commands.push(cmd);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SUNSTEEL_STRIKE, SunsteelStrikeStrategy);
}
