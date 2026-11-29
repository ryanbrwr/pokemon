//! port of core/abilities/shadow-ball.ts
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

pub struct ShadowBallStrategy;

impl AbilityStrategy for ShadowBallStrategy {
    // port of shadow-ball.ts:ShadowBallStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(v) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[v].team {
                        v.add_special_defense(sim, -2.0, pokemon, 0.0, false, false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHADOW_BALL, ShadowBallStrategy);
}
