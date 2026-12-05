//! port of core/abilities/shattered-psyche.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;
use crate::utils::distance::distance_m;
use crate::utils::random::pick_n_random_in;

pub struct ShatteredPsycheStrategy;

// port of board.ts:getClosestAvailablePlace (with `excludingCells`)
fn get_closest_available_place(sim: &Simulation, target_x: i32, target_y: i32, excluding_cells: &[(i32, i32)]) -> Option<(i32, i32)> {
    let mut candidates: Vec<(i32, i32, i32)> = sim
        .board
        .for_each_cell()
        .into_iter()
        .filter(|c| c.value.is_none() && !excluding_cells.iter().any(|e| e.0 == c.x && e.1 == c.y))
        .map(|c| (c.x, c.y, distance_m(c.x, c.y, target_x, target_y)))
        .collect();
    candidates.sort_by_key(|c| c.2);
    candidates.first().map(|c| (c.0, c.1))
}

impl AbilityStrategy for ShatteredPsycheStrategy {
    // port of shattered-psyche.ts:ShatteredPsycheStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage_wave = by_stars(&[10.0, 20.0, 40.0, 80.0, 150.0], sim[pokemon].stars, 150.0);
        let damage_shatter = by_stars(&[20.0, 40.0, 80.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        let nb_mirrors = 3;
        let confusion_duration = 5.0 * 1000.0;

        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != team).collect();
        if enemies.is_empty() {
            return;
        }

        let flip = if team == Team::BLUE_TEAM { 1 } else { -1 };
        let pos = |e: Eid| (sim[e].position_x, sim[e].position_y);
        let leftest_enemy = enemies.iter().copied().reduce(|l, e| if pos(e).0 < pos(l).0 { e } else { l }).unwrap();
        let rightest_enemy = enemies.iter().copied().reduce(|r, e| if pos(e).0 > pos(r).0 { e } else { r }).unwrap();
        let topest_enemy = enemies.iter().copied().reduce(|t, e| if pos(e).1 * flip > pos(t).1 * flip { e } else { t }).unwrap();

        let (tx, ty) = pos(topest_enemy);
        let mut mirror_positions: Vec<(i32, i32)> = vec![get_closest_available_place(sim, tx, ty + flip, &[]).unwrap_or((tx, ty))];
        let (lx, ly) = pos(leftest_enemy);
        let p = get_closest_available_place(sim, lx - 1, ly, &mirror_positions).unwrap_or((lx, ly));
        mirror_positions.push(p);
        let (rx, ry) = pos(rightest_enemy);
        let p = get_closest_available_place(sim, rx + 1, ry, &mirror_positions).unwrap_or((rx, ry));
        mirror_positions.push(p);

        let mut mirrored_enemies = pick_n_random_in(&mut sim.rng, &enemies, nb_mirrors);
        while mirrored_enemies.len() < nb_mirrors {
            let e = sim.pick_random_in(&enemies).unwrap();
            mirrored_enemies.push(e);
        }

        // { x, y, reflectedPokemon }
        let mirrors: Vec<(i32, i32, Eid)> = mirrored_enemies
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let (x, y) = mirror_positions.get(i).copied().unwrap_or((sim[*e].position_x, sim[*e].position_y));
                (x, y, *e)
            })
            .collect();

        // Throw the psychic energy wave that bounces between the mirrors and shatter them.
        for i in 0..mirrors.len() {
            let starting_point = if i == 0 { (sim[pokemon].position_x, sim[pokemon].position_y) } else { (mirrors[i - 1].0, mirrors[i - 1].1) };
            let ending_point = mirrors[i];
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let cells = sim.board.get_cells_between(starting_point.0, starting_point.1, ending_point.0, ending_point.1);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, damage_wave, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    }
                },
                250.0 + 500.0 * i as f64, // trigger damage mid-path
            ));

            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    // Shatter the mirror and deal additional damage to the reflected pokemon
                    let reflected = ending_point.2;
                    reflected.handle_special_damage(sim, damage_shatter, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_confusion(sim, reflected, confusion_duration, Some(pokemon), false);
                },
                500.0 * (i + 1) as f64,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHATTERED_PSYCHE, ShatteredPsycheStrategy);
}
