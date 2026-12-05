//! port of core/effects/items.ts:ItemEffects[Item.GREEN_ORB] (+ class GreenOrbEffect)
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{Effect, EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect, Origin, PeriodicEffect};
use crate::enums::Item;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::GREEN_ORB, decls);
}

// port of items.ts:GreenOrbEffect
fn green_orb_effect() -> Rc<dyn Effect> {
    Rc::new(PeriodicEffect {
        origin: Some(Origin::Item(Item::GREEN_ORB)),
        interval_ms: 2000.0,
        timer: Cell::new(2000.0),
        count: Cell::new(0.0),
        class_name: "GreenOrbEffect",
        f: Box::new(|sim, pokemon, _this| {
            let adjacent_cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, true);
            for cell in adjacent_cells {
                if let Some(v) = cell.value {
                    if sim[v].team == sim[pokemon].team {
                        let heal = 0.05 * sim[v].max_hp;
                        let r = v.handle_heal(sim, heal, pokemon, 0.0, false);
                        if r.overheal > 0.0 {
                            v.add_pp(sim, 0.3 * r.overheal, pokemon, 0.0, false);
                        }
                    }
                }
            }
        }),
    })
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:GREEN_ORB/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects_set.add(green_orb_effect());
            })
        })),
        EffectDecl::Instance(sim.singleton("item:GREEN_ORB/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                for effect in sim[pokemon].effects_set.values() {
                    if effect.class_name() == "GreenOrbEffect" {
                        sim[pokemon].effects_set.delete(&effect);
                        break;
                    }
                }
            })
        })),
    ]
}
