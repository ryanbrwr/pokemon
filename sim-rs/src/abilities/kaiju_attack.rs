//! port of core/abilities/kaiju-attack.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use std::rc::Rc;

pub struct KaijuAttackStrategy;

impl AbilityStrategy for KaijuAttackStrategy {
    // port of kaiju-attack.ts:KaijuAttackStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let hp_gain = by_stars(&[100.0, 100.0, 100.0, 120.0, 150.0], sim[pokemon].stars, 150.0);
        let flinch_duration = 4.0;
        let damage = by_stars(&[100.0, 200.0, 300.0, 400.0, 800.0], sim[pokemon].stars, 800.0);
        let v = js::round(sim[pokemon].base_hp * (hp_gain / 100.0));
        pokemon.add_max_hp(sim, v, pokemon, 1.0, crit, false);
        let mut enemies: Vec<Eid> = vec![];
        let cells: Vec<Eid> = sim.board.cells.iter().flatten().copied().collect();
        for p in cells {
            if sim[p].team != sim[pokemon].team {
                status::trigger_flinch(sim, p, flinch_duration * 1000.0, Some(pokemon));
                enemies.push(p);
            }
        }
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let Some(&first) = enemies.first() else {
                    // `[].reduce(...)` without an initial value throws
                    sim.unsupported("ability:KAIJU_ATTACK:no-enemy");
                    return;
                };
                let highest_hp_enemy = enemies[1..].iter().fold(first, |prev, &curr| if sim[prev].base_hp > sim[curr].base_hp { prev } else { curr });
                sim.commands.push(SimulationCommand::delayed(
                    move |sim| {
                        let team = sim[pokemon].team;
                        let enemies_hit: Vec<Eid> = sim
                            .board
                            .get_adjacent_cells(sim[highest_hp_enemy].position_x, sim[highest_hp_enemy].position_y, true)
                            .into_iter()
                            .filter_map(|c| c.value)
                            .filter(|v| sim[*v].team != team)
                            .collect();
                        for enemy in enemies_hit {
                            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    },
                    500.0,
                ));
            },
            1000.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::KAIJU_ATTACK, KaijuAttackStrategy);
}
