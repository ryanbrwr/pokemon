//! port of core/effects/passives.ts:PassiveEffects[Passive.WOBBUFFET] ([treeEffect])
use crate::core::simulation::Simulation;
use crate::effects::passives::{tree_effect, PassiveRegistry};
use crate::effects::EffectDecl;
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::WOBBUFFET, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(tree_effect(sim))]
}
