//! port of core/abilities/cotton-spore.ts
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

pub struct CottonSporeStrategy;

impl AbilityStrategy for CottonSporeStrategy {
    // port of cotton-spore.ts:CottonSporeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        const NB_MAX_TARGETS: usize = 3;
        let speed_debuff = by_stars(&[10.0, 20.0, 30.0, 50.0], sim[pokemon].stars, 50.0);
        let team = sim[pokemon].team;
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let mut enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|v| sim[*v].team != team).collect();
        enemies.sort_by_key(|e| distance_c(px, py, sim[*e].position_x, sim[*e].position_y));
        for enemy in enemies.into_iter().take(NB_MAX_TARGETS) {
            enemy.add_speed(sim, -speed_debuff, pokemon, 1.0, crit, false);
            let (ex, ey) = (sim[enemy].position_x, sim[enemy].position_y);
            board::add_board_effect(sim, ex, ey, EffectEnum::COTTON_BALL);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::COTTON_SPORE, CottonSporeStrategy);
}
