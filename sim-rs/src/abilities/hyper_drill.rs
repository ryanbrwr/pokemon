//! port of core/abilities/hyper-drill.ts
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

pub struct HyperDrillStrategy;

impl AbilityStrategy for HyperDrillStrategy {
    // port of hyper-drill.ts:HyperDrillStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let mut double_damage = false;
        if let Some(bp) = sim.blue_player {
            let index = (sim[target].position_y * crate::core::simulation::BOARD_WIDTH + sim[target].position_x) as usize;
            let holes = &mut sim.players[bp].ground_holes;
            if holes.get(index).copied() == Some(crate::data::data().config["synergies"]["SynergyConfigs"]["GROUND"]["maxDepth"].as_f64().unwrap_or(f64::NAN)) {
                double_damage = true;
            } else {
                if holes.len() <= index {
                    holes.resize(index + 1, 0.0);
                }
                holes[index] += 1.0;
            }
        }
        if sim[target].status.protect {
            sim[target].status.protect = false;
            sim[target].status.protect_cooldown = 0.0;
        }
        let d = damage * if double_damage { 2.0 } else { 1.0 };
        target.handle_special_damage(sim, d, AttackType::TRUE, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HYPER_DRILL, HyperDrillStrategy);
}
