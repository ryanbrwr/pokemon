//! port of core/effects/passives.ts:PassiveEffects[Passive.TADBULB]
use crate::core::simulation::Simulation;
use crate::effects::passives::{supercharge_tadbulb, PassiveRegistry};
use crate::effects::{EffectDecl, OnDamageReceivedEffect, OnSimulationStartEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::TADBULB, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:TADBULB/0", || {
            OnSimulationStartEffect::new(None, |sim, args| {
                if sim[args.entity].status.light {
                    supercharge_tadbulb(sim, args.entity);
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("passive:TADBULB/1", || {
            OnDamageReceivedEffect::new(None, |sim, args| {
                if args.damage_before_reduction >= 50.0 && !args.is_retaliation {
                    supercharge_tadbulb(sim, args.pokemon);
                }
            })
        })),
    ]
}
