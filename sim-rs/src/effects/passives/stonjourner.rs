//! port of core/effects/passives.ts:PassiveEffects[Passive.STONJOURNER] ([stonjournerPowerSpotOnSimulationStartEffect, treeEffect])
use crate::core::simulation::Simulation;
use crate::effects::passives::{tree_effect, PassiveRegistry};
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::STONJOURNER, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:STONJOURNER/0", || {
            OnSimulationStartEffect::new(Some(Origin::Passive(Passive::STONJOURNER)), |sim, args| {
                let entity = args.entity;
                let cells = sim.board.get_adjacent_cells(sim[entity].position_x, sim[entity].position_y, false);
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[v].team == sim[entity].team {
                            let boosted = entity.in_spotlight(sim) && args.player.map(|p| sim.players[p].has_synergy_active(Synergy::LIGHT)).unwrap_or(false);
                            v.add_ability_power(sim, if boosted { 100.0 } else { 50.0 }, v, 0.0, false, false);
                        }
                    }
                }
            })
        })),
        EffectDecl::Instance(tree_effect(sim)),
    ]
}
