//! port of core/abilities/cavernous-chomp.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct CavernousChompStrategy;

impl AbilityStrategy for CavernousChompStrategy {
    // port of cavernous-chomp.ts:CavernousChompStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        let r = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if r.death {
            let enraged_duration = by_stars(&[1000.0, 2000.0, 3000.0], sim[pokemon].stars, 3000.0);
            status::trigger_rage(sim, pokemon, enraged_duration);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CAVERNOUS_CHOMP, CavernousChompStrategy);
}
