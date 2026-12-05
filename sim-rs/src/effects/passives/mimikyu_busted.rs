//! port of core/effects/passives.ts:PassiveEffects[Passive.MIMIKYU_BUSTED] (MimikyuBustedResurrectionEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::{transform_to_busted_mimikyu, PassiveRegistry};
use crate::effects::{EffectDecl, OnResurrectionEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::MIMIKYU_BUSTED, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passives:MimikyuBustedResurrectionEffect", || {
        OnResurrectionEffect::new(Some(Origin::Passive(Passive::MIMIKYU_BUSTED)), |sim, args| {
            let pokemon = args.pokemon;
            let r = sim[pokemon].ref_to_board_pokemon;
            // a unit that starts in this form already gets these stats from resurrect()
            if sim[pokemon].name == Pkm::MIMIKYU_BUSTED && sim[r].name != Pkm::MIMIKYU_BUSTED {
                transform_to_busted_mimikyu(sim, pokemon); // reapply busted mimikyu buffs on resurrect
            }
        })
    }))]
}
