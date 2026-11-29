//! port of core/abilities/wood-hammer.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct WoodHammerStrategy;

impl AbilityStrategy for WoodHammerStrategy {

    // port of wood-hammer.ts:WoodHammerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let atk_mult = by_stars(&[4.0, 4.0, 8.0, 16.0], sim[pokemon].stars, 16.0);
        let damage = atk_mult * sim[pokemon].atk;
        let recoil = sim[pokemon].atk;
        sim[pokemon].commands.push(crate::core::simulation_command::SimulationCommand::delayed(
            move |sim| {
                target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                if !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
                    pokemon.handle_special_damage(sim, recoil, AttackType::PHYSICAL, Some(pokemon), false, false);
                }
            },
            500.0,
        ));
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WOOD_HAMMER, WoodHammerStrategy);
}
