//! port of core/abilities/shields-down.ts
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

pub struct ShieldsDownStrategy;

impl AbilityStrategy for ShieldsDownStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of shields-down.ts:ShieldsDownStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        // broadcastAbility({ skill: SHIELDS_UP }) dropped
        let pkm = sim
            .pick_random_in(&[Pkm::MINIOR_KERNEL_BLUE, Pkm::MINIOR_KERNEL_GREEN, Pkm::MINIOR_KERNEL_ORANGE, Pkm::MINIOR_KERNEL_RED])
            .expect("non-empty");
        sim[pokemon].index = pkm_index(pkm).unwrap_or("");
        sim[pokemon].name = pkm;
        sim[pokemon].skill = Ability::SHIELDS_UP;
        sim[pokemon].cooldown = 0.0;
        if let Some(p) = pokemon.player(sim) {
            let s = pkm.as_str().to_string();
            if !sim.players[p].pokemons_played.contains(&s) {
                sim.players[p].pokemons_played.push(s);
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHIELDS_DOWN, ShieldsDownStrategy);
}
