//! port of core/abilities/magnetic-absorption.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, at_least, by_stars};
use crate::utils::distance::distance_m;

pub struct MagneticAbsorptionStrategy;

impl AbilityStrategy for MagneticAbsorptionStrategy {
    // port of magnetic-absorption.ts:MagneticAbsorptionStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let base_speed_stolen = 20.0;
        let adjacent_cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        let mut empty_cells_around: Vec<(i32, i32)> = adjacent_cells.iter().filter(|v| v.value.is_none()).map(|v| (v.x, v.y)).collect();
        empty_cells_around.sort_by_key(|(x, y)| distance_m(*x, *y, tx, ty));
        let destination = empty_cells_around.first().copied();
        let should_pull = destination.is_some() && distance_m(sim[pokemon].position_x, sim[pokemon].position_y, tx, ty) > 1;
        if should_pull {
            let (dx, dy) = destination.unwrap();
            target.move_to(sim, dx, dy, true);
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if should_pull {
            sim[target].cooldown = at_least(600.0, sim[target].cooldown);
        }

        // stealing speed
        let speed_before = sim[target].speed;
        target.add_speed(sim, -base_speed_stolen, pokemon, 1.0, crit, false);
        let speed_after = sim[target].speed;
        let speed_stolen = at_least(0.0, speed_before - speed_after);

        let team = sim[pokemon].team;
        let adjacent_allies: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team == team)
            .collect();
        let n = adjacent_allies.len() as f64;
        for ally in adjacent_allies.iter().copied() {
            ally.add_speed(sim, js::round(speed_stolen / n), pokemon, 0.0, false, false);
        }
        if adjacent_allies.is_empty() {
            // if no allies, keep the speed
            pokemon.add_speed(sim, speed_stolen, pokemon, 0.0, false, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAGNETIC_ABSORPTION, MagneticAbsorptionStrategy);
}
