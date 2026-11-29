//! port of core/abilities/sacred-sword-cavern.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::pokemon_entity::Team;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SacredSwordCavernStrategy;

impl AbilityStrategy for SacredSwordCavernStrategy {
    // port of sacred-sword-cavern.ts:SacredSwordCavernStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let team = sim[pokemon].team;
        let number_of_enemies_in_our_side = sim
            .board
            .entities()
            .into_iter()
            .filter(|c| sim[*c].team != team && if team == Team::BLUE_TEAM { sim[*c].position_y < 3 } else { sim[*c].position_y > 2 })
            .count() as f64;
        let base_dmg = by_stars(&[40.0, 60.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let per_enemy_dmg = by_stars(&[20.0, 20.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        let damage = base_dmg + per_enemy_dmg * number_of_enemies_in_our_side;
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SACRED_SWORD_CAVERN, SacredSwordCavernStrategy);
}
