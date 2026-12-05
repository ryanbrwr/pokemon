//! port of core/effects/items.ts:ItemEffects[Item.RUNNING_SHOES]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{Effect, EffectDecl, HookKind, OnItemLostInCombatEffect};
use crate::enums::Item;
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::RUNNING_SHOES, decls);
}

/// port of items.ts:RunningShoesOnMoveEffect
pub struct RunningShoesOnMoveEffect {
    pub stacks: Cell<f64>,
}

impl Effect for RunningShoesOnMoveEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnMove
    }
    fn class_name(&self) -> &'static str {
        "RunningShoesOnMoveEffect"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn on_move(&self, sim: &mut Simulation, pkm: crate::core::pokemon_entity::Eid, _old_x: i32, _old_y: i32, _new_x: i32, _new_y: i32) {
        pkm.add_speed(sim, 5.0, pkm, 0.0, false, false);
        self.stacks.set(self.stacks.get() + 1.0);
    }
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        // needs new instance of effect for each pokemon due to internal stack counter
        EffectDecl::factory(|_sim| Rc::new(RunningShoesOnMoveEffect { stacks: Cell::new(0.0) })),
        EffectDecl::Instance(sim.singleton("item:RUNNING_SHOES/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                // upstream reads `Object.values(pokemon.effectsSet)`, which is always [] for a Set,
                // so `stacks` is always 0 here
                let stacks = 0.0;
                pokemon.add_speed(sim, -5.0 * stacks, pokemon, 0.0, false, false);
            })
        })),
    ]
}
