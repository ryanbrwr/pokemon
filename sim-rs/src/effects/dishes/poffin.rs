//! port of core/effects/dishes.ts:DishEffects[Item.POFFIN]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::{Item, BERRIES};

pub fn register(r: &mut DishRegistry) {
    r.add(Item::POFFIN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:POFFIN/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            entity.add_shield(sim, 100.0, entity, 0.0, false);
            if !entity.is_ghost_opponent(sim) && [Item::GOLDEN_NANAB_BERRY, Item::GOLDEN_PINAP_BERRY, Item::GOLDEN_RAZZ_BERRY].iter().all(|item| sim[entity].items.has(*item)) {
                if let Some(player) = entity.player(sim) {
                    crate::effects::passives::add_title(sim, player, "POFFIN_MASTER");
                }
            }
            let berries: Vec<Item> = sim[entity].items.values().into_iter().filter(|i| BERRIES.contains(i)).collect();
            for item in berries {
                entity.eat_berry(sim, item, None, true, 0.0, false);
            }
        })
    }))]
}
