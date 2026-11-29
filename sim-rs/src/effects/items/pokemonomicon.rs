//! port of core/effects/items.ts:ItemEffects[Item.POKEMONOMICON]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnDamageDealtEffect};
use crate::enums::{AttackType, Item};
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::POKEMONOMICON, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    // items.ts:pokemonomiconOnDamageEffect
    vec![EffectDecl::Instance(sim.singleton("item:POKEMONOMICON/0", || {
        OnDamageDealtEffect::new(None, |sim, args| {
            if args.attack_type == Some(AttackType::SPECIAL) {
                let (pokemon, target) = (args.pokemon, args.target);
                status::trigger_burn(sim, target, 3000.0, Some(pokemon));
                target.add_special_defense(sim, -1.0, pokemon, 0.0, false, false);
            }
        })
    }))]
}
