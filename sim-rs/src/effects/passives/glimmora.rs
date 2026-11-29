//! port of core/effects/passives.ts:PassiveEffects[Passive.GLIMMORA] (ToxicSpikesEffect)
use crate::core::board;
use crate::core::pokemon_entity::Team;
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnDamageReceivedEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::GLIMMORA, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:GLIMMORA/0", || {
        OnDamageReceivedEffect::new(Some(Origin::Passive(Passive::GLIMMORA)), |sim, args| {
            let pokemon = args.pokemon;
            if !(sim[pokemon].passive == Passive::GLIMMORA && sim[pokemon].hp < 0.5 * sim[pokemon].max_hp) {
                return;
            }
            pokemon.change_passive(sim, Passive::NONE);
            let (mut start_y, mut end_y) = (1, 3);
            if sim[pokemon].team == Team::RED_TEAM {
                start_y = -2;
                end_y = 0;
            }
            let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
            let mut cells = vec![];
            for x in -1..2 {
                for y in start_y..end_y {
                    if sim.board.is_on_board(px + x, py + y) {
                        cells.push((px + x, py + y, sim.board.get_entity_on_cell(px + x, py + y)));
                    }
                }
            }
            for (cx, cy, value) in cells {
                board::add_board_effect(sim, cx, cy, EffectEnum::TOXIC_SPIKES);
                if let Some(v) = value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, 20.0, AttackType::SPECIAL, Some(pokemon), false, true);
                    }
                }
            }
        })
    }))]
}
