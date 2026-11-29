//! port of core/abilities/bullet-punch.ts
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

pub struct BulletPunchStrategy;

impl AbilityStrategy for BulletPunchStrategy {
    // port of bullet-punch.ts:BulletPunchStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 30.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
        let speed_buff = by_stars(&[20.0, 30.0, 40.0, 80.0], sim[pokemon].stars, 80.0)
            * (1.0 + sim[pokemon].ap / 100.0)
            * (if crit { sim[pokemon].crit_power } else { 1.0 });
        pokemon.add_speed(sim, speed_buff, pokemon, 0.0, false, false);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                pokemon.add_speed(sim, -speed_buff, pokemon, 0.0, false, false);
            },
            2000.0,
        ));
        pokemon.reset_cooldown(sim, 250.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BULLET_PUNCH, BulletPunchStrategy);
}
