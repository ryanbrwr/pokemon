//! port of core/abilities/transe.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::data::data;
use crate::enums::{Ability, EffectEnum, Passive, Pkm};
use crate::js::{self, at_least};

pub struct TranseStrategy;

impl AbilityStrategy for TranseStrategy {
    // port of transe.ts:TranseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        if sim[pokemon].name == Pkm::GALARIAN_DARMANITAN_ZEN {
            sim[pokemon].index = data().units[&Pkm::GALARIAN_DARMANITAN].index;
            sim[pokemon].name = Pkm::GALARIAN_DARMANITAN;
            pokemon.change_passive(sim, Passive::GALARIAN_DARMANITAN);
            sim[pokemon].status.tree = false;
            sim[pokemon].status.untargettable = false;
            pokemon.add_attack(sim, -6.0, pokemon, 0.0, false, false);
            pokemon.add_speed(sim, 60.0, pokemon, 0.0, false, false);
        } else {
            sim[pokemon].index = data().units[&Pkm::DARMANITAN].index;
            sim[pokemon].name = Pkm::DARMANITAN;
            pokemon.change_passive(sim, Passive::DARMANITAN);
            pokemon.add_attack(sim, 10.0, pokemon, 0.0, false, false);
            pokemon.add_speed(sim, 20.0, pokemon, 0.0, false, false);
            pokemon.add_defense(sim, -6.0, pokemon, 0.0, false, false);
            pokemon.add_special_defense(sim, -6.0, pokemon, 0.0, false, false);
            let r = sim[pokemon].range;
            sim[pokemon].range = at_least(1.0, r - 4.0);
            sim[pokemon].effects.delete(EffectEnum::SPECIAL_ATTACKS);
        }
        sim[pokemon].skill = Ability::HEADBUTT;
        let heal = js::round(0.3 * sim[pokemon].max_hp);
        pokemon.handle_heal(sim, heal, pokemon, 0.0, false);
        pokemon.to_moving_state(sim);
        sim[pokemon].cooldown = 0.0;
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TRANSE, TranseStrategy);
}
