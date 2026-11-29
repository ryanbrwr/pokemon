//! port of core/effects/items.ts:ItemEffects[Item.STICKY_BARB]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackReceivedEffect};
use crate::enums::{AttackType, Item};
use crate::js;
use crate::models::status;
use crate::utils::distance::distance_c;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::STICKY_BARB, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:STICKY_BARB/0", || {
        OnAttackReceivedEffect::new(None, |sim, args| {
            let (pokemon, attacker) = (args.pokemon, args.attacker);
            if !sim[attacker].items.has(Item::PROTECTIVE_PADS)
                && distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[attacker].position_x, sim[attacker].position_y) == 1
            {
                let damage = js::round(3.0 + 0.15 * sim[pokemon].def);
                attacker.handle_damage(sim, damage, AttackType::TRUE, Some(pokemon), true, false);
                status::trigger_wound(sim, attacker, 3000.0, Some(pokemon));
            }
        })
    }))]
}
