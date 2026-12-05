//! port of core/effects/passives.ts:PassiveEffects[Passive.BOMBIRDIER]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnMoveEffect};
use crate::enums::*;
use crate::utils::distance::distance_c;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::BOMBIRDIER, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:BOMBIRDIER/0", || {
        OnMoveEffect::new(None, |sim, pokemon, old_x, old_y, new_x, new_y| {
            if distance_c(old_x, old_y, new_x, new_y) > 1 {
                // dash or fly away
                let crit = if sim[pokemon].effects.has(EffectEnum::ABILITY_CRIT) {
                    let p = sim[pokemon].crit_chance / 100.0;
                    sim.chance(p, Some(pokemon))
                } else {
                    false
                };
                let _ = crit;
                // rockyPayloadEffect (core/abilities/rocky-payload.ts) belongs to the abilities port
                sim.unsupported("passive:BOMBIRDIER:rockyPayloadEffect");
            }
        })
    }))]
}
