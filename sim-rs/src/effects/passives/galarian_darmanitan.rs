//! port of core/effects/passives.ts:PassiveEffects[Passive.GALARIAN_DARMANITAN] (GalarianDarmanitanZenTransformEffects)
use crate::core::simulation::Simulation;
use crate::effects::passives::{transform_to_galarian_darmanitan_zen, PassiveRegistry};
use crate::effects::{EffectDecl, OnDamageReceivedEffect, OnResurrectionEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::GALARIAN_DARMANITAN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:GALARIAN_DARMANITAN/0", || {
            OnDamageReceivedEffect::new(Some(Origin::Passive(Passive::GALARIAN_DARMANITAN)), |sim, args| {
                let pokemon = args.pokemon;
                if sim[pokemon].hp < 0.3 * sim[pokemon].max_hp && sim[pokemon].passive == Passive::GALARIAN_DARMANITAN {
                    transform_to_galarian_darmanitan_zen(sim, pokemon);
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("passive:GALARIAN_DARMANITAN/1", || {
            OnResurrectionEffect::new(Some(Origin::Passive(Passive::GALARIAN_DARMANITAN)), |sim, args| {
                if sim[args.pokemon].name == Pkm::GALARIAN_DARMANITAN_ZEN {
                    transform_to_galarian_darmanitan_zen(sim, args.pokemon);
                }
            })
        })),
    ]
}
