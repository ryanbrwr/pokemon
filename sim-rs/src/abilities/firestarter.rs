//! port of core/abilities/firestarter.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::by_stars;
use std::cell::RefCell;
use std::rc::Rc;

pub struct FirestarterStrategy;

impl AbilityStrategy for FirestarterStrategy {
    // port of firestarter.ts:FirestarterStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let speed_buff = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let start_x = sim[pokemon].position_x;
        let start_y = sim[pokemon].position_y;
        let fly_away_cell = pokemon.fly_away(sim, Some(false), None);
        let targets_hit: Rc<RefCell<Vec<Eid>>> = Rc::new(RefCell::new(vec![]));
        if let Some(fac) = fly_away_cell {
            let cells = sim.board.get_cells_between(start_x, start_y, fac.x, fac.y);
            for (i, cell) in cells.into_iter().enumerate() {
                let i = i as f64;
                if cell.x == fac.x && cell.y == fac.y {
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            pokemon.add_speed(sim, speed_buff, pokemon, 1.0, crit, false);
                        },
                        500.0,
                    ));
                } else {
                    let th = targets_hit.clone();
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::EMBER);
                            if let Some(v) = cell.value {
                                if sim[v].team != sim[pokemon].team {
                                    if !th.borrow().contains(&v) {
                                        th.borrow_mut().push(v);
                                    }
                                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                }
                            }
                        },
                        i * 50.0,
                    ));
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::EMBER);
                        },
                        400.0 + i * 50.0,
                    ));
                }
            }
        }
        // targetsHit is only filled by the delayed commands, so it is still empty here
        if targets_hit.borrow().is_empty() {
            // ensure to at least hit the target
            if let Some(target) = target {
                target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FIRESTARTER, FirestarterStrategy);
}
