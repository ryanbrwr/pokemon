//! port of core/abilities/twinkle-tackle.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board::{self, Cell};
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct TwinkleTackleStrategy;

impl AbilityStrategy for TwinkleTackleStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of twinkle-tackle.ts:TwinkleTackleStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[100.0, 200.0, 300.0, 400.0, 800.0], sim[pokemon].stars, 800.0);
        let duration = 2000.0;
        let eject_chance = 0.3;

        // A magical zone opens within a 4-tile radius of the caster; all enemies in the zone are CHARM by the caster.
        for cell in sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 4.0, false) {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    status::trigger_charm(sim, v, duration, Some(pokemon), false);
                }
            }
        }

        // TWINKLE_STAR broadcast (visual), the command is kept
        sim.commands.push(SimulationCommand::delayed(|_sim: &mut Simulation| {}, duration - 800.0));

        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                let team = sim[pokemon].team;
                let adjacent_enemies: Vec<Eid> = sim
                    .board
                    .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
                    .into_iter()
                    .filter_map(|c| c.value)
                    .filter(|p| sim[*p].team != team)
                    .collect();

                for enemy in adjacent_enemies {
                    let mut farthest_empty_cell: Option<Cell> = None;
                    let mut blocked = false;
                    board::effect_in_orientation(sim, pokemon, Ok(enemy), None, |_sim, cell| {
                        if cell.value.is_some() && cell.value != Some(enemy) {
                            blocked = true;
                        } else {
                            farthest_empty_cell = Some(cell);
                        }
                    });

                    let can_be_moved = farthest_empty_cell.is_some() && enemy.can_be_moved(sim);
                    let (resurrection, magic_bounce, protect) = {
                        let s = &sim[enemy].status;
                        (s.resurrection, s.magic_bounce, s.protect)
                    };
                    let will_eject = can_be_moved && !blocked && !resurrection && !magic_bounce && !protect && sim.chance(eject_chance, Some(pokemon));

                    if will_eject {
                        // eject from the board
                        sim[enemy].cooldown = 9999.0;
                        let death = enemy.handle_special_damage(sim, 9999.0, AttackType::TRUE, Some(pokemon), crit, true).death;
                        if !death {
                            // force death even with shiny charm
                            pokemon_state::trigger_death(sim, enemy, Some(pokemon), AttackType::TRUE);
                        }
                    } else {
                        // push as far as possible
                        enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        if let (true, Some(c)) = (can_be_moved, farthest_empty_cell) {
                            let (ix, iy) = (sim[enemy].position_x, sim[enemy].position_y);
                            enemy.move_to(sim, c.x, c.y, true);
                            pokemon.move_to(sim, ix, iy, true);
                        }
                    }
                }
            },
            duration,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TWINKLE_TACKLE, TwinkleTackleStrategy);
}
