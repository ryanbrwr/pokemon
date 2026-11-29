//! port of core/abilities/crab-hammer.ts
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

pub struct CrabHammerStrategy;

impl AbilityStrategy for CrabHammerStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of crab-hammer.ts:CrabHammerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, _crit: bool, prevent: bool) {
        let mut damage = by_stars(&[40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        let p = (sim[pokemon].crit_chance + 30.0) / 100.0;
        let crit = sim.chance(p, Some(pokemon)); // can crit by default with a 30% increased crit chance
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut attack_type = AttackType::SPECIAL;
        if sim[target].hp / sim[target].max_hp < 0.3 {
            damage = 9999.0;
            attack_type = AttackType::TRUE;
        }
        target.handle_special_damage(sim, damage, attack_type, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CRABHAMMER, CrabHammerStrategy);
}
