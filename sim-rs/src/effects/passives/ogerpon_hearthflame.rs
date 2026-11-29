//! port of core/effects/passives.ts:PassiveEffects[Passive.OGERPON_HEARTHFLAME] (ogerponMaskDropEffect(HEARTHFLAME_MASK, OGERPON_HEARTHFLAME_MASK, OGERPON_HEARTHFLAME))
use crate::core::simulation::Simulation;
use crate::effects::passives::{add_pokemon_played, set_name_and_index, PassiveRegistry};
use crate::effects::{EffectDecl, OnShieldDepletedEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::OGERPON_HEARTHFLAME, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:OGERPON_HEARTHFLAME/0", || {
        OnShieldDepletedEffect::new(Some(Origin::Item(Item::HEARTHFLAME_MASK)), |sim, args| {
            let pokemon = args.pokemon;
            if sim[pokemon].name == Pkm::OGERPON_HEARTHFLAME_MASK && sim[pokemon].items.has(Item::HEARTHFLAME_MASK) {
                set_name_and_index(sim, pokemon, Pkm::OGERPON_HEARTHFLAME);
                pokemon.remove_item(sim, Item::HEARTHFLAME_MASK, false);
                if let Some(p) = pokemon.player(sim) {
                    add_pokemon_played(sim, p, Pkm::OGERPON_HEARTHFLAME);
                }
            }
        })
    }))]
}
