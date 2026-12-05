//! port of core/abilities/egg-bomb.ts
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

pub struct EggBombStrategy;

impl AbilityStrategy for EggBombStrategy {
    // port of egg-bomb.ts:EggBombStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                let tteam = sim[target].team;
                let list: Vec<Eid> = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, true).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team == tteam).collect();
                for v in list {
                    let kill = v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    if kill.death && !pokemon.is_ghost_opponent(sim) && pokemon.player(sim).is_some() && sim.chance(0.25, Some(pokemon)) {
                        let player = pokemon.player(sim).unwrap();
                        if let Some(egg) = crate::models::player::give_random_egg(sim, player, false) {
                            sim.pokemons[egg.0 as usize].stacks = crate::models::player::get_hatch_time(sim, player, egg) - 1.0;
                        }
                    }
                    status::trigger_armor_reduction(sim, v, 4000.0);
                }
            },
            800.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::EGG_BOMB, EggBombStrategy);
}
