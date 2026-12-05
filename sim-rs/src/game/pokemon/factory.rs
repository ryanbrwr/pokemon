//! port of models/pokemon-factory.ts (game-side) + config/game/pokemons.ts alt forms.
//! Owner: batch `pokemon`. The core `create_pokemon_from_name(_custom)` builds the model (one
//! uuid); this adds the `custom?: PkmCustom | Player` resolution (alt forms, shiny/emotion).

use crate::enums::*;
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

/// `custom?: PkmCustom | Player`
#[derive(Clone, Debug)]
pub enum Custom {
    None,
    Player(Seat),
    Custom { shiny: bool, emotion: String },
}

// port of pokemon-factory.ts:PokemonFactory.createPokemonFromName(name, custom)
pub fn create_pokemon_from_name(g: &mut Game, name: Pkm, custom: Custom) -> Pid {
    let (shiny, emotion) = match custom {
        Custom::None => (false, String::from("Normal")),
        Custom::Custom { shiny, emotion } => (shiny, emotion),
        Custom::Player(seat) => {
            let custom = crate::game::models::customs::get_pkm_with_custom(g, seat, name);
            (custom.shiny, custom.emotion)
        }
    };
    let pid = crate::models::pokemon_factory::create_pokemon_from_name_custom(
        &mut g.world,
        name,
        shiny,
        &emotion,
    );
    g.world[pid].action = crate::game::enums::PokemonActionState::IDLE.as_str().into();
    pid
}

// port of pokemon-factory.ts:getPokemonBaseline(name)
pub fn get_pokemon_baseline(g: &mut Game, name: Pkm) -> Pkm {
    crate::game::data::game_data().baseline(name)
}

// port of pokemon-factory.ts:isSameFamily(pkm1, pkm2)
pub fn is_same_family(g: &mut Game, pkm1: Pkm, pkm2: Pkm) -> bool {
    get_pokemon_baseline(g, pkm1) == get_pokemon_baseline(g, pkm2)
}

// port of core/alt-form-logic.ts:getAltFormForPlayer(pkm, player)
pub fn get_alt_form_for_player(g: &mut Game, pkm: Pkm, player: Seat) -> Pkm {
    let base = get_base_alt_form(g, pkm);
    match base {
        Pkm::FLABEBE | Pkm::FLOETTE | Pkm::FLORGES => {
            let color = g.world.players[player].flower_pots_spawn_order.first();
            match color {
                None | Some(FlowerPot::PINK) => base,
                Some(c) => Pkm::parse(&format!("{}_{}", base.as_str(), c.as_str())).unwrap_or(base),
            }
        }
        Pkm::VIVILLON => {
            let options = [
                (Synergy::SOUND, Pkm::VIVILLON),
                (Synergy::NORMAL, Pkm::VIVILLON_ICY_SNOW),
                (Synergy::GHOST, Pkm::VIVILLON_POLAR),
                (Synergy::ICE, Pkm::VIVILLON_TUNDRA),
                (Synergy::FOSSIL, Pkm::VIVILLON_CONTINENTAL),
                (Synergy::GRASS, Pkm::VIVILLON_GARDEN),
                (Synergy::PSYCHIC, Pkm::VIVILLON_ELEGANT),
                (Synergy::FIELD, Pkm::VIVILLON_MODERN),
                (Synergy::WATER, Pkm::VIVILLON_MARINE),
                (Synergy::FIGHTING, Pkm::VIVILLON_ARCHIPELAGO),
                (Synergy::HUMAN, Pkm::VIVILLON_HIGH_PLAINS),
                (Synergy::ROCK, Pkm::VIVILLON_SANDSTORM),
                (Synergy::AQUATIC, Pkm::VIVILLON_RIVER),
                (Synergy::STEEL, Pkm::VIVILLON_MONSOON),
                (Synergy::ELECTRIC, Pkm::VIVILLON_SAVANNA),
                (Synergy::FIRE, Pkm::VIVILLON_SUN),
                (Synergy::LIGHT, Pkm::VIVILLON_OCEAN),
                (Synergy::POISON, Pkm::VIVILLON_JUNGLE),
                (Synergy::FAIRY, Pkm::VIVILLON_FANCY),
                (Synergy::ARTIFICIAL, Pkm::VIVILLON_POKE_BALL),
            ];
            let keys: Vec<Synergy> = options.iter().map(|(s, _)| *s).collect();
            let synergy = crate::game::pokemon::hooks::get_dominant_synergy(g, player, &keys)
                .unwrap_or(Synergy::NORMAL);
            options.iter().find(|(s, _)| *s == synergy).map(|(_, f)| *f).unwrap_or(Pkm::VIVILLON_ICY_SNOW)
        }
        _ => base,
    }
}

// port of config/game/pokemons.ts:getBaseAltForm(pkm)
pub fn get_base_alt_form(g: &mut Game, pkm: Pkm) -> Pkm {
    crate::game::data::game_data()
        .pokemons
        .get(pkm.as_str())
        .and_then(|row| Pkm::parse(&row.base_alt_form))
        .unwrap_or(pkm)
}

// port of player.ts:transformPokemon; game-side acquisition uses the full pokemon hooks.
pub fn transform_pokemon(g: &mut Game, player: Seat, before: Pid, new_entry: Pkm) -> Pid {
    let after = create_pokemon_from_name(g, new_entry, Custom::Player(player));
    crate::models::player::carry_over_permanent_stats(&mut g.world, after, &[before]);
    crate::models::player::carry_over_changed_abilities(&mut g.world, after, &[before], player);
    crate::models::player::carry_over_tera_shards(&mut g.world, after, &[before]);
    let old = &g.world.pokemons[before.0 as usize];
    let (dishes, x, y) = (old.dishes.clone(), old.position_x, old.position_y);
    let new = &mut g.world.pokemons[after.0 as usize];
    new.dishes = dishes;
    new.position_x = x;
    new.position_y = y;
    g.world.players[player].board.delete(before);
    g.world.players[player].board.set(after, ());
    let mut cursor = 0;
    while cursor < g.world.pokemons[before.0 as usize].items.slot_count() {
        let item = g.world.pokemons[before.0 as usize].items.slot(cursor);
        cursor += 1;
        if let Some(item) = item {
            crate::game::pokemon::add_items(g, after, &[item], player);
            if item == Item::SHINY_CHARM {
                g.world.pokemons[after.0 as usize].shiny = true;
            }
        }
    }
    crate::game::pokemon::hooks::on_acquired(g, after, player);
    crate::game::models::player::update_synergies(g, player);
    let played = &mut g.world.players[player].pokemons_played;
    let name = g.world.pokemons[after.0 as usize].name.as_str();
    if !played.iter().any(|p| p == name) {
        played.push(name.to_owned());
    }
    after
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use sha1::{Digest, Sha1};

    #[test]
    fn factory_fields_region_ids_and_alt_forms_match_all_species() {
        let expected: Value =
            serde_json::from_str(include_str!("../../../game-parity/pokemon/factory.json"))
                .unwrap();
        let mut g = Game::default();
        crate::models::player::Player::new(&mut g.world, "player", "player", 0.0);
        g.state.players.push(Default::default());
        g.world.players[0].flower_pots_spawn_order = vec![FlowerPot::WHITE];
        g.world.players[0].synergies.set(Synergy::WATER, 3.0);
        g.world.players[0].synergies.set(Synergy::FIRE, 3.0);
        for (name, row) in expected.as_object().unwrap() {
            let name = Pkm::parse(name).unwrap();
            let before = g.world.uuid_counter;
            let pid = create_pokemon_from_name(
                &mut g,
                name,
                Custom::Custom {
                    shiny: true,
                    emotion: "Happy".into(),
                },
            );
            assert_eq!(g.world.uuid_counter, before + 1);
            let p = &g.world[pid];
            let fields = vec![
                p.name.as_str().into(),
                p.types
                    .values()
                    .iter()
                    .map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
                p.rarity.as_str().into(),
                p.index.into(),
                p.evolution.as_str().into(),
                p.speed.to_string(),
                p.def.to_string(),
                p.spe_def.to_string(),
                p.atk.to_string(),
                p.hp.to_string(),
                p.max_hp.to_string(),
                p.pp.to_string(),
                p.max_pp.to_string(),
                p.ap.to_string(),
                p.luck.to_string(),
                p.skill.as_str().into(),
                p.passive.as_str().into(),
                p.items
                    .values()
                    .iter()
                    .map(|i| i.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
                p.shiny.to_string(),
                p.emotion.clone(),
                p.action.clone(),
                p.stacks.to_string(),
                p.stacks_required.to_string(),
                p.evolution_rule.clone(),
                p.additional.to_string(),
                p.regional.to_string(),
                p.can_hold_items.to_string(),
                p.base_skill.as_str().into(),
                p.base_max_pp.to_string(),
                p.position_x.to_string(),
                p.position_y.to_string(),
                p.evolutions
                    .iter()
                    .map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
                p.stars.to_string(),
                p.range.to_string(),
                p.shield.to_string(),
                p.crit_chance.to_string(),
                p.crit_power.to_string(),
                p.dodge.to_string(),
            ];
            let digest = format!("{:x}", Sha1::digest(fields.join("|").as_bytes()));
            assert_eq!(
                digest,
                row[0].as_str().unwrap(),
                "factory {name:?}: {fields:?}"
            );
            for (i, map) in ["town", "CraggyCoast", "DarkIceMountain"]
                .into_iter()
                .enumerate()
            {
                let before = g.world.uuid_counter;
                let value = if i == 0 {
                    super::super::regions::is_in_region(&mut g, name, map)
                } else {
                    g.state.additional_pokemons = if i == 2 { Pkm::ALL.to_vec() } else { vec![] };
                    super::super::regions::is_in_region_with_state(&mut g, name, map)
                };
                assert_eq!(
                    serde_json::json!([value, g.world.uuid_counter - before]),
                    row[1][i],
                    "region {name:?}, {map}"
                );
            }
            assert_eq!(
                get_alt_form_for_player(&mut g, name, 0).as_str(),
                row[2].as_str().unwrap(),
                "alt {name:?}"
            );
        }
    }
}
