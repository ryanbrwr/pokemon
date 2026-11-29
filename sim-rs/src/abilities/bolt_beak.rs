//! port of core/abilities/bolt-beak.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct BoltBeakStrategy;

impl AbilityStrategy for BoltBeakStrategy {
    // port of bolt-beak.ts:BoltBeakStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[target].hp > 0.0 {
                    let d = if sim[target].pp > 40.0 { damage * 2.0 } else { damage };
                    target.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            },
            250.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BOLT_BEAK, BoltBeakStrategy);
}
