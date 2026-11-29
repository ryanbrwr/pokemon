//! port of core/abilities/sparkling-aria.ts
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

pub struct SparklingAriaStrategy;

impl AbilityStrategy for SparklingAriaStrategy {
    // port of sparkling-aria.ts:SparklingAriaStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 25.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, false);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        for cell in cells {
            let Some(entity) = cell.value else { continue };
            if sim[entity].team != sim[pokemon].team {
                entity.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            } else if sim[entity].team == sim[pokemon].team && sim[entity].status.burn {
                status::heal_burn(sim, entity);
                sim[entity].effects.add(EffectEnum::IMMUNITY_BURN);
                let cmd = SimulationCommand::delayed(
                    move |sim: &mut Simulation| {
                        sim[entity].effects.delete(EffectEnum::IMMUNITY_BURN);
                    },
                    3000.0,
                );
                sim[entity].commands.push(cmd);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPARKLING_ARIA, SparklingAriaStrategy);
}
