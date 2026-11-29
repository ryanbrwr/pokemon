//! port of core/effects/items.ts:ItemEffects[Item.BLUE_ORB]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::core::pokemon_entity::Team;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::{AttackType, Item};

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::BLUE_ORB, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    // items.ts:blueOrbOnAttackEffect
    vec![EffectDecl::Instance(sim.singleton("item:BLUE_ORB/0", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            sim[pokemon].count.static_holder_count += 1.0;
            if sim[pokemon].count.static_holder_count >= 3.0 {
                sim[pokemon].count.static_holder_count = 0.0;
                let nb_bounces = 2;
                let enemy_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
                let closest_enemies = sim.board_get_closest_enemies(sim[pokemon].position_x, sim[pokemon].position_y, enemy_team);
                for i in 0..nb_bounces {
                    if let Some(&secondary_target_hit) = closest_enemies.get(i) {
                        secondary_target_hit.handle_special_damage(sim, 10.0, AttackType::SPECIAL, Some(pokemon), false, false);
                        secondary_target_hit.add_pp(sim, -15.0, pokemon, 0.0, false);
                        sim[secondary_target_hit].count.mana_burn_count += 1.0;
                    } else {
                        break;
                    }
                }
            }
        })
    }))]
}
