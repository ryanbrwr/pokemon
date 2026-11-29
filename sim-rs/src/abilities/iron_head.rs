//! port of core/abilities/iron-head.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct IronHeadStrategy;

impl AbilityStrategy for IronHeadStrategy {
    // port of iron-head.ts:IronHeadStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let buff = by_stars(&[5.0, 10.0, 15.0, 30.0], sim[pokemon].stars, 30.0);
        pokemon.add_defense(sim, buff, pokemon, 1.0, crit, false);
        pokemon.add_special_defense(sim, buff, pokemon, 1.0, crit, false);
        let damage = sim[pokemon].def + sim[pokemon].spe_def;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::IRON_HEAD, IronHeadStrategy);
}
