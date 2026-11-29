//! port of core/effects/passives.ts:PassiveEffects[Passive.MIMIKYU] (MimikuBustedTransformEffects)
use crate::core::simulation::Simulation;
use crate::effects::passives::{transform_to_busted_mimikyu, PassiveRegistry};
use crate::effects::{EffectDecl, OnDamageReceivedEffect, OnResurrectionEffect, Origin};
use crate::enums::*;
use crate::models::status;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::MIMIKYU, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:MIMIKYU/0", || {
            OnDamageReceivedEffect::new(Some(Origin::Passive(Passive::MIMIKYU)), |sim, args| {
                let pokemon = args.pokemon;
                if sim[pokemon].hp / sim[pokemon].max_hp < 0.5 {
                    transform_to_busted_mimikyu(sim, pokemon);
                    status::trigger_protect(sim, pokemon, 1500.0);
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("passive:MIMIKYU/1", || {
            OnResurrectionEffect::new(Some(Origin::Passive(Passive::MIMIKYU)), |sim, args| {
                if sim[args.pokemon].name == Pkm::MIMIKYU_BUSTED {
                    transform_to_busted_mimikyu(sim, args.pokemon); // reapply busted mimikyu buffs on resurrect
                }
            })
        })),
    ]
}
