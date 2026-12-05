//! port of core/abilities/breakneck-blitz.ts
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
use crate::effects::{HookKind, OnShieldDepletedArgs};

pub struct BreakneckBlitzStrategy;

impl AbilityStrategy for BreakneckBlitzStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of breakneck-blitz.ts:BreakneckBlitzStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let buildup_time = 1000.0;
        let damage = by_stars(&[60.0, 120.0, 200.0, 300.0, 500.0], sim[pokemon].stars, 500.0);
        let damage_reduction_per_tile = 0.3;
        let shield_percentage = 1.0;
        let radius = 3.0;
        sim[pokemon].cooldown = 1500.0;
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
                let most_surrounded = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team);
                if let Some((mx, my)) = most_surrounded {
                    pokemon.move_to(sim, mx, my, false);
                    let movement_duration = js::round(500.0 / crate::core::move_speed::get_move_speed(sim, pokemon));
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            let total_damage = damage + sim[pokemon].shield * shield_percentage;
                            if sim[pokemon].shield > 0.0 {
                                sim[pokemon].shield = 0.0;
                                let args = OnShieldDepletedArgs { pokemon, attacker: Some(pokemon), damage };
                                for effect in pokemon.get_effects(sim, HookKind::OnShieldDepleted) {
                                    effect.on_shield_depleted(sim, &args);
                                }
                            }
                            let cells = sim.board.get_cells_in_radius(mx, my, radius, false);
                            for cell in cells {
                                let distance = distance_c(mx, my, cell.x, cell.y) as f64;
                                let damage_reduced_by_distance = total_damage * (1.0 - damage_reduction_per_tile * (distance - 1.0));
                                if let Some(v) = cell.value {
                                    if sim[v].team != sim[pokemon].team {
                                        v.handle_special_damage(sim, damage_reduced_by_distance, AttackType::SPECIAL, Some(pokemon), crit, true);
                                    }
                                }
                            }
                        },
                        movement_duration,
                    ));
                }
            },
            buildup_time,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BREAKNECK_BLITZ, BreakneckBlitzStrategy);
}
