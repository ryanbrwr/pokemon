//! port of core/effects/passives.ts:PassiveEffects[Passive.CLEAR_WING] (`() => new ClearWingEffect()`)
use crate::core::simulation::Simulation;
use crate::effects::passives::{periodic, PassiveRegistry};
use crate::effects::{EffectDecl, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::CLEAR_WING, decls);
}

fn decls(_sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::factory(|_sim| {
        periodic("ClearWingEffect", Some(Origin::Passive(Passive::CLEAR_WING)), 1000.0, |sim, pokemon, _this| {
            pokemon.add_speed(sim, 1.0, pokemon, 0.0, false, false);
        })
    })]
}
