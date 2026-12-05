//! port of core/effects/passives.ts:PassiveEffects[Passive.DARMANITAN_ZEN] (DarmanitanZenOnHitEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::{transform_to_darmanitan_zen, PassiveRegistry};
use crate::effects::{EffectDecl, OnHitEffect, OnResurrectionEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::DARMANITAN_ZEN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:DARMANITAN_ZEN/0", || {
            OnHitEffect::new(Some(Origin::Passive(Passive::DARMANITAN_ZEN)), |sim, args| {
                args.attacker.handle_heal(sim, args.total_taken_damage, args.attacker, 0.0, false);
            })
        })),
        // port of passives.ts:DarmanitanZenResurrectionEffect
        EffectDecl::Instance(sim.singleton("passives:DarmanitanZenResurrectionEffect", || {
            OnResurrectionEffect::new(Some(Origin::Passive(Passive::DARMANITAN_ZEN)), |sim, args| {
                let pokemon = args.pokemon;
                let r = sim[pokemon].ref_to_board_pokemon;
                if sim[pokemon].name == Pkm::DARMANITAN_ZEN && sim[r].name != Pkm::DARMANITAN_ZEN {
                    transform_to_darmanitan_zen(sim, pokemon);
                }
            })
        })),
    ]
}
