//! port of core/abilities/fury-swipes.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct FurySwipesStrategy;

impl AbilityStrategy for FurySwipesStrategy {
    // port of fury-swipes.ts:FurySwipesStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let scale = 1.0 + sim[pokemon].ap / 100.0;
        let nb_attacks = js::round(by_stars(&[5.0, 5.0, 5.0, 10.0], sim[pokemon].stars, 10.0) * scale);
        let hit_per_second = js::round(1000.0 / nb_attacks);
        let mut n = 0.0;
        while n < nb_attacks {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    match target {
                        Some(t) if sim[t].hp > 0.0 => {
                            let atk = js::ceil(sim[pokemon].atk);
                            t.handle_special_damage(sim, atk, AttackType::PHYSICAL, Some(pokemon), crit, false);
                        }
                        _ => {
                            pokemon.add_pp(sim, 20.0, pokemon, 0.0, false); // regain 20 PP per remaining hit
                        }
                    }
                },
                n * hit_per_second,
            ));
            n += 1.0;
        }
        sim[pokemon].cooldown += 1000.0;
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FURY_SWIPES, FurySwipesStrategy);
}
