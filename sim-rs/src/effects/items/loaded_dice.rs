//! port of core/effects/items.ts:ItemEffects[Item.LOADED_DICE]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::core::pokemon_entity::Eid;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::{AttackType, Item};
use crate::js;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::LOADED_DICE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    // items.ts:loadedDiceOnAttackEffect
    vec![EffectDecl::Instance(sim.singleton("item:LOADED_DICE/0", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            let (physical_damage, special_damage, true_damage) = (args.physical_damage, args.special_damage, args.true_damage);
            let Some(target) = args.target else { return };
            if !(args.total_damage > 0.0 && sim.chance(0.5, Some(pokemon))) {
                return;
            }
            let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, false);
            let team = sim[pokemon].team;
            let mut candidate_targets: Vec<Eid> = cells.iter().filter_map(|c| c.value).filter(|v| team != sim[*v].team).collect();
            // target lowest life first
            candidate_targets.sort_by(|a, b| {
                let d = sim[*a].hp - sim[*b].hp;
                d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
            });

            let nb_bounces = 1;
            let second_hit_physical_damage = js::round(physical_damage * 0.75);
            let second_hit_special_damage = js::round(special_damage * 0.75);
            let second_hit_true_damage = js::round(true_damage * 0.75);
            let mut candidates = candidate_targets.into_iter();
            for _ in 0..nb_bounces {
                let Some(second_hit_target) = candidates.next() else { break };
                let mut total_taken_damage = 0.0;
                if physical_damage > 0.0 {
                    let r = second_hit_target.handle_damage(sim, second_hit_physical_damage, AttackType::PHYSICAL, Some(pokemon), true, false);
                    total_taken_damage += r.taken_damage;
                }
                if second_hit_special_damage > 0.0 {
                    let r = second_hit_target.handle_damage(sim, second_hit_special_damage, AttackType::SPECIAL, Some(pokemon), true, false);
                    total_taken_damage += r.taken_damage;
                    if sim[second_hit_target].items.has(Item::POWER_LENS) && !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
                        let spe_def = if sim[second_hit_target].status.armor_reduction {
                            js::round(sim[second_hit_target].spe_def * (1.0 - crate::effects::game_config("statuses", "StatusConfigs", "ARMOR_BREAK", "effectivenessReductionPercent") / 100.0))
                        } else {
                            sim[second_hit_target].spe_def
                        };
                        let damage_after_reduction = second_hit_special_damage / (1.0 + crate::core::ARMOR_FACTOR * spe_def);
                        let damage_blocked = js::at_least(0.0, second_hit_special_damage - damage_after_reduction);
                        pokemon.handle_damage(sim, js::round(damage_blocked), AttackType::SPECIAL, Some(second_hit_target), true, true);
                    }
                }
                if second_hit_true_damage > 0.0 {
                    let r = second_hit_target.handle_damage(sim, second_hit_true_damage, AttackType::TRUE, Some(pokemon), true, false);
                    total_taken_damage += r.taken_damage;
                }
                pokemon.on_hit(sim, second_hit_target, total_taken_damage, second_hit_physical_damage, second_hit_special_damage, second_hit_true_damage);

                if sim[pokemon].items.has(Item::RAZOR_FANG) {
                    status::trigger_armor_reduction(sim, second_hit_target, 2000.0);
                }
            }
        })
    }))]
}
