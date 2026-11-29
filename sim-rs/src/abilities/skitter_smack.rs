//! port of core/abilities/skitter-smack.ts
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

pub struct SkitterSmackStrategy;

impl AbilityStrategy for SkitterSmackStrategy {
    // port of skitter-smack.ts:SkitterSmackStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let o = board::orientation(sim, px, py, tx, ty, pokemon, Some(target));
        sim[pokemon].orientation = o;
        let (dx, dy) = crate::utils::orientation::orientation_vector(o);
        let next_x = sim[target].position_x + dx;
        let next_y = sim[target].position_y + dy;
        if let Some(c) = sim.board.get_closest_available_place(next_x, next_y) {
            pokemon.move_to(sim, c.x, c.y, true);
        }
        let cmd = SimulationCommand::delayed(
            move |sim: &mut Simulation| {
                if sim[target].hp > 0.0 {
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    target.add_ability_power(sim, -20.0, pokemon, 0.0, false, false);
                }
            },
            300.0,
        );
        sim[pokemon].commands.push(cmd);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SKITTER_SMACK, SkitterSmackStrategy);
}
