//! port of core/abilities/pyro-ball.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct PyroBallStrategy;

impl AbilityStrategy for PyroBallStrategy {
    // port of pyro-ball.ts:PyroBallStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let farthest_target = pokemon_state::get_farthest_target(sim, pokemon, None).unwrap_or(target);
        let mut targets_hit: Vec<Eid> = vec![]; // Set<PokemonEntity>
        let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[farthest_target].position_x, sim[farthest_target].position_y);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                    targets_hit.push(v);
                }
            }
        }
        if targets_hit.is_empty() {
            targets_hit.push(target); // guarantee at least the target is hit
        }
        for enemy in targets_hit {
            status::trigger_burn(sim, enemy, 2000.0, Some(pokemon));
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PYRO_BALL, PyroBallStrategy);
}
