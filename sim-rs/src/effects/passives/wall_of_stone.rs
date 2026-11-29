//! port of core/effects/passives.ts:PassiveEffects[Passive.WALL_OF_STONE]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnShieldDepletedEffect, OnSimulationStartEffect};
use crate::enums::*;
use crate::models::status;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::WALL_OF_STONE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:WALL_OF_STONE/0", || {
        OnSimulationStartEffect::new(None, |sim, args| {
            let entity = args.entity;
            // At the start of the fight, user and all Rock allies on the same row get 50 Shield and are Locked until their shield is depleted
            for cell in sim.board.for_each_cell() {
                let Some(ally) = cell.value else { continue };
                if sim[ally].team == sim[entity].team && cell.y == sim[entity].position_y && sim[ally].types.has(Synergy::ROCK) {
                    ally.add_shield(sim, 50.0, entity, 0.0, false);
                    status::trigger_locked(sim, ally, 60000.0);
                    let e = OnShieldDepletedEffect::new(None, |sim, args| {
                        sim[args.pokemon].status.locked_cooldown = 0.0;
                        status::update_locked(sim, 0.0, args.pokemon);
                    });
                    sim[ally].effects_set.add(e);
                }
            }
        })
    }))]
}
