//! port of core/abilities/dragon-claw.ts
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

pub struct DragonClawStrategy;

impl AbilityStrategy for DragonClawStrategy {
    // port of dragon-claw.ts:DragonClawStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        let mut lowest_hp = 9999.0;
        let mut lowest_hp_target: Option<Eid> = None;
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && sim[v].max_hp < lowest_hp {
                    lowest_hp = sim[v].max_hp;
                    lowest_hp_target = Some(v);
                }
            }
        }
        let Some(lowest) = lowest_hp_target.or(target) else { return };
        lowest.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_wound(sim, lowest, 4000.0, Some(pokemon));
        pokemon.set_target(sim, Some(lowest));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRAGON_CLAW, DragonClawStrategy);
}
