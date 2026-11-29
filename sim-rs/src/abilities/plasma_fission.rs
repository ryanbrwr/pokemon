//! port of core/abilities/plasma-fission.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::utils::distance::distance_c;

pub struct PlasmaFissionStrategy;

impl AbilityStrategy for PlasmaFissionStrategy {
    // port of plasma-fission.ts:PlasmaFissionStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let team = sim[pokemon].team;
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let mut enemies_on_the_path: Vec<Eid> = sim
            .board
            .get_cells_between(px, py, sim[target].position_x, sim[target].position_y)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team != team)
            .collect();
        enemies_on_the_path.sort_by_key(|a| distance_c(px, py, sim[*a].position_x, sim[*a].position_y));
        let primary_target = enemies_on_the_path.first().copied().unwrap_or(target);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                primary_target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                let (vx, vy) = (sim[primary_target].position_x - sim[pokemon].position_x, sim[primary_target].position_y - sim[pokemon].position_y);
                for (dx, dy) in [(-vy, vx), (vy, -vx)] {
                    let (ptx, pty) = (sim[primary_target].position_x, sim[primary_target].position_y);
                    let steps_x = if dx > 0 {
                        BOARD_WIDTH - ptx
                    } else if dx < 0 {
                        ptx + 1
                    } else {
                        BOARD_WIDTH + BOARD_HEIGHT
                    };
                    let steps_y = if dy > 0 {
                        BOARD_HEIGHT - pty
                    } else if dy < 0 {
                        pty + 1
                    } else {
                        BOARD_WIDTH + BOARD_HEIGHT
                    };
                    let steps = steps_x.min(steps_y);
                    let (sdx, sdy) = (ptx + dx * steps, pty + dy * steps);
                    let mut residual_damage = damage;
                    let team = sim[pokemon].team;
                    let mut enemies: Vec<Eid> = sim
                        .board
                        .get_cells_between(ptx, pty, sdx, sdy)
                        .into_iter()
                        .filter_map(|c| c.value)
                        .filter(|v| sim[*v].team != team && *v != primary_target)
                        .collect();
                    enemies.sort_by_key(|a| distance_c(ptx, pty, sim[*a].position_x, sim[*a].position_y));
                    for enemy in enemies {
                        enemy.handle_special_damage(sim, residual_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        residual_damage = js::max(1.0, js::round(residual_damage / 2.0));
                    }
                }
            },
            400.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PLASMA_FISSION, PlasmaFissionStrategy);
}
