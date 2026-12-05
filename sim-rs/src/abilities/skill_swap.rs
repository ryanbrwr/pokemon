//! port of core/abilities/abilities.ts:SkillSwapStrategy
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;

pub struct SkillSwapStrategy;

impl AbilityStrategy for SkillSwapStrategy {
    // port of abilities.ts:SkillSwapStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let skill = sim[target].skill;
        if !crate::data::data().inimitable_abilities.contains(&skill) {
            sim[pokemon].skill = skill;
            // target.refToBoardPokemon is always set for an entity
            let tref = sim[target].ref_to_board_pokemon;
            sim[pokemon].max_pp = sim[tref].max_pp;
            let pref = sim[pokemon].ref_to_board_pokemon;
            if !(sim[pref].skill == Ability::SKETCH && sim[pref].tm == Ability::DEFAULT) {
                sim[pref].skill = skill;
                sim[pref].max_pp = sim[target].max_pp;
            }
            crate::abilities::process(sim, skill, pokemon, Some(target), crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SKILL_SWAP, SkillSwapStrategy);
}
