//! port of core/pools.ts (v7: starters, unique and legendary propositions moved out of shop.ts).

use crate::data::get_pokemon_data;
use crate::enums::*;
use crate::game::data::game_data;
use crate::game::enums::*;
use crate::game::pokemon::factory::get_alt_form_for_player;
use crate::game::pokemon::regions::is_in_region;
use crate::game::{Game, Seat};
use crate::utils::random::{chance, pick_n_random_in, pick_random_in};

fn config(key: &str) -> &'static serde_json::Value {
    &game_data().config[key]
}
fn rate(key: &str) -> f64 {
    config(key).as_f64().unwrap_or(f64::NAN)
}

// port of Pokemon.ts:pkmsFromProposition(proposition)[0]
pub fn first_pkm(proposition: &PkmProposition) -> Option<Pkm> {
    match proposition {
        PkmProposition::Pkm(p) => Some(*p),
        PkmProposition::Duo(d) => game_data().pkm_duos.get(d)?.first().and_then(|s| Pkm::parse(s)),
    }
}

/// `UniquePool` / `LegendaryPool` (config/game/pools.ts)
pub fn proposition_pool(key: &str) -> Vec<PkmProposition> {
    config(key)
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let s = v.as_str()?;
            Some(Pkm::parse(s).map(PkmProposition::Pkm).unwrap_or_else(|| PkmProposition::Duo(s.to_string())))
        })
        .collect()
}

// port of synergies.ts:hasSynergy on a fresh model (types or STELLAR)
fn has_synergy(types: &[Synergy], s: Synergy) -> bool {
    types.contains(&s) || types.contains(&Synergy::STELLAR)
}

// port of pools.ts:filterCandidates(proposition, synergyWanted, map, pokemonsProposed, excluding)
pub fn filter_candidates(
    g: &mut Game,
    player: Seat,
    proposition: &PkmProposition,
    synergy_wanted: Option<Synergy>,
    pokemons_proposed: &[PkmProposition],
    excluding: &[Pkm],
) -> bool {
    let Some(pkm) = first_pkm(proposition) else {
        return false;
    };
    if excluding.contains(&pkm) {
        return false;
    }
    let types = get_pokemon_data(pkm).types;
    if synergy_wanted.is_some_and(|wanted| !types.contains(&wanted)) {
        return false;
    }
    let row = &game_data().pokemons[pkm.as_str()];
    if row.regional {
        g.next_uuid();
        if !is_in_region(g, pkm, &g.world.players[player].map.clone()) {
            return false;
        }
    }
    if pokemons_proposed.iter().filter_map(first_pkm).any(|p| {
        game_data().pokemons[p.as_str()].family == row.family || crate::game::precomputed::is_regional_variant(g, p, pkm)
    }) {
        return false;
    }
    if let Some(variants) = game_data().pkm_regional_variants.get(pkm.as_str()) {
        for variant in variants.iter().filter_map(|s| Pkm::parse(s)) {
            g.next_uuid();
            let variant_types = get_pokemon_data(variant).types;
            if is_in_region(g, variant, &g.world.players[player].map.clone())
                && synergy_wanted.is_some_and(|t| types.contains(&t) && !has_synergy(&variant_types, t))
            {
                return false;
            }
        }
    }
    true
}

// shared tail of the three proposition loops: pick, regional variant, alt form
fn pick_candidate(
    g: &mut Game,
    player: Seat,
    all: &[PkmProposition],
    wanted: Option<Synergy>,
    proposed: &[PkmProposition],
    excluding: &[Pkm],
) -> (Option<PkmProposition>, bool) {
    let mut candidates: Vec<_> =
        all.iter().filter(|p| filter_candidates(g, player, p, wanted, proposed, excluding)).cloned().collect();
    let initially_empty = candidates.is_empty();
    if initially_empty {
        candidates = all.iter().filter(|p| filter_candidates(g, player, p, None, proposed, excluding)).cloned().collect();
    }
    let Some(mut selected) = pick_random_in(&mut g.world.rng, &candidates) else {
        return (None, initially_empty);
    };
    if let PkmProposition::Pkm(p) = selected {
        if let Some(variants) = game_data().pkm_regional_variants.get(p.as_str()) {
            let regional: Vec<_> = variants
                .iter()
                .filter_map(|s| Pkm::parse(s))
                .filter(|&v| {
                    g.next_uuid();
                    is_in_region(g, v, &g.world.players[player].map.clone())
                })
                .collect();
            if !regional.is_empty() {
                selected = PkmProposition::Pkm(pick_random_in(&mut g.world.rng, &regional).unwrap_or(p));
            }
        }
    }
    if let PkmProposition::Pkm(p) = selected {
        if config("PkmAltFormsByPkm").get(p.as_str()).is_some() {
            selected = PkmProposition::Pkm(get_alt_form_for_player(g, p, player));
        }
    }
    (Some(selected), initially_empty)
}

fn remove_from(list: &mut Vec<PkmProposition>, value: &PkmProposition) {
    if let Some(j) = list.iter().position(|p| p == value) {
        list.remove(j);
    }
}

fn limit_synergies(g: &mut Game, portal_synergies: &[Synergy]) -> Vec<Synergy> {
    let n = rate("NB_UNIQUE_PROPOSITIONS") as usize;
    if portal_synergies.len() > n {
        pick_n_random_in(&mut g.world.rng, portal_synergies, n)
    } else {
        portal_synergies.to_vec()
    }
}

// port of pools.ts:assignStarters(player, state, portalSynergies)
pub fn assign_starters(g: &mut Game, player: Seat, portal_synergies: &[Synergy]) {
    let mut starter_rarity = Rarity::COMMON;
    if g.state.town_encounter == Some(Pkm::BIDOOF) {
        starter_rarity = Rarity::UNCOMMON;
    } else if g.state.town_encounter == Some(Pkm::LOUDRED) {
        starter_rarity = Rarity::RARE;
    }
    let pool = match crate::game::shop::get_pool(&mut g.state.shop, starter_rarity) {
        Some(p) => p.clone(),
        None => g.state.shop.common_pool.clone(),
    };
    let rule = g.state.special_game_rule;
    let pkms_with_alt_forms: Vec<Pkm> = config("PkmsWithAltForms")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| Pkm::parse(v.as_str()?))
        .collect();
    let mut all: Vec<PkmProposition> = vec![];
    for pkm in pool {
        // only keep desired alt form for player
        if pkms_with_alt_forms.contains(&pkm) && get_alt_form_for_player(g, pkm, player) != pkm {
            continue;
        }
        all.push(PkmProposition::Pkm(pkm));
    }
    if rule == Some(SpecialGameRule::UNIQUE_STARTER) {
        all = proposition_pool("UniquePool");
    } else if rule == Some(SpecialGameRule::FIRST_PARTNER) {
        all = crate::game::side::scribbles::pick_first_partners(g, player).into_iter().map(PkmProposition::Pkm).collect();
    }
    let types = limit_synergies(g, portal_synergies);
    let count = rate("NB_STARTERS") as usize;
    let mut proposed: Vec<PkmProposition> = vec![];
    let mut items: Vec<Item> = vec![];
    for i in 0..count {
        let wanted = types.get(i).copied();
        let (selected, initially_empty) = pick_candidate(g, player, &all, wanted, &proposed, &[]);
        let Some(mut selected) = selected else {
            g.unsupported("game:pools:assignStarters:empty");
            return;
        };
        let components: Vec<Item> =
            ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF.iter().copied().filter(|c| !items.contains(c)).collect();
        // itemsProposed[i] = pickRandomIn(...) (undefined when empty: not reachable with 3 starters)
        let item = pick_random_in(&mut g.world.rng, &components);
        if let Some(item) = item {
            items.push(item);
        }
        if !proposed.contains(&PkmProposition::Pkm(Pkm::EEVEE))
            && (chance(&mut g.world.rng, rate("EEVEE_RATE"), None, 1.0) || initially_empty)
            && rule != Some(SpecialGameRule::FIRST_PARTNER)
            && rule != Some(SpecialGameRule::UNIQUE_STARTER)
        {
            selected = PkmProposition::Pkm(Pkm::EEVEE);
            if let Some(stone) = pick_random_in(&mut g.world.rng, &FOSSIL_STONES) {
                if i < items.len() {
                    items[i] = stone;
                }
            }
        }
        remove_from(&mut all, &selected);
        proposed.push(selected);
    }
    let choice = crate::game::models::schema::new_player_choice(g, PlayerChoiceType::STARTER, items, proposed, vec![]);
    g.state.players[player].choices.push(choice);
}

// port of pools.ts:assignUniquePropositions(player, portalSynergies)
pub fn assign_unique_propositions(g: &mut Game, player: Seat, portal_synergies: &[Synergy]) {
    let mut all = proposition_pool("UniquePool");
    let types = limit_synergies(g, portal_synergies);
    let count = rate("NB_UNIQUE_PROPOSITIONS") as usize;
    let mut proposed: Vec<PkmProposition> = vec![];
    for i in 0..count {
        let wanted = types.get(i).copied();
        let (selected, _) = pick_candidate(g, player, &all, wanted, &proposed, &[]);
        let Some(mut selected) = selected else {
            g.unsupported("game:pools:assignUniquePropositions:empty");
            return;
        };
        if !proposed.contains(&PkmProposition::Pkm(Pkm::KECLEON)) && chance(&mut g.world.rng, rate("KECLEON_RATE"), None, 1.0) {
            selected = PkmProposition::Pkm(Pkm::KECLEON);
        }
        remove_from(&mut all, &selected);
        proposed.push(selected);
    }
    let choice = crate::game::models::schema::new_player_choice(g, PlayerChoiceType::UNIQUE, vec![], proposed, vec![]);
    g.state.players[player].choices.push(choice);
}

// port of pools.ts:assignLegendaries(player, synergiesWanted)
pub fn assign_legendaries(g: &mut Game, player: Seat, synergies_wanted: &[Synergy]) -> Vec<PkmProposition> {
    let mut proposed: Vec<PkmProposition> = vec![];
    let mut all = proposition_pool("LegendaryPool");
    for i in 0..crate::models::player::NB_LEGENDARY_PROPOSITIONS {
        let wanted = synergies_wanted.get(i).copied();
        let obtained: Vec<Pkm> = g.world.players[player]
            .board
            .keys()
            .into_iter()
            .filter(|pid| g.world[*pid].rarity == Rarity::LEGENDARY)
            .map(|pid| g.world[pid].name)
            .collect();
        let (selected, _) = pick_candidate(g, player, &all, wanted, &proposed, &obtained);
        let Some(mut selected) = selected else {
            g.unsupported("game:pools:assignLegendaries:empty");
            return proposed;
        };
        if !proposed.contains(&PkmProposition::Pkm(Pkm::ARCEUS)) && chance(&mut g.world.rng, rate("ARCEUS_RATE"), None, 1.0) {
            selected = PkmProposition::Pkm(Pkm::ARCEUS);
        }
        remove_from(&mut all, &selected);
        proposed.push(selected);
    }
    proposed
}
