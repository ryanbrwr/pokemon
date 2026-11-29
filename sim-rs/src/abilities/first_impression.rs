//! port of core/abilities/first-impression.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use crate::effects::{Effect, HookKind, OnAttackReceivedEffect, OnDamageReceivedArgs, OnDamageReceivedEffect, Origin};
use std::any::Any;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub struct FirstImpressionStrategy;

impl AbilityStrategy for FirstImpressionStrategy {
    // port of first-impression.ts:FirstImpressionStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[45.0, 90.0, 180.0, 360.0], sim[pokemon].stars, 360.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_flinch(sim, target, 5000.0, Some(pokemon));
        if sim[pokemon].count.ult == 1.0 {
            // On first cast, find a cell to jump away to after the attack
            let new_cell = sim.board.get_safe_place_away_from(sim[pokemon].position_x, sim[pokemon].position_y, Some(sim[pokemon].team), None);
            let x = sim[pokemon].position_x;
            let y = sim[pokemon].position_y;
            if let Some(new_cell) = new_cell {
                pokemon.move_to(sim, new_cell.x, new_cell.y, false);
                // If original position is now empty, spawn a random bug pokemon
                if sim.board.get_entity_on_cell(x, y).is_none() {
                    // PRECOMPUTED_POKEMONS_PER_RARITY[r] filtered by BUG == PRECOMPUTED_POKEMONS_PER_TYPE.BUG
                    // filtered by rarity r (both are stable index sorts of precomputedPokemonsImplemented)
                    let rarity = match sim[pokemon].stars as i32 {
                        1 => Rarity::COMMON,
                        2 => Rarity::UNCOMMON,
                        _ => Rarity::RARE,
                    };
                    let d = crate::data::data();
                    let possible_bugs_pkm: Vec<Pkm> = d.pokemons_per_type.get(&Synergy::BUG).cloned().unwrap_or_default().into_iter().filter(|pkm| {
                        let data = crate::data::get_pokemon_data(*pkm);
                        data.rarity == rarity && data.stars == 1.0 && data.skill != Ability::DEFAULT && data.types.contains(&Synergy::BUG)
                    }).collect();
                    let random_bug_pkm = sim.pick_random_in(&possible_bugs_pkm);
                    let name = random_bug_pkm.unwrap_or(Pkm::DEFAULT);
                    let random_bug = crate::models::pokemon_factory::create_pokemon_from_name(sim, name);
                    let team = sim[pokemon].team;
                    sim.add_pokemon(random_bug, x, y, team, true, false);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FIRST_IMPRESSION, FirstImpressionStrategy);
}
