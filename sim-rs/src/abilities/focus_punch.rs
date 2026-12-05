//! port of core/abilities/focus-punch.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board::{self, Cell};
use crate::core::pokemon_state;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct FocusPunchStrategy;

impl AbilityStrategy for FocusPunchStrategy {
    // port of focus-punch.ts:FocusPunchStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        sim[pokemon].cooldown = 1000.0;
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
                let will_eject = can_be_moved && !blocked && !s.resurrection && !s.magic_bounce && !s.protect;
                if will_eject {
                    // eject from the board
                    sim[target].cooldown = 9999.0;
                    let r = target.handle_special_damage(sim, 9999.0, AttackType::TRUE, Some(pokemon), crit, true);
                    if !r.death {
                        // force death even with shiny charm
                        pokemon_state::trigger_death(sim, target, Some(pokemon), AttackType::TRUE);
                    }
                } else {
                    // push as far as possible
                    let damage_multiplier = by_stars(&[5.0, 5.0, 5.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
                    let damage = damage_multiplier * sim[pokemon].atk;
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    if let (true, Some(c)) = (can_be_moved, farthest_empty_cell) {
                        let (ix, iy) = (sim[target].position_x, sim[target].position_y);
                        target.move_to(sim, c.x, c.y, true);
                        pokemon.move_to(sim, ix, iy, true);
                    }
                }
            },
            900.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FOCUS_PUNCH, FocusPunchStrategy);
}
