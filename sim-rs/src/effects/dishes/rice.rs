//! port of core/effects/dishes.ts:DishEffects[Item.RICE]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnDishConsumedEffect};
use crate::enums::{EffectEnum, Item, Pkm};

pub fn register(r: &mut DishRegistry) {
    r.add(Item::RICE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:RICE/0", || {
        OnDishConsumedEffect::new(None, |sim, args| {
            let entity = args.entity;
            if let Some(e) = entity {
                e.add_max_hp(sim, 50.0, e, 0.0, false, false);
                sim[e].effects.add(EffectEnum::RICE);
            }
            let Some(player) = args.player else { return };
            // getBaseAltForm(name) === TATSUGIRI_CURLY (PkmAltFormsByPkm[TATSUGIRI_CURLY] = [DROOPY, STRETCHY])
            let tatsugiri_on_board = sim.players[player]
                .board
                .keys()
                .into_iter()
                .map(|pid| sim.pokemons[pid.0 as usize].name)
                .find(|n| matches!(n, Pkm::TATSUGIRI_CURLY | Pkm::TATSUGIRI_DROOPY | Pkm::TATSUGIRI_STRETCHY));
            let Some(e) = entity else { return };
            match tatsugiri_on_board {
                Some(Pkm::TATSUGIRI_CURLY) => e.add_attack(sim, 8.0, e, 0.0, false, false),
                Some(Pkm::TATSUGIRI_DROOPY) => e.add_defense(sim, 8.0, e, 0.0, false, false),
                Some(Pkm::TATSUGIRI_STRETCHY) => e.add_speed(sim, 25.0, e, 0.0, false, false),
                _ => {}
            }
        })
    }))]
}
