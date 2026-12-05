//! port of core/abilities/baby-boom.ts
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

pub struct BabyBoomStrategy;

impl AbilityStrategy for BabyBoomStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of baby-boom.ts:BabyBoomStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let nb_eggs_thrown = 3;
        let nb_eggs_on_bench = 3;
        let damage = 100.0;
        let golden_egg_chance = by_stars(&[0.1, 0.1, 0.1, 1.0], sim[pokemon].stars, 1.0);
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != team).collect();

        for i in 0..nb_eggs_thrown {
            let target = sim.pick_random_in(&enemies);
            let golden = sim.chance(golden_egg_chance, Some(pokemon));
            if let Some(target) = target {
                let target_x = sim[target].position_x;
                let target_y = sim[target].position_y;
                sim.commands.push(SimulationCommand::delayed(
                    move |sim| {
                        let cells = sim.board.get_adjacent_cells(target_x, target_y, true);
                        for cell in cells {
                            if let Some(v) = cell.value {
                                if sim[v].team != sim[pokemon].team {
                                    let death = v.handle_special_damage(sim, damage * if golden { 2.0 } else { 1.0 }, AttackType::SPECIAL, Some(pokemon), crit, true).death;
                                    if death && golden && !pokemon.is_ghost_opponent(sim) {
                                        if let Some(player) = pokemon.player(sim) {
                                            crate::models::player::add_money(sim, player, 1.0, true, Some(pokemon));
                                            sim[pokemon].count.money_count += sim[pokemon].stars;
                                        }
                                    }
                                }
                            }
                        }
                    },
                    i as f64 * 500.0 + 1000.0,
                ));
            }
        }

        for _ in 0..nb_eggs_on_bench {
            let golden = sim.chance(golden_egg_chance, Some(pokemon));
            if let Some(player) = pokemon.player(sim) {
                if !pokemon.is_ghost_opponent(sim) {
                    if let Some(egg) = crate::models::player::give_random_egg(sim, player, golden) {
                        sim.pokemons[egg.0 as usize].stacks = crate::models::player::get_hatch_time(sim, player, egg) - 1.0;
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BABY_BOOM, BabyBoomStrategy);
}
