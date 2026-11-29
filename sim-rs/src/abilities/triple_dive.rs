//! port of core/abilities/triple-dive.ts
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

pub struct TripleDiveStrategy;

impl AbilityStrategy for TripleDiveStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of triple-dive.ts:TripleDiveStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let team = sim[pokemon].team;
        // Find 3 lowest HP enemies
        let mut enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|v| sim[*v].team != team).collect();
        enemies.sort_by(|a, b| sim[*a].hp.partial_cmp(&sim[*b].hp).unwrap_or(std::cmp::Ordering::Equal));
        enemies.truncate(3);
        for (i, enemy) in enemies.into_iter().enumerate() {
            let cmd = SimulationCommand::delayed(
                move |sim: &mut Simulation| {
                    if let Some(c) = sim.board.get_closest_available_place(sim[enemy].position_x, sim[enemy].position_y) {
                        pokemon.move_to(sim, c.x, c.y, false);
                    }
                    enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                },
                400.0 * i as f64,
            );
            sim[pokemon].commands.push(cmd);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TRIPLE_DIVE, TripleDiveStrategy);
}
