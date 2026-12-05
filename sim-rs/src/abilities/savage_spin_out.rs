//! port of core/abilities/savage-spin-out.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board::{self, Cell};
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SavageSpinOutStrategy;

const HP_THRESHOLD_TO_EJECT: f64 = 100.0;

impl AbilityStrategy for SavageSpinOutStrategy {
    // port of savage-spin-out.ts:SavageSpinOutStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[40.0, 70.0, 100.0, 130.0, 200.0], sim[pokemon].stars, f64::NAN);
        let target_damage = by_stars(&[15.0, 20.0, 25.0, 30.0, 50.0], sim[pokemon].stars, f64::NAN);

        sim[pokemon].cooldown = 2000.0;
        sim[target].cooldown = 2000.0;

        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 2.0, false);
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team && v != target {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            target.handle_special_damage(sim, target_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                }
            },
            600.0,
        ));

        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[target].hp <= 0.0 {
                    sim[pokemon].pp = sim[pokemon].max_pp;
                    return;
                }
                let mut farthest_empty_cell: Option<Cell> = None;
                let mut blocked = false;
                board::effect_in_orientation(sim, pokemon, Ok(target), None, |_sim, cell| {
                    if cell.value.is_some() && cell.value != Some(target) {
                        blocked = true;
                    } else {
                        farthest_empty_cell = Some(cell);
                    }
                });

                let can_be_moved = farthest_empty_cell.is_some() && target.can_be_moved(sim);
                let s = &sim[target].status;
                let target_team = sim[target].team;
                let will_eject = can_be_moved
                    && !blocked
                    && !s.resurrection
                    && !s.magic_bounce
                    && !s.protect
                    && (sim[target].hp < HP_THRESHOLD_TO_EJECT
                        || sim.board.cells.iter().flatten().filter(|e| sim[**e].team == target_team && **e != target).count() == 0);

                if will_eject {
                    // eject from the board
                    sim[target].cooldown = 9999.0;
                    let death = target.handle_special_damage(sim, 9999.0, AttackType::TRUE, Some(pokemon), crit, true).death;
                    if !death {
                        // force death even with shiny charm
                        pokemon_state::trigger_death(sim, target, Some(pokemon), AttackType::TRUE);
                    }
                } else if let (true, Some(c)) = (can_be_moved, farthest_empty_cell) {
                    // push as far as possible
                    let (ix, iy) = (sim[target].position_x, sim[target].position_y);
                    target.move_to(sim, c.x, c.y, true);
                    pokemon.move_to(sim, ix, iy, true);
                }
            },
            1200.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SAVAGE_SPIN_OUT, SavageSpinOutStrategy);
}
