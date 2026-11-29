//! port of core/abilities/frost-breath.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;
use crate::utils::orientation::{orientation_array_index, orientation_vector, ORIENTATION_ARRAY};

pub struct FrostBreathStrategy;

impl AbilityStrategy for FrostBreathStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of frost-breath.ts:FrostBreathStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[35.0, 70.0, 140.0, 280.0], sim[pokemon].stars, 280.0);
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let o = board::orientation(sim, px, py, tx, ty, pokemon, Some(target));
        sim[pokemon].orientation = o;
        let (dx, dy) = orientation_vector(o);
        let i = orientation_array_index(o);
        let orientations = [o, ORIENTATION_ARRAY[(i + 1) % 8], ORIENTATION_ARRAY[(i + 7) % 8]];
        let mut cells_hit = vec![(px + dx, py + dy)];
        for o in orientations {
            let (vx, vy) = orientation_vector(o);
            cells_hit.push((px + dx + vx, py + dy + vy));
        }
        for (x, y) in cells_hit {
            if let Some(value) = sim.board.get_entity_on_cell(x, y) {
                if sim[value].team != sim[pokemon].team {
                    value.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    if sim.chance(0.5, Some(pokemon)) {
                        status::trigger_freeze(sim, value, 2000.0, Some(pokemon));
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FROST_BREATH, FrostBreathStrategy);
}
