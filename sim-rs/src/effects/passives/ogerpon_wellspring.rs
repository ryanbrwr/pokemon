//! port of core/effects/passives.ts:PassiveEffects[Passive.OGERPON_WELLSPRING] (ogerponMaskDropEffect(WELLSPRING_MASK, OGERPON_WELLSPRING_MASK, OGERPON_WELLSPRING))
use crate::core::simulation::Simulation;
use crate::effects::passives::{add_pokemon_played, set_name_and_index, PassiveRegistry};
use crate::effects::{EffectDecl, OnShieldDepletedEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::OGERPON_WELLSPRING, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:OGERPON_WELLSPRING/0", || {
        OnShieldDepletedEffect::new(Some(Origin::Item(Item::WELLSPRING_MASK)), |sim, args| {
            let pokemon = args.pokemon;
            if sim[pokemon].name == Pkm::OGERPON_WELLSPRING_MASK && sim[pokemon].items.has(Item::WELLSPRING_MASK) {
                set_name_and_index(sim, pokemon, Pkm::OGERPON_WELLSPRING);
                pokemon.remove_item(sim, Item::WELLSPRING_MASK, false);
                if let Some(p) = pokemon.player(sim) {
                    add_pokemon_played(sim, p, Pkm::OGERPON_WELLSPRING);
                }
            }
        })
    }))]
}
