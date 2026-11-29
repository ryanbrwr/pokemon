//! port of core/abilities/infernal-parade.ts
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

pub struct InfernalParadeStrategy;

impl AbilityStrategy for InfernalParadeStrategy {

    // port of infernal-parade.ts:InfernalParadeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        let farthest_target = crate::core::pokemon_state::get_farthest_target(sim, pokemon, None).or(target);
        default_process(sim, pokemon, farthest_target, crit, false);
        let Some(farthest_target) = farthest_target else { return };
        let mut targets_hit: Vec<Eid> = vec![]; // Set (insertion order)
        let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[farthest_target].position_x, sim[farthest_target].position_y);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                    targets_hit.push(v);
                }
            }
        }
        if targets_hit.is_empty() {
            if let Some(t) = target {
                targets_hit.push(t); // guarantee at least the target is hit
            }
        }
        for enemy in targets_hit {
            if sim.chance(0.5, Some(pokemon)) {
                status::trigger_burn(sim, enemy, 3000.0, Some(pokemon));
            }
            let d = by_stars(&[30.0, 30.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
            enemy.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
            sim[enemy].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let d = by_stars(&[30.0, 30.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
                    enemy.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                },
                500.0,
            ));
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::INFERNAL_PARADE, InfernalParadeStrategy);
}
