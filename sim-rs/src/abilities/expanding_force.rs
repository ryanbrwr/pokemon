//! port of core/abilities/expanding-force.ts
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

pub struct ExpandingForceStrategy;

impl AbilityStrategy for ExpandingForceStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of expanding-force.ts:ExpandingForceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        // User gains PSYCHIC_FIELD, or spreads it to a nearby ally.
        if !sim[pokemon].status.psychic_field {
            status::add_psychic_field(sim, pokemon);
        } else {
            let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
            let mut nearby_allies: Vec<Eid> = sim.board.entities().into_iter().filter(|a| sim[*a].team == team && !sim[*a].status.psychic_field).collect();
            nearby_allies.sort_by_key(|a| distance_m(sim[*a].position_x, sim[*a].position_y, px, py));
            if let Some(&chosen) = nearby_allies.first() {
                status::add_psychic_field(sim, chosen);
            }
        }
        // All allies in a PSYCHIC_FIELD: deal SPECIAL to adjacent enemies
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let allies: Vec<Eid> = sim.board.entities().into_iter().filter(|a| sim[*a].team == team && sim[*a].status.psychic_field).collect();
        for ally in allies {
            let cells = sim.board.get_adjacent_cells(sim[ally].position_x, sim[ally].position_y, false);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::EXPANDING_FORCE, ExpandingForceStrategy);
}
