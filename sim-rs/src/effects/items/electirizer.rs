//! port of core/effects/items.ts:ItemEffects[Item.ELECTIRIZER]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::ELECTIRIZER, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:ELECTIRIZER/0", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            if let Some(target) = args.target {
                if args.is_attack_successful && sim[pokemon].count.attack_count % 3.0 == 0.0 {
                    status::trigger_paralysis(sim, target, 2000.0, Some(pokemon), false);
                }
            }
        })
    }))]
}
