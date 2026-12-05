//! port of core/abilities/stored-power.ts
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

pub struct StoredPowerStrategy;

impl AbilityStrategy for StoredPowerStrategy {
    // port of stored-power.ts:StoredPowerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let index = sim[pokemon].index;
        // `PkmClass ? new PkmClass(pokemon.name).speed : DEFAULT_SPEED`: constructing the class
        // allocates a model id (crypto.randomUUID), so spend one uuid exactly when it exists.
        let class = crate::enums::pkm_by_index(&index).and_then(|p| crate::data::data().units.get(&p));
        let base_speed = match class {
            Some(unit) => {
                sim.next_uuid();
                unit.speed
            }
            None => crate::core::DEFAULT_SPEED,
        };
        let p = &sim[pokemon];
        let boost_speed = js::at_least(0.0, p.speed / base_speed - 1.0);
        let boost_atk = js::at_least(0.0, p.atk / p.base_atk - 1.0);
        let boost_def = js::at_least(0.0, p.def / p.base_def - 1.0);
        let boost_spe_def = js::at_least(0.0, p.spe_def / p.base_spe_def - 1.0);
        let boost_ap = js::at_least(0.0, p.ap / 100.0 - 1.0);
        let damage = js::round(by_stars(&[10.0, 15.0, 20.0, 40.0], p.stars, 40.0) * (1.0 + boost_atk + boost_def + boost_spe_def + boost_speed + boost_ap));
        // STORED_POWER_TIMING = { target: 850, impact: 1050 }
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[target].hp <= 0.0 {
                    return;
                }
                // broadcastAbility STORED_POWER_TARGET dropped (visual)
            },
            850.0,
        ));
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[target].hp <= 0.0 {
                    return;
                }
                target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            },
            1050.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STORED_POWER, StoredPowerStrategy);
}
