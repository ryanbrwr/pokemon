//! port of core/effects/passives.ts:PassiveEffects[Passive.HISUIAN_QWILFISH]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::HISUIAN_QWILFISH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:HISUIAN_QWILFISH/0", || {
        OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| pokemon.add_stack(sim, 1.0))
    }))]
}
