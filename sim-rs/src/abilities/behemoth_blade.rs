//! port of core/abilities/behemoth-blade.ts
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

pub struct BehemothBladeStrategy;

impl AbilityStrategy for BehemothBladeStrategy {
    // port of behemoth-blade.ts:BehemothBladeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 90.0, 120.0, 240.0], sim[pokemon].stars, 240.0) + sim[pokemon].atk;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let orientation = board::orientation(sim, px, py, tx, ty, pokemon, None);
        let destination = sim.board.get_knock_back_place(tx, ty, orientation);
        if let Some((x, y)) = destination {
            pokemon.move_to(sim, x, y, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BEHEMOTH_BLADE, BehemothBladeStrategy);
}
