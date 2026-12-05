//! port of core/abilities/grudge-dive.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::{Ability, AttackType, Item};
use crate::js::{self, by_stars};

pub struct GrudgeDiveStrategy;

impl AbilityStrategy for GrudgeDiveStrategy {
    // port of grudge-dive.ts:GrudgeDiveStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 90.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        let recoil = js::round(sim[pokemon].max_hp * 0.1);
        let damage_per_fallen_ally = by_stars(&[5.0, 10.0, 15.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        let nb_fallen_allies = board::get_fallen_allies_count(sim, pokemon);
        target.handle_special_damage(sim, damage + nb_fallen_allies * damage_per_fallen_ally, AttackType::SPECIAL, Some(pokemon), crit, true);
        if !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
            pokemon.handle_special_damage(sim, recoil, AttackType::PHYSICAL, Some(pokemon), false, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GRUDGE_DIVE, GrudgeDiveStrategy);
}
