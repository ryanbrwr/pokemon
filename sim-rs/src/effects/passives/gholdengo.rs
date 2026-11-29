//! port of core/effects/passives.ts:PassiveEffects[Passive.GHOLDENGO]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
#[allow(unused_imports)]
use crate::effects::{EffectDecl, OnSpawnEffect, Origin};
use crate::enums::*;
use crate::models::status;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::GHOLDENGO, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:GHOLDENGO/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            if let Some(p) = entity.player(sim) {
                if sim.players[p].money >= sim.players[p].max_interest * 10.0 {
                    status::trigger_rune_protect(sim, entity, 60000.0, Some(entity));
                }
            }
        })
    }))]
}
