//! port of core/abilities/call-of-the-wild.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use std::rc::Rc;
use crate::data::{data, get_pokemon_data, PokemonData};

pub struct CallOfTheWildStrategy;

impl AbilityStrategy for CallOfTheWildStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of call-of-the-wild.ts:CallOfTheWildStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let nb_spawns = 2;
        let nb_catchs = js::round(3.0 * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        let wild: Vec<PokemonData> = data().pokemons_per_type.get(&Synergy::WILD).cloned().unwrap_or_default().into_iter().map(get_pokemon_data).collect();
        let (rarity, stars) = (sim[pokemon].rarity, sim[pokemon].stars);
        let mut candidates: Vec<PokemonData> = wild.iter().filter(|p| p.rarity == rarity && p.stars == stars).cloned().collect();
        if candidates.is_empty() {
            candidates.push(get_pokemon_data(Pkm::URSALUNA));
        }
        let spawns: Vec<Pkm> = (0..nb_spawns).map(|_| sim.pick_random_in(&candidates).map(|p| p.name).unwrap_or(Pkm::DEFAULT)).collect();
        for spawn in spawns {
            let team = sim[pokemon].team;
            let Some((x, y)) = sim.get_closest_free_cell_to_pokemon_entity(pokemon, Some(team)) else { continue };
            let mon = crate::models::pokemon_factory::create_pokemon_from_name(sim, spawn);
            sim.add_pokemon(mon, x, y, team, false, false);
        }

        if let Some(player) = pokemon.player(sim) {
            if !pokemon.is_ghost_opponent(sim) {
                let cost = &data().rarity_cost;
                let own_cost = cost.get(&rarity).copied().unwrap_or(f64::NAN);
                let catchable_candidates: Vec<PokemonData> = wild
                    .iter()
                    .filter(|p| p.rarity != Rarity::SPECIAL && cost.get(&p.rarity).copied().unwrap_or(f64::NAN) < own_cost && p.stars < stars)
                    .cloned()
                    .collect();
                if !catchable_candidates.is_empty() {
                    let mut i = 0.0;
                    let mut catchable_spawns: Vec<Pkm> = vec![];
                    while i < nb_catchs {
                        catchable_spawns.push(sim.pick_random_in(&catchable_candidates).map(|p| p.name).unwrap_or(Pkm::DEFAULT));
                        i += 1.0;
                    }
                    for spawn in catchable_spawns {
                        // player.spawnWanderingPokemon({ pkm, behavior: SPECTATE, type: CATCHABLE }):
                        // default `shiny = chance(0.01)` then `crypto.randomUUID()`
                        let shiny = sim.chance(0.01, None);
                        let id = sim.next_uuid();
                        crate::core::room_hooks::with_hooks(sim, (), |h, sim| h.wandering_pokemon_spawned(sim, player, &id, Some(spawn), shiny));
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CALL_OF_THE_WILD, CallOfTheWildStrategy);
}
