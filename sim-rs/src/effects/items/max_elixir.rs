//! port of core/effects/items.ts:ItemEffects[Item.MAX_ELIXIR]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::core::simulation_command::SimulationCommand;
use crate::effects::{EffectDecl, OnAbilityCastEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::MAX_ELIXIR, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:MAX_ELIXIR/0", || {
        OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
            if sim[pokemon].count.ult == 1.0 {
                sim[pokemon].commands.push(SimulationCommand::delayed(
                    move |sim: &mut Simulation| {
                        let max_pp = sim[pokemon].max_pp;
                        pokemon.add_pp(sim, max_pp, pokemon, 0.0, false);
                        pokemon.remove_item(sim, Item::MAX_ELIXIR, false);
                    },
                    1000.0,
                ));
            }
        })
    }))]
}
