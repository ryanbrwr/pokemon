//! port of core/abilities/blaze-kick.ts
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

pub struct BlazeKickStrategy;

impl AbilityStrategy for BlazeKickStrategy {
    // port of blaze-kick.ts:BlazeKickStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        if sim[target].status.burn {
            damage = js::round(damage * 1.3);
        }
        status::trigger_burn(sim, target, 2000.0, Some(pokemon));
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
    r.add(Ability::BLAZE_KICK, BlazeKickStrategy);
}
