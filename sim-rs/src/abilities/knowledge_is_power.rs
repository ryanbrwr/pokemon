//! port of core/abilities/abilities.ts:KnowledgeIsPowerStrategy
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
use crate::data::data;

pub struct KnowledgeIsPowerStrategy;

impl AbilityStrategy for KnowledgeIsPowerStrategy {
    // port of abilities.ts:KnowledgeIsPowerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let candidates: Vec<Ability> = Z_MOVES.iter().copied().filter(|s| *s != Ability::KNOWLEDGE_IS_POWER).collect();
        let random_z_move = sim.pick_random_in(&candidates).expect("non-empty");
        sim[pokemon].skill = random_z_move;
        // use TM field to store the information that it has knowledge is power
        sim[pokemon].tm = Ability::KNOWLEDGE_IS_POWER;
        if !pokemon.is_ghost_opponent(sim) {
            let r = sim[pokemon].ref_to_board_pokemon;
            sim[r].tm = Ability::KNOWLEDGE_IS_POWER;
            sim[r].skill = random_z_move;
        }
        if let Some(player) = pokemon.player(sim) {
            if !pokemon.is_ghost_opponent(sim) {
                experience_manager_add_experience(sim, player, 4.0);
            }
        }
        crate::abilities::process(sim, random_z_move, pokemon, target, crit, false);
    }
}

// port of experience-manager.ts:ExperienceManager.addExperience (maxLevel 9)
fn experience_manager_add_experience(sim: &mut Simulation, player: usize, quantity: f64) -> f64 {
    let exp_table = |level: f64| data().config["experience"]["ExpTable"][crate::js::json_number(level)].as_f64().unwrap_or(f64::NAN);
    let max_level = 9.0;
    if !(sim.players[player].level < max_level) {
        return 0.0;
    }
    let mut exp_to_add = quantity;
    while sim.players[player].experience + exp_to_add >= exp_table(sim.players[player].level) && sim.players[player].level < max_level {
        exp_to_add -= exp_table(sim.players[player].level);
        sim.players[player].level += 1.0;
    }
    if sim.players[player].level < max_level {
        sim.players[player].experience += exp_to_add;
        exp_to_add = 0.0;
    } else {
        sim.players[player].experience = 0.0;
    }
    quantity - exp_to_add
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::KNOWLEDGE_IS_POWER, KnowledgeIsPowerStrategy);
}
