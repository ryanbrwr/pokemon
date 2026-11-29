//! port of core/effects/passives.ts:PassiveEffects[Passive.PINCURCHIN]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnDamageReceivedEffect};
use crate::enums::*;
use crate::models::status;
use crate::utils::distance::distance_c;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::PINCURCHIN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:PINCURCHIN/0", || {
        OnDamageReceivedEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            if args.attack_type == Some(AttackType::SPECIAL) {
                sim[pokemon].status.electric_field = true;
            }
            if let Some(attacker) = args.attacker {
                if sim[pokemon].status.electric_field && distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[attacker].position_x, sim[attacker].position_y) <= 1 {
                    status::trigger_paralysis(sim, attacker, 2000.0, Some(pokemon), false);
                }
            }
        })
    }))]
}
