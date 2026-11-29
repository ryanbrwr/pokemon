//! port of models/colyseus-models/pokemon-customs.ts + utils/avatar.ts (avatar strings, shiny /
//! emotion customs used by createPokemonFromName(pkm, player)). Owner: batch `player`.

use crate::enums::Pkm;
use crate::game::{Game, Seat};

/// `{ shiny, emotion }` resolved for a Pkm
#[derive(Clone, Debug, Default)]
pub struct PkmCustom {
    pub shiny: bool,
    pub emotion: String,
}

// port of pokemon-customs.ts:PokemonCustoms.constructor(collection, avatar)
pub fn init_customs(g: &mut Game, player: Seat) {
    // TrainingRoom passes an empty collection when seating each self-play player.
    g.state.players[player].pokemon_customs.clear();
}

// port of pokemon-customs.ts:getPkmWithCustom(pkm, customs)
pub fn get_pkm_with_custom(g: &mut Game, player: Seat, pkm: Pkm) -> PkmCustom {
    let index = crate::game::data::game_data().pkm_index.get(pkm.as_str());
    let custom = g.state.players[player].pokemon_customs.iter()
        .find(|(k, _)| Some(k) == index).map_or(0, |(_, v)| *v as u8);
    PkmCustom {
        shiny: custom >= 128,
        emotion: COLLECTION_EMOTIONS.get((custom & 127) as usize).copied().unwrap_or("Normal").to_owned(),
    }
}

// port of avatar.ts:getAvatarString(index, shiny, emotion) (callers pass PkmIndex[MAGIKARP]
// = "0129" when upstream passes undefined, and "Normal" for a missing emotion)
pub fn get_avatar_string(index: &str, shiny: bool, emotion: &str) -> String {
    let shiny_pad = if shiny { if index.len() == 4 { "/0000/0001" } else { "/0001" } } else { "" };
    format!("{}{}/{}", index.replacen('-', "/", 1), shiny_pad, if emotion.is_empty() { "Normal" } else { emotion })
}

// port of avatar.ts:getPokemonCustomFromAvatar(avatar) -> (name, shiny, emotion)
pub fn get_pokemon_custom_from_avatar(g: &mut Game, avatar: &str) -> (Pkm, bool, String) {
    let mut emotion = "Normal";
    let mut no_emotion = avatar.to_owned();
    for candidate in EMOTIONS {
        if avatar.contains(candidate) {
            emotion = candidate;
            no_emotion = avatar.replacen(candidate, "", 1);
        }
    }
    let trimmed = no_emotion.strip_suffix('/').unwrap_or(&no_emotion);
    let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
    let parts: Vec<_> = trimmed.split('/').collect();
    let (index, shiny) = if trimmed.contains("/0000/0001") {
        (parts[0].to_owned(), true)
    } else {
        match parts.as_slice() {
            [a] => (a.to_string(), false),
            [a, b] => (format!("{a}-{b}"), false),
            [a, b, c] => (format!("{a}-{b}"), *c == "0001"),
            [a, b, c, d] => (format!("{a}-{b}-0000-{d}"), *c == "0001"),
            _ => ("0019".to_owned(), false),
        }
    };
    let pkm = crate::game::data::game_data().pkm_by_index.get(&index)
        .and_then(|s| Pkm::parse(s)).unwrap_or(Pkm::RATTATA);
    (pkm, shiny, emotion.to_owned())
}

const EMOTIONS: [&str; 20] = ["Normal", "Happy", "Pain", "Angry", "Worried", "Sad", "Crying", "Shouting", "Teary-Eyed", "Determined", "Joyous", "Inspired", "Surprised", "Dizzy", "Special0", "Special1", "Sigh", "Stunned", "Special2", "Special3"];

const COLLECTION_EMOTIONS: [&str; 20] = ["Normal", "Happy", "Pain", "Angry", "Worried", "Sad", "Crying", "Shouting", "Teary-Eyed", "Determined", "Joyous", "Inspired", "Surprised", "Dizzy", "Sigh", "Stunned", "Special0", "Special1", "Special2", "Special3"];
