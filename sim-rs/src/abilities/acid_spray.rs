//! port of core/abilities/acid-spray.ts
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

pub struct AcidSprayStrategy;

impl AbilityStrategy for AcidSprayStrategy {
    // port of acid-spray.ts:AcidSprayStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let mut tg: Option<Eid> = target;
        let mut affected_targets_ids: Vec<Eid> = vec![];
        let damage = by_stars(&[11.0, 22.0, 33.0, 66.0], sim[pokemon].stars, 66.0);
        for _ in 0..5 {
            let Some(t) = tg else { break };
            t.add_special_defense(sim, -5.0, pokemon, 0.0, false, false);
            t.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            affected_targets_ids.push(t);
            let cells = sim.board.get_adjacent_cells(sim[t].position_x, sim[t].position_y, false);
            tg = cells.iter().filter_map(|v| v.value).find(|v| sim[*v].team != sim[pokemon].team && !affected_targets_ids.contains(v));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ACID_SPRAY, AcidSprayStrategy);
}
