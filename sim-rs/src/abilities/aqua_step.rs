//! port of core/abilities/aqua-step.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use crate::effects::{Effect, HookKind, OnAttackReceivedEffect, OnDamageReceivedArgs, OnDamageReceivedEffect, Origin};
use std::any::Any;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub struct AquaStepStrategy;

impl AbilityStrategy for AquaStepStrategy {
    // port of aqua-step.ts:AquaStepStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let speed_gain = by_stars(&[10.0, 15.0, 20.0, 25.0], sim[pokemon].stars, 25.0);
        let dx = sim[target].position_x - sim[pokemon].position_x;
        let dy = sim[target].position_y - sim[pokemon].position_y;
        let step_cell = sim.board.get_closest_available_place(sim[pokemon].position_x + dx.signum(), sim[pokemon].position_y + dy.signum());
        if let Some(c) = step_cell {
            pokemon.move_to(sim, c.x, c.y, false);
        }
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                pokemon.add_speed(sim, speed_gain, pokemon, 1.0, crit, false);
            },
            300.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AQUA_STEP, AquaStepStrategy);
}
