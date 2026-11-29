//! port of core/effects/passives.ts:PassiveEffects[Passive.COMATOSE]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::COMATOSE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:COMATOSE/0", || {
        OnSpawnEffect::new(None, |sim, pkm, _player, _is_spawn| {
            let s = &mut sim[pkm].status;
            s.sleep = true;
            s.sleep_cooldown = 1000.0;
            s.burn = false;
            s.poison_stacks = 0.0;
            s.freeze = false;
            s.paralysis = false;
            let e = &mut sim[pkm].effects;
            e.add(EffectEnum::IMMUNITY_BURN);
            e.add(EffectEnum::IMMUNITY_POISON);
            e.add(EffectEnum::IMMUNITY_FREEZE);
            e.add(EffectEnum::IMMUNITY_PARALYSIS);
        })
    }))]
}
