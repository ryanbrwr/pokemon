//! port of core/effects/items.ts:ItemEffects[Item.AQUA_EGG]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::AQUA_EGG, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:AQUA_EGG/0", || {
        OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
            let max_pp = sim[pokemon].max_pp;
            let pp_regained = js::at_most(max_pp - 10.0, js::round(0.2 * max_pp + 2.0 * sim[pokemon].count.ult));
            pokemon.add_pp(sim, pp_regained, pokemon, 0.0, false);
        })
    }))]
}
