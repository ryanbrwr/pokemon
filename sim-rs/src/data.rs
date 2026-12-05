//! Static game data exported from the pinned upstream revision (see `parity/export-data.ts`).
//! Everything is parsed once on first use and then shared read-only between fights/threads.

use crate::enums::*;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

/// One row of `data/units.json`: the board model `PokemonFactory.createPokemonFromName(name)` builds.
#[derive(Clone, Debug)]
pub struct UnitData {
    pub name: Pkm,
    pub index: &'static str,
    pub rarity: Rarity,
    pub stars: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub atk: f64,
    pub def: f64,
    pub spe_def: f64,
    pub speed: f64,
    pub range: f64,
    pub max_pp: f64,
    pub ap: f64,
    pub luck: f64,
    pub crit_chance: f64,
    pub crit_power: f64,
    pub skill: Ability,
    pub passive: Passive,
    pub evolution: Pkm,
    pub evolutions: Vec<Pkm>,
    pub evolution_rule: String,
    pub additional: bool,
    pub regional: bool,
    pub can_hold_items: bool,
    pub stacks: f64,
    pub stacks_required: f64,
    pub dodge: f64,
    pub types: Vec<Synergy>,
    /// `evolutionRule.moneyRequired` (money evolutions)
    pub money_required: Option<f64>,
    /// `evolutionRule.numberRequired` (count evolutions)
    pub number_required: Option<f64>,
}

/// upstream `getPokemonData(name)` (precomputed-pokemon-data.ts).
#[derive(Clone, Debug)]
pub struct PokemonData {
    pub name: Pkm,
    pub skill: Ability,
    pub passive: Passive,
    pub stars: f64,
    pub rarity: Rarity,
    pub hp: f64,
    pub pp: f64,
    pub range: f64,
    pub types: Vec<Synergy>,
}

/// One entry of `PRECOMPUTED_POKEMONS_PER_TYPE_AND_CATEGORY`
#[derive(Clone, Debug, Default)]
pub struct TypeCategories {
    pub pokemons: Vec<Pkm>,
    pub unique_pokemons: Vec<Pkm>,
    pub legendary_pokemons: Vec<Pkm>,
    pub additional_pokemons: Vec<Pkm>,
    pub special_pokemons: Vec<Pkm>,
}

#[derive(Clone, Copy, Debug)]
pub struct AbilityFlags {
    pub requires_target: bool,
    pub can_crit_by_default: bool,
}

/// How an upstream effect table entry (ItemEffects/PassiveEffects/DishEffects) is wired.
#[derive(Clone, Debug)]
pub struct EffectEntry {
    /// declared as a factory function (fresh instance each time) rather than a shared instance
    pub is_fn: bool,
    /// JS constructor name (used for "delete by constructor")
    pub cls: String,
    /// the hook base class (OnHitEffect, PeriodicEffect, ...)
    pub base: String,
    pub interval_ms: Option<f64>,
}

pub struct Data {
    pub units: HashMap<Pkm, UnitData>,
    pub pokemon_data: HashMap<Pkm, PokemonData>,
    pub pokemons_per_type: HashMap<Synergy, Vec<Pkm>>,
    /// `PRECOMPUTED_POKEMONS_PER_RARITY[rarity]` (index-sorted)
    pub pokemons_per_rarity: HashMap<Rarity, Vec<Pkm>>,
    /// `PRECOMPUTED_POKEMONS_PER_TYPE_AND_CATEGORY[type]` (types absent upstream are absent here)
    pub pokemons_per_type_and_category: HashMap<Synergy, TypeCategories>,
    pub abilities: HashMap<Ability, AbilityFlags>,
    pub ability_class: HashMap<Ability, String>,
    pub item_effects: HashMap<Item, Vec<EffectEntry>>,
    pub passive_effects: HashMap<Passive, Vec<EffectEntry>>,
    pub dish_effects: HashMap<Item, Vec<EffectEntry>>,
    /// sprite timings `delays[index] = {d, t}`
    pub delays: HashMap<String, (f64, f64)>,
    /// `ItemStats[item]` as ordered (stat, value) pairs (insertion order matters)
    pub item_stats: HashMap<Item, Vec<(Stat, f64)>>,
    pub synergy_tiers: HashMap<Synergy, Vec<EffectEnum>>,
    pub synergy_thresholds: HashMap<Synergy, Vec<f64>>,
    pub weather_threshold: HashMap<Weather, f64>,
    pub rarity_cost: HashMap<Rarity, f64>,
    pub inimitable_abilities: Vec<Ability>,
    pub fairy_wands_by_synergy_level: Vec<Vec<Item>>,
    pub config: Value,
    /// dense copies of the hot enum-keyed tables (index = discriminant), for the accessors below
    dense: Dense,
}

/// Enum-indexed copies of `synergy_tiers`, `synergy_thresholds` and `item_stats` (perf: no hashing).
struct Dense {
    synergy_tiers: Vec<Vec<EffectEnum>>,
    synergy_thresholds: Vec<Vec<f64>>,
    item_stats: Vec<Vec<(Stat, f64)>>,
}

impl Dense {
    fn build(synergy_tiers: &HashMap<Synergy, Vec<EffectEnum>>, synergy_thresholds: &HashMap<Synergy, Vec<f64>>, item_stats: &HashMap<Item, Vec<(Stat, f64)>>) -> Dense {
        fn by_synergy<T: Clone>(m: &HashMap<Synergy, Vec<T>>) -> Vec<Vec<T>> {
            let mut v = vec![Vec::new(); Synergy::ALL.len()];
            for (k, x) in m {
                v[*k as usize] = x.clone();
            }
            v
        }
        let mut items = vec![Vec::new(); Item::ALL.len()];
        for (k, x) in item_stats {
            items[*k as usize] = x.clone();
        }
        Dense { synergy_tiers: by_synergy(synergy_tiers), synergy_thresholds: by_synergy(synergy_thresholds), item_stats: items }
    }
}

static DATA: OnceLock<Data> = OnceLock::new();

pub fn data() -> &'static Data {
    DATA.get_or_init(load)
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

#[derive(Deserialize)]
struct RawEntry {
    #[serde(rename = "fn")]
    is_fn: bool,
    cls: String,
    base: String,
    #[serde(rename = "intervalMs")]
    interval_ms: Option<f64>,
}

fn load() -> Data {
    let units_v: Value = serde_json::from_str(include_str!("../data/units.json")).unwrap();
    let mut units = HashMap::new();
    for u in units_v.as_array().unwrap() {
        let name = Pkm::parse(s(&u["name"])).expect("pkm");
        units.insert(
            name,
            UnitData {
                name,
                index: leak(s(&u["index"])),
                rarity: Rarity::parse(s(&u["rarity"])).unwrap_or(Rarity::SPECIAL),
                stars: num(&u["stars"]),
                hp: num(&u["hp"]),
                max_hp: num(&u["maxHP"]),
                atk: num(&u["atk"]),
                def: num(&u["def"]),
                spe_def: num(&u["speDef"]),
                speed: num(&u["speed"]),
                range: num(&u["range"]),
                max_pp: num(&u["maxPP"]),
                ap: num(&u["ap"]),
                luck: num(&u["luck"]),
                crit_chance: num(&u["critChance"]),
                crit_power: num(&u["critPower"]),
                skill: Ability::parse(s(&u["skill"])).unwrap_or(Ability::DEFAULT),
                passive: Passive::parse(s(&u["passive"])).unwrap_or(Passive::NONE),
                evolution: Pkm::parse(s(&u["evolution"])).unwrap_or(Pkm::DEFAULT),
                evolutions: u["evolutions"].as_array().map(|a| a.iter().filter_map(|x| Pkm::parse(s(x))).collect()).unwrap_or_default(),
                evolution_rule: s(&u["evolutionRule"]["type"]).to_string(),
                additional: u["additional"].as_bool().unwrap_or(false),
                regional: u["regional"].as_bool().unwrap_or(false),
                can_hold_items: u["canHoldItems"].as_bool().unwrap_or(true),
                stacks: num(&u["stacks"]),
                stacks_required: num(&u["stacksRequired"]),
                dodge: num(&u["dodge"]),
                types: u["types"].as_array().unwrap().iter().filter_map(|x| Synergy::parse(s(x))).collect(),
                money_required: u["evolutionRule"]["moneyRequired"].as_f64(),
                number_required: u["evolutionRule"]["numberRequired"].as_f64(),
            },
        );
    }

    let pre: Value = serde_json::from_str(include_str!("../data/precomputed.json")).unwrap();
    let mut pokemon_data = HashMap::new();
    for (k, d) in pre["pokemonData"].as_object().unwrap() {
        let Some(key) = Pkm::parse(k) else { continue };
        pokemon_data.insert(
            key,
            PokemonData {
                name: Pkm::parse(s(&d["name"])).unwrap_or(Pkm::DEFAULT),
                skill: Ability::parse(s(&d["skill"])).unwrap_or(Ability::DEFAULT),
                passive: Passive::parse(s(&d["passive"])).unwrap_or(Passive::NONE),
                stars: num(&d["stars"]),
                rarity: Rarity::parse(s(&d["rarity"])).unwrap_or(Rarity::SPECIAL),
                hp: num(&d["hp"]),
                pp: num(&d["pp"]),
                range: num(&d["range"]),
                types: d["types"].as_array().map(|a| a.iter().filter_map(|x| Synergy::parse(s(x))).collect()).unwrap_or_default(),
            },
        );
    }
    let mut pokemons_per_type = HashMap::new();
    for (k, v) in pre["pokemonsPerType"].as_object().unwrap() {
        if let Some(syn) = Synergy::parse(k) {
            pokemons_per_type.insert(syn, v.as_array().unwrap().iter().filter_map(|x| Pkm::parse(s(x))).collect());
        }
    }

    let mut pokemons_per_rarity = HashMap::new();
    for (k, v) in pre["pokemonsPerRarity"].as_object().unwrap() {
        if let Some(r) = Rarity::parse(k) {
            pokemons_per_rarity.insert(r, v.as_array().unwrap().iter().filter_map(|x| Pkm::parse(s(x))).collect());
        }
    }

    let list = |v: &Value| -> Vec<Pkm> { v.as_array().map(|a| a.iter().filter_map(|x| Pkm::parse(s(x))).collect()).unwrap_or_default() };
    let mut pokemons_per_type_and_category = HashMap::new();
    for (k, v) in pre["pokemonsPerTypeAndCategory"].as_object().unwrap() {
        if let Some(t) = Synergy::parse(k) {
            pokemons_per_type_and_category.insert(
                t,
                TypeCategories {
                    pokemons: list(&v["pokemons"]),
                    unique_pokemons: list(&v["uniquePokemons"]),
                    legendary_pokemons: list(&v["legendaryPokemons"]),
                    additional_pokemons: list(&v["additionalPokemons"]),
                    special_pokemons: list(&v["specialPokemons"]),
                },
            );
        }
    }

    let ab: Value = serde_json::from_str(include_str!("../data/abilities.json")).unwrap();
    let mut abilities = HashMap::new();
    let mut ability_class = HashMap::new();
    for (k, v) in ab.as_object().unwrap() {
        let a = Ability::parse(k).expect("ability");
        abilities.insert(
            a,
            AbilityFlags { requires_target: v["requiresTarget"].as_bool().unwrap(), can_crit_by_default: v["canCritByDefault"].as_bool().unwrap() },
        );
        ability_class.insert(a, s(&v["cls"]).to_string());
    }

    let fx: Value = serde_json::from_str(include_str!("../data/effect-index.json")).unwrap();
    let entries = |v: &Value| -> Vec<EffectEntry> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let r: RawEntry = serde_json::from_value(e.clone()).unwrap();
                EffectEntry { is_fn: r.is_fn, cls: r.cls, base: r.base, interval_ms: r.interval_ms }
            })
            .collect()
    };
    let mut item_effects = HashMap::new();
    for (k, v) in fx["items"].as_object().unwrap() {
        if let Some(i) = Item::parse(k) {
            item_effects.insert(i, entries(v));
        }
    }
    let mut passive_effects = HashMap::new();
    for (k, v) in fx["passives"].as_object().unwrap() {
        if let Some(p) = Passive::parse(k) {
            passive_effects.insert(p, entries(v));
        }
    }
    let mut dish_effects = HashMap::new();
    for (k, v) in fx["dishes"].as_object().unwrap() {
        if let Some(i) = Item::parse(k) {
            dish_effects.insert(i, entries(v));
        }
    }

    let dl: Value = serde_json::from_str(include_str!("../data/delays.json")).unwrap();
    let mut delays = HashMap::new();
    for (k, v) in dl.as_object().unwrap() {
        delays.insert(k.clone(), (num(&v["d"]), num(&v["t"])));
    }

    let config: Value = serde_json::from_str(include_str!("../data/config.json")).unwrap();
    let mut item_stats = HashMap::new();
    for (k, v) in config["items"]["ItemStats"].as_object().unwrap() {
        if let Some(i) = Item::parse(k) {
            let stats = v.as_object().unwrap().iter().filter_map(|(st, val)| Stat::parse(st).map(|st| (st, num(val)))).collect();
            item_stats.insert(i, stats);
        }
    }
    let mut synergy_tiers = HashMap::new();
    for (k, v) in config["synergies"]["SynergyTiers"].as_object().unwrap() {
        synergy_tiers.insert(Synergy::parse(k).unwrap(), v.as_array().unwrap().iter().map(|e| EffectEnum::parse(s(e)).expect("effect")).collect());
    }
    let mut synergy_thresholds = HashMap::new();
    for (k, v) in config["synergies"]["SynergyTiersThresholds"].as_object().unwrap() {
        synergy_thresholds.insert(Synergy::parse(k).unwrap(), v.as_array().unwrap().iter().map(num).collect());
    }
    let mut weather_threshold = HashMap::new();
    for (k, v) in config["battle"]["WeatherThreshold"].as_object().unwrap() {
        weather_threshold.insert(Weather::parse(k).unwrap(), num(v));
    }
    let mut rarity_cost = HashMap::new();
    for (k, v) in config["shop"]["RarityCost"].as_object().unwrap() {
        rarity_cost.insert(Rarity::parse(k).unwrap(), num(v));
    }
    let inimitable_abilities = config["abilities"]["InimitableAbilities"].as_array().unwrap().iter().filter_map(|x| Ability::parse(s(x))).collect();
    let fairy_wands_by_synergy_level = config["synergies"]["FAIRY_WANDS_BY_SYNERGY_LEVEL"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_array().unwrap().iter().map(|x| Item::parse(s(x)).unwrap()).collect())
        .collect();

    let dense = Dense::build(&synergy_tiers, &synergy_thresholds, &item_stats);
    Data {
        dense,
        units,
        pokemon_data,
        pokemons_per_type,
        pokemons_per_rarity,
        pokemons_per_type_and_category,
        abilities,
        ability_class,
        item_effects,
        passive_effects,
        dish_effects,
        delays,
        item_stats,
        synergy_tiers,
        synergy_thresholds,
        weather_threshold,
        rarity_cost,
        inimitable_abilities,
        fairy_wands_by_synergy_level,
        config,
    }
}

/// Names of the behaviour hooks a unit's class overrides (data/unit-hooks.json).
pub fn unit_hooks(name: Pkm) -> &'static [String] {
    static H: OnceLock<HashMap<Pkm, Vec<String>>> = OnceLock::new();
    let h = H.get_or_init(|| {
        let v: HashMap<String, Vec<String>> = serde_json::from_str(include_str!("../data/unit-hooks.json")).unwrap();
        v.into_iter().filter_map(|(k, v)| Pkm::parse(&k).map(|p| (p, v))).collect()
    });
    h.get(&name).map(|v| v.as_slice()).unwrap_or(&[])
}

/// `SynergyTiers[synergy]`
pub fn synergy_tiers(s: Synergy) -> &'static [EffectEnum] {
    &data().dense.synergy_tiers[s as usize]
}

/// `SynergyTiersThresholds[synergy]`
pub fn synergy_thresholds(s: Synergy) -> &'static [f64] {
    &data().dense.synergy_thresholds[s as usize]
}

/// `ItemStats[item] ?? {}` as ordered entries.
pub fn item_stats(i: Item) -> &'static [(Stat, f64)] {
    &data().dense.item_stats[i as usize]
}

/// `getPokemonData(name)`, with the upstream fallback for unknown names.
pub fn get_pokemon_data(name: Pkm) -> PokemonData {
    data().pokemon_data.get(&name).cloned().unwrap_or(PokemonData {
        name: Pkm::DEFAULT,
        skill: Ability::DEFAULT,
        passive: Passive::NONE,
        stars: 1.0,
        rarity: Rarity::SPECIAL,
        hp: 10.0,
        pp: 100.0,
        range: 1.0,
        types: vec![],
    })
}

/// A numeric array from a config module, e.g. `config_list("synergies", "SOUND_ATK_BUFF_PER_SYNERGY_TIER")`.
pub fn config_list(module: &str, name: &str) -> Vec<f64> {
    data().config[module][name].as_array().map(|a| a.iter().map(num).collect()).unwrap_or_default()
}

/// `list[index] ?? 0` for a config list.
pub fn config_at(module: &str, name: &str, index: f64) -> f64 {
    let l = config_list(module, name);
    if index >= 0.0 && index.fract() == 0.0 && (index as usize) < l.len() { l[index as usize] } else { 0.0 }
}

/// A number from a v7 config table, e.g. `cfg("effects", "EffectConfigs", &["HONE_CLAWS", "critChancePercent"])`.
/// NaN when the path does not exist (upstream would read `undefined`).
pub fn cfg(module: &str, table: &str, path: &[&str]) -> f64 {
    let mut v = &data().config[module][table];
    for k in path {
        v = &v[*k];
    }
    num(v)
}

/// The value at a config path (for lists and nested objects).
pub fn cfg_value(module: &str, table: &str, path: &[&str]) -> &'static Value {
    let mut v = &data().config[module][table];
    for k in path {
        v = &v[*k];
    }
    v
}

/// `EffectConfigs[effect][key]` (config/game/effects.ts).
pub fn effect_cfg(effect: &str, key: &str) -> f64 {
    cfg("effects", "EffectConfigs", &[effect, key])
}

/// `StatusConfigs[status][key]` (config/game/statuses.ts).
pub fn status_cfg(status: &str, key: &str) -> f64 {
    cfg("statuses", "StatusConfigs", &[status, key])
}

/// `WeatherConfigs[weather][key]` (config/game/weathers.ts).
pub fn weather_cfg(weather: &str, key: &str) -> f64 {
    cfg("weathers", "WeatherConfigs", &[weather, key])
}

/// `SynergyConfigs[synergy][key]` (config/game/synergies.ts).
pub fn synergy_cfg(synergy: &str, key: &str) -> f64 {
    cfg("synergies", "SynergyConfigs", &[synergy, key])
}

/// `1 - StatusConfigs.PARALYSIS.speedReductionPercent / 100`, cached (hot path).
pub fn paralysis_speed_factor() -> f64 {
    static F: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *F.get_or_init(|| 1.0 - status_cfg("PARALYSIS", "speedReductionPercent") / 100.0)
}

/// `EffectConfigs[effect][path...]` for nested values like `burnChance.value`.
pub fn effect_cfg_value(effect: &str, path: &[&str]) -> f64 {
    let mut full = vec![effect];
    full.extend_from_slice(path);
    cfg("effects", "EffectConfigs", &full)
}

/// `SynergyConfigs[synergy][path...]` for nested values like `freezeChance.value`.
pub fn synergy_cfg_value(synergy: &str, path: &[&str]) -> f64 {
    let mut full = vec![synergy];
    full.extend_from_slice(path);
    cfg("synergies", "SynergyConfigs", &full)
}
