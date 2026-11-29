//! port of core/abilities/night-shade.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct NightShadeStrategy;

impl AbilityStrategy for NightShadeStrategy {
    // port of night-shade.ts:NightShadeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let flat_damage_percent = by_stars(&[0.125, 0.165, 0.25, 0.35], sim[pokemon].stars, 0.35);
        let flat_damage = flat_damage_percent * sim[target].max_hp;
        let damage_with_ap = js::ceil(flat_damage * (2.0 + sim[pokemon].ap / 100.0));
        target.handle_special_damage(sim, damage_with_ap, AttackType::TRUE, Some(pokemon), crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::NIGHT_SHADE, NightShadeStrategy);
}
