//! port of core/abilities/dragon-pulse.ts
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

pub struct DragonPulseStrategy;

impl AbilityStrategy for DragonPulseStrategy {
    // port of dragon-pulse.ts:DragonPulseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[10.0, 15.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        let cmd = SimulationCommand::delayed(
            move |sim: &mut Simulation| {
                let Some(target) = target else { return };
                if sim[target].hp > 0.0 {
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    pokemon.add_ability_power(sim, 5.0, pokemon, 0.0, false, false);
                    let cells: Vec<_> = sim
                        .board
                        .get_adjacent_cells(sim[target].position_x, sim[target].position_y, false)
                        .into_iter()
                        .filter(|cell| cell.value.map(|v| sim[v].team != sim[pokemon].team).unwrap_or(false))
                        .collect();
                    for cell in cells {
                        if let Some(cv) = cell.value {
                            cv.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            pokemon.add_ability_power(sim, 5.0, pokemon, 0.0, false, false);
                            let inner = SimulationCommand::delayed(
                                move |sim: &mut Simulation| {
                                    let cs: Vec<_> = sim
                                        .board
                                        .get_adjacent_cells(sim[cv].position_x, sim[cv].position_y, false)
                                        .into_iter()
                                        .filter(|c| c.value.map(|v| sim[v].team != sim[pokemon].team).unwrap_or(false))
                                        .collect();
                                    for c in cs {
                                        if let Some(v) = c.value {
                                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                        }
                                        pokemon.add_ability_power(sim, 5.0, pokemon, 0.0, false, false);
                                    }
                                },
                                400.0,
                            );
                            sim[pokemon].commands.push(inner);
                        }
                    }
                }
            },
            400.0,
        );
        sim[pokemon].commands.push(cmd);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRAGON_PULSE, DragonPulseStrategy);
}
