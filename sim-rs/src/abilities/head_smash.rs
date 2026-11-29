//! port of core/abilities/head-smash.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Item};
use crate::js::by_stars;

pub struct HeadSmashStrategy;

impl AbilityStrategy for HeadSmashStrategy {
    // port of head-smash.ts:HeadSmashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[40.0, 80.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        let recoil = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        if sim[target].status.sleep || sim[target].status.freeze {
            target.handle_special_damage(sim, 9999.0, AttackType::TRUE, Some(pokemon), crit, true);
        } else {
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
        if !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
            pokemon.handle_special_damage(sim, recoil, AttackType::PHYSICAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HEAD_SMASH, HeadSmashStrategy);
}
