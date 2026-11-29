//! port of core/effects/passives.ts:PassiveEffects[Passive.SKARMORY] (skarmorySpikesOnSimulationStartEffect)
use crate::core::board;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::*;
use crate::js;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SKARMORY, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:SKARMORY/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::SKARMORY)), |sim, args| {
            let entity = args.entity;
            sim[entity].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let nb_spikes = 10;
                    let mut positions: Vec<(i32, i32)> = vec![];
                    for _ in 0..nb_spikes {
                        let (mut x, mut y);
                        loop {
                            x = js::floor(sim.rng.next() * sim.board.columns as f64) as i32;
                            y = js::floor((sim.rng.next() * sim.board.rows as f64) / 2.0) as i32 + if sim[entity].position_y < 3 { 3 } else { 0 };
                            if !positions.contains(&(x, y)) {
                                break;
                            }
                        }
                        positions.push((x, y));
                        board::add_board_effect(sim, x, y, EffectEnum::SPIKES);
                    }
                },
                300.0,
            ));
        })
    }))]
}
