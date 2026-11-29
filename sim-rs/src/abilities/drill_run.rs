//! port of core/abilities/drill-run.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::utils::orientation::orientation_vector;

pub struct DrillRunStrategy;

impl AbilityStrategy for DrillRunStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of drill-run.ts:DrillRunStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let o = board::orientation(sim, px, py, tx, ty, pokemon, Some(target));
        sim[pokemon].orientation = o;
        let (dx, dy) = orientation_vector(o);
        let next_x = sim[target].position_x + dx;
        let next_y = sim[target].position_y + dy;
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        pokemon.move_to(sim, tx, ty, false);
        if sim.board.is_on_board(next_x, next_y) {
            if let Some(next_entity) = sim.board.get_entity_on_cell(next_x, next_y) {
                if sim[next_entity].team == sim[target].team {
                    let p = &mut sim[pokemon];
                    p.target_x = next_x;
                    p.target_y = next_y;
                    p.target_entity_id = Some(next_entity);
                    p.pp = p.max_pp;
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRILL_RUN, DrillRunStrategy);
}
