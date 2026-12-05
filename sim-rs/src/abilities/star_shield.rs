//! port of core/abilities/star-shield.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct StarShieldStrategy;

// port of star-shield.ts:getAllyWithLowestHP
fn get_ally_with_lowest_hp(sim: &Simulation, pokemon: Eid) -> Option<Eid> {
    let team = sim[pokemon].team;
    let mut allies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team == team).collect();
    allies.sort_by(|a, b| {
        let d = sim[*a].hp / sim[*a].max_hp - sim[*b].hp / sim[*b].max_hp;
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    allies.first().copied()
}

impl AbilityStrategy for StarShieldStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of star-shield.ts:StarShieldStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let burn_duration = 2000.0;
        let shield = by_stars(&[10.0, 15.0, 20.0, 25.0], sim[pokemon].stars, 25.0);
        for i in 0..3 {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let Some(ally) = get_ally_with_lowest_hp(sim, pokemon) else { return };
                    let (ax, ay) = (sim[ally].position_x, sim[ally].position_y);
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            let adjacent_cells = sim.board.get_adjacent_cells(ax, ay, true);
                            for cell in adjacent_cells {
                                if let Some(v) = cell.value {
                                    if sim[v].team == sim[pokemon].team {
                                        v.add_shield(sim, shield, pokemon, 1.0, crit);
                                    } else {
                                        status::trigger_burn(sim, v, burn_duration, Some(pokemon));
                                    }
                                }
                            }
                        },
                        1500.0,
                    ));
                },
                i as f64 * 1500.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STAR_SHIELD, StarShieldStrategy);
}
