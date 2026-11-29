//! port of core/abilities/charge-beam.ts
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

pub struct ChargeBeamStrategy;

impl AbilityStrategy for ChargeBeamStrategy {
    // port of charge-beam.ts:ChargeBeamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut chain = vec![target];
        const NB_MAX_TARGETS: i32 = 3;
        let (mut x, mut y) = (sim[target].position_x, sim[target].position_y);
        let tteam = sim[target].team;
        for _n in 1..NB_MAX_TARGETS {
            let next_cell = sim
                .board
                .get_adjacent_cells(x, y, false)
                .into_iter()
                .find(|cell| cell.value.map(|v| sim[v].team == tteam && !chain.contains(&v)).unwrap_or(false));
            if let Some(c) = next_cell {
                chain.push(c.value.unwrap());
                x = c.x;
                y = c.y;
            }
        }
        for i in 0..chain.len() {
            let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
            chain[i].handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CHARGE_BEAM, ChargeBeamStrategy);
}
