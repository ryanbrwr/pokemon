//! port of core/effects/passives.ts:PassiveEffects[Passive.QWILFISH] (QwilfishPassiveEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnDamageReceivedEffect, Origin};
use crate::enums::*;
use crate::models::status;
use crate::utils::distance::distance_c;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::QWILFISH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:QWILFISH/0", || {
        OnDamageReceivedEffect::new(Some(Origin::Passive(Passive::QWILFISH)), |sim, args| {
            let pokemon = args.pokemon;
            let Some(attacker) = args.attacker else { return };
            if args.attack_type == Some(AttackType::PHYSICAL)
                && !args.is_retaliation
                && !sim[attacker].items.has(Item::PROTECTIVE_PADS)
                && distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[attacker].position_x, sim[attacker].position_y) == 1
            {
                let damage = 5.0;
                attacker.handle_damage(sim, damage, AttackType::TRUE, Some(pokemon), true, false);
                if sim.chance(0.3, Some(pokemon)) {
                    status::trigger_poison(sim, attacker, 3000.0, Some(pokemon));
                }
            }
        })
    }))]
}
