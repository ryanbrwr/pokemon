//! port of core/effects/items.ts:ItemEffects[Item.MACH_RIBBON] (+ class MachRibbonEffect)
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{downcast, Effect, EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect, Origin, PeriodicEffect};
use crate::enums::Item;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::MACH_RIBBON, decls);
}

// port of items.ts:MachRibbonEffect
fn mach_ribbon_effect() -> Rc<dyn Effect> {
    Rc::new(PeriodicEffect {
        origin: Some(Origin::Item(Item::MACH_RIBBON)),
        interval_ms: 3000.0,
        timer: Cell::new(3000.0),
        count: Cell::new(0.0),
        class_name: "MachRibbonEffect",
        f: Box::new(|sim, pokemon, _this| {
            pokemon.add_speed(sim, 20.0, pokemon, 0.0, false, false);
            sim[pokemon].count.mach_ribbon_count += 1.0;
            if sim[pokemon].count.mach_ribbon_count >= 10.0 {
                if let Some(player) = pokemon.player(sim) {
                    crate::effects::passives::add_title(sim, player, "TOP_GUN");
                }
            }
        }),
    })
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:MACH_RIBBON/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects_set.add(mach_ribbon_effect());
            })
        })),
        EffectDecl::Instance(sim.singleton("item:MACH_RIBBON/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                for effect in sim[pokemon].effects_set.values() {
                    if effect.class_name() == "MachRibbonEffect" {
                        let count = downcast::<PeriodicEffect>(&effect).map(|e| e.count.get()).unwrap_or(0.0);
                        pokemon.add_speed(sim, -20.0 * count, pokemon, 0.0, false, false);
                        sim[pokemon].effects_set.delete(&effect);
                        sim[pokemon].count.mach_ribbon_count = 0.0;
                        break;
                    }
                }
            })
        })),
    ]
}
