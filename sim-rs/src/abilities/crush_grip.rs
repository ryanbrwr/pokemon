//! port of core/abilities/crush-grip.ts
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

pub struct CrushGripStrategy;

impl AbilityStrategy for CrushGripStrategy {
    // port of crush-grip.ts:CrushGripStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let base = by_stars(&[15.0, 25.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let scaling = by_stars(&[50.0, 100.0, 200.0, 400.0], sim[pokemon].stars, 400.0);
        let damage = js::round(base + (sim[target].hp / sim[target].max_hp) * scaling);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CRUSH_GRIP, CrushGripStrategy);
}
