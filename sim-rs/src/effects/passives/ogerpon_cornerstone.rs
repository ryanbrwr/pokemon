//! port of core/effects/passives.ts:PassiveEffects[Passive.OGERPON_CORNERSTONE] (ogerponMaskDropEffect(CORNERSTONE_MASK, OGERPON_CORNERSTONE_MASK, OGERPON_CORNERSTONE))
use crate::core::simulation::Simulation;
use crate::effects::passives::{add_pokemon_played, set_name_and_index, PassiveRegistry};
use crate::effects::{EffectDecl, OnShieldDepletedEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::OGERPON_CORNERSTONE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:OGERPON_CORNERSTONE/0", || {
        OnShieldDepletedEffect::new(Some(Origin::Item(Item::CORNERSTONE_MASK)), |sim, args| {
            let pokemon = args.pokemon;
            if sim[pokemon].name == Pkm::OGERPON_CORNERSTONE_MASK && sim[pokemon].items.has(Item::CORNERSTONE_MASK) {
                set_name_and_index(sim, pokemon, Pkm::OGERPON_CORNERSTONE);
                pokemon.remove_item(sim, Item::CORNERSTONE_MASK, false);
                if let Some(p) = pokemon.player(sim) {
                    add_pokemon_played(sim, p, Pkm::OGERPON_CORNERSTONE);
                }
            }
        })
    }))]
}
