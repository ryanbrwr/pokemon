//! port of core/abilities/abilities.ts:KnowledgeThiefStrategy
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct KnowledgeThiefStrategy;

impl AbilityStrategy for KnowledgeThiefStrategy {
    // port of abilities.ts:KnowledgeThiefStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        let skill = target.map(|t| sim[t].skill);
        match skill {
            Some(s) if !crate::data::data().inimitable_abilities.contains(&s) => {
                crate::abilities::process(sim, s, pokemon, target, crit, false);
            }
            _ => default_process(sim, pokemon, target, crit, false),
        }
        if let Some(p) = pokemon.player(sim) {
            if !pokemon.is_ghost_opponent(sim) {
                let xp_gain = by_stars(&[1.0, 1.0, 1.0, 2.0, 3.0], sim[pokemon].stars, 3.0);
                let xp_actually_gained = crate::models::player::add_experience(sim, p, xp_gain);
                pokemon.add_stack(sim, xp_actually_gained);
            }
        }
    }
}




pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::KNOWLEDGE_THIEF, KnowledgeThiefStrategy);
}
