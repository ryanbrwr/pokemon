//! port of core/effects/passives.ts:PassiveEffects[Passive.AEGISLASH]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnResurrectionEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::AEGISLASH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:AEGISLASH/0", || {
        OnResurrectionEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            if sim[pokemon].name == Pkm::AEGISLASH_BLADE {
                // preserve the stat changes of blade form when resurrecting
                pokemon.add_attack(sim, 10.0, pokemon, 0.0, false, false);
                pokemon.add_defense(sim, -5.0, pokemon, 0.0, false, false);
                pokemon.add_special_defense(sim, -5.0, pokemon, 0.0, false, false);
            }
        })
    }))]
}
