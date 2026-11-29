//! port of core/abilities/kowtow-cleave.ts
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

pub struct KowtowCleaveStrategy;

impl AbilityStrategy for KowtowCleaveStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of kowtow-cleave.ts:KowtowCleaveStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let nb_fallen_allies = board::get_fallen_allies_count(sim, pokemon);
        let damage = js::round(
            sim[pokemon].atk * (1.5 + nb_fallen_allies * by_stars(&[0.2, 0.2, 0.2, 0.5], sim[pokemon].stars, 0.5) * (1.0 + sim[pokemon].ap / 100.0)),
        );
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::KOWTOW_CLEAVE, KowtowCleaveStrategy);
}
