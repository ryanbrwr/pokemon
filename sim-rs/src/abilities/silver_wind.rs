//! port of core/abilities/silver-wind.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SilverWindStrategy;

impl AbilityStrategy for SilverWindStrategy {
    // port of silver-wind.ts:SilverWindStrategy.process
    #[allow(unused_variables)]
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let farthest_coordinate = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        pokemon.add_attack(sim, 1.0, pokemon, 0.0, false, false);
        pokemon.add_defense(sim, 1.0, pokemon, 0.0, false, false);
        pokemon.add_special_defense(sim, 1.0, pokemon, 0.0, false, false);
        pokemon.add_speed(sim, 10.0, pokemon, 0.0, false, false);
        pokemon.add_ability_power(sim, 10.0, pokemon, 0.0, false, false);
        let mut targets_hit: Vec<Eid> = vec![]; // Set (insertion order)
        if let Some(fc) = farthest_coordinate {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, fc.x, fc.y);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                        targets_hit.push(v);
                    }
                }
            }
            pokemon.move_to(sim, fc.x, fc.y, false);
        }
        if targets_hit.is_empty() {
            if let Some(t) = target {
                targets_hit.push(t); // guarantee at least the target is hit
            }
        }
        for enemy in targets_hit {
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SILVER_WIND, SilverWindStrategy);
}
