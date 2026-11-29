//! port of core/abilities/sacred-sword-iron.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SacredSwordIronStrategy;

impl AbilityStrategy for SacredSwordIronStrategy {
    // port of sacred-sword-iron.ts:SacredSwordIronStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let nb_fallen_allies = board::get_fallen_allies_count(sim, pokemon);
        let base_dmg = by_stars(&[40.0, 60.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let per_fallen_dmg = by_stars(&[15.0, 15.0, 15.0, 30.0], sim[pokemon].stars, 30.0);
        let damage = base_dmg + per_fallen_dmg * nb_fallen_allies;
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SACRED_SWORD_IRON, SacredSwordIronStrategy);
}
