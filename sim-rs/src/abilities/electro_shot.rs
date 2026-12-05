//! port of core/abilities/electro-shot.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType, Weather};
use crate::js::by_stars;

pub struct ElectroShotStrategy;

impl AbilityStrategy for ElectroShotStrategy {
    // port of electro-shot.ts:ElectroShotStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        if sim.weather != Weather::STORM {
            sim[pokemon].cooldown = 2000.0;
        }
        let delay = if sim.weather == Weather::STORM { 0.0 } else { 2000.0 };
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[pokemon].status.resurrecting || sim[pokemon].status.silence {
                    return; // cancel ability if pokemon is resurrecting or silenced
                }
                let damage = by_stars(&[80.0, 100.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
                let ap_boost = 40.0;
                pokemon.add_ability_power(sim, ap_boost, pokemon, 0.0, false, false);
                board::effect_in_line(sim, pokemon, target, |sim, cell| {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                });
            },
            delay,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ELECTRO_SHOT, ElectroShotStrategy);
}
