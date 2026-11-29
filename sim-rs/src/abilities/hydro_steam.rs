//! port of core/abilities/hydro-steam.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;
use crate::utils::orientation::{orientation_array_index, orientation_vector, ORIENTATION_ARRAY};

pub struct HydroSteamStrategy;

impl AbilityStrategy for HydroSteamStrategy {
    // port of hydro-steam.ts:HydroSteamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let o = board::orientation(sim, px, py, tx, ty, pokemon, Some(target));
        sim[pokemon].orientation = o;
        let (dx, dy) = orientation_vector(o);
        let i = orientation_array_index(o);
        let orientations = [o, ORIENTATION_ARRAY[(i + 1) % 8], ORIENTATION_ARRAY[(i + 7) % 8]];
        let mut cells_hit = vec![(px + dx, py + dy)];
        for o in orientations {
            let (ox, oy) = orientation_vector(o);
            cells_hit.push((px + dx + ox, py + dy + oy));
        }
        for (x, y) in cells_hit {
            if let Some(v) = sim.board.get_entity_on_cell(x, y) {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_burn(sim, v, 4000.0, Some(pokemon));
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HYDRO_STEAM, HydroSteamStrategy);
}
