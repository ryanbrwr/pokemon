//! port of core/effects/dishes.ts:DishEffects[Item.SPINDA_COCKTAIL]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::SPINDA_COCKTAIL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:SPINDA_COCKTAIL/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            if sim.chance(0.8, Some(entity)) {
                entity.add_attack(sim, 10.0, entity, 0.0, false, false);
            }
            if sim.chance(0.8, Some(entity)) {
                entity.add_speed(sim, 50.0, entity, 0.0, false, false);
            }
            if sim.chance(0.8, Some(entity)) {
                entity.add_ability_power(sim, 50.0, entity, 0.0, false, false);
            }
            if sim.chance(0.8, Some(entity)) {
                entity.add_shield(sim, 100.0, entity, 0.0, false);
            }
            if !sim.chance(0.8, Some(entity)) {
                status::trigger_confusion(sim, entity, 5000.0, Some(entity), false);
            } else if !sim.chance(0.8, Some(entity)) {
                status::trigger_blinded(sim, entity, 5000.0, Some(entity), false);
            } else if !sim.chance(0.8, Some(entity)) {
                status::trigger_sleep(sim, entity, 5000.0);
            }
        })
    }))]
}
