//! port of core/abilities/city-shuttle.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::utils::distance::distance_c;

pub struct CityShuttleStrategy;

impl AbilityStrategy for CityShuttleStrategy {
    // port of city-shuttle.ts:CityShuttleStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let shield = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);

        // Step 1: closest ally to carry as a passenger (excluding the caster)
        let passenger = sim.board_get_closest_ally(sim[pokemon].position_x, sim[pokemon].position_y, sim[pokemon].team, Some(pokemon));
        let carried_ally_attack = passenger.map(|p| sim[p].atk).unwrap_or(0.0);

        // Step 2: move next to the passenger
        if let Some(passenger) = passenger {
            if let Some(place) = sim.board.get_closest_available_place(sim[passenger].position_x, sim[passenger].position_y) {
                pokemon.move_to(sim, place.x, place.y, false);
            }
        }

        // Step 3: dash to the farthest enemy
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if let Some(farthest) = board::get_farthest_target_coordinate_available_place(sim, pokemon, false) {
                    let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, farthest.x, farthest.y);
                    let start_x = sim[pokemon].position_x;
                    let start_y = sim[pokemon].position_y;
                    let total_distance = distance_c(sim[pokemon].position_x, sim[pokemon].position_y, farthest.x, farthest.y) as f64;
                    // Step 4
                    pokemon.move_to(sim, farthest.x, farthest.y, false);
                    // Step 5: drop the passenger
                    if let Some(passenger) = passenger {
                        if let Some(place) = sim.board.get_closest_available_place(farthest.x, farthest.y) {
                            passenger.move_to(sim, place.x, place.y, false);
                        }
                    }
                    // Step 6: damage enemies in the path
                    for cell in cells {
                        let total_damage = damage + carried_ally_attack;
                        let distance = distance_c(start_x, start_y, cell.x, cell.y) as f64;
                        sim[pokemon].commands.push(SimulationCommand::delayed(
                            move |sim| {
                                if let Some(v) = cell.value {
                                    if sim[v].team == sim[target].team {
                                        v.handle_special_damage(sim, total_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                    }
                                }
                            },
                            (distance / total_distance) * 300.0,
                        ));
                    }
                }
                // Step 7: shields
                pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
                if let Some(passenger) = passenger {
                    passenger.add_shield(sim, shield, pokemon, 1.0, crit);
                }
            },
            300.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CITY_SHUTTLE, CityShuttleStrategy);
}
