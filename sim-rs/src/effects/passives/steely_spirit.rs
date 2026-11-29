//! port of core/effects/passives.ts:PassiveEffects[Passive.STEELY_SPIRIT]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSimulationStartEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::STEELY_SPIRIT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:STEELY_SPIRIT/0", || {
        OnSimulationStartEffect::new(None, |sim, args| {
            let entity = args.entity;
            for cell in sim.board.for_each_cell() {
                let Some(pkm) = cell.value else { continue };
                if sim[pkm].team == sim[entity].team && cell.y == sim[entity].position_y && (cell.x - sim[entity].position_x).abs() <= 1 {
                    sim[pkm].effects.add(EffectEnum::STEELY_SPIRIT_BONUS);
                }
            }
        })
    }))]
}
