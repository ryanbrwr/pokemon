//! port of core/effects/items.ts:ItemEffects[Item.SOUL_DEW] (+ class SoulDewEffect)
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{downcast, Effect, EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect, Origin, PeriodicEffect};
use crate::enums::Item;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SOUL_DEW, decls);
}

// port of items.ts:SoulDewEffect
fn soul_dew_effect() -> Rc<dyn Effect> {
    Rc::new(PeriodicEffect {
        origin: Some(Origin::Item(Item::SOUL_DEW)),
        interval_ms: 1000.0,
        timer: Cell::new(1000.0),
        count: Cell::new(0.0),
        class_name: "SoulDewEffect",
        f: Box::new(|sim, pokemon, _this| {
            pokemon.add_ability_power(sim, 5.0, pokemon, 0.0, false, false);
            pokemon.add_pp(sim, 5.0, pokemon, 0.0, false);
            sim[pokemon].count.soul_dew_count += 1.0;
        }),
    })
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:SOUL_DEW/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects_set.add(soul_dew_effect());
            })
        })),
        EffectDecl::Instance(sim.singleton("item:SOUL_DEW/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                for effect in sim[pokemon].effects_set.values() {
                    if effect.class_name() == "SoulDewEffect" {
                        let count = downcast::<PeriodicEffect>(&effect).map(|e| e.count.get()).unwrap_or(0.0);
                        pokemon.add_ability_power(sim, -5.0 * count, pokemon, 0.0, false, false);
                        sim[pokemon].effects_set.delete(&effect);
                        sim[pokemon].count.soul_dew_count = 0.0;
                        break;
                    }
                }
            })
        })),
    ]
}
