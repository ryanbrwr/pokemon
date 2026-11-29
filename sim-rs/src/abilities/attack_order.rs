//! port of core/abilities/attack-order.ts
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

pub struct AttackOrderStrategy;

impl AbilityStrategy for AttackOrderStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of attack-order.ts:AttackOrderStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        // Spawn a Combee nearby then all Combee allies get enraged for 3 seconds
        default_process(sim, pokemon, target, crit, true);
        let combee = crate::models::pokemon_factory::create_pokemon_from_name(sim, Pkm::COMBEE);
        let coord = pokemon_state::get_nearest_available_place_coordinates(sim, pokemon, None);
        if let Some(coord) = coord {
            if let Some(p) = pokemon.player(sim) {
                let n = Pkm::COMBEE.as_str().to_string();
                if !sim.players[p].pokemons_played.contains(&n) {
                    sim.players[p].pokemons_played.push(n);
                }
            }
            let team = sim[pokemon].team;
            sim.add_pokemon(combee, coord.x, coord.y, team, true, false);
        }
        sim[pokemon].effects.add(EffectEnum::ATTACK_ORDER_NEXT_ATTACK);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(p) = sim.board.get_entity_on_cell(x, y) {
                    if sim[p].name == Pkm::COMBEE && sim[p].team == sim[pokemon].team {
                        status::trigger_rage(sim, p, 3000.0);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ATTACK_ORDER, AttackOrderStrategy);
}
