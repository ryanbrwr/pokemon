//! port of core/simulation.ts
//!
//! [`Simulation`] owns everything a fight touches: the RNG, the uuid counter, the entity arena,
//! the board-Pokemon arena (`pokemons`), both players, the board and the clock. Upstream's
//! `room.state` is [`Room`]; `room.clock.setTimeout`/`setTimeout` go through [`Simulation::set_timeout`].

use crate::core::board::{self, Board};
use crate::core::pokemon_entity::{Eid, PokemonEntity, Team};
use crate::core::simulation_command::SimulationCommand;
use crate::data::{self, effect_cfg, synergy_cfg, synergy_cfg_value, synergy_tiers, weather_cfg};
use crate::effects::{self, HookKind, OnSimulationStartArgs};
use crate::enums::*;
use crate::js::{self, OrderedMap, OrderedSet, Rng};
use crate::models::player::Player;
use crate::models::pokemon::Pid;
use crate::models::status;
use crate::utils::is_on_bench;
use crate::utils::random;
use std::collections::HashMap;
use std::ops::{Index, IndexMut};
use std::rc::Rc;

pub const BOARD_HEIGHT: i32 = 6;
pub const BOARD_WIDTH: i32 = 8;
pub const BOARD_SIDE_HEIGHT: i32 = 4;

/// port of core/dps.ts:Dps — per-entity snapshot of the damage/heal/shield counters, refreshed in
/// `Simulation::update` just before each entity updates (read by e.g. EXPLOSIVE_BAND).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dps {
    pub physical_damage: f64,
    pub special_damage: f64,
    pub true_damage: f64,
    pub physical_damage_reduced: f64,
    pub special_damage_reduced: f64,
    pub shield_damage_taken: f64,
    pub heal: f64,
    pub shield: f64,
}

impl Dps {
    // port of dps.ts:Dps.update (values taken from the entity)
    pub fn of(p: &PokemonEntity) -> Dps {
        Dps {
            physical_damage: p.physical_damage,
            special_damage: p.special_damage,
            true_damage: p.true_damage,
            physical_damage_reduced: p.physical_damage_reduced,
            special_damage_reduced: p.special_damage_reduced,
            shield_damage_taken: p.shield_damage_taken,
            heal: p.heal_done,
            shield: p.shield_done,
        }
    }
}

/// The parts of `room.state` the simulation reads.
#[derive(Clone, Debug)]
pub struct Room {
    pub stage_level: f64,
    pub special_game_rule: Option<SpecialGameRule>,
    pub light_x: i32,
    pub light_y: i32,
}

pub struct Timer {
    pub at: f64,
    pub run: Box<dyn FnOnce(&mut Simulation)>,
}

scoped_tls_hkt::scoped_thread_local!(static PRACTICE_UUID: std::cell::Cell<u32>);

/// Legacy practice planning fights allocate IDs through the same process-wide
/// crypto callback as the live TrainingRoom. Scope the counter to a single collector.
pub(crate) fn with_practice_uuids<T>(run: impl FnOnce() -> T) -> T {
    PRACTICE_UUID.set(&std::cell::Cell::new(0), run)
}

pub struct Simulation {
    // ---- harness state (mocked globals of oracle.ts)
    pub rng: Rng,
    pub uuid_counter: u32,
    /// current tick number (0 before the first update)
    pub tick: u32,
    /// ms elapsed since the fight started (Date.now() - 1.8e12)
    pub elapsed: f64,
    /// `room.state.time`: FIGHTING_PHASE_DURATION at start, minus tickMs before each update
    pub room_time: f64,
    pub room: Room,
    pub timers: Vec<Timer>,
    /// features hit that are not ported yet, with the tick they were first hit
    pub unsupported_features: Vec<(String, u32)>,
    /// cast log `[tick, entityId, skill]` recorded when a strategy's `process` is entered
    pub casts: Vec<(u32, String, Ability)>,
    pub singletons: HashMap<String, Rc<dyn effects::Effect>>,

    // ---- arenas
    pub entities: Vec<PokemonEntity>,
    pub pokemons: Vec<crate::models::pokemon::Pokemon>,
    pub players: Vec<Player>,

    // ---- upstream fields
    pub weather: Weather,
    pub winner_id: String,
    pub blue_team: OrderedMap<Eid, ()>,
    pub red_team: OrderedMap<Eid, ()>,
    /// `blueDpsMeter.size` (one meter per entity ever added; read by getFallenAlliesCount)
    pub blue_dps_meter_size: usize,
    pub red_dps_meter_size: usize,
    /// `blueDpsMeter` / `redDpsMeter` (entries are never removed)
    pub blue_dps_meter: OrderedMap<Eid, Dps>,
    pub red_dps_meter: OrderedMap<Eid, Dps>,
    /// environmental-effect keys of `blueDpsMeter` / `redDpsMeter` (getEffectDps)
    pub blue_effect_dps: Vec<EffectEnum>,
    pub red_effect_dps: Vec<EffectEnum>,
    pub id: String,
    pub blue_player_id: String,
    pub red_player_id: String,
    pub is_ghost_battle: bool,
    pub started: bool,
    pub blue_effects: OrderedSet<EffectEnum>,
    pub red_effects: OrderedSet<EffectEnum>,
    pub board: Board,
    pub finished: bool,
    pub blue_flower_spawn: f64,
    pub red_flower_spawn: f64,
    pub stage_level: f64,
    pub blue_player: Option<usize>,
    pub red_player: Option<usize>,
    pub blue_abilities_cast: Vec<Ability>,
    pub red_abilities_cast: Vec<Ability>,
    pub storm_lightning_timer: f64,
    pub tidal_wave_timer: f64,
    pub tidal_wave_counter: f64,
    pub board_burn_timer: f64,
    /// `this.entities` (every entity added, in order)
    pub entities_added: Vec<Eid>,
    pub finished_at: f64,
    pub reinforcements_sent: bool,
    pub commands: Vec<Rc<SimulationCommand>>,
    /// room callbacks (None = the combat oracle's mock room), see core/room_hooks.rs
    pub hooks: Option<Rc<dyn crate::core::room_hooks::RoomHooks>>,
    /// `room.state.gameMode` (DOUBLE_UP branches)
    pub game_mode: crate::core::room_hooks::GameMode,
}

impl Index<Eid> for Simulation {
    type Output = PokemonEntity;
    fn index(&self, e: Eid) -> &PokemonEntity {
        &self.entities[e.0 as usize]
    }
}

impl IndexMut<Eid> for Simulation {
    fn index_mut(&mut self, e: Eid) -> &mut PokemonEntity {
        &mut self.entities[e.0 as usize]
    }
}

impl Index<Pid> for Simulation {
    type Output = crate::models::pokemon::Pokemon;
    fn index(&self, p: Pid) -> &crate::models::pokemon::Pokemon {
        &self.pokemons[p.0 as usize]
    }
}

impl IndexMut<Pid> for Simulation {
    fn index_mut(&mut self, p: Pid) -> &mut crate::models::pokemon::Pokemon {
        &mut self.pokemons[p.0 as usize]
    }
}

impl Simulation {
    // port of simulation.ts:getEffectDps (only the meter key is tracked; damage totals are display-only)
    pub fn get_effect_dps(&mut self, team: Team, effect: EffectEnum) {
        let (keys, size) = if team == Team::BLUE_TEAM {
            (&mut self.blue_effect_dps, &mut self.blue_dps_meter_size)
        } else {
            (&mut self.red_effect_dps, &mut self.red_dps_meter_size)
        };
        if !keys.contains(&effect) {
            keys.push(effect);
            *size += 1;
        }
    }

    /// The process/room state before any Player exists (Math.random seeded, uuid counter at 0).
    pub fn blank(seed: i32, room: Room) -> Simulation {
        Simulation {
            rng: Rng::new(seed),
            uuid_counter: 0,
            tick: 0,
            elapsed: 0.0,
            room_time: status::FIGHTING_PHASE_DURATION,
            room,
            timers: vec![],
            unsupported_features: vec![],
            casts: vec![],
            singletons: HashMap::new(),
            entities: vec![],
            pokemons: vec![],
            players: vec![],
            weather: Weather::NEUTRAL,
            winner_id: String::new(),
            blue_team: OrderedMap::new(),
            red_team: OrderedMap::new(),
            blue_dps_meter_size: 0,
            red_dps_meter_size: 0,
            blue_dps_meter: OrderedMap::new(),
            red_dps_meter: OrderedMap::new(),
            blue_effect_dps: Vec::new(),
            red_effect_dps: Vec::new(),
            id: String::new(),
            blue_player_id: String::new(),
            red_player_id: String::new(),
            is_ghost_battle: false,
            started: false,
            blue_effects: OrderedSet::new(),
            red_effects: OrderedSet::new(),
            board: Board::new(BOARD_HEIGHT, BOARD_WIDTH),
            finished: false,
            blue_flower_spawn: 0.0,
            red_flower_spawn: 0.0,
            stage_level: 0.0,
            blue_player: None,
            red_player: None,
            blue_abilities_cast: vec![],
            red_abilities_cast: vec![],
            storm_lightning_timer: 0.0,
            tidal_wave_timer: 0.0,
            tidal_wave_counter: 0.0,
            board_burn_timer: 0.0,
            entities_added: vec![],
            finished_at: 0.0,
            reinforcements_sent: false,
            commands: vec![],
            hooks: None,
            game_mode: crate::core::room_hooks::GameMode::RANKED,
        }
    }

    // ---------------------------------------------------------------- harness helpers

    /// `crypto.randomUUID()` (deterministic counter shared by Pokemon models and entities)
    pub fn next_uuid(&mut self) -> String {
        self.uuid_counter = if PRACTICE_UUID.is_set() {
            PRACTICE_UUID.with(|counter| {
                let next = counter.get() + 1;
                counter.set(next);
                next
            })
        } else {
            self.uuid_counter + 1
        };
        format!("u{:05}", self.uuid_counter)
    }

    /// Record that the fight reached logic that is not ported yet (no-op otherwise).
    pub fn unsupported(&mut self, feature: &str) {
        if !self.unsupported_features.iter().any(|(f, _)| f == feature) {
            self.unsupported_features.push((feature.to_string(), self.tick));
        }
    }

    /// A shared effect instance standing for an upstream **module-level** constant (e.g.
    /// `export const humanHealEffect = new OnDamageDealtEffect(...)`, or a non-factory entry of
    /// ItemEffects/PassiveEffects/DishEffects). Contract (GAME.md R6): keys are static per
    /// upstream instance — never per entity, player or fight — so the game may share this map
    /// across fights and rounds exactly like the JS module scope. Per-fight or per-player state
    /// belongs in entity/player fields.
    pub fn singleton(&mut self, key: &str, make: impl FnOnce() -> Rc<dyn effects::Effect>) -> Rc<dyn effects::Effect> {
        if let Some(e) = self.singletons.get(key) {
            return e.clone();
        }
        let e = make();
        self.singletons.insert(key.to_string(), e.clone());
        e
    }

    /// `setTimeout(run, delay)` / `room.clock.setTimeout(run, delay)`; fired at the start of the
    /// first tick whose elapsed time reaches `elapsed + delay`, before `sim.update`.
    pub fn set_timeout(&mut self, delay: f64, run: impl FnOnce(&mut Simulation) + 'static) {
        self.timers.push(Timer { at: self.elapsed + delay, run: Box::new(run) });
    }

    /// `Date.now()`
    pub fn now(&self) -> f64 {
        1_800_000_000_000.0 + self.elapsed
    }

    /// `chance(probability, pokemon)` from utils/random.ts
    pub fn chance(&mut self, probability: f64, pokemon: Option<Eid>) -> bool {
        let luck = pokemon.map(|p| self[p].luck);
        random::chance(&mut self.rng, probability, luck, 1.0)
    }

    /// `chance(probability, pokemon, cap)`
    pub fn chance_cap(&mut self, probability: f64, pokemon: Option<Eid>, cap: f64) -> bool {
        let luck = pokemon.map(|p| self[p].luck);
        random::chance(&mut self.rng, probability, luck, cap)
    }

    /// `randomBetween(min, max)`
    pub fn random_between(&mut self, min: f64, max: f64) -> f64 {
        random::random_between(&mut self.rng, min, max)
    }

    /// `pickRandomIn(list)` (consumes one draw even when empty)
    pub fn pick_random_in<T: Clone>(&mut self, list: &[T]) -> Option<T> {
        random::pick_random_in(&mut self.rng, list)
    }

    /// `shuffleArray(array)`
    pub fn shuffle_array<T>(&mut self, array: &mut [T]) {
        random::shuffle_array(&mut self.rng, array)
    }

    /// Entities of a team map in MapSchema order (snapshot).
    pub fn team_values(&self, team: Team) -> Vec<Eid> {
        match team {
            Team::BLUE_TEAM => self.blue_team.keys(),
            Team::RED_TEAM => self.red_team.keys(),
        }
    }

    pub fn team_map(&self, team: Team) -> &OrderedMap<Eid, ()> {
        match team {
            Team::BLUE_TEAM => &self.blue_team,
            Team::RED_TEAM => &self.red_team,
        }
    }

    pub fn team_effects(&self, team: Team) -> &OrderedSet<EffectEnum> {
        match team {
            Team::BLUE_TEAM => &self.blue_effects,
            Team::RED_TEAM => &self.red_effects,
        }
    }

    pub fn team_effects_mut(&mut self, team: Team) -> &mut OrderedSet<EffectEnum> {
        match team {
            Team::BLUE_TEAM => &mut self.blue_effects,
            Team::RED_TEAM => &mut self.red_effects,
        }
    }

    // ---------------------------------------------------------------- upstream

    // port of simulation.ts:constructor (redPlayer None = PvE: `{ id: "pve", board }`)
    pub fn construct(&mut self, id: &str, blue_player: usize, red_player: Option<usize>, red_board_player: usize, stage_level: f64, weather: Weather, is_ghost_battle: bool) {
        self.id = id.to_string();
        self.blue_player = Some(blue_player);
        self.red_player = red_player;
        self.blue_player_id = self.players[blue_player].id.clone();
        self.red_player_id = self.players[red_board_player].id.clone();
        self.stage_level = stage_level;
        self.weather = weather;
        self.is_ghost_battle = is_ghost_battle;
        self.board = Board::new(BOARD_HEIGHT, BOARD_WIDTH);
        self.started = false;

        for e in self.players[blue_player].effects.values() {
            self.blue_effects.add(e);
        }
        if let Some(r) = red_player {
            for e in self.players[r].effects.values() {
                self.red_effects.add(e);
            }
        }

        // beforeSimulationStart hooks
        for (player, team) in [(Some(blue_player), Team::BLUE_TEAM), (red_player, Team::RED_TEAM)] {
            let Some(player) = player else { continue };
            let mut i = 0;
            while i < self.players[player].board.slot_count() {
                if let Some((pid, _)) = self.players[player].board.slot(i) {
                    crate::models::pokemon::before_simulation_start(self, pid, player, team);
                    let p = &self.pokemons[pid.0 as usize];
                    if is_on_bench(p) && self.team_effects(team).has(EffectEnum::COACHING) && crate::models::synergies::has_synergy(&p.types, Synergy::FIGHTING) {
                        // OnBenchedDuringFightEffect should be applied here
                        effects::synergies::fighting_training_effect_apply(self, pid, player);
                    }
                }
                i += 1;
            }
        }

        if let Some(weather_effect) = weather_effects(self.weather) {
            self.blue_effects.add(weather_effect);
            self.red_effects.add(weather_effect);
        }

        self.finished = false;
        self.winner_id = String::new();
        let initial_delay_min_ms = weather_cfg("STORM", "initialDelayMinMs");
        let initial_delay_max_ms = weather_cfg("STORM", "initialDelayMaxMs");
        self.storm_lightning_timer = self.random_between(initial_delay_min_ms, initial_delay_max_ms);
        if synergy_tiers(Synergy::AQUATIC).iter().any(|e| self.blue_effects.has(*e) || self.red_effects.has(*e)) {
            self.tidal_wave_timer = synergy_cfg("AQUATIC", "firstWaveDelaySeconds") * 1000.0;
        }
        if self.blue_effects.has(EffectEnum::DESOLATE_LAND) || self.red_effects.has(EffectEnum::DESOLATE_LAND) {
            self.board_burn_timer = 10000.0;
        }

        let blue_board = self.players[blue_player].board.keys();
        for pid in blue_board {
            let p = &self.pokemons[pid.0 as usize];
            if !is_on_bench(p) {
                let (x, y) = (p.position_x, p.position_y - 1);
                self.add_pokemon(pid, x, y, Team::BLUE_TEAM, false, false);
            }
        }
        let red_board = self.players[red_board_player].board.keys();
        for pid in red_board {
            let p = &self.pokemons[pid.0 as usize];
            if !is_on_bench(p) {
                let (x, y) = (p.position_x, 5 - (p.position_y - 1));
                self.add_pokemon(pid, x, y, Team::RED_TEAM, false, false);
            }
        }

        self.apply_post_effects(blue_player, red_board_player);
    }

    // port of simulation.ts:start
    pub fn start(&mut self) {
        self.started = true;
        for (player, team) in [(self.blue_player, Team::BLUE_TEAM), (self.red_player, Team::RED_TEAM)] {
            let mut i = 0;
            while i < self.team_map(team).slot_count() {
                if let Some((entity, _)) = self.team_map(team).slot(i) {
                    let board_pokemon = self[entity].ref_to_board_pokemon;
                    if self.pokemons[board_pokemon.0 as usize].dishes.size() > 0 {
                        for dish in self.pokemons[board_pokemon.0 as usize].dishes.values() {
                            self.apply_dish_effects(dish, board_pokemon, Some(entity), player);
                        }
                        self[board_pokemon].action = "Idle".into();
                        self.pokemons[board_pokemon.0 as usize].dishes.clear(); // consume all dishes
                    }
                    let entity_player = entity.player(self);
                    let args = OnSimulationStartArgs { player: entity_player, team, entity };
                    for effect in entity.get_effects(self, HookKind::OnSimulationStart) {
                        effect.on_simulation_start(self, &args);
                    }
                }
                i += 1;
            }
        }
    }

    // port of simulation.ts:getEffects
    pub fn get_effects_for_player(&self, player_id: &str) -> Option<&OrderedSet<EffectEnum>> {
        if self.blue_player.map(|p| self.players[p].id == player_id).unwrap_or(false) {
            Some(&self.blue_effects)
        } else if self.red_player.map(|p| self.players[p].id == player_id).unwrap_or(false) {
            Some(&self.red_effects)
        } else {
            None
        }
    }

    // port of simulation.ts:addPokemon
    pub fn add_pokemon(&mut self, pokemon: Pid, x: i32, y: i32, team: Team, is_spawn: bool, skip_synergy_effects: bool) -> Eid {
        let player = if team == Team::BLUE_TEAM { self.blue_player } else { self.red_player };
        let entity = Eid::new_entity(self, pokemon, x, y, team);
        self[entity].is_spawn = is_spawn;
        self[entity].orientation = if team == Team::BLUE_TEAM { Orientation::UPRIGHT } else { Orientation::DOWNLEFT };
        if !skip_synergy_effects {
            self.apply_synergy_effects(entity, None);
        }
        self.apply_items_effects(entity);
        let (ex, ey) = (self[entity].position_x, self[entity].position_y);
        board::set_entity_on_cell(self, ex, ey, Some(entity));
        if team == Team::BLUE_TEAM {
            self.blue_team.set(entity, ());
            self.blue_dps_meter_size += 1;
            self.blue_dps_meter.set(entity, Dps::default());
        } else {
            self.red_team.set(entity, ());
            self.red_dps_meter_size += 1;
            self.red_dps_meter.set(entity, Dps::default());
        }
        self.entities_added.push(entity);

        // 1) synergy effects 2) item effects 3) OnSpawn effects
        crate::models::pokemon::on_spawn(self, pokemon, entity, is_spawn);
        for effect in entity.get_effects(self, HookKind::OnSpawn) {
            effect.on_spawn(self, entity, player, is_spawn);
        }
        entity
    }

    // port of simulation.ts:getFirstFreeCell
    pub fn get_first_free_cell(&self, team: Team) -> Option<(i32, i32)> {
        if team == Team::BLUE_TEAM {
            for y in 0..=BOARD_SIDE_HEIGHT - 1 {
                for x in 0..self.board.columns {
                    if self.board.is_on_board(x, y) && self.board.get_entity_on_cell(x, y).is_none() {
                        return Some((x, y));
                    }
                }
            }
        } else {
            let mut y = self.board.rows - 1;
            while y >= self.board.rows - BOARD_SIDE_HEIGHT {
                let mut x = self.board.columns - 1;
                while x >= 0 {
                    if self.board.is_on_board(x, y) && self.board.get_entity_on_cell(x, y).is_none() {
                        return Some((x, y));
                    }
                    x -= 1;
                }
                y -= 1;
            }
        }
        None
    }

    // port of simulation.ts:getClosestFreeCellTo
    pub fn get_closest_free_cell_to(&self, position_x: i32, position_y: i32, team: Team) -> Option<(i32, i32)> {
        const PLACES: [(i32, i32); 36] = [
            (0, 0),
            (-1, 0),
            (1, 0),
            (0, -1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
            (0, 1),
            (-2, 0),
            (2, 0),
            (-2, -1),
            (2, -1),
            (0, -2),
            (-1, -2),
            (1, -2),
            (-2, -2),
            (2, -2),
            (-2, 1),
            (2, 1),
            (-3, 0),
            (3, 0),
            (-3, -1),
            (3, -1),
            (-3, -2),
            (3, -2),
            (0, -3),
            (-1, -3),
            (1, -3),
            (-2, -3),
            (2, -3),
            (-3, -3),
            (3, -3),
            (-3, 1),
            (3, 1),
            (0, 0),
        ];
        for (dx, dy) in PLACES.iter().take(35) {
            let x = position_x + dx;
            let y = position_y + dy * if team == Team::BLUE_TEAM { 1 } else { -1 };
            if self.board.is_on_board(x, y) && self.board.get_entity_on_cell(x, y).is_none() {
                return Some((x, y));
            }
        }
        self.get_first_free_cell(team)
    }

    // port of simulation.ts:getClosestFreeCellToPokemon
    pub fn get_closest_free_cell_to_pokemon(&self, pokemon: Pid, team: Team) -> Option<(i32, i32)> {
        let p = &self.pokemons[pokemon.0 as usize];
        let y = if team == Team::BLUE_TEAM { p.position_y - 1 } else { 5 - (p.position_y - 1) };
        self.get_closest_free_cell_to(p.position_x, y, team)
    }

    // port of simulation.ts:getClosestFreeCellToPokemonEntity
    pub fn get_closest_free_cell_to_pokemon_entity(&self, pokemon: Eid, team: Option<Team>) -> Option<(i32, i32)> {
        let team = team.unwrap_or(self[pokemon].team);
        self.get_closest_free_cell_to(self[pokemon].position_x, self[pokemon].position_y, team)
    }

    // port of simulation.ts:applyItemsEffects
    pub fn apply_items_effects(&mut self, pokemon: Eid) {
        if self[pokemon].passive == Passive::PICKUP && self[pokemon].items.size() == 0 {
            let list: Vec<Item> = CRAFTABLE_ITEMS_NO_SCARVES.iter().chain(NON_SPECIAL_BERRIES.iter()).copied().collect();
            let item = self.pick_random_in(&list).unwrap();
            self[pokemon].items.add(item);
        }
        // wonderbox should be applied first so that wonderbox items effects can be applied after
        if self[pokemon].items.has(Item::WONDER_BOX) {
            self[pokemon].items.delete(Item::WONDER_BOX);
            let mut wonderbox_items: Vec<Item> = vec![];
            for _ in 0..2 {
                let eligible: Vec<Item> = CRAFTABLE_ITEMS_NO_SCARVES
                    .iter()
                    .copied()
                    .filter(|i| !SYNERGY_STONES.contains(i) && !wonderbox_items.contains(i) && !self[pokemon].items.has(*i) && *i != Item::WONDER_BOX)
                    .collect();
                if let Some(i) = self.pick_random_in(&eligible) {
                    wonderbox_items.push(i);
                }
            }
            for item in wonderbox_items {
                if self[pokemon].items.size() < 3 {
                    self[pokemon].items.add(item);
                }
            }
        }
        let mut i = 0;
        while i < self[pokemon].items.slot_count() {
            if let Some(item) = self[pokemon].items.slot(i) {
                pokemon.apply_item_effect(self, item);
            }
            i += 1;
        }
    }

    // port of simulation.ts:applySynergyEffects
    pub fn apply_synergy_effects(&mut self, pokemon: Eid, single_type: Option<Synergy>) {
        let team = self[pokemon].team;
        let ally_effects = self.team_effects(team).clone();
        match single_type {
            Some(t) => {
                if let Some(effect) = synergy_tiers(t).iter().copied().find(|e| ally_effects.has(*e)) {
                    if !self[pokemon].effects.has(effect) {
                        self.apply_effect(pokemon, effect);
                    }
                }
            }
            None => {
                // `allyEffects.forEach` — live Set iteration (applyEffect does not mutate team effects)
                let mut i = 0;
                while i < self.team_effects(team).slot_count() {
                    if let Some(effect) = self.team_effects(team).slot(i) {
                        self.apply_effect(pokemon, effect);
                    }
                    i += 1;
                }
            }
        }
        let ally_effects = self.team_effects(team).clone();
        if (single_type == Some(Synergy::SOUND) || (single_type.is_none() && pokemon.has_synergy(self, Synergy::SOUND)))
            && !synergy_tiers(Synergy::SOUND).iter().any(|e| ally_effects.has(*e))
        {
            // allow sound pokemon to always wake up allies without searching through the board twice
            let e = effects::synergies::sound_cry_effect(self, None);
            self[pokemon].effects_set.add(e);
        }
        if pokemon.has_synergy(self, Synergy::ELECTRIC) {
            if let Some(player) = pokemon.player(self) {
                let nb_cell_batteries = self.players[player].items.iter().filter(|i| **i == Item::CELL_BATTERY).count() as f64;
                if nb_cell_batteries > 0.0 {
                    pokemon.add_speed(self, 2.0 * nb_cell_batteries, pokemon, 0.0, false, false);
                }
            }
        }
        let r = self[pokemon].ref_to_board_pokemon;
        if self.pokemons[r.0 as usize].supercharged {
            self.pokemons[r.0 as usize].supercharged = false;
            status::add_electric_field(self, pokemon);
            let speed_bonus = effect_cfg("SUPERCHARGE", "speedBonus");
            let shield = effect_cfg("SUPERCHARGE", "shield");
            pokemon.add_speed(self, speed_bonus, pokemon, 0.0, false, false);
            pokemon.add_shield(self, shield, pokemon, 0.0, false);
        }
    }

    // port of simulation.ts:applyDishEffects
    pub fn apply_dish_effects(&mut self, dish: Item, pokemon: Pid, entity: Option<Eid>, player: Option<usize>) {
        // `if (!dishEffects) return` — only a missing entry returns; an empty list falls through
        if !effects::dishes::dish_has_entry(dish) {
            return;
        }
        let decls = effects::dishes::dish_effects(self, dish);
        for decl in decls {
            let effect = decl.instantiate(self);
            if let Some(e) = entity {
                self[e].effects_set.add(effect.clone());
            }
            if effect.kind() == HookKind::OnDishConsumed {
                effect.on_dish_consumed(self, &effects::OnDishConsumedArgs { pokemon, dish, entity, player });
            }
            if effect.kind() == HookKind::OnSpawn {
                if let Some(e) = entity {
                    effect.on_spawn(self, e, player, true);
                }
            }
        }
        if self.pokemons[pokemon.0 as usize].passive == Passive::GLUTTON && !entity.map(|e| e.is_ghost_opponent(self)).unwrap_or(false) {
            self.pokemons[pokemon.0 as usize].add_max_hp(20.0);
            if let Some(e) = entity {
                e.add_max_hp(self, 20.0, e, 0.0, false, false);
            }
            if self[pokemon].max_hp > 750.0 {
                if let Some(player) = player {
                    crate::effects::passives::add_title(self, player, "GLUTTON");
                }
            }
        }
    }

    // port of simulation.ts:applyPostEffects
    pub fn apply_post_effects(&mut self, blue_board_player: usize, red_board_player: usize) {
        // SPAWNS (bug, rotom, white flute, etc)
        for (board_player, team_index) in [(blue_board_player, Team::BLUE_TEAM), (red_board_player, Team::RED_TEAM)] {
            let player = if team_index == Team::BLUE_TEAM { self.blue_player } else { self.red_player };
            let fx = self.team_effects(team_index).clone();
            if [EffectEnum::COCOON, EffectEnum::INFESTATION, EffectEnum::HORDE, EffectEnum::HEART_OF_THE_SWARM].iter().any(|e| fx.has(*e)) {
                effects::synergies::clone_bugs(self, board_player, team_index, player);
            }
            let board = self.players[board_player].board.keys();
            for pid in board {
                let p = &self.pokemons[pid.0 as usize];
                if p.items.has(Item::GOLD_MASK) && !is_on_bench(p) {
                    let mut candidates: Vec<Pkm> = vec![];
                    for t in p.types.values() {
                        for c in data::data().pokemons_per_type.get(&t).cloned().unwrap_or_default() {
                            if !candidates.contains(&c) {
                                candidates.push(c);
                            }
                        }
                    }
                    let candidates: Vec<data::PokemonData> = candidates.into_iter().map(data::get_pokemon_data).collect();
                    let mut spawns: Vec<Pkm> = vec![];
                    let mut pick_spawn = |sim: &mut Simulation, rarity: Rarity, tier: f64| {
                        let list: Vec<Pkm> = candidates.iter().filter(|c| c.rarity == rarity && c.stars == tier).map(|c| c.name).collect();
                        if let Some(s) = sim.pick_random_in(&list) {
                            spawns.push(s);
                        }
                    };
                    let s = self.stage_level;
                    use Rarity::*;
                    let plan: [(Rarity, f64); 3] = if s <= 5.0 {
                        [(COMMON, 1.0), (COMMON, 1.0), (COMMON, 1.0)]
                    } else if s <= 10.0 {
                        [(COMMON, 1.0), (COMMON, 1.0), (UNCOMMON, 1.0)]
                    } else if s <= 15.0 {
                        [(UNCOMMON, 1.0), (UNCOMMON, 1.0), (RARE, 1.0)]
                    } else if s <= 20.0 {
                        [(UNCOMMON, 1.0), (RARE, 1.0), (EPIC, 1.0)]
                    } else if s <= 25.0 {
                        [(UNCOMMON, 2.0), (RARE, 1.0), (EPIC, 1.0)]
                    } else if s <= 30.0 {
                        [(RARE, 2.0), (EPIC, 1.0), (EPIC, 1.0)]
                    } else if s <= 35.0 {
                        [(RARE, 2.0), (EPIC, 2.0), (UNIQUE, 3.0)]
                    } else {
                        [(EPIC, 2.0), (UNIQUE, 3.0), (ULTRA, 2.0)]
                    };
                    for (r, t) in plan {
                        pick_spawn(self, r, t);
                    }
                    for spawn in spawns {
                        let Some(coord) = self.get_closest_free_cell_to_pokemon(pid, team_index) else { continue };
                        let mon = crate::models::pokemon_factory::create_pokemon_from_name(self, spawn);
                        self.add_pokemon(mon, coord.0, coord.1, team_index, true, false);
                    }
                }
            }
        }

        // ATLAS EFFECTS
        for team in [Team::BLUE_TEAM, Team::RED_TEAM] {
            let player = if team == Team::BLUE_TEAM { self.blue_player } else { self.red_player };
            let mut i = 0;
            while i < self.team_map(team).slot_count() {
                if let Some((pokemon, _)) = self.team_map(team).slot(i) {
                    if let Some(pl) = player {
                        if self.players[pl].atlas_has_node("ampharos") {
                            let encounters_unlocked = self.players[pl]
                                .atlas
                                .unlocked_nodes
                                .iter()
                                .filter(|node_id| crate::game::atlas::node_type(node_id) == "encounter")
                                .count() as f64;
                            pokemon.add_shield(self, 10.0 * encounters_unlocked, pokemon, 0.0, false);
                        }
                        let rarity = self[pokemon].rarity;
                        if (self.players[pl].atlas_has_node("azurill") && rarity == Rarity::COMMON)
                            || (self.players[pl].atlas_has_node("bidoof") && rarity == Rarity::UNCOMMON)
                            || (self.players[pl].atlas_has_node("loudred") && rarity == Rarity::RARE)
                        {
                            let stars = self[pokemon].stars;
                            pokemon.add_max_hp(self, 30.0 * stars, pokemon, 0.0, false, false);
                            pokemon.add_attack(self, 3.0 * stars, pokemon, 0.0, false, false);
                            pokemon.add_ability_power(self, 10.0 * stars, pokemon, 0.0, false, false);
                        }
                    }
                }
                i += 1;
            }
        }

        // SUPPORT ITEMS EFFECTS (exp share, gracidea etc)
        for team in [Team::BLUE_TEAM, Team::RED_TEAM] {
            let mut i = 0;
            while i < self.team_map(team).slot_count() {
                let Some((pokemon, _)) = self.team_map(team).slot(i) else {
                    i += 1;
                    continue;
                };
                let (px, py) = (self[pokemon].position_x, self[pokemon].position_y);
                if self[pokemon].items.has(Item::ABILITY_SHIELD) {
                    for offset in [-1, 0, 1] {
                        if let Some(ally) = self.board.get_entity_on_cell(px + offset, py) {
                            if self[ally].team == self[pokemon].team {
                                let v = js::ceil(0.2 * self[ally].max_hp);
                                ally.add_shield(self, v, ally, 0.0, false);
                                status::trigger_safeguard(self, ally, 5000.0, Some(pokemon));
                            }
                        }
                    }
                }
                if self[pokemon].items.has(Item::GRACIDEA_FLOWER) {
                    for offset in [-1, 0, 1] {
                        if let Some(v) = self.board.get_entity_on_cell(px + offset, py) {
                            v.add_speed(self, 20.0, pokemon, 0.0, false, false);
                        }
                    }
                }
                if self[pokemon].items.has(Item::EXP_SHARE) {
                    for offset in [-1, 1] {
                        if let Some(v) = self.board.get_entity_on_cell(px + offset, py) {
                            let (a, d, s, ap) = (self[v].atk, self[v].def, self[v].spe_def, self[v].ap);
                            let p = &mut self[pokemon];
                            if a > p.atk {
                                p.atk = a;
                            }
                            if d > p.def {
                                p.def = d;
                            }
                            if s > p.spe_def {
                                p.spe_def = s;
                            }
                            if ap > p.ap {
                                p.ap = ap;
                            }
                        }
                    }
                }
                if self[pokemon].passive == Passive::LUVDISC {
                    let l0 = self.board.get_entity_on_cell(px - 1, py);
                    let l1 = self.board.get_entity_on_cell(px + 1, py);
                    if let (Some(a), Some(b)) = (l0, l1) {
                        let best_atk = js::max(self[a].atk, self[b].atk);
                        let best_def = js::max(self[a].def, self[b].def);
                        let best_spe_def = js::max(self[a].spe_def, self[b].spe_def);
                        let best_ap = js::max(self[a].ap, self[b].ap);
                        for x in [a, b] {
                            self[x].atk = best_atk;
                            self[x].def = best_def;
                            self[x].spe_def = best_spe_def;
                            self[x].ap = best_ap;
                        }
                    }
                }
                i += 1;
            }
        }

        // TARGET SELECTION EFFECTS (ghost curse)
        for team in [Team::BLUE_TEAM, Team::RED_TEAM] {
            let fx = self.team_effects(team).clone();
            let opponent_team = if team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
            use EffectEnum::*;
            if fx.has(CURSE_OF_VULNERABILITY) || fx.has(CURSE_OF_WEAKNESS) || fx.has(CURSE_OF_TORMENT) || fx.has(CURSE_OF_FATE) {
                self.apply_curse(CURSE_OF_VULNERABILITY, opponent_team);
            }
            if fx.has(CURSE_OF_WEAKNESS) || fx.has(CURSE_OF_TORMENT) || fx.has(CURSE_OF_FATE) {
                self.apply_curse(CURSE_OF_WEAKNESS, opponent_team);
            }
            if fx.has(CURSE_OF_TORMENT) || fx.has(CURSE_OF_FATE) {
                self.apply_curse(CURSE_OF_TORMENT, opponent_team);
            }
            if fx.has(CURSE_OF_FATE) {
                self.apply_curse(CURSE_OF_FATE, opponent_team);
            }
        }
    }

    // port of simulation.ts:applyEffect
    pub fn apply_effect(&mut self, pokemon: Eid, effect: EffectEnum) {
        use EffectEnum as E;
        let player = pokemon.player(self);
        let has = |s: &Simulation, t: Synergy| pokemon.has_synergy(s, t);
        let me = pokemon;
        match effect {
            E::HONE_CLAWS => {
                if has(self, Synergy::DARK) {
                    let crit_chance_percent = effect_cfg("HONE_CLAWS", "critChancePercent");
                    let crit_power_percent = effect_cfg("HONE_CLAWS", "critPowerPercent");
                    me.add_crit_chance(self, crit_chance_percent, me, 0.0, false);
                    me.add_crit_power(self, crit_power_percent, me, 0.0, false);
                    self[me].effects.add(E::HONE_CLAWS);
                }
            }
            E::ASSURANCE => {
                if has(self, Synergy::DARK) {
                    let crit_chance_percent = effect_cfg("ASSURANCE", "critChancePercent");
                    let crit_power_percent = effect_cfg("ASSURANCE", "critPowerPercent");
                    me.add_crit_chance(self, crit_chance_percent, me, 0.0, false);
                    me.add_crit_power(self, crit_power_percent, me, 0.0, false);
                    self[me].effects.add(E::ASSURANCE);
                }
            }
            E::BEAT_UP => {
                if has(self, Synergy::DARK) {
                    let crit_chance_percent = effect_cfg("BEAT_UP", "critChancePercent");
                    let crit_power_percent = effect_cfg("BEAT_UP", "critPowerPercent");
                    me.add_crit_chance(self, crit_chance_percent, me, 0.0, false);
                    me.add_crit_power(self, crit_power_percent, me, 0.0, false);
                    self[me].effects.add(E::BEAT_UP);
                }
            }
            E::ANCIENT_POWER | E::ELDER_POWER | E::FORGOTTEN_POWER => {
                if has(self, Synergy::FOSSIL) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::fossil_power_effect(self, effect);
                    self[me].effects_set.add(e);
                }
            }
            E::FLAME_BODY | E::WILDFIRE | E::BLAZE | E::DESOLATE_LAND => {
                if has(self, Synergy::FIRE) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::fire_hit_effect(self, effect);
                    self[me].effects_set.add(e);
                }
            }
            E::INGRAIN | E::GROWTH | E::SPORE | E::OVERGROW => {
                if has(self, Synergy::GRASS) {
                    self[me].effects.add(effect);
                }
            }
            E::RAIN_DANCE | E::DRIZZLE | E::PRIMORDIAL_SEA => {
                if has(self, Synergy::WATER) {
                    self[me].effects.add(effect);
                }
            }
            E::STAMINA | E::STRENGTH | E::ENDURE | E::PURE_POWER => {
                if has(self, Synergy::NORMAL) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::normal_shield_effect(self);
                    self[me].effects_set.add(e);
                }
            }
            E::RISING_VOLTAGE | E::POWER_SURGE | E::SUPERCHARGED => {
                if has(self, Synergy::ELECTRIC) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::electric_triple_attack_effect(self);
                    self[me].effects_set.add(e);
                }
            }
            E::GUTS | E::STURDY | E::DEFIANT | E::COACHING => {
                if has(self, Synergy::FIGHTING) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::fighting_knockback_effect(self, effect);
                    self[me].effects_set.add(e);
                }
            }
            E::STEEL_SURGE | E::STEEL_SPIKE | E::CORKSCREW_CRASH | E::MAX_MELTDOWN => {
                me.add_defense(self, synergy_cfg("STEEL", "teamDefense"), me, 0.0, false, false);
                if has(self, Synergy::STEEL) {
                    self[me].effects.add(effect);
                }
            }
            E::BULK_UP | E::RAGE | E::ANGER_POINT => {
                if has(self, Synergy::FIELD) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::on_field_death_effect(self, effect);
                    self[me].effects_set.add(e);
                }
            }
            E::PURSUIT | E::BRUTAL_SWING | E::POWER_TRIP | E::MERCILESS => {
                if has(self, Synergy::MONSTER) {
                    self[me].effects.add(effect);
                }
            }
            E::PRECOGNITION => {
                if has(self, Synergy::PSYCHIC) {
                    self[me].effects.add(E::PRECOGNITION);
                    me.add_ability_power(self, effect_cfg("PRECOGNITION", "abilityPower"), me, 0.0, false, false);
                }
            }
            E::AURA => {
                if has(self, Synergy::PSYCHIC) {
                    self[me].effects.add(E::AURA);
                    me.add_ability_power(self, effect_cfg("AURA", "abilityPower"), me, 0.0, false, false);
                }
            }
            E::TRANSCENDENCE => {
                if has(self, Synergy::PSYCHIC) {
                    self[me].effects.add(E::TRANSCENDENCE);
                    me.add_ability_power(self, effect_cfg("TRANSCENDENCE", "abilityPower"), me, 0.0, false, false);
                }
            }
            E::MEDITATE | E::FOCUS_ENERGY | E::CALM_MIND => {
                if has(self, Synergy::HUMAN) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::human_heal_effect(self);
                    self[me].effects_set.add(e);
                }
            }
            E::TAILWIND | E::FEATHER_DANCE | E::MAX_AIRSTREAM | E::SKYDIVE => {
                if has(self, Synergy::FLYING) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::flying_protection_effect(self, effect);
                    self[me].effects_set.add(e);
                }
            }
            E::SWIFT_SWIM | E::HYDRATION | E::WATER_VEIL | E::SURGE_SURFER => {
                self[me].effects.add(effect);
            }
            E::COTTONWEED | E::FLYCATCHER | E::FRAGRANT | E::FLOWER_POWER => {
                if has(self, Synergy::FLORA) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::on_flower_mon_death(self);
                    self[me].effects_set.add(e);
                }
            }
            E::BATTLE_ARMOR => {
                if has(self, Synergy::ROCK) {
                    me.add_defense(self, effect_cfg("BATTLE_ARMOR", "defense"), me, 0.0, false, false);
                    self[me].effects.add(E::BATTLE_ARMOR);
                }
            }
            E::MOUTAIN_RESISTANCE => {
                if has(self, Synergy::ROCK) {
                    me.add_defense(self, effect_cfg("MOUTAIN_RESISTANCE", "defense"), me, 0.0, false, false);
                    self[me].effects.add(E::MOUTAIN_RESISTANCE);
                }
            }
            E::DIAMOND_STORM => {
                if has(self, Synergy::ROCK) {
                    me.add_defense(self, effect_cfg("DIAMOND_STORM", "defense"), me, 0.0, false, false);
                    self[me].effects.add(E::DIAMOND_STORM);
                }
            }
            E::AROMATIC_MIST | E::FAIRY_AURA | E::PIXILATE | E::MOON_FORCE => {
                if has(self, Synergy::FAIRY) {
                    self[me].effects.add(effect);
                    if me.player_has_item(self, Item::LONG_WAND) && self[me].range > 1.0 {
                        self[me].range += 1.0;
                    }
                    if me.player_has_item(self, Item::POUNCE_WAND) {
                        let e = effects::synergies::pounce_wand_effect(self);
                        self[me].effects_set.add(e);
                    }
                    if effect == E::MOON_FORCE {
                        me.add_luck(self, effect_cfg("MOON_FORCE", "luck"), me, 0.0, false, false);
                    }
                }
            }
            E::DRAGON_ENERGY | E::DRAGON_SCALES | E::DRAGON_DANCE => {
                if has(self, Synergy::DRAGON) {
                    self[me].effects.add(effect);
                    if let Some(pl) = player {
                        let mut dragon_level = 0.0;
                        for pid in self.players[pl].board.keys() {
                            let p = &self.pokemons[pid.0 as usize];
                            if crate::models::synergies::has_synergy(&p.types, Synergy::DRAGON) && !is_on_bench(p) {
                                dragon_level += p.stars;
                            }
                        }
                        if effect == E::DRAGON_SCALES || effect == E::DRAGON_DANCE {
                            let shield = dragon_level * effect_cfg("DRAGON_SCALES", "shieldPerStar");
                            me.add_shield(self, shield, me, 0.0, false);
                        }
                        if effect == E::DRAGON_DANCE {
                            let ability_power_per_star = effect_cfg("DRAGON_DANCE", "abilityPowerPerStar");
                            let speed_per_star = effect_cfg("DRAGON_DANCE", "speedPerStar");
                            me.add_ability_power(self, dragon_level * ability_power_per_star, me, 0.0, false, false);
                            me.add_speed(self, dragon_level * speed_per_star, me, 0.0, false, false);
                        }
                    }
                }
            }
            E::CHILLY => {
                self[me].effects.add(E::CHILLY);
                me.add_special_defense(self, effect_cfg("CHILLY", "specialDefense"), me, 0.0, false, false);
            }
            E::FROSTY => {
                self[me].effects.add(E::FROSTY);
                me.add_special_defense(self, effect_cfg("FROSTY", "specialDefense"), me, 0.0, false, false);
            }
            E::FREEZING => {
                self[me].effects.add(E::FREEZING);
                me.add_special_defense(self, effect_cfg("FREEZING", "specialDefense"), me, 0.0, false, false);
            }
            E::SHEER_COLD => {
                self[me].effects.add(E::SHEER_COLD);
                me.add_special_defense(self, effect_cfg("SHEER_COLD", "specialDefense"), me, 0.0, false, false);
            }
            E::POISONOUS | E::VENOMOUS | E::TOXIC => {
                if has(self, Synergy::POISON) {
                    self[me].effects.add(effect);
                }
            }
            E::LARGO | E::ALLEGRO | E::PRESTO => {
                if has(self, Synergy::SOUND) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::sound_cry_effect(self, Some(effect));
                    self[me].effects_set.add(e);
                }
            }
            E::COCOON | E::INFESTATION | E::HORDE | E::HEART_OF_THE_SWARM => {
                if has(self, Synergy::BUG) {
                    self[me].effects.add(effect);
                }
            }
            E::TILLER | E::DIGGER | E::DRILLER | E::DEEP_MINER => {
                if has(self, Synergy::GROUND) {
                    self[me].effects.add(effect);
                    let e = effects::synergies::ground_hole_effect(self, effect);
                    self[me].effects_set.add(e);
                }
            }
            E::DUBIOUS_DISC | E::LINK_CABLE | E::GOOGLE_SPECS => {
                if has(self, Synergy::ARTIFICIAL) && self[me].items.size() > 0 {
                    let nb_items = js::at_most(3.0, self[me].items.size() as f64 + if self[me].items.has(Item::WONDER_BOX) { 1.0 } else { 0.0 });
                    let base_atk = self[me].base_atk;
                    let max_hp = self[me].max_hp;
                    let (attack_boost, ap_boost, shield_boost) = match effect {
                        E::LINK_CABLE => {
                            let b = effect_cfg("LINK_CABLE", "itemBonusPercent");
                            ((b / 100.0) * base_atk, b, (b / 100.0) * max_hp)
                        }
                        E::GOOGLE_SPECS => {
                            let b = effect_cfg("GOOGLE_SPECS", "itemBonusPercent");
                            ((b / 100.0) * base_atk, b, (b / 100.0) * max_hp)
                        }
                        _ => (0.0, 0.0, 0.0),
                    };
                    me.add_attack(self, attack_boost * nb_items, me, 0.0, false, false);
                    me.add_ability_power(self, ap_boost * nb_items, me, 0.0, false, false);
                    me.add_shield(self, shield_boost * nb_items, me, 0.0, false);
                    self[me].effects.add(effect);
                }
            }
            E::GRASSY_TERRAIN => {
                if has(self, Synergy::GRASS) {
                    self[me].status.grass_field = true;
                    self[me].effects.add(E::GRASSY_TERRAIN);
                }
            }
            E::PSYCHIC_TERRAIN => {
                if has(self, Synergy::PSYCHIC) {
                    status::add_psychic_field(self, me);
                    self[me].effects.add(E::PSYCHIC_TERRAIN);
                }
            }
            E::ELECTRIC_TERRAIN => {
                if has(self, Synergy::ELECTRIC) {
                    status::add_electric_field(self, me);
                    self[me].effects.add(E::ELECTRIC_TERRAIN);
                }
            }
            E::MISTY_TERRAIN => {
                if has(self, Synergy::FAIRY) {
                    self[me].status.fairy_field = true;
                    self[me].effects.add(E::MISTY_TERRAIN);
                }
            }
            E::SHINING_RAY | E::LIGHT_PULSE | E::ETERNAL_LIGHT | E::MAX_ILLUMINATION => {
                if me.in_spotlight(self) {
                    self[me].status.light = true;
                    self[me].effects.add(effect);
                    let base_attack_bonus_percent = effect_cfg("SHINING_RAY", "baseAttackBonusPercent");
                    let ability_power = effect_cfg("SHINING_RAY", "abilityPower");
                    let v = js::ceil(self[me].base_atk * (base_attack_bonus_percent / 100.0));
                    me.add_attack(self, v, me, 0.0, false, false);
                    me.add_ability_power(self, ability_power, me, 0.0, false, false);
                    if effect == E::ETERNAL_LIGHT || effect == E::MAX_ILLUMINATION {
                        let safeguard_duration_seconds = effect_cfg("ETERNAL_LIGHT", "safeguardDurationSeconds");
                        let defense_bonus_percent = effect_cfg("ETERNAL_LIGHT", "defenseBonusPercent");
                        status::trigger_safeguard(self, me, safeguard_duration_seconds * 1000.0, Some(me));
                        let bd = (defense_bonus_percent / 100.0) * self[me].base_def;
                        me.add_defense(self, bd, me, 0.0, false, false);
                        let bs = (defense_bonus_percent / 100.0) * self[me].base_spe_def;
                        me.add_special_defense(self, bs, me, 0.0, false, false);
                    }
                    if effect == E::MAX_ILLUMINATION {
                        me.add_shield(self, effect_cfg("MAX_ILLUMINATION", "shield"), me, 0.0, false);
                        status::add_resurrection(self, me);
                    }
                }
            }
            E::QUICK_FEET => {
                if has(self, Synergy::WILD) {
                    self[me].effects.add(E::QUICK_FEET);
                    me.add_speed(self, effect_cfg("QUICK_FEET", "speed"), me, 0.0, false, false);
                }
            }
            E::RUN_AWAY => {
                if has(self, Synergy::WILD) {
                    self[me].effects.add(E::RUN_AWAY);
                    me.add_speed(self, effect_cfg("RUN_AWAY", "speed"), me, 0.0, false, false);
                }
            }
            E::HUSTLE => {
                if has(self, Synergy::WILD) {
                    self[me].effects.add(E::HUSTLE);
                    let base_attack_bonus_percent = effect_cfg("HUSTLE", "baseAttackBonusPercent");
                    let speed = effect_cfg("HUSTLE", "speed");
                    let v = js::ceil((base_attack_bonus_percent / 100.0) * self[me].base_atk);
                    me.add_attack(self, v, me, 0.0, false, false);
                    me.add_speed(self, speed, me, 0.0, false, false);
                }
            }
            E::BERSERK => {
                if has(self, Synergy::WILD) {
                    self[me].effects.add(E::BERSERK);
                    let e = effects::synergies::wild_berserk_effect(self);
                    self[me].effects_set.add(e);
                    let base_attack_bonus_percent = effect_cfg("HUSTLE", "baseAttackBonusPercent");
                    let speed = effect_cfg("HUSTLE", "speed");
                    let v = js::ceil((base_attack_bonus_percent / 100.0) * self[me].base_atk);
                    me.add_attack(self, v, me, 0.0, false, false);
                    me.add_speed(self, speed, me, 0.0, false, false);
                }
            }
            E::FLUID | E::SHAPELESS | E::ETHEREAL => {
                let active_synergies = player.map(|p| self.players[p].count_active_synergies()).unwrap_or(0.0);
                let tier = synergy_tiers(Synergy::AMORPHOUS).iter().position(|e| *e == effect).map(|i| i as f64).unwrap_or(-1.0) + 1.0;
                let speed_factor = data::config_at("synergies", "AMORPHOUS_SPEED_BUFF_PER_SYNERGY_TIER", tier);
                let hp_factor = data::config_at("synergies", "AMORPHOUS_HP_BUFF_PER_SYNERGY_TIER", tier);
                self[me].effects.add(effect);
                me.add_speed(self, speed_factor * active_synergies, me, 0.0, false, false);
                me.add_max_hp(self, hp_factor * active_synergies, me, 0.0, false, false);
            }
            E::CURSE_OF_VULNERABILITY | E::CURSE_OF_WEAKNESS | E::CURSE_OF_TORMENT | E::CURSE_OF_FATE => {
                if has(self, Synergy::GHOST) {
                    self[me].effects.add(effect);
                    me.add_dodge_chance(self, synergy_cfg_value("GHOST", &["effectChance", "value"]) / 100.0, me, 0.0, false);
                }
            }
            E::VICTINI_PASSIVE => {
                self[me].effects.add(effect);
                me.add_dodge_chance(self, -1.0, me, 0.0, false);
            }
            E::GOOD_LUCK => {
                self[me].effects.add(effect);
                me.add_luck(self, 20.0, me, 0.0, false, false);
            }
            E::WATER_SPRING => {
                let e = effects::passives::water_spring_effect(self);
                self[me].effects_set.add(e);
            }
            E::WINDY => {
                let nb_float_stones = if player.is_some() { me.player_item_count(self, Item::FLOAT_STONE) } else { 0.0 };
                let speed_buff = if has(self, Synergy::FLYING) { weather_cfg("WINDY", "flyingSpeedBonus") } else { weather_cfg("WINDY", "speedBonus") };
                let v = speed_buff + nb_float_stones * 10.0;
                me.add_speed(self, v, crate::core::pokemon_entity::Caster::Environment, 0.0, false, false);
            }
            E::SNOW => {
                if !has(self, Synergy::ICE) {
                    let speed_debuff = weather_cfg("SNOW", "speedReduction");
                    me.add_speed(self, -1.0 * speed_debuff, crate::core::pokemon_entity::Caster::Environment, 0.0, false, false);
                }
            }
            E::SMOG => {
                let opponent_player = if self[me].team == Team::BLUE_TEAM { self.red_player } else { self.blue_player };
                let nb = opponent_player.map(|p| self.players[p].items.iter().filter(|i| **i == Item::SMELLY_CLAY).count() as f64).unwrap_or(0.0);
                let dodge = weather_cfg("SMOG", "accuracyReductionPercent") / 100.0 - 0.05 * nb;
                me.add_dodge_chance(self, dodge, crate::core::pokemon_entity::Caster::Environment, 0.0, false);
            }
            E::NIGHT => {
                let nb = if player.is_some() { me.player_item_count(self, Item::BLACK_AUGURITE) } else { 0.0 };
                let crit_chance = weather_cfg("NIGHT", "critChanceBonusPercent") + 5.0 * nb;
                me.add_crit_chance(self, crit_chance, crate::core::pokemon_entity::Caster::Environment, 0.0, false);
            }
            E::DROUGHT => {
                let nb = if player.is_some() { me.player_item_count(self, Item::HEAT_ROCK) } else { 0.0 };
                me.add_attack(self, 3.0 * nb, crate::core::pokemon_entity::Caster::Environment, 0.0, false, false);
            }
            E::MURKY => {
                let nb = me.player_item_count(self, Item::ODD_KEYSTONE);
                let reduction = if has(self, Synergy::GHOST) { 0.0 } else { weather_cfg("MURKY", "luckReduction") };
                let luck_debuff = 10.0 * nb - reduction;
                me.add_luck(self, luck_debuff, crate::core::pokemon_entity::Caster::Environment, 0.0, false, false);
            }
            E::MISTY => {
                let nb = me.player_item_count(self, Item::MIST_STONE);
                if nb > 0.0 {
                    me.add_special_defense(self, 3.0 * nb, crate::core::pokemon_entity::Caster::Environment, 0.0, false, false);
                }
            }
            _ => {}
        }

        if matches!(effect, E::PURSUIT | E::BRUTAL_SWING | E::POWER_TRIP | E::MERCILESS) && self[me].effects.has(effect) {
            let flinch = effects::synergies::monster_flinch_on_attack_effect(self, effect);
            self[me].effects_set.add(flinch);
            let kill = effects::synergies::monster_kill_effect(self, effect);
            self[me].effects_set.add(kill);
        }
    }

    // port of simulation.ts:update
    pub fn update(&mut self, dt: f64) {
        if self.blue_team.size() == 0 || self.red_team.size() == 0 {
            self.on_finish();
        } else {
            let snapshot = self.commands.clone();
            for c in snapshot {
                c.update(self, dt);
            }
            self.commands.retain(|c| !c.executed.get());
        }

        let mut i = 0;
        while i < self.blue_team.slot_count() {
            if let Some((pkm, _)) = self.blue_team.slot(i) {
                if self.blue_dps_meter.has(pkm) {
                    let d = Dps::of(&self[pkm]);
                    self.blue_dps_meter.set(pkm, d);
                }
                let player = self.blue_player;
                pkm.update(self, dt, player);
            }
            i += 1;
        }
        let mut i = 0;
        while i < self.red_team.slot_count() {
            if let Some((pkm, _)) = self.red_team.slot(i) {
                if self.red_dps_meter.has(pkm) {
                    let d = Dps::of(&self[pkm]);
                    self.red_dps_meter.set(pkm, d);
                }
                let player = self.red_player;
                pkm.update(self, dt, player);
            }
            i += 1;
        }

        if self.weather == Weather::STORM {
            let interval_min_ms = weather_cfg("STORM", "intervalMinMs");
            let interval_max_ms = weather_cfg("STORM", "intervalMaxMs");
            let lightning_damage = weather_cfg("STORM", "lightningDamage");
            self.storm_lightning_timer -= dt;
            if self.storm_lightning_timer <= 0.0 && !self.finished {
                self.storm_lightning_timer = self.random_between(interval_min_ms, interval_max_ms);
                // trigger lightning
                let x = self.random_between(0.0, (self.board.columns - 1) as f64) as i32;
                let y = self.random_between(0.0, (self.board.rows - 1) as f64) as i32;
                if let Some(p) = self.board.get_entity_on_cell(x, y) {
                    let nb_electric_quartz = p.player_item_count(self, Item::ELECTRIC_QUARTZ);
                    if nb_electric_quartz > 0.0 {
                        p.add_shield(self, 50.0 * nb_electric_quartz, p, 0.0, false);
                    }
                    if p.has_synergy(self, Synergy::ELECTRIC) {
                        let speed_bonus = effect_cfg("SUPERCHARGE", "speedBonus");
                        let shield = effect_cfg("SUPERCHARGE", "shield");
                        status::add_electric_field(self, p);
                        p.add_speed(self, speed_bonus, p, 0.0, false, false);
                        p.add_shield(self, shield, p, 0.0, false);
                    } else {
                        crate::core::pokemon_state::handle_damage_effect(self, p, lightning_damage, AttackType::SPECIAL, None, Some(EffectEnum::LIGHTNING_STRIKE), false, false);
                    }
                }
            }
        }

        if self.tidal_wave_timer > 0.0 {
            self.tidal_wave_timer -= dt;
            if self.tidal_wave_timer <= 0.0 {
                self.tidal_wave_counter += 1.0;
                self.handle_tidal_wave_for_team(Team::BLUE_TEAM);
                self.handle_tidal_wave_for_team(Team::RED_TEAM);
                if self.red_effects.has(EffectEnum::SURGE_SURFER) || self.blue_effects.has(EffectEnum::SURGE_SURFER) || self.tidal_wave_counter < 2.0 {
                    self.tidal_wave_timer = synergy_cfg("AQUATIC", "waveIntervalSeconds") * 1000.0;
                }
            }
        }

        if self.board_burn_timer > 0.0 {
            self.board_burn_timer -= dt;
            if self.board_burn_timer <= 0.0 {
                self.burn_entire_board();
            }
        }
    }

    // port of simulation.ts:onFinish
    pub fn on_finish(&mut self) {
        self.finished_at = self.now();
        self.finished = true;
        if self.blue_team.size() == 0 && self.red_team.size() > 0 {
            self.winner_id = self.red_player_id.clone();
        } else if self.red_team.size() == 0 && self.blue_team.size() > 0 {
            self.winner_id = self.blue_player_id.clone();
        }
        let winning_team = if self.winner_id == self.red_player_id && !self.winner_id.is_empty() {
            Some(Team::RED_TEAM)
        } else if self.winner_id == self.blue_player_id && !self.winner_id.is_empty() {
            Some(Team::BLUE_TEAM)
        } else {
            None
        };
        if let Some(team) = winning_team {
            let mut i = 0;
            while i < self.team_map(team).slot_count() {
                if let Some((entity, _)) = self.team_map(team).slot(i) {
                    status::clear_negative_status(self, entity, None);
                    if self[entity].status.resurrecting {
                        self[entity].status.resurrecting = false;
                        entity.resurrect(self);
                    }
                    if !self[entity].status.tree {
                        let delay = self.random_between(0.0, 800.0);
                        self.set_timeout(delay, move |sim| sim[entity].action = "HOP");
                    }
                }
                i += 1;
            }
        }
        // Handle battle results and rewards for both players (red first, like upstream)
        for (player, opponent_team, opponent_player) in [(self.red_player, Team::BLUE_TEAM, self.blue_player), (self.blue_player, Team::RED_TEAM, self.red_player)] {
            let Some(player) = player else { continue }; // PvE pseudo player
            let player_id = self.players[player].id.clone();
            if player_id == "pve" {
                continue;
            }
            let is_ghost_player = self.id != self.players[player].simulation_id;
            let is_ghost_opponent = player_id == self.blue_player_id && self.is_ghost_battle;
            let opponent_player_id = if opponent_team == Team::BLUE_TEAM { self.blue_player_id.clone() } else { self.red_player_id.clone() };
            let is_pve = opponent_player_id == "pve";
            let battle_result = if self.winner_id == player_id {
                "WIN"
            } else if self.winner_id == opponent_player_id {
                "DEFEAT"
            } else {
                "DRAW"
            };

            if !is_ghost_player {
                let weather = self.weather;
                let pl = &mut self.players[player];
                let item = crate::models::player::HistoryItem {
                    id: pl.opponent_id.clone(),
                    name: pl.opponent_name.clone(),
                    result: battle_result.to_string(),
                    avatar: pl.opponent_avatar.clone(),
                    weather,
                };
                pl.history.push(item);
                if !is_pve {
                    let results: Vec<&str> = pl.history.iter().filter(|h| h.id != "pve" && h.result != "DRAW").map(|h| h.result.as_str()).collect();
                    let previous = if results.len() >= 2 { Some(results[results.len() - 2]) } else { None };
                    if battle_result == "DRAW" {
                        // preserve existing streak but lose HP
                    } else if Some(battle_result) != previous {
                        pl.streak = 0.0;
                    } else {
                        pl.streak += 1.0;
                    }
                }
            }

            if self.winner_id == player_id {
                if !is_pve && !is_ghost_player {
                    let can_claim_leaders_crest = !is_ghost_opponent && opponent_player.map(|p| self.players[p].items.contains(&Item::LEADERS_CREST)).unwrap_or(false);
                    let money_gain = if can_claim_leaders_crest { 5.0 } else { 1.0 };
                    crate::models::player::add_money(self, player, money_gain, true, None);
                    if can_claim_leaders_crest {
                        if let Some(op) = opponent_player {
                            if let Some(i) = self.players[op].items.iter().position(|x| *x == Item::LEADERS_CREST) {
                                self.players[op].items.remove(i);
                            }
                            if !self.players[player].items.contains(&Item::LEADERS_CREST) {
                                self.players[player].items.push(Item::LEADERS_CREST);
                            }
                        }
                    }
                }
            } else {
                // room.computeRoundDamage(opponentTeam, stageLevel)
                let team = self.team_values(opponent_team);
                let player_damage = js::ceil(self.stage_level / 2.0) + team.iter().filter(|p| !self[**p].is_spawn && self[**p].passive != Passive::INANIMATE).count() as f64;
                if !is_ghost_player && !(self.game_mode == crate::core::room_hooks::GameMode::DOUBLE_UP && !is_pve) {
                    self.players[player].life -= player_damage;
                }
                if let Some(op) = opponent_player {
                    if !is_ghost_opponent {
                        self.players[op].total_player_damage_dealt += player_damage;
                        if self.players[op].items.contains(&Item::MISSION_ORDER_RED) && self.players[op].total_player_damage_dealt >= 100.0 {
                            crate::models::player::complete_mission_order(self, op, Item::MISSION_ORDER_RED);
                        }
                    }
                }
            }

            // Handle weather rock collection
            if self.weather != Weather::NEUTRAL && self.players[player].has_synergy_active(Synergy::ROCK) && !is_ghost_player && !is_pve {
                if let Some(rock) = weather_rocks_by_weather(self.weather) {
                    self.players[player].weather_rocks.push(rock);
                    if self.players[player].weather_rocks.len() > 3 {
                        self.players[player].weather_rocks.remove(0);
                    }
                    crate::models::player::update_weather_rocks(self, player);
                }
            }
        }

        // this.room.rankPlayers()
        crate::core::room_hooks::with_hooks(self, (), |h, sim| h.after_on_finish(sim));
    }

    // port of simulation.ts:stop
    pub fn stop(&mut self) {
        let blue = self.blue_team.keys();
        for k in blue {
            self.blue_team.delete(k);
        }
        let red = self.red_team.keys();
        for k in red {
            self.red_team.delete(k);
        }
        self.weather = Weather::NEUTRAL;
        self.winner_id = String::new();
        // room.broadcast(SIMULATION_STOP) dropped (visual)
    }

    // port of simulation.ts:applyCurse (opponentTeamNumber: the cursed team)
    pub fn apply_curse(&mut self, effect: EffectEnum, opponent_team_number: Team) {
        let team = if opponent_team_number == Team::RED_TEAM { Team::BLUE_TEAM } else { Team::RED_TEAM };
        let mut opponents = self.team_values(opponent_team_number);
        self.shuffle_array(&mut opponents);
        let cursable: Vec<Eid> = opponents.into_iter().filter(|p| self[*p].hp > 0.0).collect();
        let curser = self.team_values(team).into_iter().find(|e| e.has_synergy(self, Synergy::GHOST));
        let Some(curser) = curser else { return };

        match effect {
            EffectEnum::CURSE_OF_VULNERABILITY => {
                let highest = cursable.iter().map(|p| self[*p].def + self[*p].spe_def).fold(f64::NEG_INFINITY, js::max);
                let list: Vec<Eid> = cursable.iter().copied().filter(|p| self[*p].def + self[*p].spe_def == highest).collect();
                if let Some(e) = self.pick_random_in(&list) {
                    let defense_reduction = effect_cfg("CURSE_OF_VULNERABILITY", "defenseReduction");
                    e.add_defense(self, -defense_reduction, curser, 0.0, false, false);
                    e.add_special_defense(self, -defense_reduction, curser, 0.0, false, false);
                    self[e].status.curse_vulnerability = true;
                    status::trigger_flinch(self, e, 30000.0, Some(e));
                }
            }
            EffectEnum::CURSE_OF_WEAKNESS => {
                let highest = cursable.iter().map(|p| self[*p].atk).fold(f64::NEG_INFINITY, js::max);
                let list: Vec<Eid> = cursable.iter().copied().filter(|p| self[*p].atk == highest).collect();
                if let Some(e) = self.pick_random_in(&list) {
                    let attack_reduction_percent = effect_cfg("CURSE_OF_WEAKNESS", "attackReductionPercent");
                    let v = js::round(-(attack_reduction_percent / 100.0) * self[e].atk);
                    e.add_attack(self, v, curser, 0.0, false, false);
                    self[e].status.curse_weakness = true;
                    status::trigger_paralysis(self, e, 30000.0, None, false);
                }
            }
            EffectEnum::CURSE_OF_TORMENT => {
                let highest = cursable.iter().map(|p| self[*p].ap).fold(f64::NEG_INFINITY, js::max);
                let list: Vec<Eid> = cursable.iter().copied().filter(|p| self[*p].ap == highest).collect();
                if let Some(e) = self.pick_random_in(&list) {
                    let ability_power_reduction = effect_cfg("CURSE_OF_TORMENT", "abilityPowerReduction");
                    e.add_ability_power(self, -ability_power_reduction, curser, 0.0, false, false);
                    self[e].status.curse_torment = true;
                    status::trigger_fatigue(self, e, 30000.0, None, false);
                }
            }
            EffectEnum::CURSE_OF_FATE => {
                if let Some(e) = crate::core::unit_score::get_strongest_unit(self, &cursable) {
                    self[e].status.curse_fate = true;
                    let delay = effect_cfg("CURSE_OF_FATE", "koDelaySeconds") * 1000.0;
                    status::trigger_curse(self, e, delay);
                }
            }
            _ => {}
        }
    }

    // port of simulation.ts:addPikachuSurferToBoard
    pub fn add_pikachu_surfer_to_board(&mut self, team: Team) {
        let pikachu = crate::models::pokemon_factory::create_pokemon_from_name(self, Pkm::PIKACHU_SURFER);
        let player = if team == Team::RED_TEAM { self.red_player } else { self.blue_player };
        if let Some(seat) = player {
            crate::effects::passives::add_pokemon_played(self, seat, Pkm::PIKACHU_SURFER);
        }
        if let Some(coord) = self.get_first_free_cell(team) {
            self.add_pokemon(pikachu, coord.0, coord.1, team, true, false);
        }
    }

    // port of simulation.ts:handleTidalWaveForTeam
    pub fn handle_tidal_wave_for_team(&mut self, team: Team) {
        let fx = self.team_effects(team).clone();
        let level = if fx.has(EffectEnum::WATER_VEIL) || fx.has(EffectEnum::SURGE_SURFER) {
            3.0
        } else if fx.has(EffectEnum::HYDRATION) {
            2.0
        } else if fx.has(EffectEnum::SWIFT_SWIM) {
            1.0
        } else {
            0.0
        };
        let should_trigger = (level > 0.0 && self.tidal_wave_counter == 1.0) || (level == 3.0 && self.tidal_wave_counter == 2.0) || fx.has(EffectEnum::SURGE_SURFER);
        if should_trigger {
            self.trigger_tidal_wave(team, level, false);
            if fx.has(EffectEnum::SURGE_SURFER) && self.tidal_wave_counter == 1.0 {
                self.add_pikachu_surfer_to_board(team);
            }
        }
    }

    // port of simulation.ts:triggerTidalWave
    pub fn trigger_tidal_wave(&mut self, team: Team, tidal_wave_level: f64, heal_all: bool) {
        let healing_percent_per_level = effect_cfg("TIDAL_WAVE", "healingPercentPerLevel");
        let damage_percent_per_level = effect_cfg("TIDAL_WAVE", "damagePercentPerLevel");
        let is_red = team == Team::RED_TEAM;
        let rows: Vec<i32> = if is_red { (0..self.board.rows).collect() } else { (0..self.board.rows).rev().collect() };
        let mut targets_hit: Vec<Eid> = vec![]; // a unit can move to a cell not visited yet
        for y in rows {
            for x in 0..self.board.columns {
                let hit = self.board.get_entity_on_cell(x, y);
                board::clear_board_effect(self, x, y, None);
                let Some(p) = hit else { continue };
                if targets_hit.contains(&p) {
                    continue;
                }
                targets_hit.push(p);
                if self[p].team == team {
                    status::clear_negative_status(self, p, None);
                    if p.has_synergy(self, Synergy::AQUATIC) || heal_all {
                        let v = tidal_wave_level * (healing_percent_per_level / 100.0) * self[p].max_hp;
                        p.handle_heal(self, v, effects::HealOrigin::Environment(EffectEnum::TIDAL_WAVE), 0.0, false);
                    }
                } else {
                    let v = tidal_wave_level * (damage_percent_per_level / 100.0) * self[p].max_hp;
                    crate::core::pokemon_state::handle_damage_effect(self, p, v, AttackType::TRUE, None, Some(EffectEnum::TIDAL_WAVE), false, false);
                    let mut new_y = y;
                    if is_red {
                        while new_y > 0 && self.board.get_entity_on_cell(x, new_y - 1).is_none() {
                            new_y -= 1;
                        }
                    } else {
                        while new_y < self.board.rows - 1 && self.board.get_entity_on_cell(x, new_y + 1).is_none() {
                            new_y += 1;
                        }
                    }
                    if new_y != y {
                        p.move_to(self, x, new_y, true); // push enemies away
                        self[p].cooldown = effect_cfg("TIDAL_WAVE", "knockbackDelayMs");
                    }
                }
                if self[p].items.has(Item::SURFBOARD) {
                    crate::abilities::process_surf(self, p, tidal_wave_level);
                }
                if self[p].passive == Passive::PIKACHU_SURFER {
                    let v = self[p].max_pp;
                    p.add_pp(self, v, p, 0.0, false);
                }
            }
        }
    }

    // port of simulation.ts:burnEntireBoard
    pub fn burn_entire_board(&mut self) {
        let speed_buff = effect_cfg("DESOLATE_LAND", "speedBuff");
        for team in [Team::BLUE_TEAM, Team::RED_TEAM] {
            let mut i = 0;
            while i < self.team_map(team).slot_count() {
                if let Some((pokemon, _)) = self.team_map(team).slot(i) {
                    status::trigger_burn(self, pokemon, 45000.0, None);
                    if self[pokemon].effects.has(EffectEnum::DESOLATE_LAND) {
                        pokemon.add_speed(self, speed_buff, crate::core::pokemon_entity::Caster::Environment, 0.0, false, false);
                    }
                }
                i += 1;
            }
        }
    }
}
