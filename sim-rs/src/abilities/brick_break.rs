//! port of core/abilities/brick-break.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct BrickBreakStrategy;

impl AbilityStrategy for BrickBreakStrategy {
    // port of brick-break.ts:BrickBreakStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage_multiplier = by_stars(&[1.5, 1.5, 1.5, 3.0], sim[pokemon].stars, 3.0);
        let damage = damage_multiplier * sim[pokemon].atk;
        let s = &mut sim[target].status;
        if s.protect {
            s.protect = false;
            s.protect_cooldown = 0.0;
        }
        if s.reflect {
            s.reflect = false;
            s.reflect_cooldown = 0.0;
        }
        if s.magic_bounce {
            s.magic_bounce = false;
            s.magic_bounce_cooldown = 0.0;
        }
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
        status::trigger_armor_reduction(sim, target, 4000.0);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BRICK_BREAK, BrickBreakStrategy);
}
