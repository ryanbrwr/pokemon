//! port of core/abilities/topsy-turvy.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct TopsyTurvyStrategy;

impl AbilityStrategy for TopsyTurvyStrategy {
    // port of topsy-turvy.ts:TopsyTurvyStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                if sim[target].atk != sim[target].base_atk {
                    let d = sim[target].atk - sim[target].base_atk;
                    target.add_attack(sim, -2.0 * d, pokemon, 0.0, false, false);
                }
                if sim[target].ap != 0.0 {
                    let v = -2.0 * sim[target].ap;
                    target.add_ability_power(sim, v, pokemon, 0.0, false, false);
                }
                if sim[target].def != sim[target].base_def {
                    let d = sim[target].def - sim[target].base_def;
                    target.add_defense(sim, -2.0 * d, pokemon, 0.0, false, false);
                }
                if sim[target].spe_def != sim[target].base_spe_def {
                    let d = sim[target].spe_def - sim[target].base_spe_def;
                    target.add_special_defense(sim, -2.0 * d, pokemon, 0.0, false, false);
                }
            },
            500.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TOPSY_TURVY, TopsyTurvyStrategy);
}
