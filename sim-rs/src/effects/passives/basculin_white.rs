//! port of core/effects/passives.ts:PassiveEffects[Passive.BASCULIN_WHITE]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnDeathEffect, OnKillEffect};
use crate::enums::*;
use crate::js;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::BASCULIN_WHITE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:BASCULIN_WHITE/0", || {
            OnKillEffect::new(None, |sim, args| {
                let attacker = args.attacker;
                let pokemon = sim[attacker].ref_to_board_pokemon;
                // `pokemon instanceof BasculinWhite`
                if sim[pokemon].name == Pkm::BASCULIN_WHITE {
                    sim[pokemon].stacks = js::max(sim[pokemon].death_count, sim[pokemon].kill_count);
                    sim[attacker].stacks = sim[pokemon].stacks; // update entity tooltip in real time
                    if sim[pokemon].kill_count == sim[pokemon].stacks_required && sim[pokemon].death_count < sim[pokemon].stacks_required {
                        attacker.add_stack(sim, 0.0); // trigger evolution
                    }
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("passive:BASCULIN_WHITE/1", || {
            OnDeathEffect::new(None, |sim, args| {
                let pokemon_entity = args.pokemon;
                let pokemon = sim[pokemon_entity].ref_to_board_pokemon;
                if sim[pokemon].name == Pkm::BASCULIN_WHITE {
                    sim[pokemon].stacks = sim[pokemon].death_count;
                    if sim[pokemon].death_count == sim[pokemon].stacks_required && sim[pokemon].kill_count < sim[pokemon].stacks_required {
                        pokemon_entity.add_stack(sim, 0.0); // trigger evolution
                    }
                }
            })
        })),
    ]
}
