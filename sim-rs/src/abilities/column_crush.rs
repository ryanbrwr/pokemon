//! port of core/abilities/column-crush.ts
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

pub struct ColumnCrushStrategy;

impl AbilityStrategy for ColumnCrushStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of column-crush.ts:ColumnCrushStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        const PILLARS: [Pkm; 3] = [Pkm::PILLAR_WOOD, Pkm::PILLAR_IRON, Pkm::PILLAR_CONCRETE];
        let team = sim[pokemon].team;
        let pillar = sim.board.entities().into_iter().find(|e| sim[*e].team == team && PILLARS.contains(&sim[*e].name));
        if let Some(pillar) = pillar {
            // jump to the pillar and throw it at the closest target
            let pillar_x = sim[pillar].position_x;
            let pillar_y = sim[pillar].position_y;
            let remaining_hp = sim[pillar].hp;
            sim[pillar].shield = 0.0;
            pillar.handle_special_damage(sim, 9999.0, AttackType::TRUE, None, false, true);
            pokemon.move_to(sim, pillar_x, pillar_y, false);
            pokemon.reset_cooldown(sim, 800.0, None);
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let damage = by_stars(&[50.0, 100.0, 150.0, 300.0], sim[pokemon].stars, 300.0) + remaining_hp;
                    let mut enemy_hit: Option<Eid> = None;
                    let target_coordinate = pokemon_state::get_nearest_target_at_sight(sim, pokemon);
                    if let Some(tc) = target_coordinate {
                        enemy_hit = Some(tc.target);
                    }
                    if enemy_hit.is_none() {
                        let team = sim[pokemon].team;
                        enemy_hit = sim.board.entities().into_iter().find(|e| sim[*e].team != team);
                    }
                    if let Some(enemy_hit) = enemy_hit {
                        pokemon.set_target(sim, Some(enemy_hit));
                        let travel_time = distance_e(pillar_x, pillar_y, sim[enemy_hit].position_x, sim[enemy_hit].position_y) * 160.0;
                        sim[pokemon].commands.push(SimulationCommand::delayed(
                            move |sim| {
                                if sim[enemy_hit].hp > 0.0 {
                                    enemy_hit.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                }
                            },
                            travel_time,
                        ));
                    }
                },
                500.0,
            ));
        } else {
            // Builds a pillar on the closest empty spot.
            let Some(coord) = sim.get_closest_free_cell_to_pokemon_entity(pokemon, None) else { return };
            let i = sim[pokemon].stars as i64 - 1;
            let pillar_type = if (0..3).contains(&i) { PILLARS[i as usize] } else { Pkm::PILLAR_CONCRETE };
            let pillar = crate::models::pokemon_factory::create_pokemon_from_name(sim, pillar_type);
            sim.add_pokemon(pillar, coord.0, coord.1, team, true, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::COLUMN_CRUSH, ColumnCrushStrategy);
}
