//! port of core/abilities/link-cable.ts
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

pub struct LinkCableStrategy;

impl AbilityStrategy for LinkCableStrategy {
    // port of link-cable.ts:LinkCableStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let farthest_target = pokemon_state::get_farthest_target(sim, pokemon, None);
        let farthest_coordinate = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        if let (Some(fc), Some(ft)) = (farthest_coordinate, farthest_target) {
            pokemon.move_to(sim, fc.x, fc.y, false);
            pokemon.set_target(sim, Some(ft));
        }
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[pokemon].hp <= 0.0 {
                    return;
                }
                let partner = board::find(sim, |_x, _y, e| sim[e].skill == Ability::LINK_CABLE && e != pokemon && sim[e].team == sim[pokemon].team);
                let team = sim[pokemon].team;
                if let Some(partner) = partner {
                    let damage = by_stars(&[40.0, 40.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
                    let mut targets_hit: Vec<Eid> = vec![];
                    board::effect_in_line(sim, pokemon, partner, |sim, cell| {
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                                targets_hit.push(v);
                            }
                        }
                    });
                    for c in sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false) {
                        if let Some(v) = c.value {
                            if sim[v].team != team && !targets_hit.contains(&v) {
                                targets_hit.push(v);
                            }
                        }
                    }
                    for c in sim.board.get_adjacent_cells(sim[partner].position_x, sim[partner].position_y, false) {
                        if let Some(v) = c.value {
                            if sim[v].team != team && !targets_hit.contains(&v) {
                                targets_hit.push(v);
                            }
                        }
                    }
                    for t in targets_hit {
                        t.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                } else {
                    let damage = by_stars(&[20.0, 20.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
                    let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    }
                }
            },
            300.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LINK_CABLE, LinkCableStrategy);
}
