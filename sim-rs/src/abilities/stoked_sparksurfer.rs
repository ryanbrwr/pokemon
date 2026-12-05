//! port of core/abilities/stoked-sparksurfer.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::{Simulation, BOARD_HEIGHT};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct StokedSparksurferStrategy;

impl AbilityStrategy for StokedSparksurferStrategy {
    // port of stoked-sparksurfer.ts:StokedSparksurferStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let nb_rows = 2usize;
        let damage = by_stars(&[30.0, 60.0, 100.0, 150.0, 250.0], sim[pokemon].stars, 250.0);
        let paralysis_duration = 4000.0;
        status::trigger_protect(sim, pokemon, 2000.0);
        sim[pokemon].cooldown = 2200.0;
        let (team, stars) = (sim[pokemon].team, sim[pokemon].stars);
        sim.trigger_tidal_wave(team, stars, false);

        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let team = sim[pokemon].team;
                let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].team != team).collect();
                // groupBy -> object keyed by row: Object.entries iterates integer keys in ascending order
                let mut groups: Vec<(i32, usize)> = vec![];
                for e in enemies.iter() {
                    let y = sim[*e].position_y;
                    match groups.iter_mut().find(|g| g.0 == y) {
                        Some(g) => g.1 += 1,
                        None => groups.push((y, 1)),
                    }
                }
                groups.sort_by_key(|g| g.0);
                groups.sort_by(|a, b| b.1.cmp(&a.1));
                let mut most_crowded_rows: Vec<i32> = groups.iter().take(nb_rows).map(|g| g.0).collect();

                while most_crowded_rows.len() < nb_rows {
                    for r in 0..BOARD_HEIGHT {
                        let row = if team == Team::RED_TEAM { r } else { BOARD_HEIGHT - 1 - r };
                        if !most_crowded_rows.contains(&row) && most_crowded_rows.len() < nb_rows {
                            most_crowded_rows.push(row);
                            break;
                        }
                    }
                }

                most_crowded_rows.sort();

                for (i, row) in most_crowded_rows.into_iter().enumerate() {
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            let enemies_in_row: Vec<Eid> =
                                sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].team != sim[pokemon].team && sim[*p].position_y == row).collect();
                            for enemy in enemies_in_row {
                                status::trigger_paralysis(sim, enemy, paralysis_duration, Some(pokemon), false);
                                enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        },
                        650.0 + i as f64 * 650.0,
                    ));
                }
            },
            1.0, // to take into account the movement from the tidal wave before identifying the most crowded rows
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STOKED_SPARKSURFER, StokedSparksurferStrategy);
}
