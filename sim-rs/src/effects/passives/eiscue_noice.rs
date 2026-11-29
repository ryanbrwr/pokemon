//! port of core/effects/passives.ts:PassiveEffects[Passive.EISCUE_NOICE]
use crate::core::simulation::Simulation;
use crate::effects::passives::{transform_to_ice_face, PassiveRegistry};
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::EISCUE_NOICE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:EISCUE_NOICE/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::EISCUE_NOICE)), |sim, args| {
            if sim.weather == Weather::SNOW {
                transform_to_ice_face(sim, args.entity, true);
            }
        })
    }))]
}
