//! port of core/abilities/follow-me.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct FollowMeStrategy;

impl AbilityStrategy for FollowMeStrategy {
    // port of follow-me.ts:FollowMeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let cell_to_jump = sim.board.get_safe_place_away_from(sim[pokemon].position_x, sim[pokemon].position_y, Some(team), None);
        if let Some(cell_to_jump) = cell_to_jump {
            let enemies_targeting_pokemon: Vec<Eid> =
                sim.board.entities().into_iter().filter(|e| sim[*e].target_entity_id == Some(pokemon) && sim[*e].team != team).collect();
            let charm_duration = by_stars(&[1000.0, 2000.0, 3000.0, 5000.0], sim[pokemon].stars, 5000.0);
            for enemy in enemies_targeting_pokemon {
                status::trigger_charm(sim, enemy, charm_duration, Some(pokemon), false);
            }
            pokemon.move_to(sim, cell_to_jump.x, cell_to_jump.y, false);
            let shield = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
            pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FOLLOW_ME, FollowMeStrategy);
}
