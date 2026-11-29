//! port of core/abilities/camouflage.ts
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

pub struct CamouflageStrategy;

impl AbilityStrategy for CamouflageStrategy {
    // port of camouflage.ts:CamouflageStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let flat_heal = by_stars(&[15.0, 25.0, 35.0, 70.0], sim[pokemon].stars, 70.0);
        let heal_with_ap = flat_heal * (2.0 + sim[pokemon].ap / 100.0);
        pokemon.handle_heal(sim, heal_with_ap, pokemon, 0.0, crit);
        if let Some(target) = target {
            if target.can_be_copied(sim) {
                sim[pokemon].index = sim[target].index;
                sim[pokemon].atk = js::max(sim[pokemon].atk, sim[target].atk);
                sim[pokemon].def = js::max(sim[pokemon].def, sim[target].def);
                sim[pokemon].spe_def = js::max(sim[pokemon].spe_def, sim[target].spe_def);
                if sim[pokemon].range > sim[target].range {
                    pokemon.to_moving_state(sim); // might need to readjust target if range is reduced
                }
                sim[pokemon].range = sim[target].range;
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CAMOUFLAGE, CamouflageStrategy);
}
