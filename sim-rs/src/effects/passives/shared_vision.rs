//! port of core/effects/passives.ts:PassiveEffects[Passive.SHARED_VISION] (SharedVisionEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnAttackEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SHARED_VISION, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:SHARED_VISION/0", || {
        OnAttackEffect::new(Some(Origin::Passive(Passive::SHARED_VISION)), |sim, args| {
            let pokemon = args.pokemon;
            for cell in sim.board.for_each_cell() {
                let Some(ally) = cell.value else { continue };
                // do not self inflict damage if ally is confused and targeting you
                if sim[ally].passive == Passive::SHARED_VISION && sim[pokemon].team == sim[ally].team && sim[pokemon].target_entity_id != Some(ally) {
                    sim[ally].target_x = sim[pokemon].target_x;
                    sim[ally].target_y = sim[pokemon].target_y;
                    sim[ally].target_entity_id = sim[pokemon].target_entity_id;
                }
            }
        })
    }))]
}
