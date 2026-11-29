//! port of core/effects/passives.ts:PassiveEffects[Passive.SPIRITOMB] (spiritombWispEffect)
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnDeathEffect, OnSimulationStartEffect, Origin};
use crate::enums::*;
use crate::js;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SPIRITOMB, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:SPIRITOMB/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::SPIRITOMB)), |sim, args| {
            let entity = args.entity;
            let Some(player) = entity.player(sim) else { return };
            let nb_odd_keystones = js::at_most(3.0, sim.players[player].items.iter().filter(|i| **i == Item::ODD_KEYSTONE).count() as f64);
            if nb_odd_keystones == 0.0 {
                return;
            }
            let shield_amount = nb_odd_keystones * 10.0;
            let on_ko_effect = OnDeathEffect::new(None, move |sim, _args| {
                if sim[entity].hp <= 0.0 {
                    return;
                }
                sim[entity].commands.push(SimulationCommand::delayed(
                    move |sim| {
                        entity.add_shield(sim, shield_amount, entity, 0.0, false);
                    },
                    1000.0,
                ));
            });
            for pkm in sim.board.cells.clone().into_iter().flatten() {
                if pkm != entity {
                    sim[pkm].effects_set.add(on_ko_effect.clone());
                }
            }
        })
    }))]
}
