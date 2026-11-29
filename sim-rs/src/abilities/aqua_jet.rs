//! port of core/abilities/aqua-jet.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct AquaJetStrategy;

impl AbilityStrategy for AquaJetStrategy {

    // port of aqua-jet.ts:AquaJetStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let farthest = crate::core::board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        let mut targets_hit: Vec<Eid> = vec![]; // Set (insertion order)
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
    r.add(Ability::AQUA_JET, AquaJetStrategy);
}
