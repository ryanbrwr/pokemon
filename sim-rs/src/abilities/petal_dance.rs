//! port of core/abilities/petal-dance.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::utils::distance::distance_m;

pub struct PetalDanceStrategy;

impl AbilityStrategy for PetalDanceStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of petal-dance.ts:PetalDanceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[20.0, 30.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let count = by_stars(&[3.0, 4.0, 5.0, 6.0], sim[pokemon].stars, 6.0);
        let team = sim[pokemon].team;
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let mut enemies: Vec<(Eid, i32)> = sim
            .board
            .entities()
            .into_iter()
            .filter(|p| sim[*p].team != team)
            .map(|e| (e, distance_m(sim[e].position_x, sim[e].position_y, px, py)))
            .collect();
        enemies.sort_by_key(|a| a.1);
        if enemies.is_empty() {
            return;
        }
        let projectile_speed = 10.0;
        let mut i = 0usize;
        while (i as f64) < count {
            let (enemy, distance) = enemies[i % enemies.len()];
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    if sim[enemy].hp > 0.0 {
                        enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                },
                i as f64 * 100.0 + (distance as f64 * 1000.0 / projectile_speed),
            ));
            i += 1;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PETAL_DANCE, PetalDanceStrategy);
}
