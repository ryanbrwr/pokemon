//! port of core/abilities/payday.ts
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

pub struct PaydayStrategy;

impl AbilityStrategy for PaydayStrategy {
    // port of payday.ts:PaydayStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let flat_damage = by_stars(&[15.0, 30.0, 60.0, 120.0, 180.0], sim[pokemon].stars, 180.0);
        let damage_with_ap = js::floor(flat_damage * (2.0 + sim[pokemon].ap / 100.0));
        let r = target.handle_special_damage(sim, damage_with_ap, AttackType::SPECIAL, Some(pokemon), crit, false);
        if r.death {
            if let Some(player) = pokemon.player(sim) {
                let stars = sim[pokemon].stars;
                crate::models::player::add_money(sim, player, stars, true, Some(pokemon));
                sim[pokemon].count.money_count += stars;
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PAYDAY, PaydayStrategy);
}
