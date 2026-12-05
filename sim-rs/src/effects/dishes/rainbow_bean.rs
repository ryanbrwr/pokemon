//! port of core/effects/dishes.ts:DishEffects[Item.RAINBOW_BEAN]
use crate::core::room_hooks::with_hooks;
use crate::core::simulation::Simulation;
use crate::data::synergy_thresholds;
use crate::effects::dishes::DishRegistry;
use crate::effects::synergies::FlyingProtectionEffect;
use crate::effects::{downcast, EffectDecl, OnAbilityCastEffect, OnSpawnEffect};
use crate::enums::{EffectEnum, Item, Synergy, SWEETS};
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::RAINBOW_BEAN, decls);
}

// port of models/colyseus-models/synergies.ts:Synergies.getActiveSynergies
fn get_active_synergies(sim: &Simulation, player: usize) -> Vec<Synergy> {
    sim.players[player]
        .synergies
        .entries()
        .into_iter()
        .filter(|(synergy, value)| synergy_thresholds(*synergy).first().is_some_and(|t| *value >= *t))
        .map(|(synergy, _)| synergy)
        .collect()
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:RAINBOW_BEAN/0", || {
        OnSpawnEffect::new(None, |sim, entity, player, _is_spawn| {
            let reward_player = if entity.is_ghost_opponent(sim) { None } else { player };
            let active_synergies = match player {
                Some(p) => get_active_synergies(sim, p),
                None => sim[entity].types.values(),
            };
            let n = active_synergies.len() as f64;
            for synergy in active_synergies {
                match synergy {
                    Synergy::AMORPHOUS => entity.add_max_hp(sim, 1.0 * n, entity, 0.0, false, false),
                    Synergy::ARTIFICIAL => {
                        let v = 10.0 * sim[entity].items.size() as f64;
                        entity.add_shield(sim, v, entity, 0.0, false);
                    }
                    Synergy::BABY => {
                        if let Some(rp) = reward_player {
                            with_hooks(sim, (), |h, sim| h.add_golden_egg_chance(sim, rp, 0.1));
                        }
                    }
                    Synergy::AQUATIC => sim[entity].effects.add(EffectEnum::RAINBOW_BEAN_AQUATIC),
                    Synergy::BUG => {} // handled in cloneBugs
                    Synergy::DARK => entity.add_crit_chance(sim, 10.0, entity, 0.0, false),
                    Synergy::DRAGON => {
                        let v = 10.0 * sim[entity].stars;
                        entity.add_shield(sim, v, entity, 0.0, false);
                    }
                    Synergy::ELECTRIC => sim[entity].effects.add(EffectEnum::RAINBOW_BEAN_ELECTRIC),
                    Synergy::FAIRY => entity.add_luck(sim, 10.0, entity, 0.0, false, false),
                    Synergy::FIELD => entity.add_speed(sim, 10.0, entity, 0.0, false, false),
                    Synergy::FIGHTING => sim[entity].effects.add(EffectEnum::RAINBOW_BEAN_FIGHTING),
                    Synergy::FIRE => entity.add_attack(sim, 5.0, entity, 0.0, false, false),
                    Synergy::FLORA => {
                        if let Some(rp) = reward_player {
                            with_hooks(sim, (), |h, sim| h.collect_mulch(sim, rp, 1.0));
                        }
                    }
                    Synergy::FLYING => {
                        for ef in entity.get_effects_class(sim, "FlyingProtectionEffect") {
                            if let Some(f) = downcast::<FlyingProtectionEffect>(&ef) {
                                f.flying_protection.set(f.flying_protection.get() + 1.0);
                            }
                        }
                    }
                    Synergy::FOSSIL => status::add_resurrection(sim, entity),
                    Synergy::GHOST => entity.add_dodge_chance(sim, 0.05, entity, 0.0, false),
                    Synergy::GOURMET => {
                        if let Some(rp) = reward_player {
                            if let Some(sweet) = sim.pick_random_in(&SWEETS) {
                                sim.players[rp].items.push(sweet);
                            }
                        }
                    }
                    Synergy::GRASS => {
                        let v = 0.05 * sim[entity].max_hp;
                        entity.add_max_hp(sim, v, entity, 0.0, false, false);
                    }
                    Synergy::GROUND => {
                        entity.add_attack(sim, 1.0, entity, 0.0, false, false);
                        entity.add_defense(sim, 1.0, entity, 0.0, false, false);
                        entity.add_special_defense(sim, 1.0, entity, 0.0, false, false);
                    }
                    Synergy::HUMAN => sim[entity].effects.add(EffectEnum::RAINBOW_BEAN_HUMAN),
                    Synergy::ICE => entity.add_special_defense(sim, 5.0, entity, 0.0, false, false),
                    Synergy::LIGHT => {
                        if entity.in_spotlight(sim) {
                            entity.add_ability_power(sim, 10.0, entity, 0.0, false, false);
                            let v = 0.1 * sim[entity].base_atk;
                            entity.add_attack(sim, v, entity, 0.0, false, false);
                        }
                    }
                    Synergy::MONSTER => {
                        let v = 0.05 * sim[entity].max_hp;
                        entity.add_max_hp(sim, v, entity, 0.0, false, false);
                    }
                    Synergy::NORMAL => {
                        let v = 0.05 * sim[entity].max_hp;
                        entity.add_shield(sim, v, entity, 0.0, false);
                    }
                    Synergy::POISON => sim[entity].effects.add(EffectEnum::IMMUNITY_POISON),
                    Synergy::PSYCHIC => entity.add_ability_power(sim, 15.0, entity, 0.0, false, false),
                    Synergy::ROCK => entity.add_defense(sim, 5.0, entity, 0.0, false, false),
                    Synergy::SOUND => {
                        let e = OnAbilityCastEffect::new(None, |sim, e, _target, _crit| {
                            e.add_ability_power(sim, 5.0, e, 0.0, false, false);
                        });
                        sim[entity].effects_set.add(e);
                    }
                    Synergy::STEEL => sim[entity].effects.add(EffectEnum::RAINBOW_BEAN_STEEL),
                    Synergy::WATER => entity.add_pp(sim, 15.0, entity, 0.0, false),
                    Synergy::WILD => status::trigger_rage(sim, entity, 1500.0),
                    _ => {}
                }
            }
        })
    }))]
}
