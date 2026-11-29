//! port of core/abilities/psyshield-bash.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct PsyshieldBashStrategy;

impl AbilityStrategy for PsyshieldBashStrategy {
    // port of psyshield-bash.ts:PsyshieldBashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[30.0, 40.0, 50.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let farthest = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        let mut targets_hit: Vec<Eid> = vec![]; // Set<PokemonEntity>
        if let Some(f) = farthest {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, f.x, f.y);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                        targets_hit.push(v);
                    }
                }
            }
            pokemon.move_to(sim, f.x, f.y, false);
        }
        status::trigger_protect(sim, pokemon, 1000.0);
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
    r.add(Ability::PSYSHIELD_BASH, PsyshieldBashStrategy);
}
