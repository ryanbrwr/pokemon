//! port of core/abilities/meteor-mash.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct MeteorMashStrategy;

impl AbilityStrategy for MeteorMashStrategy {
    // port of meteor-mash.ts:MeteorMashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let nb_hits = 3 + if sim[pokemon].status.psychic_field { 1 } else { 0 };
        let damage = js::round(sim[pokemon].atk * by_stars(&[100.0, 120.0, 140.0, 200.0], sim[pokemon].stars, 200.0) / 100.0);
        for _ in 0..nb_hits {
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            pokemon.add_attack(sim, 2.0, pokemon, 0.0, false, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::METEOR_MASH, MeteorMashStrategy);
}
