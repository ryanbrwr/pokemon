//! port of core/abilities/laser-blade.ts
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

pub struct LaserBladeStrategy;

impl AbilityStrategy for LaserBladeStrategy {

    // port of laser-blade.ts:LaserBladeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        if sim[pokemon].count.ult % 2.0 == 1.0 {
            let damage = by_stars(&[25.0, 25.0, 25.0, 50.0], sim[pokemon].stars, 50.0);
            let shield = by_stars(&[25.0, 25.0, 25.0, 50.0], sim[pokemon].stars, 50.0);
            let team = sim[pokemon].team;
            let mut enemies_hit: Vec<Eid> = vec![]; // Set (insertion order)
            let mut cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
            cells.extend(sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, false));
            for e in cells.into_iter().filter_map(|c| c.value) {
                if sim[e].team != team && !enemies_hit.contains(&e) {
                    enemies_hit.push(e);
                }
            }
            let (tx, ty) = (sim[target].position_x, sim[target].position_y);
            pokemon.move_to(sim, tx, ty, true);
            pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
            for enemy in enemies_hit {
                enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        } else {
            let damage = by_stars(&[25.0, 25.0, 25.0, 50.0], sim[pokemon].stars, 50.0) + sim[pokemon].atk;
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                },
                300.0,
            ));
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LASER_BLADE, LaserBladeStrategy);
}
