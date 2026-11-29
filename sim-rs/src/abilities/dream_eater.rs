//! port of core/abilities/dream-eater.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::core::pokemon_state;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct DreamEaterStrategy;

impl AbilityStrategy for DreamEaterStrategy {
    // port of dream-eater.ts:DreamEaterStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let team = sim[pokemon].team;
        let sleeping_target = board::find(sim, |_x, _y, entity| sim[entity].status.sleep && sim[entity].team != team);
        if let Some(sleeping_target) = sleeping_target {
            if let Some(coord) = pokemon_state::get_nearest_available_place_coordinates(sim, sleeping_target, Some(1.0)) {
                pokemon.move_to(sim, coord.x, coord.y, false);
            }
            let damage = by_stars(&[45.0, 90.0, 150.0, 250.0], sim[pokemon].stars, 250.0);
            let r = sleeping_target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            pokemon.handle_heal(sim, r.taken_damage, pokemon, 0.0, false);
        } else {
            let mut candidates: Vec<Eid> = vec![];
            if let Some(t) = target {
                candidates.push(t);
            }
            candidates.extend(sim.board.entities().into_iter().filter(|e| sim[*e].team != team));
            let target_that_can_sleep = candidates.into_iter().find(|e| {
                let s = &sim[*e].status;
                !s.rune_protect && !s.skydiving && !sim[*e].effects.has(EffectEnum::IMMUNITY_SLEEP) && s.cc_cooldown <= 0.0
            });
            if let Some(t) = target_that_can_sleep {
                let duration = js::round(by_stars(&[3000.0, 4000.0, 5000.0, 6000.0], sim[pokemon].stars, 6000.0) * (1.0 + sim[pokemon].ap / 100.0));
                status::trigger_sleep(sim, t, duration);
                sim[pokemon].pp = sim[pokemon].max_pp;
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DREAM_EATER, DreamEaterStrategy);
}
