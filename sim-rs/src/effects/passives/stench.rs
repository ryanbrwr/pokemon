//! port of core/effects/passives.ts:PassiveEffects[Passive.STENCH]
use crate::core::board;
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnMoveEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::STENCH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:STENCH/0", || {
        OnMoveEffect::new(None, |sim, _pokemon, old_x, old_y, _new_x, _new_y| {
            board::add_board_effect(sim, old_x, old_y, EffectEnum::POISON_GAS);
        })
    }))]
}
