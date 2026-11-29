//! port of core/abilities/heart-swap.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct HeartSwapStrategy;

impl AbilityStrategy for HeartSwapStrategy {

    // port of heart-swap.ts:HeartSwapStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let boost_spe_def = js::at_least(0.0, sim[target].spe_def - sim[target].base_spe_def);
        let boost_ap = sim[target].ap;
        let spe_def_lost = sim[target].spe_def - sim[target].base_spe_def;
        let ap_lost = sim[target].ap;
        let damage = by_stars(&[60.0, 80.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if !sim[target].items.has(Item::TWIST_BAND) {
            target.add_special_defense(sim, -spe_def_lost, pokemon, 0.0, false, false);
            target.add_ability_power(sim, -ap_lost, pokemon, 0.0, false, false);
            pokemon.add_special_defense(sim, boost_spe_def, pokemon, 0.0, false, false);
            pokemon.add_ability_power(sim, boost_ap, pokemon, 0.0, false, false);
        }
        status::transfer_negative_status(sim, pokemon, target);
        status::clear_negative_status(sim, pokemon, Some(pokemon));
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HEART_SWAP, HeartSwapStrategy);
}
