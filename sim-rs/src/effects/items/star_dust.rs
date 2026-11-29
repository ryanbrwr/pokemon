//! port of core/effects/items.ts:ItemEffects[Item.STAR_DUST]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::STAR_DUST, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:STAR_DUST/0", || {
        OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
            let v = js::round(0.5 * sim[pokemon].max_pp);
            pokemon.add_shield(sim, v, pokemon, 0.0, false);
            sim[pokemon].count.star_dust_count += 1.0;
        })
    }))]
}
