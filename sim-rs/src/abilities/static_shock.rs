//! port of core/abilities/static-shock.ts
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

pub struct StaticShockStrategy;

impl AbilityStrategy for StaticShockStrategy {
    // port of static-shock.ts:StaticShockStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 50.0, 70.0, 100.0], sim[pokemon].stars, 100.0);
        let heal = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let shield = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let adjacent_cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        let fairy_count = adjacent_cells.iter().filter(|c| c.value.map(|v| v.has_synergy(sim, Synergy::FAIRY)).unwrap_or(false)).count() as f64;
        if fairy_count > 0.0 {
            pokemon.handle_heal(sim, heal * fairy_count, pokemon, 1.0, crit);
        }
        let electric_count = adjacent_cells.iter().filter(|c| c.value.map(|v| v.has_synergy(sim, Synergy::ELECTRIC)).unwrap_or(false)).count() as f64;
        if electric_count > 0.0 {
            pokemon.add_shield(sim, shield * electric_count, pokemon, 1.0, crit);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STATIC_SHOCK, StaticShockStrategy);
}
