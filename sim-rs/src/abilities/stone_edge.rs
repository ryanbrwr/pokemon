//! port of core/abilities/stone-edge.ts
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

pub struct StoneEdgeStrategy;

impl AbilityStrategy for StoneEdgeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of stone-edge.ts:StoneEdgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let duration = by_stars(&[5.0, 8.0, 10.0, 10.0], sim[pokemon].stars, 10.0) * 1000.0;
        if sim[pokemon].effects.has(EffectEnum::STONE_EDGE) {
            return; // ignore if already active
        }
        status::trigger_silence(sim, pokemon, duration, Some(pokemon));
        sim[pokemon].effects.add(EffectEnum::STONE_EDGE);
        let crit_gain = 20.0 * (1.0 + sim[pokemon].ap / 100.0);
        pokemon.add_crit_chance(sim, crit_gain, pokemon, 0.0, false);
        sim[pokemon].range += 2.0;
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                // skip the revert if Spectral Thief already took this crit chance
                if !sim[pokemon].item_stats_stolen.delete(crate::core::pokemon_entity::StolenStat::Effect(EffectEnum::STONE_EDGE)) {
                    pokemon.add_crit_chance(sim, -crit_gain, pokemon, 0.0, false);
                }
                let p = &mut sim[pokemon];
                p.range = at_least(p.base_range, p.range - 2.0);
                p.effects.delete(EffectEnum::STONE_EDGE);
            },
            duration,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STONE_EDGE, StoneEdgeStrategy);
}
