//! port of core/effects/passives.ts:PassiveEffects[Passive.OGERPON_TEAL] (ogerponMaskDropEffect(TEAL_MASK, OGERPON_TEAL_MASK, OGERPON_TEAL))
use crate::core::simulation::Simulation;
use crate::effects::passives::{add_pokemon_played, set_name_and_index, PassiveRegistry};
use crate::effects::{EffectDecl, OnShieldDepletedEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::OGERPON_TEAL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:OGERPON_TEAL/0", || {
        OnShieldDepletedEffect::new(Some(Origin::Item(Item::TEAL_MASK)), |sim, args| {
            let pokemon = args.pokemon;
            if sim[pokemon].name == Pkm::OGERPON_TEAL_MASK && sim[pokemon].items.has(Item::TEAL_MASK) {
                set_name_and_index(sim, pokemon, Pkm::OGERPON_TEAL);
                pokemon.remove_item(sim, Item::TEAL_MASK, false);
                if let Some(p) = pokemon.player(sim) {
                    add_pokemon_played(sim, p, Pkm::OGERPON_TEAL);
                }
            }
        })
    }))]
}
