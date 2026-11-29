//! port of core/abilities/psycho-shift.ts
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

pub struct PsychoShiftStrategy;

impl AbilityStrategy for PsychoShiftStrategy {
    // port of psycho-shift.ts:PsychoShiftStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let farthest_enemy = crate::core::pokemon_state::get_farthest_target(sim, pokemon, None);
        let damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        if let Some(fe) = farthest_enemy {
            if fe != target {
                let (tx, ty) = (sim[target].position_x, sim[target].position_y);
                fe.move_to(sim, tx, ty, true);
                fe.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PSYCHO_SHIFT, PsychoShiftStrategy);
}
