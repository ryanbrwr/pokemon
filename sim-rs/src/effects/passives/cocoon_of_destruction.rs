//! port of core/effects/passives.ts:PassiveEffects[Passive.COCOON_OF_DESTRUCTION]
use crate::core::simulation::Simulation;
use crate::effects::passives::{restore_yveltal, PassiveRegistry};
use crate::effects::{EffectDecl, OnHealReceivedEffect, OnResurrectionEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::COCOON_OF_DESTRUCTION, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:COCOON_OF_DESTRUCTION/0", || {
            OnHealReceivedEffect::new(Some(Origin::Passive(Passive::COCOON_OF_DESTRUCTION)), |sim, args| {
                let pokemon = args.pokemon;
                if sim[pokemon].hp >= 0.5 * sim[pokemon].max_hp {
                    restore_yveltal(sim, pokemon);
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("passive:COCOON_OF_DESTRUCTION/1", || {
            OnResurrectionEffect::new(Some(Origin::Passive(Passive::COCOON_OF_DESTRUCTION)), |sim, args| {
                restore_yveltal(sim, args.pokemon);
            })
        })),
    ]
}
