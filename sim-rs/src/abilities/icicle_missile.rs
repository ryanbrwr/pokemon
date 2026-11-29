//! port of core/abilities/icicle-missile.ts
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

pub struct IcicleMissileStrategy;

impl AbilityStrategy for IcicleMissileStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of icicle-missile.ts:IcicleMissileStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = 50.0;
        let count = by_stars(&[1.0, 2.0, 3.0, 5.0], sim[pokemon].stars, 5.0);
        let mut rank: Vec<Eid> = vec![];
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[tg].team {
                        rank.push(tg);
                    }
                }
            }
        }
        rank.sort_by(|a, b| {
            if sim[*a].team == Team::BLUE_TEAM {
                sim[*a].position_y.cmp(&sim[*b].position_y)
            } else {
                sim[*b].position_y.cmp(&sim[*a].position_y)
            }
        });
        let mut i = 0usize;
        while (i as f64) < count {
            if let Some(&tg) = rank.get(i) {
                let target_x = sim[tg].position_x;
                let target_y = sim[tg].position_y;
                sim[pokemon].commands.push(SimulationCommand::delayed(
                    move |sim| {
                        let entity_hit = sim.board.get_entity_on_cell(target_x, target_y);
                        if let Some(e) = entity_hit {
                            if sim[e].hp > 0.0 && sim[e].team != sim[pokemon].team {
                                // upstream: entityHit.status.triggerFreeze(2000, tg, pokemon)
                                crate::models::status::trigger_freeze_on(sim, e, tg, 2000.0, Some(pokemon));
                                e.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    },
                    1000.0,
                ));
            }
            i += 1;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ICICLE_MISSILE, IcicleMissileStrategy);
}
