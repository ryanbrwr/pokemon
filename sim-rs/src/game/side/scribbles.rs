//! port of core/scribbles.ts.

use crate::enums::{Pkm, Rarity};
use crate::game::models::customs::get_pokemon_custom_from_avatar;
use crate::game::{Game, Seat, data::game_data};
use crate::models::pokemon::Pid;

// port of scribbles.ts:spawnDIAYAvatar
pub fn spawn_diay_avatar(g: &mut Game, player: Seat) -> Option<Pid> {
    let avatar = g.state.players[player].avatar.clone();
    let (name, shiny, emotion) = get_pokemon_custom_from_avatar(g, &avatar);
    let mut power = game_data().pokemons.get(name.as_str())?.power_score;
    let partner = match name {
        Pkm::AEGISLASH_BLADE => Pkm::AEGISLASH,
        Pkm::HOOPA_UNBOUND => Pkm::HOOPA,
        Pkm::MINIOR_KERNEL_BLUE
        | Pkm::MINIOR_KERNEL_GREEN
        | Pkm::MINIOR_KERNEL_ORANGE
        | Pkm::MINIOR_KERNEL_RED => Pkm::MINIOR,
        Pkm::MORPEKO_HANGRY => Pkm::MORPEKO,
        Pkm::DARMANITAN_ZEN => Pkm::DARMANITAN,
        _ => name,
    };
    g.state.players[player].first_partner = Some(partner);
    match partner {
        Pkm::COSMOG | Pkm::POIPOLE | Pkm::CHIMECHO | Pkm::GIMMIGHOUL => power = 5.0,
        Pkm::COSMOEM => power = 6.0,
        Pkm::NAGANADEL | Pkm::GHOLDENGO => power = 8.0,
        _ => {}
    }
    let pid = if partner == Pkm::EGG {
        crate::game::side::eggs::create_random_egg(g, player, false)
    } else {
        crate::models::pokemon_factory::create_pokemon_from_name_custom(
            &mut g.world,
            partner,
            shiny,
            &emotion,
        )
    };
    let x = crate::game::utils::get_first_available_position_in_bench(g, player).unwrap_or(0);
    let p = &mut g.world.pokemons[pid.0 as usize];
    p.position_x = x;
    p.position_y = 0;
    if p.name == Pkm::EGG {
        power = 5.0;
        if p.shiny {
            g.world.players[player].money = 1.0;
        }
    }
    if p.rarity == Rarity::HATCH {
        power = crate::js::by_stars(&[5.0, 6.0, 7.0], p.stars + 1.0, 7.0);
    }
    if p.rarity == Rarity::SPECIAL {
        power = crate::js::by_stars(&[1.0, 3.0, 7.0, 7.0], p.stars, 7.0);
    }
    if power < 5.0 {
        g.world.players[player].money += 55.0 - crate::js::round(10.0 * power);
    } else {
        p.ap = crate::js::at_least(-100.0, p.ap - (power - 5.0) * 10.0);
        p.add_attack(-crate::js::round(p.atk * (power - 5.0) * 0.1));
    }
    p.max_hp = crate::js::at_least(10.0, p.max_hp + crate::js::round(150.0 - power * 30.0));
    p.hp = p.max_hp;
    Some(pid)
}

// port of scribbles.ts:pickFirstPartners
pub fn pick_first_partners(g: &mut Game, player: Seat) -> Vec<Pkm> {
    // Array.from iterates code points; charCodeAt(0) selects the first UTF-16 unit.
    let even = g.state.preparation_id.chars().fold(0u32, |sum, c| {
        sum.wrapping_add(c.encode_utf16(&mut [0; 2])[0] as u32)
    }) % 2
        == 0;
    let rarity = if even {
        Rarity::COMMON
    } else {
        Rarity::UNCOMMON
    };
    let data = game_data();
    let mut result = Vec::new();
    for name in &data.shop_lists[rarity.as_str()] {
        if data.pokemons[name].stages != Some(3.0) {
            continue;
        }
        let Some(mut pkm) = Pkm::parse(name) else {
            continue;
        };
        if let Some(variants) = data.pkm_regional_variants.get(name) {
            let eligible: Vec<_> = variants
                .iter()
                .filter_map(|v| Pkm::parse(v))
                .filter(|v| g.world.players[player].regional_pokemons.contains(v))
                .collect();
            if !eligible.is_empty() {
                pkm = g.world.pick_random_in(&eligible).unwrap_or(pkm);
            }
        }
        if data
            .config("PkmsWithAltForms")
            .and_then(|v| v.as_array())
            .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(pkm.as_str())))
        {
            pkm = crate::game::pokemon::factory::get_alt_form_for_player(g, pkm, player);
        }
        result.push(pkm);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::FlowerPot;
    use serde_json::{Value, json};
    #[test]
    fn scribble_avatars_and_first_partners_match_upstream() {
        let fixtures: Vec<Value> = serde_json::from_str(include_str!(
            "../../../game-parity/matchmaking/scribbles.json"
        ))
        .unwrap();
        for f in fixtures {
            let mut g = Game::blank(32, None);
            crate::models::player::Player::pseudo(&mut g.world, "blue", &[]);
            let p = &mut g.world.players[0];
            p.money = 5.0;
            p.regional_pokemons = game_data()
                .pkm_regional_variants
                .values()
                .flatten()
                .filter_map(|n| Pkm::parse(n))
                .collect();
            p.flower_pots_spawn_order = vec![FlowerPot::YELLOW];
            g.state.players.push(Default::default());
            g.state.players[0].avatar = f["avatar"].as_str().unwrap().into();
            g.state.preparation_id = if f["shiny"] == true { "A" } else { "B" }.into();
            let id = spawn_diay_avatar(&mut g, 0).unwrap();
            let p = &g.world.pokemons[id.0 as usize];
            let u = &f["unit"];
            assert_eq!(Some(p.name.as_str()), u[0].as_str());
            for (i, n) in [p.ap, p.hp, p.max_hp, p.atk].into_iter().enumerate() {
                assert_eq!(Some(n), u[i + 1].as_f64());
            }
            assert_eq!(
                json!([p.shiny, p.evolution.as_str(), p.position_x, p.position_y]),
                json!(u.as_array().unwrap()[5..])
            );
            assert_eq!(Some(g.world.players[0].money), f["money"].as_f64());
            assert_eq!(
                g.state.players[0].first_partner.map(Pkm::as_str),
                f["first"].as_str()
            );
            let names: Vec<_> = pick_first_partners(&mut g, 0)
                .into_iter()
                .map(Pkm::as_str)
                .collect();
            assert_eq!(json!(names), f["partners"]);
            assert_eq!(Some(g.world.rng.calls), f["calls"].as_u64());
            assert_eq!(Some(g.world.uuid_counter as u64), f["uuid"].as_u64());
        }
    }
}
