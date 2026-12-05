//! port of core/abilities/supersonic-skystrike.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, at_least, by_stars};
use crate::models::status;
use crate::utils::distance::distance_c;

pub struct SupersonicSkystrikeStrategy;

impl AbilityStrategy for SupersonicSkystrikeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of supersonic-skystrike.ts:SupersonicSkystrikeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let msc = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team);
        if let Some((mx, my)) = msc {
            status::trigger_protect(sim, pokemon, 2000.0);
            pokemon.skydive_to(sim, mx, my);
            // broadcastAbility after 500ms dropped (visual), but the command is kept
            sim[pokemon].commands.push(SimulationCommand::delayed(|_sim: &mut Simulation| {}, 500.0));
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim: &mut Simulation| {
                    let cells = sim.board.get_cells_in_radius(mx, my, 4.0, true);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team {
                                let base_damage = by_stars(&[50.0, 100.0, 150.0, 200.0, 300.0], sim[pokemon].stars, 300.0);
                                let distance = distance_c(cell.x, cell.y, mx, my) as f64 - 1.0;
                                let damage = js::round(base_damage * at_least(0.0, 1.0 - distance * 0.2));
                                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    }
                },
                1000.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SUPERSONIC_SKYSTRIKE, SupersonicSkystrikeStrategy);
}
