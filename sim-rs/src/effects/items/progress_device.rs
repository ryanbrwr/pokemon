//! port of core/effects/items.ts:ItemEffects[Item.PROGRESS_DEVICE] (+ class ProgressDeviceEffect)
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{Effect, EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect, Origin, PeriodicEffect};
use crate::enums::Item;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::PROGRESS_DEVICE, decls);
}

// port of items.ts:ProgressDeviceEffect (PeriodicEffect with callImmediately = true)
fn progress_device_effect() -> Rc<dyn Effect> {
    let saved_hp = Cell::new(0.0);
    let stacks = Cell::new(0.0);
    Rc::new(PeriodicEffect {
        origin: Some(Origin::Item(Item::PROGRESS_DEVICE)),
        interval_ms: 5000.0,
        timer: Cell::new(0.0),
        count: Cell::new(0.0),
        class_name: "ProgressDeviceEffect",
        f: Box::new(move |sim, pokemon, _this| {
            if saved_hp.get() == 0.0 {
                saved_hp.set(sim[pokemon].hp);
            } else if stacks.get() < 5.0 {
                stacks.set(stacks.get() + 1.0);
                let hp_diff = saved_hp.get() - sim[pokemon].hp;
                if hp_diff > 0.0 {
                    pokemon.handle_heal(sim, hp_diff, pokemon, 0.0, false);
                }
            }
        }),
    })
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:PROGRESS_DEVICE/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects_set.add(progress_device_effect());
            })
        })),
        EffectDecl::Instance(sim.singleton("item:PROGRESS_DEVICE/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                for effect in sim[pokemon].effects_set.values() {
                    if effect.class_name() == "ProgressDeviceEffect" {
                        sim[pokemon].effects_set.delete(&effect);
                        break;
                    }
                }
            })
        })),
    ]
}
