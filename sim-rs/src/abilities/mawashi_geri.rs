//! port of core/abilities/mawashi-geri.ts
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

pub struct MawashiGeriStrategy;

impl AbilityStrategy for MawashiGeriStrategy {
    // port of mawashi-geri.ts:MawashiGeriStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        if sim[pokemon].atk > sim[target].atk {
            damage *= 2.0;
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let mut farthest_empty_cell: Option<(i32, i32)> = None;
        board::effect_in_orientation(sim, pokemon, Ok(target), None, |_sim, cell| {
            if cell.value.is_none() {
                farthest_empty_cell = Some((cell.x, cell.y));
            }
        });
        if let Some((x, y)) = farthest_empty_cell {
            target.move_to(sim, x, y, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAWASHI_GERI, MawashiGeriStrategy);
}
