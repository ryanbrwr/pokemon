//! port of core/abilities/armor-cannon.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::utils::distance::distance_m;

pub struct ArmorCannonStrategy;

impl AbilityStrategy for ArmorCannonStrategy {
    // port of armor-cannon.ts:ArmorCannonStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let main_damage = by_stars(&[15.0, 30.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let secondary_damage = by_stars(&[15.0, 30.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let final_damage = by_stars(&[6.0, 12.0, 25.0, 50.0], sim[pokemon].stars, 50.0);
        let number_of_targets = 2;
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                target.handle_special_damage(sim, main_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                let mut possible_targets: Vec<Eid> = vec![];
                for y in 0..sim.board.rows {
                    for x in 0..sim.board.columns {
                        if let Some(entity) = sim.board.get_entity_on_cell(x, y) {
                            if sim[entity].team != sim[pokemon].team && entity != target {
                                possible_targets.push(entity);
                            }
                        }
                    }
                }
                let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                possible_targets.sort_by_key(|a| distance_m(sim[*a].position_x, sim[*a].position_y, px, py));
                possible_targets.truncate(number_of_targets);
                for tg in possible_targets {
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            tg.handle_special_damage(sim, secondary_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            sim[pokemon].commands.push(SimulationCommand::delayed(
                                move |sim| {
                                    target.handle_special_damage(sim, final_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                },
                                300.0,
                            ));
                        },
                        300.0,
                    ));
                }
            },
            300.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ARMOR_CANNON, ArmorCannonStrategy);
}
