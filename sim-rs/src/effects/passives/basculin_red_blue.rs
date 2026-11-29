//! port of core/effects/passives.ts:PassiveEffects[Passive.BASCULIN_RED_BLUE]
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::BASCULIN_RED_BLUE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:BASCULIN_RED_BLUE/0", || {
        OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
            let team = sim[pokemon].team;
            let mut basculins: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].team == team && sim[*p].passive == Passive::BASCULIN_RED_BLUE).collect();
            basculins.sort_by(|a, b| {
                let d = sim[*b].atk - sim[*a].atk;
                if d > 0.0 {
                    std::cmp::Ordering::Greater
                } else if d < 0.0 {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            });
            if let Some(best) = basculins.first().copied() {
                if sim[pokemon].atk < sim[best].atk {
                    let delta = sim[best].atk - sim[pokemon].atk;
                    pokemon.add_attack(sim, delta, pokemon, 0.0, false, false);
                }
            }
        })
    }))]
}
