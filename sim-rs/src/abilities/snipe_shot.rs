//! port of core/abilities/snipe-shot.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SnipeShotStrategy;

impl AbilityStrategy for SnipeShotStrategy {
    // port of snipe-shot.ts:SnipeShotStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let damage = by_stars(&[40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        let farthest_target = pokemon_state::get_farthest_target(sim, pokemon, None).or(target);
        default_process(sim, pokemon, farthest_target, crit, prevent);
        let mut targets_hit: Vec<Eid> = vec![]; // Set<PokemonEntity> (insertion order)
        if let Some(f) = farthest_target {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[f].position_x, sim[f].position_y);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                        targets_hit.push(v);
                    }
                }
            }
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
    r.add(Ability::SNIPE_SHOT, SnipeShotStrategy);
}
