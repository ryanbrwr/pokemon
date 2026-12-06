//! port of rooms/states/game-state.ts + the game-only fields of models/colyseus-models/player.ts
//! and the small schema models (history-item, player-choice, wanderer, pokemon-avatar,
//! floating-item, portal, game-stats, experience-manager).
//!
//! FROZEN (integrator). Single source of truth rule: a field that the core `Player`
//! (`g.world.players[seat]`, src/models/player.rs) already has is NOT duplicated here —
//! `money, life, streak, maxInterest, map, items, board, synergies, effects, level
//! (experienceManager.level), shopFreeRolls, totalMoneyEarned (gameStats.totalMoneyEarned),
//! lightX/Y, titles, isBot, team, simulationId, berry/flower/tm/buried/weather-rock inventories,
//! regionalPokemons, pokemonsPlayed, bonusSynergies, elo, name, id` live there.
//! Pending wand choices: keep `world.players[seat].wand_choices` == number of `choices` of type
//! "wand" (the core synergy updater reads the count).

use crate::enums::*;
use crate::game::enums::*;
use crate::js::OrderedMap;
use crate::models::pokemon::Pid;

/// `room.state` (GameState) — schema + plain fields, minus players/simulations/shop which have
/// their own homes (`world.players` + `state.players`, `Game::fights`, `state.shop`).
pub struct GameState {
    pub after_game_id: String,
    /// `roundTime` (uint8 seconds shown to clients; written by OnUpdateCommand)
    pub round_time: f64,
    pub phase: GamePhaseState,
    /// v7: `phase` is `null` until startGame dispatches the first OnUpdatePhaseCommand
    pub phase_unset: bool,
    /// game-only part of `state.players`, MapSchema insertion order == seat index
    pub players: Vec<GamePlayer>,
    /// `avatars` / `floatingItems` / `portals` / `symbols` MapSchemas (insertion order; key = `.id`)
    pub avatars: Vec<PokemonAvatarModel>,
    pub floating_items: Vec<FloatingItem>,
    pub portals: Vec<Portal>,
    pub symbols: Vec<SynergySymbol>,
    pub additional_pokemons: Vec<Pkm>,
    pub stage_level: f64,
    pub weather: Weather,
    pub shiny_encounter: bool,
    pub no_elo: bool,
    pub game_mode: GameMode,
    pub light_x: f64,
    pub light_y: f64,
    pub special_game_rule: Option<SpecialGameRule>,
    pub town_encounter: Option<TownEncounter>,
    /// ms left in the phase (`state.time`)
    pub time: f64,
    pub update_phase_needed: bool,
    pub bot_manager: crate::game::side::bots::BotManager,
    pub shop: crate::game::shop::Shop,
    pub simulation_paused: bool,
    pub game_finished: bool,
    pub game_loaded: bool,
    pub name: String,
    pub start_time: f64,
    pub end_time: Option<f64>,
    pub preparation_id: String,
    pub town_encounters: Vec<TownEncounter>,
    pub pve_rewards: Vec<Item>,
    pub pve_rewards_propositions: Vec<Item>,
    pub min_rank: Option<String>,
    pub max_rank: Option<String>,
    pub outlaw_stage: Option<f64>,
    /// `getTreasureBoxReward()` result (config/game/town-encounters.ts)
    pub treasure_box_reward_given: String,
    /// `pokemon.cook` (v7 Chef hat cooking process), keyed by board pokemon
    pub cooks: std::collections::HashMap<Pid, crate::game::pokemon::effects::Cook>,
}

impl Default for GameState {
    fn default() -> Self {
        GameState {
            after_game_id: String::new(),
            round_time: 0.0,
            phase: GamePhaseState::TOWN,
            phase_unset: true,
            players: vec![],
            avatars: vec![],
            floating_items: vec![],
            portals: vec![],
            symbols: vec![],
            additional_pokemons: vec![],
            stage_level: 0.0,
            weather: Weather::NEUTRAL,
            shiny_encounter: false,
            no_elo: false,
            game_mode: GameMode::CUSTOM_LOBBY,
            light_x: 0.0,
            light_y: 0.0,
            special_game_rule: None,
            town_encounter: None,
            time: 0.0,
            update_phase_needed: false,
            bot_manager: Default::default(),
            shop: Default::default(),
            simulation_paused: false,
            game_finished: false,
            game_loaded: false,
            name: String::new(),
            start_time: 0.0,
            end_time: None,
            preparation_id: String::new(),
            town_encounters: vec![],
            pve_rewards: vec![],
            pve_rewards_propositions: vec![],
            min_rank: None,
            max_rank: None,
            outlaw_stage: None,
            treasure_box_reward_given: String::new(),
            cooks: Default::default(),
        }
    }
}

/// models/colyseus-models/experience-manager.ts (`level` lives in `world.players[seat].level`)
#[derive(Clone, Debug, Default)]
pub struct ExperienceManager {
    pub experience: f64,
    pub exp_needed: f64,
    pub max_level: f64,
}

/// models/colyseus-models/history-item.ts
#[derive(Clone, Debug)]
pub struct HistoryItem {
    pub id: String,
    pub name: String,
    pub result: BattleResult,
    pub avatar: String,
    pub weather: Weather,
}

/// models/colyseus-models/player-choice.ts
#[derive(Clone, Debug)]
pub struct PlayerChoice {
    pub id: String,
    pub kind: PlayerChoiceType,
    pub items: Vec<Item>,
    pub pokemons: Vec<PkmProposition>,
    pub costs: Vec<f64>,
    /// v7 `onChoice` closure (not schema)
    pub on_choice: Option<OnChoice>,
}

/// The `onChoice` closures upstream attaches to a PlayerChoice (items.ts form changes).
#[derive(Clone, Debug)]
pub enum OnChoice {
    /// `if (player.board.has(pokemon.id)) player.transformPokemon(pokemon, forms[choiceIndex])`
    FormChange { pokemon: Pid, forms: Vec<Pkm> },
}

/// models/colyseus-models/wanderer.ts
#[derive(Clone, Debug)]
pub struct Wanderer {
    pub id: String,
    pub pkm: Pkm,
    pub shiny: bool,
    pub kind: WandererType,
    pub behavior: WandererBehavior,
    pub data: String,
}

/// models/colyseus-models/game-stats.ts (totalMoneyEarned lives in the core Player)
#[derive(Clone, Debug, Default)]
pub struct GameStats {
    pub max_hp: f64,
    pub max_attack: f64,
    pub max_defense: f64,
    pub max_ap: f64,
    pub max_special_defense: f64,
    pub max_speed: f64,
    pub max_physical_damage: f64,
    pub max_special_damage: f64,
    pub max_true_damage: f64,
    pub max_shield: f64,
    pub max_heal: f64,
    pub max_win_streak: f64,
    pub dittos_used: f64,
    pub reroll_count: f64,
    pub total_player_damage_dealt: f64,
    pub reroll_count_since_last_ditto: f64,
}

/// `pokemonsTrainingInDojo` entries
#[derive(Clone, Debug)]
pub struct DojoTraining {
    pub pokemon: Pid,
    pub return_stage: f64,
    pub ticket_level: f64,
}

/// The game-only half of upstream `Player` (see the module doc for what lives in the core half).
#[derive(Clone, Debug, Default)]
pub struct GamePlayer {
    /// `PAC_ITEM_PICKER` hero seat: carousel and item choices follow the elite recipe prior.
    pub item_picker: bool,
    /// `PAC_V7FIX` bits on learner seats (policy::v7fix): 1 exchange tickets, 2 recycle tickets, 4 scored Atlas.
    pub v7fix: u32,
    /// `PAC_ARCHETYPE` hero seat, and the archetype it committed to.
    pub archetype_commit: bool,
    pub archetype: Option<usize>,
    /// `PAC_ROUTE` hero seat (craft-played archetype route; commits through `archetype`), and whether it pivoted.
    pub route: bool,
    pub route_pivoted: bool,
    pub policy_vertical_goal: Option<Synergy>,
    pub policy_measured_items: bool,
    pub policy_horizon_market: bool,
    pub policy_archetype: Vec<usize>,
    pub policy_progression:Option<crate::policy::Progression>,
    pub avatar: String,
    /// `shop` (ArraySchema<Pkm>, 6 slots, `Pkm::DEFAULT` = empty)
    pub shop: Vec<Pkm>,
    pub experience_manager: ExperienceManager,
    pub shop_locked: bool,
    pub interest: f64,
    pub opponent_id: String,
    pub opponent_name: String,
    pub opponent_avatar: String,
    pub opponent_title: String,
    pub double_up_partner_id: String,
    pub double_up_team_id: String,
    pub trade_cooldown: f64,
    pub trade_status: f64,
    pub spectated_player_id: String,
    pub board_size: f64,
    pub rank: f64,
    pub games: f64,
    pub alive: bool,
    pub history: Vec<HistoryItem>,
    /// `pokemonCustoms` (MapSchema<uint8>) as insertion-ordered (index, value) pairs
    pub pokemon_customs: Vec<(String, f64)>,
    pub emotes_unlocked: String,
    pub title: String,
    pub role: Option<Role>,
    pub choices: Vec<PlayerChoice>,
    pub pve_rewards: Vec<Item>,
    pub pve_rewards_propositions: Vec<Item>,
    pub loading_progress: f64,
    pub mulch: f64,
    pub mulch_cap: f64,
    pub egg_chance: f64,
    pub golden_egg_chance: f64,
    pub cell_battery: f64,
    /// `wanderers` (Map<id, Wanderer>) in insertion order
    pub wanderers: Vec<Wanderer>,
    pub game_stats: GameStats,
    pub common_regional_pool: Vec<Pkm>,
    pub uncommon_regional_pool: Vec<Pkm>,
    pub rare_regional_pool: Vec<Pkm>,
    pub epic_regional_pool: Vec<Pkm>,
    pub ultra_regional_pool: Vec<Pkm>,
    /// `opponents` (Map<playerId, count>) in insertion order
    pub opponents: Vec<(String, f64)>,
    pub random_components_given: Vec<Item>,
    pub random_eggs_given: Vec<Pkm>,
    pub gifts_given: Vec<Gift>,
    pub ghost: bool,
    pub first_partner: Option<Pkm>,
    pub has_left_game: bool,
    pub pokemons_training_in_dojo: Vec<DojoTraining>,
    pub shops_since_last_unown_shop: f64,
    /// `regions` (DungeonPMDO values)
    pub regions: Vec<String>,
    pub unown_reminiscences: f64,
    pub double_up_elimination_round: f64,
}

/// models/colyseus-models/pokemon-avatar.ts (town avatar)
#[derive(Clone, Debug)]
pub struct PokemonAvatarModel {
    pub id: String,
    pub name: Pkm,
    pub shiny: bool,
    pub x: f64,
    pub y: f64,
    pub target_x: f64,
    pub target_y: f64,
    pub action: PokemonActionState,
    pub orientation: Orientation,
    pub timer: f64,
    pub item_id: String,
    pub portal_id: String,
    /// matter-js constraint attached while carrying an item/portal (mini_game owns the handle)
    pub constraint: Option<u32>,
}

/// models/colyseus-models/floating-item.ts
#[derive(Clone, Debug)]
pub struct FloatingItem {
    pub id: String,
    pub name: Item,
    pub x: f64,
    pub y: f64,
    pub avatar_id: String,
    pub index: f64,
}

/// models/colyseus-models/portal.ts:Portal
#[derive(Clone, Debug)]
pub struct Portal {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub avatar_id: String,
    /// DungeonPMDO value
    pub map: String,
    pub index: f64,
}

/// models/colyseus-models/portal.ts:SynergySymbol
#[derive(Clone, Debug)]
pub struct SynergySymbol {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub synergy: Synergy,
    pub portal_id: String,
    pub index: f64,
}
