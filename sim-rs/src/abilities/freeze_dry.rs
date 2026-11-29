//! port of core/abilities/freeze-dry.ts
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

pub struct FreezeDryStrategy;

impl AbilityStrategy for FreezeDryStrategy {
    // port of freeze-dry.ts:FreezeDryStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let cmd = SimulationCommand::delayed(
            move |sim: &mut Simulation| {
                let Some(target) = target else { return };
                if sim[target].hp > 0.0 {
                    let stars = sim[pokemon].stars;
                    let ap = sim[pokemon].ap;
                    let damage = by_stars(&[30.0, 50.0, 70.0, 140.0], stars, 140.0) * (1.0 + ap / 100.0) + sim[pokemon].spe_def;
                    let kill_damage = by_stars(&[10.0, 20.0, 30.0, 60.0], stars, 60.0) * (1.0 + ap / 100.0) + sim[pokemon].spe_def * 0.5;
                    let x = sim[target].position_x;
                    let y = sim[target].position_y;
                    let attack_result = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, false);
                    if attack_result.death {
                        let cells = sim.board.get_adjacent_cells(x, y, false);
                        for cell in cells {
                            if let Some(v) = cell.value {
                                if sim[v].team != sim[pokemon].team {
                                    v.handle_special_damage(sim, kill_damage, AttackType::SPECIAL, Some(pokemon), crit, false);
                                }
                            }
                        }
                    }
                }
            },
            250.0,
        );
        sim[pokemon].commands.push(cmd);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FREEZE_DRY, FreezeDryStrategy);
}
