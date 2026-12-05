//! port of core/effects/items.ts:ItemEffects[Item.GRIP_CLAW]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::Item;
use crate::models::status;
use crate::utils::distance::distance_c;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::GRIP_CLAW, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:GRIP_CLAW/0", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            let Some(target) = args.target else { return };
            if sim.chance(0.3, Some(pokemon))
                && distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y) <= 1
            {
                status::trigger_locked(sim, target, 5000.0);
                status::trigger_locked(sim, pokemon, 5000.0);
            }
        })
    }))]
}
