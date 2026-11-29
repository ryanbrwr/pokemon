//! port of core/effects/passives.ts:PassiveEffects[Passive.PIKACHU_SURFER] (PikachuSurferBuffEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::{get_synergy_tier, PassiveRegistry};
use crate::effects::{EffectDecl, OnSpawnEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::PIKACHU_SURFER, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:PIKACHU_SURFER/0", || {
        OnSpawnEffect::new(Some(Origin::Passive(Passive::PIKACHU_SURFER)), |sim, pkm, _player, _is_spawn| {
            let Some(player) = pkm.player(sim) else { return };
            let aquatic_tier = get_synergy_tier(sim, player, Synergy::AQUATIC);
            pkm.add_shield(sim, 50.0 * aquatic_tier, pkm, 0.0, false);
            pkm.add_attack(sim, 3.0 * aquatic_tier, pkm, 0.0, false, false);
        })
    }))]
}
