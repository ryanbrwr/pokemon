//! port of core/abilities/stinging-toxins.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct StingingToxinsStrategy;

impl AbilityStrategy for StingingToxinsStrategy {
    // port of stinging-toxins.ts:StingingToxinsStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[1.0, 2.0, 3.0, 4.0], sim[pokemon].stars, 4.0);
        let base_duration = 1500.0;
        let duration = js::round(base_duration * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        for i in 0..3 {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let cone_cells = board::get_cells_in_front(sim, pokemon, target, 1);
                    for cell in cone_cells {
                        let Some(enemy) = cell.value else { continue };
                        if sim[enemy].team == sim[pokemon].team {
                            continue;
                        }
                        enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        let s = sim[enemy].status.clone();
                        if s.poison_stacks == 0.0 {
                            status::trigger_poison(sim, enemy, duration, Some(pokemon));
                        } else if !s.paralysis {
                            status::trigger_paralysis(sim, enemy, duration, Some(pokemon), false);
                        } else if !s.armor_reduction {
                            status::trigger_armor_reduction(sim, enemy, duration);
                        } else if !s.fatigue {
                            status::trigger_fatigue(sim, enemy, duration, Some(pokemon), false);
                        }
                    }
                },
                1000.0 * i as f64,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STINGING_TOXINS, StingingToxinsStrategy);
}
