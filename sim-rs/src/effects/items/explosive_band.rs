//! port of core/effects/items.ts:ItemEffects[Item.EXPLOSIVE_BAND]
use crate::core::pokemon_entity::Team;
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnShieldDepletedEffect};
use crate::enums::{AttackType, Item};

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::EXPLOSIVE_BAND, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:EXPLOSIVE_BAND/0", || {
        OnShieldDepletedEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            if !sim[pokemon].items.has(Item::EXPLOSIVE_BAND) {
                return; // failsafe
            }
            // The first time user shield is depleted, this item explodes,
            // dealing 50% of all shield gained so far as special damage to adjacent enemies.
            let adjacent_cells = pokemon.adjacent_cells(sim);
            let dps = if sim[pokemon].team == Team::BLUE_TEAM { &sim.blue_dps_meter } else { &sim.red_dps_meter };
            let shield_gained = dps.get(pokemon).map(|d| d.shield).unwrap_or(0.0);
            let explosion_damage = crate::js::round(0.5 * shield_gained);
            pokemon.remove_item(sim, Item::EXPLOSIVE_BAND, false);
            for cell in adjacent_cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, explosion_damage, AttackType::SPECIAL, Some(pokemon), false, false);
                    }
                }
            }
        })
    }))]
}
