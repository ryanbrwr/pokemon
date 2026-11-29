//! port of core/abilities/shadow-punch.ts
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

pub struct ShadowPunchStrategy;

impl AbilityStrategy for ShadowPunchStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of shadow-punch.ts:ShadowPunchStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let mut enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team != team).collect();
        enemies.sort_by(|a, b| {
            let d = sim[*a].hp / sim[*a].max_hp - sim[*b].hp / sim[*b].max_hp;
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        if let Some(&lowest) = enemies.first() {
            let other = if sim[lowest].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
            let coord = sim.get_closest_free_cell_to_pokemon_entity(lowest, Some(other));
            if let Some((cx, cy)) = coord {
                let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                let o = board::orientation(sim, cx, cy, px, py, pokemon, Some(lowest));
                sim[pokemon].orientation = o;
                pokemon.move_to(sim, cx, cy, false);
            }
            sim[pokemon].effects.add(EffectEnum::SHADOW_PUNCH_NEXT_ATTACK);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHADOW_PUNCH, ShadowPunchStrategy);
}
