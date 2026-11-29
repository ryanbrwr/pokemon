//! port of core/abilities/torch-song.ts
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

pub struct TorchSongStrategy;

impl AbilityStrategy for TorchSongStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of torch-song.ts:TorchSongStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage_per_flame = 0.5 * sim[pokemon].atk;
        let ap_gain_per_flame = by_stars(&[1.0, 2.0, 3.0, 6.0], sim[pokemon].stars, 6.0);
        let mut enemies: Vec<Eid> = vec![];
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[tg].team {
                        enemies.push(tg);
                    }
                }
            }
        }
        let nb_flames = js::round(4.0 * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        let mut i = 0.0;
        while i < nb_flames {
            let random_target = sim.pick_random_in(&enemies);
            if let Some(rt) = random_target {
                sim[pokemon].commands.push(SimulationCommand::delayed(
                    move |sim| {
                        pokemon.add_ability_power(sim, ap_gain_per_flame, pokemon, 0.0, false, false);
                        if sim[rt].hp > 0.0 {
                            rt.handle_special_damage(sim, damage_per_flame, AttackType::SPECIAL, Some(pokemon), false, false);
                            if sim.chance(0.3, Some(pokemon)) {
                                status::trigger_burn(sim, rt, 2000.0, Some(pokemon));
                            }
                        }
                    },
                    100.0 * i,
                ));
            }
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TORCH_SONG, TorchSongStrategy);
}
