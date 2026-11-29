//! port of core/effects/items.ts:ItemEffects[Item.SHELL_BELL]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnDamageDealtEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SHELL_BELL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:SHELL_BELL/0", || {
        OnDamageDealtEffect::new(None, |sim, args| {
            let (pokemon, target) = (args.pokemon, args.target);
            if target == pokemon {
                return; // prevent healing from self-inflicted damage (e.g. Flame Orb)
            }
            pokemon.handle_heal(sim, js::ceil(0.33 * args.damage), pokemon, 0.0, false);
        })
    }))]
}
