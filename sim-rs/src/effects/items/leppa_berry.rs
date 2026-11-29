//! port of core/effects/items.ts:ItemEffects[Item.LEPPA_BERRY]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::LEPPA_BERRY, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:LEPPA_BERRY/0", || {
        OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
            pokemon.eat_berry(sim, Item::LEPPA_BERRY, None, false, 0.0, false);
        })
    }))]
}
