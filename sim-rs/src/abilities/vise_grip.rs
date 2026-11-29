//! port of core/abilities/vise-grip.ts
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

pub struct ViseGripStrategy;

impl AbilityStrategy for ViseGripStrategy {
    // port of vise-grip.ts:ViseGripStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        status::trigger_locked(sim, target, 4000.0);
        status::trigger_locked(sim, pokemon, 4000.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let def_gain = sim[target].def * 1.0;
        let spedef_gain = sim[target].spe_def * 1.0;
        pokemon.add_defense(sim, def_gain, pokemon, 1.0, crit, false);
        pokemon.add_special_defense(sim, spedef_gain, pokemon, 1.0, crit, false);
        let cmd = SimulationCommand::delayed(
            move |sim: &mut Simulation| {
                pokemon.add_defense(sim, -def_gain, pokemon, 1.0, crit, false);
                pokemon.add_special_defense(sim, -spedef_gain, pokemon, 1.0, crit, false);
            },
            4000.0,
        );
        sim[pokemon].commands.push(cmd);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::VISE_GRIP, ViseGripStrategy);
}
