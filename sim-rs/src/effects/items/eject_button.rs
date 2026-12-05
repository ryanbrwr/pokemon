//! port of core/effects/items.ts:ItemEffects[Item.EJECT_BUTTON] (ejectButtonEffect)
use crate::core::board;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnDamageReceivedEffect};
use crate::enums::{AttackType, Item};
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::EJECT_BUTTON, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:EJECT_BUTTON/0", || {
        // port of items.ts:ejectButtonEffect
        OnDamageReceivedEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            if sim[pokemon].hp > 0.0 && sim[pokemon].hp < 0.3 * sim[pokemon].max_hp {
                let destination = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
                if let Some(destination) = destination {
                    pokemon.remove_item(sim, Item::EJECT_BUTTON, false);
                    status::trigger_protect(sim, pokemon, 2000.0);
                    pokemon.skydive_to(sim, destination.x, destination.y);
                    // FLYING_SKYDIVE broadcast (visual only) — keep the command slot
                    sim[pokemon].commands.push(SimulationCommand::delayed(|_sim| {}, 500.0));
                    let target = destination.target;
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            if sim[target].hp > 0.0 {
                                target.handle_special_damage(sim, 100.0, AttackType::SPECIAL, Some(pokemon), false, true);
                            }
                        },
                        1000.0,
                    ));
                }
            }
        })
    }))]
}
