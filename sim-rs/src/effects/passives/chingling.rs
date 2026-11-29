//! port of core/effects/passives.ts:PassiveEffects[Passive.CHINGLING] (chinglingCountCastsEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect, OnSimulationStartEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::CHINGLING, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:CHINGLING/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::CHINGLING)), |sim, args| {
            let entity = args.entity;
            if entity.player(sim).is_none() {
                return;
            }
            for pkm in sim.team_values(args.team) {
                let e = OnAbilityCastEffect::new(None, move |sim, _pokemon, _target, _crit| entity.add_stack(sim, 1.0));
                sim[pkm].effects_set.add(e);
            }
        })
    }))]
}
