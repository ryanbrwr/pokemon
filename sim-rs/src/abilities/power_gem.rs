//! port of core/abilities/power-gem.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct PowerGemStrategy;

impl AbilityStrategy for PowerGemStrategy {
    // port of power-gem.ts:PowerGemStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let atk_percentage = 100.0;
        let p = &sim[pokemon];
        let nb_gems = js::round(by_stars(&[4.0, 4.0, 4.0, 8.0], p.stars, 8.0) * (1.0 + p.ap / 100.0) * if crit { p.crit_power } else { 1.0 });
        let damage = js::round((atk_percentage / 100.0) * p.atk);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let mut i = 0.0;
                while i < nb_gems {
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    i += 1.0;
                }
            },
            300.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::POWER_GEM, PowerGemStrategy);
}
