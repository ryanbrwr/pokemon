//! port of core/effects/items.ts:ItemEffects[Item.SCOPE_LENS]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SCOPE_LENS, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:SCOPE_LENS/0", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            if let (true, Some(target), true) = (args.crit, args.target, args.is_attack_successful) {
                let pp_stolen = js::at_most(sim[target].pp, 10.0);
                pokemon.add_pp(sim, pp_stolen, pokemon, 0.0, false);
                target.add_pp(sim, -pp_stolen, pokemon, 0.0, false);
                sim[target].count.mana_burn_count += 1.0;
            }
        })
    }))]
}
