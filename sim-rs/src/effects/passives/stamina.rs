//! port of core/effects/passives.ts:PassiveEffects[Passive.STAMINA]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnDamageReceivedEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::STAMINA, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:STAMINA/0", || {
        OnDamageReceivedEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            let shield = 20.0;
            if sim[pokemon].count.damage_received_count % 10.0 == 0.0 {
                pokemon.add_shield(sim, shield, pokemon, 1.0, false);
            }
        })
    }))]
}
