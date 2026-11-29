//! port of core/effects/passives.ts:PassiveEffects[Passive.SUDOWOODO] ([treeEffect, () => new SudowoodoGainAttackEffect()])
use crate::core::simulation::Simulation;
use crate::effects::passives::{periodic, tree_effect, PassiveRegistry};
use crate::effects::{EffectDecl, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SUDOWOODO, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(tree_effect(sim)),
        EffectDecl::factory(|_sim| {
            periodic("SudowoodoGainAttackEffect", Some(Origin::Passive(Passive::SUDOWOODO)), 1000.0, |sim, pokemon, _this| {
                if sim[pokemon].status.tree {
                    let v = if sim[pokemon].stars == 1.0 { 1.0 } else { 2.0 };
                    pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
                }
            })
        }),
    ]
}
