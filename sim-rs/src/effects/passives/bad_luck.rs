//! port of core/effects/passives.ts:PassiveEffects[Passive.BAD_LUCK]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::BAD_LUCK, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:BAD_LUCK/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::BAD_LUCK)), |sim, args| {
            let entity = args.entity;
            for cell in sim.board.for_each_cell() {
                if let Some(pkm) = cell.value {
                    if sim[pkm].team != sim[entity].team {
                        pkm.add_luck(sim, -20.0, pkm, 0.0, false, false);
                    }
                }
            }
        })
    }))]
}
