//! port of core/effects/items.ts:ItemEffects[Item.SPELL_TAG]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnDeathEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SPELL_TAG, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:SPELL_TAG/0", || {
        OnDeathEffect::new(None, |sim, args| {
            if let Some(attacker) = args.attacker {
                status::trigger_curse(sim, attacker, 10000.0);
            }
        })
    }))]
}
