//! Game-side static data (config/*, shop lists, PVEStages boards, ExpTable, StageDuration,
//! carousel stages, prices, precomputed pools/regional lists) exported from the pinned upstream
//! into `sim-rs/data/game.json` by `sim-rs/parity/export-game-data.ts`. Owner: batch `shop` (fields may be added).
//!
//! Compiled into the engine so the bindings can run independently of the source tree.

use crate::enums::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GameData {
    /// config: StageDuration[stage] (seconds); `DEFAULT` under key -1
    pub stage_duration: HashMap<i32, f64>,
    /// config: ExpTable[level]
    pub exp_table: HashMap<i32, f64>,
    pub item_carousel_stages: Vec<f64>,
    pub portal_carousel_stages: Vec<f64>,
    pub additional_picks_stages: Vec<f64>,
    /// shop.ts: CommonShop / UncommonShop / RareShop / EpicShop / UltraShop (Pkm values; parse
    /// with `Pkm::parse` once into the shop module's own cache)
    pub shop_lists: HashMap<String, Vec<String>>,
    /// config: PoolSize[rarity][maxStars - 1]
    pub pool_size: HashMap<String, Vec<f64>>,
    /// config: RarityProbabilityPerLevel[level]
    pub rarity_probability_per_level: HashMap<i32, Vec<f64>>,
    pub pokemons: HashMap<String, GamePokemonData>,
    pub is_in_region: HashMap<String, RegionData>,
    pub pkm_duos: HashMap<String, Vec<String>>,
    pub pkm_regional_variants: HashMap<String, Vec<String>>,
    pub precomputed: Precomputed,
    pub pve_stages: serde_json::Value,
    pub pkm_by_index: HashMap<String, String>,
    pub pkm_regional_base_variants: HashMap<String, String>,
    pub unowns: Vec<String>,
    pub item_components_no_fossil_or_scarf: Vec<String>,
    pub pkm_index: HashMap<String, String>,
    /// every other exported constant, by upstream name (read with `config`)
    pub config: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GamePokemonData {
    pub can_be_benched: bool,
    pub can_be_sold: bool,
    pub items_triggering_evolution: Vec<String>,
    pub power_score: f64,
    pub regional: bool,
    pub additional: bool,
    pub stages: Option<f64>, // null = upstream Math.max(...[]) = -Infinity
    pub baseline: String,
    pub base_alt_form: String,
    pub evolution: Option<String>,
    pub family: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct RegionData {
    pub none: HashMap<String, bool>,
    pub yes: Option<HashMap<String, bool>>,
    pub no: Option<HashMap<String, bool>>,
    pub asks: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Precomputed {
    pub regional_mons: Vec<String>,
    pub pokemons_per_rarity: HashMap<String, Vec<String>>,
    pub pokemons_per_type: serde_json::Value,
}

impl GameData {
    // port of pokemon.ts:isInRegion(map, state), tabulated at export time
    pub fn in_region(&self, pkm: Pkm, map: &str, additional: Option<&[Pkm]>) -> bool {
        let Some(row) = self.is_in_region.get(pkm.as_str()) else {
            return false;
        };
        let table = additional
            .and_then(|list| {
                if row
                    .asks
                    .iter()
                    .any(|p| list.iter().any(|entry| entry.as_str() == p))
                {
                    row.yes.as_ref()
                } else {
                    row.no.as_ref()
                }
            })
            .unwrap_or(&row.none);
        table.contains_key(map)
    }

    // port of pokemon-factory.ts:getPokemonBaseline
    pub fn baseline(&self, pkm: Pkm) -> Pkm {
        self.pokemons
            .get(pkm.as_str())
            .and_then(|d| Pkm::parse(&d.baseline))
            .unwrap_or(pkm)
    }

    /// `PoolSize[rarity][clamp(maxStars, 1, 3) - 1]`
    pub fn pool_size(&self, rarity: Rarity, max_stars: f64) -> f64 {
        let i = (crate::js::clamp(max_stars, 1.0, 3.0) - 1.0) as usize;
        self.pool_size
            .get(rarity.as_str())
            .and_then(|v| v.get(i))
            .copied()
            .unwrap_or(0.0)
    }

    /// `StageDuration[stage] ?? StageDuration.DEFAULT`
    pub fn stage_duration(&self, stage: f64) -> f64 {
        self.stage_duration
            .get(&(stage as i32))
            .or_else(|| self.stage_duration.get(&-1))
            .copied()
            .unwrap_or(0.0)
    }

    // port of Item.ts:SynergyGivenByGem (gem rewards increment a permanent bonus).
    pub fn synergy_given_by_gem(&self, gem: Item) -> Option<Synergy> {
        self.config("SynergyGivenByGem")?.get(gem.as_str())?.as_str().and_then(Synergy::parse)
    }

    /// any exported constant by upstream name
    pub fn config(&self, name: &str) -> Option<&serde_json::Value> {
        self.config.get(name)
    }
}

/// Parsed once from the exporter output pinned to this build.
pub fn game_data() -> &'static GameData {
    static DATA: OnceLock<GameData> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../data/game.json"))
            .expect("invalid embedded game data")
    })
}
