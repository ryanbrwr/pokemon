//! port of core/abilities/grudge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct GrudgeStrategy;

impl AbilityStrategy for GrudgeStrategy {
    // port of grudge.ts:GrudgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let duration = 3000.0;
        let damage = by_stars(&[18.0, 36.0, 52.0, 104.0], sim[pokemon].stars, 104.0);
        status::trigger_silence(sim, target, duration, Some(pokemon));
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|e| sim[*e].team != team && sim[*e].status.silence).collect();
        for enemy in enemies {
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GRUDGE, GrudgeStrategy);
}
