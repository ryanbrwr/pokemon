//! port of core/abilities/twineedle.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct TwineedleStrategy;

impl AbilityStrategy for TwineedleStrategy {
    // port of twineedle.ts:TwineedleStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        // Deals SPECIAL to the target twice: the first hit can crit by default, the second hit has 50% chance to POISON
        let damage = by_stars(&[25.0, 50.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let first_crit = sim.chance(sim[pokemon].crit_chance / 100.0, Some(pokemon));
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), first_crit, true);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                if sim.chance(0.5, Some(pokemon)) {
                    status::trigger_poison(sim, target, 4000.0, Some(pokemon));
                }
            },
            500.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TWINEEDLE, TwineedleStrategy);
}
