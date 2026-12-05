//! port of core/effects/items.ts:ItemEffects[Item.COMFEY]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect, OnDeathArgs, OnDeathEffect, OnItemGainedEffect, OnItemLostInCombatEffect, OnResurrectingEffect, Origin};
use crate::enums::{Ability, Item, Pkm};
use crate::models::pokemon_factory::create_pokemon_from_name;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::COMFEY, decls);
}

// port of items.ts:dropComfey
fn drop_comfey(sim: &mut Simulation, args: &OnDeathArgs) {
    let pokemon = args.pokemon;
    let nearest_available_coordinate = crate::core::pokemon_state::get_nearest_available_place_coordinates(sim, pokemon, Some(2.0));
    if let Some(c) = nearest_available_coordinate {
        pokemon.remove_item(sim, Item::COMFEY, false);
        let comfey = create_pokemon_from_name(sim, Pkm::COMFEY);
        let team = sim[pokemon].team;
        sim.add_pokemon(comfey, c.x, c.y, team, false, false);
    }
}

fn comfey_stats(sim: &mut Simulation) -> (f64, f64, f64, f64) {
    let comfey = create_pokemon_from_name(sim, Pkm::COMFEY);
    let c = &sim[comfey];
    (c.max_hp, c.atk, c.def, c.spe_def)
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:COMFEY/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                let (hp, atk, def, spe_def) = comfey_stats(sim);
                pokemon.add_max_hp(sim, hp, pokemon, 0.0, false, false);
                pokemon.add_attack(sim, atk, pokemon, 0.0, false, false);
                pokemon.add_defense(sim, def, pokemon, 0.0, false, false);
                pokemon.add_special_defense(sim, spe_def, pokemon, 0.0, false, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:COMFEY/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                let (hp, atk, def, spe_def) = comfey_stats(sim);
                pokemon.add_max_hp(sim, -hp, pokemon, 0.0, false, false);
                pokemon.add_attack(sim, -atk, pokemon, 0.0, false, false);
                pokemon.add_defense(sim, -def, pokemon, 0.0, false, false);
                pokemon.add_special_defense(sim, -spe_def, pokemon, 0.0, false, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:COMFEY/2", || {
            OnAbilityCastEffect::new(Some(Origin::Item(Item::COMFEY)), |sim, pokemon, target, crit| {
                if !sim[pokemon].items.has(Item::COMFEY) {
                    return;
                }
                crate::abilities::process(sim, Ability::FLORAL_HEALING, pokemon, target, crit, true);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:COMFEY/3", || OnResurrectingEffect::new(Some(Origin::Item(Item::COMFEY)), drop_comfey))),
        EffectDecl::Instance(sim.singleton("item:COMFEY/4", || OnDeathEffect::new(Some(Origin::Item(Item::COMFEY)), drop_comfey))),
    ]
}
