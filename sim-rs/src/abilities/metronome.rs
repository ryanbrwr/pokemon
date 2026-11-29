//! port of core/abilities/abilities.ts:MetronomeStrategy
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
use std::collections::HashMap;
use std::sync::OnceLock;


pub struct MetronomeStrategy;

impl AbilityStrategy for MetronomeStrategy {
    // port of abilities.ts:MetronomeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        let r = sim.rng.next();
        let threshold = js::pow(r, 1.0 + sim[pokemon].luck / 100.0);
        let rarity = if threshold < 1.0 / 8.0 {
            Rarity::ULTRA
        } else if threshold < 2.0 / 8.0 {
            Rarity::LEGENDARY
        } else if threshold < 3.0 / 8.0 {
            Rarity::EPIC
        } else if threshold < 4.0 / 8.0 {
            Rarity::UNIQUE
        } else if threshold < 5.0 / 8.0 {
            Rarity::RARE
        } else if threshold < 6.0 / 8.0 {
            Rarity::SPECIAL
        } else if threshold < 7.0 / 8.0 {
            Rarity::UNCOMMON
        } else {
            Rarity::COMMON
        };
        let per = &crate::data::data().pokemons_per_rarity;
        let mut pokemon_options: Vec<Pkm> = per.get(&rarity).cloned().unwrap_or_default();
        if rarity == Rarity::SPECIAL {
            pokemon_options.extend(per.get(&Rarity::HATCH).cloned().unwrap_or_default());
        }
        let mut skill_options: Vec<Ability> = vec![];
        for p in pokemon_options {
            let s = crate::data::get_pokemon_data(p).skill;
            if !skill_options.contains(&s) {
                skill_options.push(s);
            }
        }
        let inimitable = &crate::data::data().inimitable_abilities;
        let filtered: Vec<Ability> = skill_options.into_iter().filter(|s| !inimitable.contains(s)).collect();
        let skill = sim.pick_random_in(&filtered);
        match skill {
            Some(skill) => crate::abilities::process(sim, skill, pokemon, target, crit, false),
            // upstream would throw on AbilityStrategies[undefined]
            None => sim.unsupported("ability:METRONOME:no-skill"),
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::METRONOME, MetronomeStrategy);
}
