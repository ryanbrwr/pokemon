//! The exporter evaluates each class on every map, both with and without GameState.
use crate::enums::*;
use crate::game::{Game, data::game_data};

// port of pokemon.ts:Pokemon.isInRegion(map,state), including its originalVariant constructor
fn check_region(g: &mut Game, pkm: Pkm, map: &str, with_state: bool) -> bool {
    let data = game_data();
    if map != "town"
        && !crate::data::unit_hooks(pkm)
            .iter()
            .any(|hook| hook == "isInRegion")
        && data
            .pokemons
            .get(pkm.as_str())
            .and_then(|row| row.family.as_ref())
            .is_some_and(|family| data.pkm_regional_base_variants.contains_key(family))
    {
        g.next_uuid();
    }
    data.in_region(
        pkm,
        map,
        with_state.then_some(g.state.additional_pokemons.as_slice()),
    )
}

// port of pokemon.ts:isInRegion(map)
pub fn is_in_region(g: &mut Game, pkm: Pkm, map: &str) -> bool {
    check_region(g, pkm, map, false)
}

// port of pokemon.ts:isInRegion(map,state)
pub fn is_in_region_with_state(g: &mut Game, pkm: Pkm, map: &str) -> bool {
    check_region(g, pkm, map, true)
}
