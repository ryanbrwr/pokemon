//! port of core/effects/dishes.ts:DishEffects[Item.MUSHROOMS]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::EffectDecl;
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::MUSHROOMS, decls);
}

fn decls(_sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![]
}
