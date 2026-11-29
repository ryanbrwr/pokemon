//! port of core/abilities/aura-wheel.ts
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

pub struct AuraWheelStrategy;

impl AbilityStrategy for AuraWheelStrategy {
    // port of aura-wheel.ts:AuraWheelStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        if sim[pokemon].name == Pkm::MORPEKO {
            sim[pokemon].name = Pkm::MORPEKO_HANGRY;
            sim[pokemon].index = pkm_index(Pkm::MORPEKO_HANGRY).unwrap_or("");
            if let Some(p) = pokemon.player(sim) {
                let n = Pkm::MORPEKO_HANGRY.as_str().to_string();
                if !sim.players[p].pokemons_played.contains(&n) {
                    sim.players[p].pokemons_played.push(n);
                }
            }
        } else {
            sim[pokemon].name = Pkm::MORPEKO;
            sim[pokemon].index = pkm_index(Pkm::MORPEKO).unwrap_or("");
        }
        pokemon.add_speed(sim, 10.0, pokemon, 0.0, false, false);
        let damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.reset_cooldown(sim, 500.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AURA_WHEEL, AuraWheelStrategy);
}
