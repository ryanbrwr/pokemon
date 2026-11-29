//! port of core/abilities/gear-grind.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct GearGrindStrategy;

impl AbilityStrategy for GearGrindStrategy {
    // port of gear-grind.ts:GearGrindStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let speed_factor = by_stars(&[0.25, 0.5, 1.0, 2.0], sim[pokemon].stars, 2.0);
        let damage = js::round(sim[pokemon].speed * speed_factor);
        for i in 0..2 {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                },
                i as f64 * 250.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GEAR_GRIND, GearGrindStrategy);
}
