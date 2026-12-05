//! port of core/effects/items.ts:ItemEffects[Item.DUBIOUS_DISC]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::DUBIOUS_DISC, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:DUBIOUS_DISC/0", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            match sim.random_between(1.0, 4.0) as i32 {
                1 => pokemon.add_attack(sim, 3.0, pokemon, 0.0, false, false),
                2 => pokemon.add_speed(sim, 5.0, pokemon, 0.0, false, false),
                3 => pokemon.add_crit_chance(sim, 5.0, pokemon, 0.0, false),
                4 => pokemon.add_crit_power(sim, 10.0, pokemon, 0.0, false),
                _ => {}
            }
        })
    }))]
}
