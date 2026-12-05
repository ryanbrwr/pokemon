//! port of core/effects/passives.ts:PassiveEffects[Passive.DURANT] (DurantBugBuffEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnAttackEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::DURANT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:DURANT/0", || {
        OnAttackEffect::new(Some(Origin::Passive(Passive::DURANT)), |sim, args| {
            let pokemon = args.pokemon;
            if let Some(target) = args.target {
                let team = sim[pokemon].team;
                let bug_allies = sim.board.cells.iter().flatten().filter(|e| sim[**e].team == team && e.has_synergy(sim, Synergy::BUG)).count() as f64 - 1.0;
                if bug_allies > 0.0 {
                    target.handle_damage(sim, bug_allies, AttackType::TRUE, Some(pokemon), true, false);
                }
            }
        })
    }))]
}
