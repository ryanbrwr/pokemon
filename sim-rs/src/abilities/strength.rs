//! port of core/abilities/strength.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct StrengthStrategy;

impl AbilityStrategy for StrengthStrategy {
    // port of strength.ts:StrengthStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let dmg_multiplier = by_stars(&[2.0, 2.0, 2.0, 4.0], sim[pokemon].stars, 4.0);
        let p = &sim[pokemon];
        let damage = dmg_multiplier * (p.atk + p.def + p.spe_def) + p.ap;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STRENGTH, StrengthStrategy);
}
