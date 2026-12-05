//! port of core/abilities/gizmos-and-gadgets.ts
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

pub struct GizmosAndGadgetsStrategy;

impl AbilityStrategy for GizmosAndGadgetsStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of gizmos-and-gadgets.ts:GizmosAndGadgetsStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let nb_gadgets = 4;
        let team = sim[pokemon].team;
        let allies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|v| sim[*v].team == team).collect();
        let items_to_give = crate::utils::random::pick_n_random_in(&mut sim.rng, &DUBIOUS_GADGETS, nb_gadgets);
        for item in items_to_give {
            let free_allies: Vec<Eid> = allies.iter().copied().filter(|a| sim[*a].items.size() < 3).collect();
            let ally_to_give = match sim.pick_random_in(&free_allies) {
                Some(a) => a,
                None => {
                    // If not enough free item slots, random other items are dropped.
                    let Some(random_ally) = sim.pick_random_in(&allies) else {
                        sim.unsupported("ability:GIZMOS_AND_GADGETS:no-ally");
                        return;
                    };
                    let items: Vec<Item> = sim[random_ally].items.values();
                    if let Some(random_item) = sim.pick_random_in(&items) {
                        random_ally.remove_item(sim, random_item, false);
                    }
                    random_ally
                }
            };
            ally_to_give.add_item(sim, item, false);
            ally_to_give.add_shield(sim, 50.0, pokemon, 1.0, crit);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GIZMOS_AND_GADGETS, GizmosAndGadgetsStrategy);
}
