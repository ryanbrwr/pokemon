//! port of core/abilities/judgement.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct JudgementStrategy;

impl AbilityStrategy for JudgementStrategy {
    // port of judgement.ts:JudgementStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let mut synergy_levels_count = 0.0;
        if let Some(player) = pokemon.player(sim) {
            for t in sim[pokemon].types.values() {
                synergy_levels_count += sim.players[player].synergy(t);
            }
        }
        let damage = by_stars(&[10.0, 10.0, 10.0, 20.0], sim[pokemon].stars, 20.0) * synergy_levels_count;
        if let Some(target) = target {
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::JUDGEMENT, JudgementStrategy);
}
