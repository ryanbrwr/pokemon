//! port of core/abilities/toxic-spore.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board::Cell;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;
use crate::utils::random::pick_n_random_in;

pub struct ToxicSporeStrategy;

impl AbilityStrategy for ToxicSporeStrategy {
    // port of toxic-spore.ts:ToxicSporeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let duration = 3000.0;

        let nearest_enemy_non_poisoned = sim
            .board_get_closest_enemies(sim[pokemon].position_x, sim[pokemon].position_y, sim[target].team)
            .into_iter()
            .find(|e| sim[*e].status.poison_stacks == 0.0)
            .unwrap_or(target);

        let nearby_positions = sim.board.get_adjacent_cells(sim[nearest_enemy_non_poisoned].position_x, sim[nearest_enemy_non_poisoned].position_y, false);
        let empty_positions: Vec<Cell> = nearby_positions.iter().filter(|c| c.value.is_none()).copied().collect();
        let occupied_positions: Vec<Cell> = nearby_positions.iter().filter(|c| c.value.is_some()).copied().collect();
        let empty_spore_positions = pick_n_random_in(&mut sim.rng, &empty_positions, 3);
        let occupied_spore_positions = pick_n_random_in(&mut sim.rng, &occupied_positions, 3usize.saturating_sub(empty_spore_positions.len()));

        let mut spore_positions = empty_spore_positions;
        spore_positions.extend(occupied_spore_positions);

        for spore_position in spore_positions {
            let (sx, sy) = (spore_position.x, spore_position.y);
            sim.commands.push(SimulationCommand::delayed(
                move |sim| {
                    let adjacent_enemies: Vec<Eid> =
                        sim.board.get_adjacent_cells(sx, sy, true).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != sim[pokemon].team).collect();
                    for enemy in adjacent_enemies {
                        enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        status::trigger_poison(sim, enemy, duration, Some(pokemon));
                    }
                },
                2000.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TOXIC_SPORE, ToxicSporeStrategy);
}
