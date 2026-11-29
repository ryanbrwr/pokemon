//! port of core/abilities/uproar.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct UproarStrategy;

impl AbilityStrategy for UproarStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of uproar.ts:UproarStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let cells = sim.board.get_cells_in_range(sim[pokemon].position_x, sim[pokemon].position_y, sim[pokemon].range, true);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team == sim[v].team && !sim[v].effects.has(EffectEnum::IMMUNITY_SLEEP) {
                    sim[v].effects.add(EffectEnum::IMMUNITY_SLEEP);
                    sim[v].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            sim[v].effects.delete(EffectEnum::IMMUNITY_SLEEP);
                        },
                        3000.0,
                    ));
                }
            }
        }
        for i in 1..=3 {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let damage = by_stars(&[5.0, 10.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
                    let cells = sim.board.get_cells_in_range(sim[pokemon].position_x, sim[pokemon].position_y, sim[pokemon].range, false);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[pokemon].team != sim[v].team {
                                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    }
                },
                i as f64 * 1000.0,
            ));
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::UPROAR, UproarStrategy);
}
