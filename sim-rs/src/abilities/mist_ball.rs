//! port of core/abilities/mist-ball.ts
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

pub struct MistBallStrategy;

impl AbilityStrategy for MistBallStrategy {
    // port of mist-ball.ts:MistBallStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team
                    && crate::utils::distance::distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[v].position_x, sim[v].position_y) <= 4
                {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    let ap_loss = by_stars(&[30.0, 30.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
                    v.add_ability_power(sim, -ap_loss, pokemon, 0.0, false, false);
                }
            }
        });
        let cmd = SimulationCommand::delayed(
            move |sim: &mut Simulation| {
                board::effect_in_line(sim, pokemon, target, |sim, cell| {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            let ap_loss = by_stars(&[30.0, 30.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
                            v.add_ability_power(sim, -ap_loss, pokemon, 0.0, false, false);
                        }
                    }
                });
            },
            1000.0,
        );
        sim[pokemon].commands.push(cmd);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MIST_BALL, MistBallStrategy);
}
