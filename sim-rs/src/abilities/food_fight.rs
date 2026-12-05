//! port of core/abilities/food-fight.ts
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

pub struct FoodFightStrategy;

impl AbilityStrategy for FoodFightStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of food-fight.ts:FoodFightStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let duration = 3000.0;
        sim[pokemon].cooldown = duration;
        let base_dishes = by_stars(&[6.0, 8.0, 10.0, 16.0, 24.0], sim[pokemon].stars, 24.0);
        let nb_dishes = js::round(base_dishes * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        let dt = js::round(duration / nb_dishes);
        let mut i = 0.0;
        while i < nb_dishes {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let dish = sim.pick_random_in(&DISHES).expect("non-empty");
                    let candidates: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| *e != pokemon).collect();
                    let Some(random_target) = sim.pick_random_in(&candidates) else { return };
                    sim.commands.push(SimulationCommand::delayed(
                        move |sim| {
                            if sim[random_target].hp <= 0.0 {
                                return;
                            }
                            if sim[random_target].team == sim[pokemon].team {
                                random_target.handle_heal(sim, 50.0, pokemon, 0.0, false);
                                let board_pokemon = sim[random_target].ref_to_board_pokemon;
                                let player = random_target.player(sim);
                                sim.apply_dish_effects(dish, board_pokemon, Some(random_target), player);
                            } else {
                                random_target.handle_special_damage(sim, 50.0, AttackType::SPECIAL, Some(pokemon), false, false);
                            }
                        },
                        500.0,
                    ));
                },
                i * dt,
            ));
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FOOD_FIGHT, FoodFightStrategy);
}
