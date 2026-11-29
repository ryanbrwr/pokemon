//! port of core/effects/dishes.ts:DishEffects[Item.SANDWICH]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::{Item, Synergy};

pub fn register(r: &mut DishRegistry) {
    r.add(Item::SANDWICH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:SANDWICH/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            for t in sim[entity].types.values() {
                match t {
                    Synergy::GRASS | Synergy::MONSTER | Synergy::GOURMET | Synergy::BUG | Synergy::AMORPHOUS => {
                        entity.add_max_hp(sim, 20.0, entity, 0.0, false, false)
                    }
                    Synergy::NORMAL | Synergy::ARTIFICIAL | Synergy::DRAGON | Synergy::BABY => entity.add_shield(sim, 30.0, entity, 0.0, false),
                    Synergy::FIRE | Synergy::STEEL | Synergy::FOSSIL => entity.add_attack(sim, 5.0, entity, 0.0, false, false),
                    Synergy::FLYING | Synergy::GHOST => entity.add_dodge_chance(sim, 0.05, entity, 0.0, false),
                    Synergy::ELECTRIC | Synergy::FIELD | Synergy::WILD => entity.add_speed(sim, 10.0, entity, 0.0, false, false),
                    Synergy::ICE | Synergy::AQUATIC | Synergy::FLORA => entity.add_special_defense(sim, 5.0, entity, 0.0, false, false),
                    Synergy::GROUND | Synergy::FIGHTING | Synergy::ROCK => entity.add_defense(sim, 5.0, entity, 0.0, false, false),
                    Synergy::PSYCHIC | Synergy::HUMAN | Synergy::LIGHT => entity.add_ability_power(sim, 20.0, entity, 0.0, false, false),
                    Synergy::FAIRY | Synergy::DARK => {
                        entity.add_crit_chance(sim, 5.0, entity, 0.0, false);
                        entity.add_crit_power(sim, 10.0, entity, 0.0, false);
                    }
                    Synergy::WATER | Synergy::SOUND => entity.add_pp(sim, 20.0, entity, 0.0, false),
                    _ => {}
                }
            }
        })
    }))]
}
