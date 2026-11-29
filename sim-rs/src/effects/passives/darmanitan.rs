//! port of core/effects/passives.ts:PassiveEffects[Passive.DARMANITAN] (DarmanitanZenTransformEffects)
use crate::core::simulation::Simulation;
use crate::effects::passives::{transform_to_darmanitan_zen, PassiveRegistry};
use crate::effects::{EffectDecl, OnDamageReceivedEffect, OnResurrectionEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::DARMANITAN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:DARMANITAN/0", || {
            OnDamageReceivedEffect::new(Some(Origin::Passive(Passive::DARMANITAN)), |sim, args| {
                let pokemon = args.pokemon;
                if sim[pokemon].hp < 0.3 * sim[pokemon].max_hp && sim[pokemon].passive == Passive::DARMANITAN {
                    let destination = sim.board.get_teleportation_cell(sim[pokemon].position_x, sim[pokemon].position_y, Some(sim[pokemon].team));
                    if let Some(d) = destination {
                        pokemon.move_to(sim, d.x, d.y, false);
                    }
                    transform_to_darmanitan_zen(sim, pokemon);
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("passive:DARMANITAN/1", || {
            OnResurrectionEffect::new(Some(Origin::Passive(Passive::DARMANITAN)), |sim, args| {
                if sim[args.pokemon].name == Pkm::DARMANITAN_ZEN {
                    transform_to_darmanitan_zen(sim, args.pokemon);
                }
            })
        })),
    ]
}
