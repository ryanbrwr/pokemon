//! Game-side precomputed lists from the pinned upstream.
use crate::enums::*;
use crate::game::{Game, data::game_data};

// port of precomputed-pokemon-data.ts:getRegularsTier1/getAdditionalsTier1
fn tier_one(pokemons: &[Pkm], additional: bool) -> Vec<Pkm> {
    pokemons
        .iter()
        .copied()
        .filter(|&p| {
            let data = crate::data::get_pokemon_data(p);
            data.stars == 1.0
                && data.skill != Ability::DEFAULT
                && game_data()
                    .pokemons
                    .get(p.as_str())
                    .is_some_and(|row| row.additional == additional && !row.regional)
        })
        .collect()
}

// port of precomputed-pokemon-data.ts:getRegularsTier1
pub fn get_regulars_tier1(_g: &mut Game, pokemons: &[Pkm]) -> Vec<Pkm> {
    tier_one(pokemons, false)
}

// port of precomputed-pokemon-data.ts:getAdditionalsTier1
pub fn get_additionals_tier1(_g: &mut Game, pokemons: &[Pkm]) -> Vec<Pkm> {
    tier_one(pokemons, true)
}

// port of precomputed-pokemon-data.ts:PRECOMPUTED_REGIONAL_MONS
pub fn precomputed_regional_mons(_g: &mut Game) -> Vec<Pkm> {
    game_data()
        .precomputed
        .regional_mons
        .iter()
        .filter_map(|s| Pkm::parse(s))
        .collect()
}

// port of precomputed-rarity.ts:PRECOMPUTED_POKEMONS_PER_RARITY
pub fn pokemons_per_rarity(_g: &mut Game, rarity: Rarity) -> Vec<Pkm> {
    game_data()
        .precomputed
        .pokemons_per_rarity
        .get(rarity.as_str())
        .into_iter()
        .flatten()
        .filter_map(|s| Pkm::parse(s))
        .collect()
}

// port of Pokemon.ts:isRegionalVariant
pub fn is_regional_variant(_g: &mut Game, a: Pkm, b: Pkm) -> bool {
    [(a, b), (b, a)].iter().any(|(base, variant)| {
        game_data()
            .pkm_regional_variants
            .get(base.as_str())
            .is_some_and(|v| v.iter().any(|x| x == variant.as_str()))
    })
}
