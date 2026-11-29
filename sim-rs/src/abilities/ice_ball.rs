//! port of core/abilities/ice-ball.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct IceBallStrategy;

impl AbilityStrategy for IceBallStrategy {
    // port of ice-ball.ts:IceBallStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let base_damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let multiplier = by_stars(&[0.5, 1.0, 1.5, 3.0], sim[pokemon].stars, 3.0);
        let spe_def_boost = 10.0;
        pokemon.add_special_defense(sim, spe_def_boost, pokemon, 0.0, false, false);
        let damage = base_damage + multiplier * sim[pokemon].spe_def;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ICE_BALL, IceBallStrategy);
}
