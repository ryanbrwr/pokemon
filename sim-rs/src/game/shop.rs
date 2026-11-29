//! port of models/shop.ts (shared pool, shops, propositions, fishing, magnet pull).
//! Owner: batch `shop`. Pools are `Vec<Pkm>` with upstream element order (removal = splice of
//! the first matching index, release = push), because `getRandomPokemonFromPool` picks by index.

use crate::data::get_pokemon_data;
use crate::game::data::game_data;
use crate::game::models::player::get_finalized_lines;
use crate::game::models::synergies::get_wild_chance;
use crate::game::pokemon::factory::get_alt_form_for_player;
use crate::game::pokemon::regions::{is_in_region, is_in_region_with_state};
use crate::utils::random::{
    chance, pick_n_random_in, pick_random_in, random_weighted, shuffle_array,
};

const RARITIES: [Rarity; 5] = [
    Rarity::COMMON,
    Rarity::UNCOMMON,
    Rarity::RARE,
    Rarity::EPIC,
    Rarity::ULTRA,
];
// port of config/game constants used by shop.ts
fn config(key: &str) -> &'static serde_json::Value {
    &game_data().config[key]
}
fn rate(key: &str) -> f64 {
    config(key).as_f64().unwrap_or(f64::NAN)
}
fn price(table: &str, key: &str) -> f64 {
    config(table)[key].as_f64().unwrap_or(f64::NAN)
}
// port of shop.ts:proposition in PkmDuos ? PkmDuos[proposition][0] : proposition
fn first_pkm(proposition: &PkmProposition) -> Option<Pkm> {
    match proposition {
        PkmProposition::Pkm(p) => Some(*p),
        PkmProposition::Duo(d) => game_data()
            .pkm_duos
            .get(d)?
            .first()
            .and_then(|s| Pkm::parse(s)),
    }
}
// port of shop.ts:Object.entries(PkmDuos).find
fn is_duo(name: Pkm) -> bool {
    game_data()
        .pkm_duos
        .values()
        .any(|list| list.iter().any(|p| p == name.as_str()))
}
// port of config/game/pokemons.ts:getUnownsPoolPerStage
fn unowns(stage: f64) -> Vec<Pkm> {
    let k = if stage < 10.0 {
        "UnownsStage1"
    } else if stage < 20.0 {
        "UnownsStage2"
    } else {
        "UnownsStage3"
    };
    config(k)
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| Pkm::parse(s.as_str()?))
        .collect()
}

use crate::enums::*;
use crate::game::enums::*;
use crate::game::state::GamePlayer;
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

/// shop.ts:Shop instance fields (shared pool per rarity)
#[derive(Clone, Debug, Default)]
pub struct Shop {
    pub common_pool: Vec<Pkm>,
    pub uncommon_pool: Vec<Pkm>,
    pub rare_pool: Vec<Pkm>,
    pub epic_pool: Vec<Pkm>,
    pub ultra_pool: Vec<Pkm>,
}

// port of shop.ts:getPoolSize(rarity, maxStars)
pub fn get_pool_size(rarity: Rarity, max_stars: f64) -> f64 {
    crate::game::data::game_data().pool_size(rarity, max_stars)
}

// port of shop.ts:getSellPrice(pokemon, specialGameRule)
pub fn get_sell_price(
    g: &mut Game,
    pokemon: Pid,
    special_game_rule: Option<SpecialGameRule>,
) -> f64 {
    let pokemon = &g.world.pokemons[pokemon.0 as usize];
    let name = pokemon.name;
    if special_game_rule == Some(SpecialGameRule::FREE_MARKET) && name != Pkm::EGG {
        return 0.0;
    }
    let candy = pokemon.items.has(Item::RARE_CANDY);
    let mut stars = if candy {
        crate::js::at_least(1.0, pokemon.stars - 1.0)
    } else {
        pokemon.stars
    };
    if matches!(name, Pkm::CHERRIM_SUNLIGHT | Pkm::MOTHIM) {
        stars -= 1.0;
    }
    let duo = is_duo(name);
    let key = match name {
        Pkm::EGG if pokemon.shiny => "SHINY_EGG",
        Pkm::EGG
        | Pkm::DITTO
        | Pkm::FALINKS_TROOPER
        | Pkm::MELTAN
        | Pkm::MAGIKARP
        | Pkm::FEEBAS
        | Pkm::WISHIWASHI
        | Pkm::REMORAID => name.as_str(),
        Pkm::PIKACHU_LIBRE | Pkm::PIKACHU_SURFER => "PIKACHU",
        Pkm::OCTILLERY if candy => "REMORAID",
        Pkm::GYARADOS if candy => "MAGIKARP",
        Pkm::MILOTIC if candy => "FEEBAS",
        Pkm::WISHIWASHI_SCHOOL if candy => "WISHIWASHI",
        Pkm::OCTILLERY | Pkm::GYARADOS | Pkm::MILOTIC | Pkm::WISHIWASHI_SCHOOL => name.as_str(),
        _ if game_data().unowns.iter().any(|u| u == name.as_str()) => "UNOWN",
        _ if pokemon.rarity == Rarity::HATCH => {
            let prices: Vec<_> = config("SellPrices")["HATCH"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p.as_f64())
                .collect();
            return crate::js::by_stars(&prices, stars, prices.last().copied().unwrap_or(f64::NAN));
        }
        _ if pokemon.rarity == Rarity::UNIQUE => {
            if duo {
                "UNIQUE_DUO"
            } else {
                "UNIQUE"
            }
        }
        _ if pokemon.rarity == Rarity::LEGENDARY => {
            if duo {
                "LEGENDARY_DUO"
            } else {
                "LEGENDARY"
            }
        }
        _ if game_data().baseline(name) == Pkm::EEVEE => "EEVEE",
        Pkm::ANNIHILAPE => "ANNIHILAPE",
        _ => {
            let cost = price("RarityCost", pokemon.rarity.as_str());
            return if duo {
                (cost * stars / 2.0).ceil()
            } else if stars == 1.0 {
                cost
            } else {
                (cost * crate::js::pow(3.0, stars - 1.0) * 0.75).ceil()
            };
        }
    };
    price("SellPrices", key)
}

// port of shop.ts:getBuyPrice(name, specialGameRule)
pub fn get_buy_price(g: &Game, name: Pkm, special_game_rule: Option<SpecialGameRule>) -> f64 {
    if special_game_rule == Some(SpecialGameRule::FREE_MARKET) {
        return 0.0;
    }
    match name {
        Pkm::DITTO | Pkm::FALINKS_TROOPER | Pkm::MELTAN => price("BuyPrices", name.as_str()),
        _ if game_data().unowns.iter().any(|u| u == name.as_str()) => price("BuyPrices", "UNOWN"),
        _ => price("RarityCost", get_pokemon_data(name).rarity.as_str()),
    }
}

// port of shop.ts:Shop.constructor (pools filled from Common/Uncommon/Rare/Epic/UltraShop)
pub fn new_shop(g: &mut Game) -> Shop {
    let mut shop = Shop::default();
    for rarity in RARITIES {
        let count = get_pool_size(rarity, 3.0) as usize;
        if let Some(pool) = get_pool(&mut shop, rarity) {
            for name in &game_data().shop_lists[rarity.as_str()] {
                if let Some(p) = Pkm::parse(name) {
                    pool.extend(std::iter::repeat_n(p, count));
                }
            }
        }
    }
    shop
}

// port of shop.ts:Shop.getPool(rarity)
pub fn get_pool(shop: &mut Shop, rarity: Rarity) -> Option<&mut Vec<Pkm>> {
    match rarity {
        Rarity::COMMON => Some(&mut shop.common_pool),
        Rarity::UNCOMMON => Some(&mut shop.uncommon_pool),
        Rarity::RARE => Some(&mut shop.rare_pool),
        Rarity::EPIC => Some(&mut shop.epic_pool),
        Rarity::ULTRA => Some(&mut shop.ultra_pool),
        _ => None,
    }
}

// port of shop.ts:Shop.getRegionalPool(rarity, player)
pub fn get_regional_pool(player: &mut GamePlayer, rarity: Rarity) -> Option<&mut Vec<Pkm>> {
    match rarity {
        Rarity::COMMON => Some(&mut player.common_regional_pool),
        Rarity::UNCOMMON => Some(&mut player.uncommon_regional_pool),
        Rarity::RARE => Some(&mut player.rare_regional_pool),
        Rarity::EPIC => Some(&mut player.epic_regional_pool),
        Rarity::ULTRA => Some(&mut player.ultra_regional_pool),
        _ => None,
    }
}

// port of shop.ts:Shop.addAdditionalPokemon(pkmProposition, state)
pub fn add_additional_pokemon(g: &mut Game, pkm_proposition: &PkmProposition) {
    let Some(pkm) = first_pkm(pkm_proposition) else {
        return;
    };
    if g.state.additional_pokemons.contains(&pkm) {
        return;
    }
    g.state.additional_pokemons.push(pkm);
    let rarity = get_pokemon_data(pkm).rarity;
    if let Some(pool) = get_pool(&mut g.state.shop, rarity) {
        let stages = game_data().pokemons[pkm.as_str()]
            .stages
            .unwrap_or(f64::NEG_INFINITY);
        pool.extend(std::iter::repeat_n(
            pkm,
            get_pool_size(rarity, stages) as usize,
        ));
    }
}

// port of shop.ts:Shop.addRegionalPokemon(pkm, player)
pub fn add_regional_pokemon(g: &mut Game, pkm: Pkm, player: Seat) {
    let rarity = get_pokemon_data(pkm).rarity;
    if let Some(pool) = get_regional_pool(&mut g.state.players[player], rarity) {
        let stages = game_data().pokemons[pkm.as_str()]
            .stages
            .unwrap_or(f64::NEG_INFINITY);
        pool.extend(std::iter::repeat_n(
            pkm,
            get_pool_size(rarity, stages) as usize,
        ));
    }
}

// port of shop.ts:Shop.resetRegionalPool(player)
pub fn reset_regional_pool(g: &mut Game, player: Seat) {
    for rarity in RARITIES {
        if let Some(pool) = get_regional_pool(&mut g.state.players[player], rarity) {
            pool.retain(|p| !game_data().pokemons[p.as_str()].regional);
        }
    }
}

// port of shop.ts:Shop.releasePokemon(pkm, player, state)
pub fn release_pokemon(g: &mut Game, pkm: Pkm, player: Seat) {
    let data = get_pokemon_data(pkm);
    let mut count: usize = match pkm {
        Pkm::CHERRIM_SUNLIGHT | Pkm::ANNIHILAPE => 3,
        Pkm::MOTHIM => 1,
        _ if data.stars >= 3.0 => 9,
        _ if data.stars == 2.0 => 3,
        _ => 1,
    };
    if is_duo(pkm) {
        count = count.div_ceil(2);
    }
    let pool = if game_data().pokemons[pkm.as_str()].regional {
        g.next_uuid();
        if !is_in_region_with_state(g, pkm, &g.world.players[player].map.clone()) {
            return;
        }
        get_regional_pool(&mut g.state.players[player], data.rarity)
    } else {
        get_pool(&mut g.state.shop, data.rarity)
    };
    if let Some(pool) = pool {
        pool.extend(std::iter::repeat_n(game_data().baseline(pkm), count));
    }
}

// port of shop.ts:Shop.refillShop(player, state, specificTypes)
pub fn refill_shop(g: &mut Game, player: Seat, specific_types: Option<&[Synergy]>) {
    for i in 0..g.state.players[player].shop.len() {
        if matches!(
            g.state.players[player].shop[i],
            Pkm::DEFAULT | Pkm::MAGIKARP
        ) {
            g.state.players[player].shop[i] =
                pick_pokemon(g, player, i as i32, false, specific_types);
        }
    }
}

// port of shop.ts:Shop.assignShop(player, manualRefresh, state)
pub fn assign_shop(g: &mut Game, player: Seat, manual_refresh: bool) {
    for p in g.state.players[player].shop.clone() {
        release_pokemon(g, p, player);
    }
    let mut psychic = g.world.players[player].synergy(Synergy::PSYCHIC);
    let gp = &mut g.state.players[player];
    if !manual_refresh && gp.unown_reminiscences > 0.0 {
        psychic += gp.unown_reminiscences;
        gp.unown_reminiscences = 0.0;
    }
    let transcendence = psychic >= crate::data::synergy_thresholds(Synergy::PSYCHIC)[2];
    if transcendence {
        gp.shops_since_last_unown_shop += 1.0;
    }
    let unown_shop = transcendence
        && ((!manual_refresh && !gp.shop_locked)
            || (manual_refresh
                && gp.shops_since_last_unown_shop == rate("UNOWN_PSY7_NB_SHOPS_INTERVAL")));
    let size = crate::game::utils::SHOP_SIZE;
    if gp.shop.len() < size {
        gp.shop.resize(size, Pkm::DEFAULT);
    }
    if unown_shop {
        g.world.players[player].shop_free_rolls += 1.0;
        gp.shops_since_last_unown_shop = 0.0;
        let mut pool = unowns(g.state.stage_level);
        for i in 0..size {
            let index = (g.world.rng.next() * pool.len() as f64).floor() as usize;
            gp.shop[i] = pool.remove(index);
        }
    } else {
        for i in 0..size {
            g.state.players[player].shop[i] = pick_pokemon(g, player, i as i32, false, None);
        }
    }
}

// port of shop.ts:Shop.assignSootheBellShop(player, state, specificTypes)
pub fn assign_soothe_bell_shop(g: &mut Game, player: Seat, specific_types: &[Synergy]) {
    for p in g.state.players[player].shop.clone() {
        release_pokemon(g, p, player);
    }
    let size = crate::game::utils::SHOP_SIZE;
    if g.state.players[player].shop.len() < size {
        g.state.players[player].shop.resize(size, Pkm::DEFAULT);
    }
    for i in 0..size {
        g.state.players[player].shop[i] =
            pick_pokemon(g, player, i as i32, true, Some(specific_types));
    }
}

// port of shop.ts:Shop.assignUniquePropositions(player, state, portalSynergies)
// (its inner `filterCandidates` closure is `filter_candidates` below)
pub fn assign_unique_propositions(g: &mut Game, player: Seat, portal_synergies: &[Synergy]) {
    let stage = g.state.stage_level;
    let stages = &game_data().portal_carousel_stages;
    let kind = if stages.first() == Some(&stage) {
        PlayerChoiceType::STARTER
    } else if stages.get(1) == Some(&stage) {
        PlayerChoiceType::UNIQUE
    } else if stages.get(2) == Some(&stage) {
        PlayerChoiceType::LEGENDARY
    } else {
        g.unsupported("game:shop:assignUniquePropositions:stage");
        return;
    };
    let starter = kind == PlayerChoiceType::STARTER;
    let rule = g.state.special_game_rule;
    let mut candidates: Vec<_> =
        if starter && stage == 0.0 && rule == Some(SpecialGameRule::FIRST_PARTNER) {
            crate::game::side::scribbles::pick_first_partners(g, player)
                .into_iter()
                .map(PkmProposition::Pkm)
                .collect()
        } else if starter && !(stage == 0.0 && rule == Some(SpecialGameRule::UNIQUE_STARTER)) {
            g.state
                .shop
                .common_pool
                .iter()
                .copied()
                .map(PkmProposition::Pkm)
                .collect()
        } else {
            let key = if kind == PlayerChoiceType::LEGENDARY {
                "LegendaryPool"
            } else {
                "UniquePool"
            };
            config(key)
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    let s = v.as_str()?;
                    Some(
                        Pkm::parse(s)
                            .map(PkmProposition::Pkm)
                            .unwrap_or_else(|| PkmProposition::Duo(s.to_string())),
                    )
                })
                .collect()
        };
    let unique_count = rate("NB_UNIQUE_PROPOSITIONS") as usize;
    let types = if portal_synergies.len() > unique_count {
        pick_n_random_in(&mut g.world.rng, portal_synergies, unique_count)
    } else {
        portal_synergies.to_vec()
    };
    let count = if starter {
        rate("NB_STARTERS") as usize
    } else {
        unique_count
    };
    let mut proposed = vec![];
    let mut items = vec![];
    for i in 0..count {
        let wanted = types.get(i).copied();
        let mut options: Vec<_> = candidates
            .iter()
            .filter(|p| filter_candidates(g, player, p, wanted, &proposed))
            .cloned()
            .collect();
        let initially_empty = options.is_empty();
        if initially_empty {
            options = candidates
                .iter()
                .filter(|p| filter_candidates(g, player, p, None, &proposed))
                .cloned()
                .collect();
        }
        let Some(mut pick) = pick_random_in(&mut g.world.rng, &options) else {
            g.unsupported("game:shop:assignUniquePropositions:empty");
            return;
        };
        if let PkmProposition::Pkm(p) = pick {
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
                    pick = PkmProposition::Pkm(
                        pick_random_in(&mut g.world.rng, &regional).unwrap_or(p),
                    );
                }
            }
        }
        if let PkmProposition::Pkm(p) = pick {
            if config("PkmAltFormsByPkm").get(p.as_str()).is_some() {
                pick = PkmProposition::Pkm(get_alt_form_for_player(g, p, player));
            }
        }
        if starter {
            let components: Vec<_> = game_data()
                .item_components_no_fossil_or_scarf
                .iter()
                .filter_map(|s| Item::parse(s))
                .filter(|c| !items.contains(c))
                .collect();
            if let Some(item) = pick_random_in(&mut g.world.rng, &components) {
                items.push(item);
            }
        }
        if starter
            && !proposed.contains(&PkmProposition::Pkm(Pkm::EEVEE))
            && (chance(&mut g.world.rng, rate("EEVEE_RATE"), None, 1.0) || initially_empty)
            && !matches!(
                rule,
                Some(SpecialGameRule::FIRST_PARTNER | SpecialGameRule::UNIQUE_STARTER)
            )
        {
            pick = PkmProposition::Pkm(Pkm::EEVEE);
            items[i] = Item::FOSSIL_STONE;
        } else if kind == PlayerChoiceType::UNIQUE
            && !proposed.contains(&PkmProposition::Pkm(Pkm::KECLEON))
            && chance(&mut g.world.rng, rate("KECLEON_RATE"), None, 1.0)
        {
            pick = PkmProposition::Pkm(Pkm::KECLEON);
        } else if kind == PlayerChoiceType::LEGENDARY
            && !proposed.contains(&PkmProposition::Pkm(Pkm::ARCEUS))
            && chance(&mut g.world.rng, rate("ARCEUS_RATE"), None, 1.0)
        {
            pick = PkmProposition::Pkm(Pkm::ARCEUS);
        }
        if let Some(j) = candidates.iter().position(|p| *p == pick) {
            candidates.remove(j);
        }
        proposed.push(pick);
    }
    let choice = crate::game::models::schema::new_player_choice(g, kind, items, proposed, vec![]);
    g.state.players[player].choices.push(choice);
}

// port of shop.ts:assignUniquePropositions.filterCandidates(proposition) (survey: filterCandidates2)
pub fn filter_candidates(
    g: &mut Game,
    player: Seat,
    proposition: &PkmProposition,
    synergy_wanted: Option<Synergy>,
    pokemons_proposed: &[PkmProposition],
) -> bool {
    let Some(pkm) = first_pkm(proposition) else {
        return false;
    };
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
        game_data().pokemons[p.as_str()].family == row.family
            || crate::game::precomputed::is_regional_variant(g, p, pkm)
    }) {
        return false;
    }
    if let Some(variants) = game_data().pkm_regional_variants.get(pkm.as_str()) {
        for variant in variants.iter().filter_map(|s| Pkm::parse(s)) {
            g.next_uuid();
            if is_in_region(g, variant, &g.world.players[player].map.clone())
                && synergy_wanted.is_some_and(|t| {
                    types.contains(&t) && !get_pokemon_data(variant).types.contains(&t)
                })
            {
                return false;
            }
        }
    }
    true
}

// port of shop.ts:Shop.getRandomPokemonFromPool(rarity, player, finals = new Set(), specificTypesWanted)
pub fn get_random_pokemon_from_pool(
    g: &mut Game,
    rarity: Rarity,
    player: Seat,
    finals: &[Pkm],
    specific_types_wanted: Option<&[Synergy]>,
) -> Pkm {
    // JS completes map before filter. Every candidate copy draws its own variant.
    let mut pool = get_pool(&mut g.state.shop, rarity)
        .cloned()
        .unwrap_or_default();
    if let Some(regional) = get_regional_pool(&mut g.state.players[player], rarity) {
        pool.extend_from_slice(regional);
    }
    // The pool has many copies of each species. Regional choices share a filtered list,
    // but each copy must still consume its own RNG draw in upstream order.
    struct ShopSpecies {
        variants: Vec<Pkm>,
        types: Vec<Synergy>,
        baseline: Pkm,
        has_alt_forms: bool,
    }
    static SPECIES: std::sync::OnceLock<Vec<ShopSpecies>> = std::sync::OnceLock::new();
    let species = SPECIES.get_or_init(|| {
        let game = game_data();
        let alt_forms = config("PkmsWithAltForms").as_array();
        Pkm::ALL.iter().map(|&pkm| ShopSpecies {
            variants: game.pkm_regional_variants.get(pkm.as_str()).into_iter().flatten()
                .filter_map(|name| Pkm::parse(name)).collect(),
            types: get_pokemon_data(pkm).types,
            baseline: game.baseline(pkm),
            has_alt_forms: alt_forms.is_some_and(|forms|
                forms.iter().any(|form| form.as_str() == Some(pkm.as_str()))),
        }).collect()
    });
    let mut previous = None;
    let mut available = Vec::new();
    for pkm in &mut pool {
        let regional = &species[*pkm as usize].variants;
        if regional.is_empty() { continue; }
        if previous != Some(*pkm) {
            previous = Some(*pkm);
            available.clear();
            available.extend(regional.iter().copied().filter(|variant|
                g.world.players[player].regional_pokemons.contains(variant)));
        }
        if !available.is_empty() {
            *pkm = pick_random_in(&mut g.world.rng, &available).unwrap_or(*pkm);
        }
    }

    // Eligibility reads the player's current forms and synergies and makes no draws.
    // It is constant for duplicates during this one shop pick.
    let mut eligible = [None; Pkm::ALL.len()];
    pool.retain(|&pkm| *eligible[pkm as usize].get_or_insert_with(|| {
        let data = &species[pkm as usize];
        let wanted = specific_types_wanted.map_or_else(
            || !data.types.contains(&Synergy::WILD),
            |types| types.iter().any(|t| data.types.contains(t)),
        );
        (!data.has_alt_forms || get_alt_form_for_player(g, pkm, player) == pkm)
            && wanted && !finals.contains(&data.baseline)
    }));
    let pkm = if !pool.is_empty() {
        pick_random_in(&mut g.world.rng, &pool).unwrap_or(Pkm::MAGIKARP)
    } else if let Some(wanted) = specific_types_wanted {
        if wanted.contains(&Synergy::WATER) {
            return Pkm::MAGIKARP;
        }
        return get_random_pokemon_from_pool(g, rarity, player, finals, None);
    } else {
        Pkm::MAGIKARP
    };
    let target = if game_data().pokemons[pkm.as_str()].regional {
        get_regional_pool(&mut g.state.players[player], rarity)
    } else {
        get_pool(&mut g.state.shop, rarity)
    };
    if let Some(target) = target {
        let baseline = game_data().baseline(pkm);
        if let Some(i) = target.iter().position(|p| *p == baseline) {
            target.remove(i);
        }
    }
    pkm
}

// port of shop.ts:Shop.pickPokemon(player, state, shopIndex = -1, noSpecial = false, specificTypes)
pub fn pick_pokemon(
    g: &mut Game,
    player: Seat,
    shop_index: i32,
    no_special: bool,
    specific_types: Option<&[Synergy]>,
) -> Pkm {
    let stage = g.state.stage_level;
    let stats = &g.state.players[player].game_stats;
    let ditto = rate("DITTO_BASE_RATE")
        + rate("DITTO_RATE_PER_REROLL") * stats.reroll_count_since_last_ditto;
    let rerolls = stats.reroll_count + stage;
    if g.state.special_game_rule != Some(SpecialGameRule::DITTO_PARTY)
        && chance(&mut g.world.rng, ditto, None, 1.0)
        && stage >= rate("MIN_STAGE_FOR_DITTO")
        && !no_special
    {
        g.state.players[player]
            .game_stats
            .reroll_count_since_last_ditto = 0.0;
        return if g.world.players[player].items.contains(&Item::MYSTERY_BOX) {
            Pkm::MELTAN
        } else {
            Pkm::DITTO
        };
    }
    let effects = &g.world.players[player].effects;
    if shop_index == 5
        && !no_special
        && ((effects.has(EffectEnum::PRECOGNITION)
            && rerolls % rate("UNOWN_PSY3_NB_SHOPS_INTERVAL") == 0.0)
            || (effects.has(EffectEnum::AURA)
                && rerolls % rate("UNOWN_PSY5_NB_SHOPS_INTERVAL") == 0.0))
    {
        return pick_random_in(&mut g.world.rng, &unowns(stage)).unwrap_or(Pkm::MAGIKARP);
    }
    if effects.has(EffectEnum::FALINKS_BRASS)
        && chance(&mut g.world.rng, rate("FALINKS_TROOPER_RATE"), None, 1.0)
    {
        return Pkm::FALINKS_TROOPER;
    }
    let wild = get_wild_chance(g, player, stage);
    let finals = get_finalized_lines(g, player);
    let board = g.world.players[player].board.keys();
    let mut attracted = None;
    for id in &board {
        let p = &g.world.pokemons[id.0 as usize];
        if p.items.has(Item::INCENSE)
            && chance(&mut g.world.rng, rate("INCENSE_CHANCE"), Some(p.luck), 1.0)
        {
            attracted = Some(*id);
        }
        if p.dishes.has(Item::HONEY)
            && chance(&mut g.world.rng, rate("HONEY_CHANCE"), Some(p.luck), 1.0)
        {
            attracted = Some(*id);
        }
    }
    let wanted = if let Some(types) = specific_types {
        Some(types.to_vec())
    } else if let Some(id) = attracted {
        Some(g.world.pokemons[id.0 as usize].types.values())
    } else if wild > 0.0 && chance(&mut g.world.rng, wild, None, 1.0) {
        Some(vec![Synergy::WILD])
    } else {
        [
            (Item::AQUA_MONICA, "AQUA_MONICA_CHANCE", Synergy::WATER),
            (Item::FIERY_DRUM, "FIERY_DRUM_CHANCE", Synergy::FIRE),
            (Item::GRASS_CORNET, "GRASS_CORNET_CHANCE", Synergy::GRASS),
            (Item::ICY_FLUTE, "ICY_FLUTE_CHANCE", Synergy::ICE),
            (Item::ROCK_HORN, "ROCK_HORN_CHANCE", Synergy::ROCK),
            (Item::SKY_MELODICA, "SKY_MELODICA_CHANCE", Synergy::FLYING),
            (Item::TERRA_CYMBAL, "TERRA_CYMBAL_CHANCE", Synergy::GROUND),
        ]
        .into_iter()
        .find_map(|(item, key, t)| {
            (g.world.players[player].items.contains(&item)
                && chance(&mut g.world.rng, rate(key), None, 1.0))
            .then(|| vec![t])
        })
    };
    let seed = g.world.rng.next();
    let probabilities = game_data()
        .rarity_probability_per_level
        .get(&(g.world.players[player].level as i32));
    let mut threshold = 0.0;
    let mut rarity = None;
    if let Some(probas) = probabilities {
        for (i, prob) in probas.iter().enumerate() {
            if seed <= threshold {
                break;
            }
            threshold += prob;
            rarity = RARITIES.get(i).copied();
        }
        if seed > threshold {
            rarity = None;
        }
    }
    if g.state.special_game_rule == Some(SpecialGameRule::HIGH_ROLLER)
        && chance(&mut g.world.rng, rate("HIGH_ROLLER_CHANCE"), None, 1.0)
        && !no_special
    {
        let special = if stage < 10.0 {
            Rarity::HATCH
        } else if stage < 20.0 {
            Rarity::UNIQUE
        } else {
            Rarity::LEGENDARY
        };
        return first_pkm(&pick_special_pokemon(g, special)).unwrap_or(Pkm::MAGIKARP);
    }
    let Some(rarity) = rarity else {
        return Pkm::MAGIKARP;
    };
    let repeat = board
        .iter()
        .filter(|id| g.world.pokemons[id.0 as usize].items.has(Item::REPEAT_BALL))
        .count();
    if shop_index >= 0
        && (shop_index as usize) < repeat
        && !no_special
        && rerolls % rate("REPEAT_BALL_UNIQUE_INTERVAL") == 0.0
    {
        if rerolls >= rate("REPEAT_BALL_LEGENDARY_CAP") {
            return first_pkm(&pick_special_pokemon(g, Rarity::LEGENDARY)).unwrap_or(Pkm::MAGIKARP);
        }
        if rerolls >= rate("REPEAT_BALL_UNIQUE_CAP") {
            return first_pkm(&pick_special_pokemon(g, Rarity::UNIQUE)).unwrap_or(Pkm::MAGIKARP);
        }
    }
    get_random_pokemon_from_pool(g, rarity, player, &finals, wanted.as_deref())
}

// port of shop.ts:Shop.pickSpecialPokemon(rarity)
pub fn pick_special_pokemon(g: &mut Game, rarity: Rarity) -> PkmProposition {
    let mut candidates: Vec<Pkm> = match rarity {
        Rarity::LEGENDARY | Rarity::UNIQUE => {
            let k = if rarity == Rarity::LEGENDARY {
                "LegendaryPool"
            } else {
                "UniquePool"
            };
            config(k)
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| Pkm::parse(v.as_str()?))
                .collect()
        }
        Rarity::HATCH => crate::game::precomputed::pokemons_per_rarity(g, rarity)
            .into_iter()
            .filter(|p| get_pokemon_data(*p).stars == 1.0)
            .collect(),
        _ => return PkmProposition::Pkm(Pkm::MAGIKARP),
    };
    shuffle_array(&mut g.world.rng, &mut candidates);
    let mut families = std::collections::HashSet::new();
    candidates.retain(|p| families.insert(&game_data().pokemons[p.as_str()].family));
    let picked = if candidates.is_empty() {
        Pkm::MAGIKARP
    } else {
        pick_random_in(&mut g.world.rng, &candidates).unwrap_or(Pkm::MAGIKARP)
    };
    PkmProposition::Pkm(picked)
}

// port of shop.ts:Shop.pickFish(player, rod, state)
pub fn pick_fish(g: &mut Game, player: Seat, rod: Item) -> Pkm {
    let mantine = g.world.players[player]
        .board
        .keys()
        .into_iter()
        .map(|id| &g.world.pokemons[id.0 as usize])
        .find(|p| matches!(p.name, Pkm::MANTINE | Pkm::MANTYKE))
        .map(|p| p.luck);
    let seed = g.world.rng.next();
    let finals = get_finalized_lines(g, player);
    let wild = get_wild_chance(g, player, g.state.stage_level);
    if !finals.contains(&Pkm::REMORAID)
        && (mantine
            .is_some_and(|luck| chance(&mut g.world.rng, rate("REMORAID_RATE"), Some(luck), 1.0))
            || chance(&mut g.world.rng, wild, None, 1.0))
    {
        return Pkm::REMORAID;
    }
    let weights = &config("FishRarityProbability")[rod.as_str()];
    let mut threshold = 0.0;
    for rarity in [
        Rarity::SPECIAL,
        Rarity::COMMON,
        Rarity::UNCOMMON,
        Rarity::RARE,
        Rarity::EPIC,
    ] {
        threshold += weights[rarity.as_str()].as_f64().unwrap_or(0.0);
        if seed < threshold {
            if rarity != Rarity::SPECIAL {
                let fish = get_random_pokemon_from_pool(
                    g,
                    rarity,
                    player,
                    &finals,
                    Some(&[Synergy::WATER]),
                );
                if fish != Pkm::MAGIKARP {
                    return fish;
                }
            }
            break;
        }
    }
    match rod {
        Item::SUPER_ROD => Pkm::WISHIWASHI,
        Item::GOOD_ROD => Pkm::FEEBAS,
        _ => Pkm::MAGIKARP,
    }
}

// port of shop.ts:Shop.magnetPull(meltan, player) — called from a fight through RoomHooks
// (the entity lives in the fight being updated; read what you need before swapping back)
pub fn magnet_pull(g: &mut Game, meltan_luck: f64, player: Seat) -> Pkm {
    magnet_pull_with_ap(g, 0.0, meltan_luck, player)
}

// port of shop.ts:Shop.magnetPull, with both stats of the live Meltan entity
pub fn magnet_pull_with_ap(g: &mut Game, ap: f64, luck: f64, player: Seat) -> Pkm {
    let finals = get_finalized_lines(g, player);
    let probabilities = game_data()
        .rarity_probability_per_level
        .get(&(g.world.players[player].level as i32));
    let Some(probabilities) = probabilities else {
        g.unsupported("game:shop:magnetPull:level");
        return Pkm::MELTAN;
    };
    let mut weights: Vec<_> = RARITIES
        .into_iter()
        .zip(probabilities.iter().copied())
        .collect();
    weights.push((Rarity::SPECIAL, 0.35));
    let rarity = random_weighted(&mut g.world.rng, &weights, Some(1.35), ap, 0.5, luck)
        .unwrap_or(Rarity::SPECIAL);
    if rarity != Rarity::SPECIAL {
        let p = get_random_pokemon_from_pool(g, rarity, player, &finals, Some(&[Synergy::STEEL]));
        if get_pokemon_data(p).types.contains(&Synergy::STEEL) {
            return p;
        }
    }
    Pkm::MELTAN
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn oracle() -> Value {
        serde_json::from_str(include_str!("../../game-parity/shop/expected.json")).unwrap()
    }

    #[test]
    fn all_species_prices_match_upstream() {
        let mut g = Game::default();
        for (name, expected) in oracle()["prices"].as_object().unwrap() {
            let p = Pkm::parse(name).unwrap();
            let pid = crate::models::pokemon_factory::create_pokemon_from_name(&mut g.world, p);
            let buy = get_buy_price(&mut g, p, None);
            let sell = get_sell_price(&mut g, pid, None);
            let unit = &mut g.world.pokemons[pid.0 as usize];
            unit.items.add(Item::RARE_CANDY);
            unit.shiny = true;
            let values = [
                buy,
                sell,
                get_sell_price(&mut g, pid, None),
                get_sell_price(&mut g, pid, Some(SpecialGameRule::FREE_MARKET)),
            ];
            for (v, e) in values.iter().zip(expected.as_array().unwrap()) {
                assert_eq!(Some(*v), e.as_f64(), "{name}");
            }
        }
    }

    fn runs(list: &[Pkm]) -> Value {
        let mut values: Vec<(&str, usize)> = Vec::new();
        for p in list {
            match values.last_mut() {
                Some((name, count)) if *name == p.as_str() => *count += 1,
                _ => values.push((p.as_str(), 1)),
            }
        }
        json!(values)
    }

    fn names(list: &[Pkm]) -> Value {
        json!(list.iter().map(|p| p.as_str()).collect::<Vec<_>>())
    }

    #[test]
    fn seeded_shop_operations_match_upstream() {
        for sample in oracle()["samples"].as_array().unwrap() {
            let seed = sample["seed"].as_i64().unwrap() as i32;
            let mut g = Game::blank(seed, None);
            crate::models::player::Player::new(&mut g.world, "player", "player", 0.0);
            g.state.players.push(Default::default());
            g.world.rng = crate::js::Rng::new(seed);
            g.world.uuid_counter = 0;
            g.world.players[0].level = 2.0;
            g.world.players[0].map = sample["map"].as_str().unwrap().to_owned();
            g.world.players[0].regional_pokemons = vec![Pkm::ALOLAN_RATTATA];
            g.world.players[0].flower_pots_spawn_order = vec![FlowerPot::PINK];
            g.state.stage_level = 6.0;
            g.state.players[0].shop = sample["shop"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| Pkm::parse(v.as_str().unwrap()).unwrap())
                .collect();
            g.state.shop = new_shop(&mut g);
            add_regional_pokemon(&mut g, Pkm::ALOLAN_RATTATA, 0);
            let duo = PkmProposition::Duo("PLUSLE_MINUN".into());
            add_additional_pokemon(&mut g, &duo);
            add_additional_pokemon(&mut g, &duo);
            release_pokemon(&mut g, Pkm::ALOLAN_RATICATE, 0);
            let mut operations = sample["operations"].as_array().unwrap().iter().enumerate();
            let mut check = |g: &Game, result: Value| {
                let (i, expected) = operations.next().unwrap();
                assert_eq!(
                    json!({"result": result, "calls":g.world.rng.calls,"uuid":g.world.uuid_counter}),
                    *expected,
                    "seed {seed}, operation {i}"
                );
            };
            assign_shop(&mut g, 0, true);
            check(&g, names(&g.state.players[0].shop));
            assign_soothe_bell_shop(&mut g, 0, &[Synergy::WATER]);
            check(&g, names(&g.state.players[0].shop));
            g.state.players[0].shop[1] = Pkm::DEFAULT;
            g.state.players[0].shop[4] = Pkm::MAGIKARP;
            refill_shop(&mut g, 0, Some(&[Synergy::ELECTRIC]));
            check(&g, names(&g.state.players[0].shop));
            for r in [Rarity::HATCH, Rarity::UNIQUE, Rarity::LEGENDARY] {
                let p = first_pkm(&pick_special_pokemon(&mut g, r)).unwrap();
                check(&g, json!(p.as_str()));
            }
            for rod in [Item::OLD_ROD, Item::GOOD_ROD, Item::SUPER_ROD] {
                let p = pick_fish(&mut g, 0, rod);
                check(&g, json!(p.as_str()));
            }
            let p = magnet_pull_with_ap(&mut g, 70.0, 10.0, 0);
            check(&g, json!(p.as_str()));
            for stage in [0.0, 10.0, 20.0] {
                g.state.stage_level = stage;
                assign_unique_propositions(
                    &mut g,
                    0,
                    &[
                        Synergy::FIRE,
                        Synergy::WATER,
                        Synergy::ELECTRIC,
                        Synergy::FLYING,
                        Synergy::GROUND,
                        Synergy::DARK,
                        Synergy::ICE,
                    ],
                );
                let choice = g.state.players[0].choices.last().unwrap();
                check(
                    &g,
                    json!({"id":choice.id,"kind":choice.kind.as_str(),"items":choice.items.iter().map(|i|i.as_str()).collect::<Vec<_>>(),
                "pokemons":choice.pokemons.iter().map(|v|match v {PkmProposition::Pkm(p)=>p.as_str(),PkmProposition::Duo(d)=>d.as_str()}).collect::<Vec<_>>() }),
                );
            }
            for (i, r) in RARITIES.into_iter().enumerate() {
                assert_eq!(
                    runs(get_pool(&mut g.state.shop, r).unwrap()),
                    sample["pools"][i]
                );
                assert_eq!(
                    runs(get_regional_pool(&mut g.state.players[0], r).unwrap()),
                    sample["regional"][i]
                );
            }
            assert_eq!(names(&g.state.additional_pokemons), sample["additional"]);
        }
    }
}
