//! port of core/effects/passives.ts:PassiveEffects[Passive.PYUKUMUKU] (PyukumukuExplodeOnDeathEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnDeathEffect, Origin};
use crate::enums::*;
use crate::js;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::PYUKUMUKU, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:PYUKUMUKU/0", || {
        OnDeathEffect::new(Some(Origin::Passive(Passive::PYUKUMUKU)), |sim, args| {
            let pokemon = args.pokemon;
            let adjcells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
            let damage = js::round(0.5 * sim[pokemon].max_hp);
            for cell in adjcells {
                if let Some(v) = cell.value {
                    if sim[pokemon].team != sim[v].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), false, true);
                    }
                }
            }
        })
    }))]
}
