//! port of core/effects/passives.ts:PassiveEffects[Passive.GUZZLORD]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnKillEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::GUZZLORD, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:GUZZLORD/0", || {
        OnKillEffect::new(None, |sim, args| {
            let attacker = args.attacker;
            if sim[attacker].items.has(Item::CHEF_HAT) {
                let is_doubled = match attacker.player(sim) {
                    Some(p) => crate::effects::passives::has_synergy_trigger_or_more(sim, p, Synergy::GOURMET, 2),
                    None => false,
                };
                attacker.add_ability_power(sim, if is_doubled { 10.0 } else { 5.0 }, attacker, 0.0, false, true);
                attacker.add_max_hp(sim, if is_doubled { 20.0 } else { 10.0 }, attacker, 0.0, false, true);
                attacker.add_stack(sim, if is_doubled { 2.0 } else { 1.0 });
            }
        })
    }))]
}
