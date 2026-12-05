//! port of core/abilities/steel-wing.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::{Ability, AttackType, Item};
use crate::js::{self, by_stars};

pub struct SteelWingStrategy;

impl AbilityStrategy for SteelWingStrategy {
    // port of steel-wing.ts:SteelWingStrategy.process
    #[allow(unused_variables)]
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let base_damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let damage = js::round(base_damage * (1.0 + sim[pokemon].ap / 100.0) + 2.0 * sim[pokemon].def);
        let farthest_coordinate = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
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
            if !sim[enemy].items.has(Item::TWIST_BAND) {
                pokemon.add_defense(sim, 1.0, pokemon, 0.0, false, false);
                enemy.add_defense(sim, -1.0, pokemon, 0.0, false, false);
            }
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STEEL_WING, SteelWingStrategy);
}
