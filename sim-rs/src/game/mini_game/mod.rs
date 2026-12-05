//! port of core/mini-game.ts (town phase: item carousel, portal carousel, avatars, town
//! encounters) on a bit-exact port of the matter-js 0.20.0 subset it uses (`matter`).
//! Owner: batch `town` (this file) — `matter/` is batch `matter`.
//! The engine's `Events.on(engine, "beforeUpdate" | "collisionStart", ..)` closures are the
//! `TownEvents` impl below; `matter::engine::update` calls them at the same points in the step.

pub mod matter;

use crate::enums::*;
use crate::game::enums::{PlayerChoiceType, PokemonActionState};
use crate::game::{Game, Seat, data::game_data, models, shop, side};
use crate::js;
use crate::utils::random::{
    chance, pick_n_random_in, pick_random_in, random_between, random_weighted, shuffle_array,
};
use matter::{
    body::{self, BodyOptions},
    engine,
    vector::{self, Vector},
};
use std::f64::consts::TAU;

const PLAYER_VELOCITY: f64 = 2.0;
const ITEM_ROTATION_SPEED: f64 = 0.0004;
const PORTAL_ROTATION_SPEED: f64 = 0.0003;
const SYMBOL_ROTATION_SPEED: f64 = 0.0006;
const CAROUSEL_RADIUS_X: f64 = 150.0;
const CAROUSEL_RADIUS_Y: f64 = 125.0;
const AVATAR_RADIUS: f64 = 25.0;
const NB_SYMBOLS_PER_PLAYER: usize = 4;

/// mini-game.ts:MiniGame instance fields (the avatars / items / portals / symbols MapSchemas are
/// `g.state.{avatars, floating_items, portals, symbols}`)
pub struct MiniGame {
    /// `symbolsByPortal` (portal id -> symbol ids), insertion ordered
    pub symbols_by_portal: Vec<(String, Vec<String>)>,
    /// `bodies` (label/id -> body handle), insertion ordered
    pub bodies: Vec<(String, matter::BodyId)>,
    /// `alivePlayers`
    pub alive_players: Vec<Seat>,
    pub engine: matter::Engine,
    pub center_x: f64,
    pub center_y: f64,
    pub time_elapsed: f64,
    pub rotation_direction: f64,
}

impl Default for MiniGame {
    fn default() -> Self {
        MiniGame {
            symbols_by_portal: vec![],
            bodies: vec![],
            alive_players: vec![],
            engine: matter::Engine::default(),
            center_x: 335.0,
            center_y: 235.0,
            time_elapsed: 0.0,
            rotation_direction: 1.0,
        }
    }
}

// port of mini-game.ts:MiniGame.constructor (engine with zero gravity, 4 static walls,
// event handlers) — called by room::on_create (GameRoom constructor)
pub fn new_mini_game(g: &mut Game) {
    let mg = &mut g.room.mini_game;
    mg.engine = engine::create(0.0, 0.0, mg.engine.common_next_id, mg.engine.common_seed);
    for (x, y, w, h) in [
        (-50.0, -70.0, 2000.0, 40.0),
        (-70.0, 0.0, 40.0, 2000.0),
        (740.0, 0.0, 40.0, 2000.0),
        (-50.0, 540.0, 2000.0, 40.0),
    ] {
        body::rectangle(
            &mut mg.engine,
            x,
            y,
            w,
            h,
            BodyOptions {
                is_static: true,
                restitution: Some(1.0),
                ..Default::default()
            },
        );
    }
}

// port of mini-game.ts:create(avatars, items, portals, symbols) — schema maps are game state
pub fn create(g: &mut Game) {}

// port of mini-game.ts:initialize(state, room)
pub fn initialize(g: &mut Game) {
    let mg = &mut g.room.mini_game;
    mg.time_elapsed = 0.0;
    mg.rotation_direction = 1.0;
    let (cx, cy) = (mg.center_x, mg.center_y);
    let stage = g.state.stage_level;
    let festival = g.state.special_game_rule == Some(SpecialGameRule::TOWN_FESTIVAL);
    let by_stage = game_data()
        .config("TownEncountersByStage")
        .and_then(|d| d.get(stage.to_string()))
        .and_then(|t| t.as_object());
    g.state.town_encounter = by_stage
        .and_then(|table| {
            let weights: Vec<_> = table
                .iter()
                .filter_map(|(key, weight)| Some((Pkm::parse(key)?, weight.as_f64()?)))
                .collect();
            random_weighted(
                &mut g.world.rng,
                &weights,
                if festival { None } else { Some(1.0) },
                0.0,
                1.0,
                0.0,
            )
        })
        // disable stage 0 encounters in scribble to not overlap with special rules
        .filter(|_| !(stage == 0.0 && g.state.special_game_rule.is_some()))
        .filter(|p| festival || !g.state.town_encounters.contains(p));
    if let Some(encounter) = g.state.town_encounter {
        if !g.state.town_encounters.contains(&encounter) {
            g.state.town_encounters.push(encounter);
        }
        let id = body::circle(
            &mut mg.engine,
            cx,
            cy,
            20.0,
            BodyOptions {
                is_static: true,
                collision_filter_mask: Some(1.0),
                ..Default::default()
            },
        );
        mg.bodies.push(("encounter".into(), id));
    }
    let alive: Vec<_> = g
        .state
        .players
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.alive.then_some(i))
        .collect();
    mg.alive_players = alive.clone();
    for (i, &seat) in alive.iter().enumerate() {
        let angle = TAU * i as f64 / alive.len() as f64;
        let (c, s) = (js::cos(angle), js::sin(angle));
        let (x, y) = (cx + c * 300.0, cy + s * 250.0);
        let base = if g.state.town_encounter.is_some() {
            10000.0
        } else {
            5000.0
        };
        let mut delay = if stage == 0.0 {
            12000.0
        } else if game_data().portal_carousel_stages.contains(&stage) {
            8000.0
        } else if stage < 5.0 {
            base
        } else {
            base + (alive.len() as f64 - g.state.players[seat].rank) * 2000.0
        };
        let is_bot = g.world.players[seat].is_bot;
        if is_bot {
            delay += random_between(&mut g.world.rng, 1000.0, 6000.0);
        }
        let id = g.world.players[seat].id.clone();
        let avatar_name = g.state.players[seat].avatar.clone();
        let mut avatar = new_avatar(g, &id, &avatar_name, x, y, delay);
        if is_bot {
            avatar.target_x = cx + c * CAROUSEL_RADIUS_X;
            avatar.target_y = cy + s * CAROUSEL_RADIUS_Y;
        }
        g.state.avatars.push(avatar);
        add_circle(g, id, x, y, AVATAR_RADIUS, false, Some(0.0));
    }
    if game_data().portal_carousel_stages.contains(&stage) {
        initialize_portal_carousel(g);
    } else if game_data().item_carousel_stages.contains(&stage) {
        initialize_items_carousel(g);
    }
    match g.state.town_encounter {
        Some(Pkm::SPINDA) => {
            g.room.mini_game.rotation_direction = if chance(&mut g.world.rng, 0.5, None, 1.0) {
                1.5
            } else {
                -1.5
            };
            let mut i = 0.0;
            while i < random_between(&mut g.world.rng, 1.0, 3.0) {
                let delay = random_between(&mut g.world.rng, 5000.0, 14000.0);
                g.clock
                    .set_timeout(delay, |g| g.room.mini_game.rotation_direction *= -1.0);
                i += 1.0;
            }
        }
        Some(Pkm::REGIROCK) => {
            for &seat in &alive {
                g.world.players[seat].life += 15.0;
            }
        }
        Some(Pkm::KINGAMBIT) => {
            if let Some(seat) = alive.iter().copied().reduce(|a, b| {
                if g.world.players[a].life > g.world.players[b].life {
                    a
                } else {
                    b
                }
            }) {
                g.world.players[seat].items.push(Item::LEADERS_CREST);
            }
        }
        encounter => {
            let item = match encounter {
                Some(Pkm::WOBBUFFET) => Some(Item::RECYCLE_TICKET),
                Some(Pkm::CROAGUNK) => Some(Item::EXCHANGE_TICKET),
                Some(Pkm::MUNCHLAX) => Some(Item::PICNIC_SET),
                Some(Pkm::XATU) => Some(Item::TREASURE_BOX),
                Some(Pkm::MAKUHITA) => Some(if stage >= 15.0 {
                    Item::GOLD_DOJO_TICKET
                } else if stage >= 10.0 {
                    Item::SILVER_DOJO_TICKET
                } else {
                    Item::BRONZE_DOJO_TICKET
                }),
                Some(Pkm::MAGNEZONE) => {
                    g.state.outlaw_stage = Some(random_between(&mut g.world.rng, 5.0, 15.0));
                    Some(Item::WANTED_NOTICE)
                }
                Some(Pkm::LAPRAS) => Some(Item::LAPRAS_PASSPORT),
                Some(Pkm::CHIMECHO) => Some(Item::SOOTHE_BELL),
                _ => None,
            };
            if let Some(item) = item {
                for seat in alive {
                    g.world.players[seat].items.push(item);
                }
            }
        }
    }
}

// port of mini-game.ts:initialize (Bodies.circle, label and Composite.add).
fn add_circle(
    g: &mut Game,
    id: String,
    x: f64,
    y: f64,
    radius: f64,
    sensor: bool,
    mask: Option<f64>,
) {
    let mg = &mut g.room.mini_game;
    let body = body::circle(
        &mut mg.engine,
        x,
        y,
        radius,
        BodyOptions {
            label: Some(id.clone()),
            is_sensor: sensor,
            collision_filter_mask: mask,
            ..Default::default()
        },
    );
    mg.bodies.push((id, body));
}

// port of mini-game.ts:initializeItemsCarousel(state)
pub fn initialize_items_carousel(g: &mut Game) {
    let items = pick_random_items(g);
    for (i, &name) in items.iter().enumerate() {
        let angle = TAU * i as f64 / items.len() as f64;
        let x = g.room.mini_game.center_x + js::cos(angle) * 100.0;
        let y = g.room.mini_game.center_y + js::sin(angle) * 90.0;
        let item = new_floating_item(g, name, x, y, i as f64);
        add_circle(g, item.id.clone(), x, y, 20.0, true, None);
        g.state.floating_items.push(item);
    }
}

// port of mini-game.ts:initializePortalCarousel(stageLevel, room)
pub fn initialize_portal_carousel(g: &mut Game) {
    let nb = (g.room.mini_game.alive_players.len() + 1).clamp(3, 9);
    for i in 0..nb {
        let angle = TAU * i as f64 / nb as f64;
        let x = g.room.mini_game.center_x + js::cos(angle) * 115.0;
        let y = g.room.mini_game.center_y + js::sin(angle) * 115.0;
        let portal = new_portal(g, x, y, i as f64);
        add_circle(g, portal.id.clone(), x, y, 30.0, true, None);
        g.state.portals.push(portal);
    }
    pick_random_synergy_symbols(g);
}

// port of mini-game.ts:update(dt) (timeElapsed, Engine.update, avatar timers/positions, ...)
pub fn update(g: &mut Game, dt: f64) {
    let mg = &mut g.room.mini_game;
    mg.time_elapsed += dt * mg.rotation_direction;
    engine::update(
        &mut mg.engine,
        dt,
        &mut TownEvents {
            state: &mut g.state,
            world: &mut g.world,
            bodies: &mut mg.bodies,
            symbols_by_portal: &mut mg.symbols_by_portal,
            alive_players: &mg.alive_players,
            center_x: mg.center_x,
            center_y: mg.center_y,
            time_elapsed: mg.time_elapsed,
        },
    );
    for a in &mut g.state.avatars {
        if a.timer > 0.0 {
            a.timer -= dt;
        }
    }
    for (id, body_id) in g.room.mini_game.bodies.clone() {
        let mg = &mut g.room.mini_game;
        let body = &mg.engine.bodies[body_id.0 as usize];
        let mut pos = body.position;
        if pos.x < 0.0 || pos.x > 720.0 || pos.y < 0.0 || pos.y > 590.0 {
            pos = Vector {
                x: js::clamp(pos.x, -50.0 + AVATAR_RADIUS, 740.0 - AVATAR_RADIUS),
                y: js::clamp(pos.y, -70.0 + AVATAR_RADIUS, 540.0 - AVATAR_RADIUS),
            };
            body::set_position(&mut mg.engine, body_id, pos, false);
        }
        if let Some(a) = g.state.avatars.iter_mut().find(|a| a.id == id) {
            a.x = pos.x;
            a.y = pos.y;
            update_player_vector(g, &id);
        } else if let Some(item) = g.state.floating_items.iter_mut().find(|i| i.id == id) {
            item.x = pos.x;
            item.y = pos.y;
        } else if let Some(p) = g.state.portals.iter_mut().find(|p| p.id == id) {
            p.x = pos.x;
            p.y = pos.y;
            if let Some((_, symbols)) = mg.symbols_by_portal.iter().find(|(k, _)| *k == id) {
                for symbol in symbols {
                    if let Some(s) = g.state.symbols.iter_mut().find(|s| s.id == *symbol) {
                        let angle = mg.time_elapsed * SYMBOL_ROTATION_SPEED
                            + TAU * s.index / symbols.len() as f64;
                        s.x = pos.x + js::cos(angle) * 25.0;
                        s.y = pos.y + js::sin(angle) * 25.0;
                    }
                }
            }
        }
    }
}

// port of mini-game.ts:pickRandomItems(state)
pub fn pick_random_items(g: &mut Game) -> Vec<Item> {
    let mut items = Vec::new();
    let mut count = (g.room.mini_game.alive_players.len() + 3).clamp(5, 9);
    let mut max_copies = 2;
    let mut set: &[Item] = &ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF;
    if g.state.stage_level >= 20.0 {
        count += 1;
        max_copies = 1;
        set = &CRAFTABLE_ITEMS_NO_SCARVES;
    }
    let filtered: Vec<Item>;
    match g.state.town_encounter {
        Some(Pkm::KECLEON) => {
            let synergies: Vec<_> = (0..g.seats())
                .flat_map(|i| models::synergies::get_top_synergies(g, i, Some(3)))
                .collect();
            filtered = SYNERGY_ITEMS_NO_SPECIAL
                .iter()
                .copied()
                .filter(|i| synergy_given_by_item(*i).is_some_and(|s| synergies.contains(&s)))
                .collect();
            set = &filtered;
            max_copies = 2;
        }
        Some(Pkm::KANGASKHAN) => {
            set = &CRAFTABLE_NO_STONES_OR_SCARVES;
            max_copies = 1;
        }
        Some(Pkm::ELECTIVIRE) => {
            set = &TOOLS;
            max_copies = 2;
        }
        Some(Pkm::CHANSEY) => {
            set = &[Item::EGG_FOR_SELL];
            count = g.room.mini_game.alive_players.len();
            max_copies = 99;
        }
        Some(Pkm::CELEBI) => {
            set = &[Item::EMERA];
            max_copies = 99;
        }
        Some(Pkm::DUSKULL) => items.extend([Item::GIMMIGHOUL_COIN; 4]),
        Some(Pkm::MEOWTH) => items.extend([Item::AMULET_COIN; 4]),
        Some(Pkm::CINCCINO) => items.extend([Item::SILK_SCARF; 4]),
        Some(Pkm::LUDICOLO) => {
            items.extend([
                Item::AQUA_MONICA,
                Item::FIERY_DRUM,
                Item::GRASS_CORNET,
                Item::ICY_FLUTE,
                Item::ROCK_HORN,
                Item::SKY_MELODICA,
                Item::TERRA_CYMBAL,
            ]);
            count -= 1;
        }
        Some(Pkm::SABLEYE) => items.extend(pick_n_random_in(&mut g.world.rng, &SYNERGY_GEMS, 4)),
        Some(Pkm::OMANYTE) => items.extend(pick_n_random_in(&mut g.world.rng, &FOSSIL_STONES, 4)),
        _ => {}
    }
    for _ in 0..count {
        for attempt in 1..=10 {
            let Some(pick) = pick_random_in(&mut g.world.rng, set) else {
                g.unsupported("game:mini-game:emptyItemPool");
                break;
            };
            if attempt == 10 || items.iter().filter(|i| **i == pick).count() < max_copies {
                items.push(pick);
                break;
            }
        }
    }
    if set == CRAFTABLE_ITEMS_NO_SCARVES {
        while items.iter().filter(|i| SYNERGY_STONES.contains(i)).count() > 3 {
            if let Some(slot) = items.iter_mut().find(|i| SYNERGY_STONES.contains(i)) {
                if let Some(item) =
                    pick_random_in(&mut g.world.rng, &CRAFTABLE_NO_STONES_OR_SCARVES)
                {
                    *slot = item;
                }
            }
        }
    } else if set == ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF && chance(&mut g.world.rng, 0.8, None, 1.0)
    {
        if let Some(stone) = pick_random_in(&mut g.world.rng, &FOSSIL_STONES) {
            items.push(stone);
        }
    }
    shuffle_array(&mut g.world.rng, &mut items);
    items
}

// port of mini-game.ts:pickRandomSynergySymbols(stageLevel, room)
pub fn pick_random_synergy_symbols(g: &mut Game) {
    let stage_level = g.state.stage_level;
    if stage_level == 0.0 {
        let usable: Vec<Synergy> = SYNERGY_ARRAY.into_iter().filter(|s| *s != Synergy::STELLAR).collect();
        let selected = pick_n_random_in(
            &mut g.world.rng,
            &usable,
            3 * (g.state.avatars.len() + 1),
        );
        for (i, synergy) in selected.into_iter().enumerate() {
            let symbol = new_synergy_symbol(
                g,
                g.room.mini_game.center_x,
                g.room.mini_game.center_y,
                synergy,
                i as f64,
            );
            g.state.symbols.push(symbol);
        }
    } else {
        let usable: Vec<_> = SYNERGY_ARRAY
            .into_iter()
            .filter(|s| *s != Synergy::STELLAR && (stage_level != 20.0 || *s != Synergy::BABY))
            .collect();
        for (i, seat) in g
            .room
            .mini_game
            .alive_players
            .clone()
            .into_iter()
            .enumerate()
        {
            let mut tiers: Vec<_> = g.world.players[seat]
                .synergies
                .entries()
                .into_iter()
                .filter(|(s, _)| usable.contains(s))
                .map(|(s, v)| {
                    let mut tier = models::synergies::get_synergy_tier(g, seat, s);
                    if s == Synergy::LIGHT {
                        tier = [0, 1, 1, 2, 3].get(tier).copied().unwrap_or(0);
                    }
                    if s == Synergy::FLORA {
                        tier = [0, 1, 2, 3, 3].get(tier).copied().unwrap_or(0);
                    }
                    if stage_level == 20.0 && s == Synergy::GOURMET {
                        tier = tier.min(2);
                    }
                    (s, tier, v, SYNERGY_ARRAY.iter().position(|ty| *ty == s))
                })
                .collect();
            tiers.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.2.total_cmp(&a.2))
                    .then(b.3.cmp(&a.3))
            });
            let mut candidates = Vec::new();
            let max = g.room.mini_game.alive_players.len();
            for &(s, tier, _, _) in &tiers {
                if get_nb_of_type(&candidates, s) < max {
                    candidates.extend(std::iter::repeat_n(s, tier));
                }
            }
            if candidates.len() < 4 {
                let incomplete: Vec<_> = tiers
                    .iter()
                    .filter(|(s, tier, v, _)| {
                        *tier == 0 && *v > 0.0 && get_nb_of_type(&candidates, *s) < max
                    })
                    .map(|r| r.0)
                    .collect();
                candidates.extend(pick_n_random_in(
                    &mut g.world.rng,
                    &incomplete,
                    4 - candidates.len(),
                ));
            }
            while candidates.len() < 4 {
                let pool: Vec<_> = usable
                    .iter()
                    .filter(|s| get_nb_of_type(&candidates, **s) < max)
                    .copied()
                    .collect();
                if let Some(s) = pick_random_in(&mut g.world.rng, &pool) {
                    candidates.push(s);
                } else {
                    g.unsupported("game:mini-game:emptySymbolPool");
                    break;
                }
            }
            candidates.truncate(7);
            let (x, y) = (g.state.avatars[i].x, g.state.avatars[i].y);
            for (j, s) in pick_n_random_in(&mut g.world.rng, &candidates, NB_SYMBOLS_PER_PLAYER)
                .into_iter()
                .enumerate()
            {
                let symbol = new_synergy_symbol(g, x, y, s, j as f64);
                g.state.symbols.push(symbol);
            }
        }
    }
    let mut ids: Vec<_> = g.state.portals.iter().map(|p| p.id.clone()).collect();
    shuffle_array(&mut g.world.rng, &mut ids);
    let mut symbols: Vec<_> = g.state.symbols.iter().map(|s| s.id.clone()).collect();
    shuffle_array(&mut g.world.rng, &mut symbols);
    g.room.mini_game.symbols_by_portal.clear();
    let nb = symbols.len();
    for (i, symbol) in symbols.into_iter().enumerate() {
        let id = ids[i % ids.len()].clone();
        let grouped = &mut g.room.mini_game.symbols_by_portal;
        if let Some((_, names)) = grouped.iter_mut().find(|(k, _)| *k == id) {
            names.push(symbol.clone());
        } else {
            grouped.push((id.clone(), vec![symbol.clone()]));
        }
        let index = (i / ids.len()) as f64;
        g.clock
            .set_timeout(1500.0 * (i as f64 / nb as f64), move |g| {
                if let Some(s) = g.state.symbols.iter_mut().find(|s| s.id == symbol) {
                    s.index = index;
                    s.portal_id = id;
                }
            });
    }
    let Some(regions) = game_data()
        .config("RegionDetails")
        .and_then(|v| v.as_object())
    else {
        g.unsupported("game:mini-game:missingRegionDetails");
        return;
    };
    // RegionDetails lists the 143 DungeonPMDO entries in enum order followed by town.
    let mut maps: Vec<_> = regions.keys().filter(|k| k.as_str() != "town").collect();
    for portal in &mut g.state.portals {
        let group = g
            .room
            .mini_game
            .symbols_by_portal
            .iter()
            .find(|(k, _)| *k == portal.id);
        let synergies: Vec<_> = group
            .into_iter()
            .flat_map(|(_, s)| s)
            .filter_map(|id| {
                g.state
                    .symbols
                    .iter()
                    .find(|s| s.id == *id)
                    .map(|s| s.synergy.as_str())
            })
            .collect();
        let mut max = 0;
        let mut candidates = Vec::new();
        for &map in &maps {
            let n = regions[map]["synergies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .filter(|s| synergies.contains(s))
                .count();
            if n > max {
                max = n;
                candidates.clear();
            }
            if n == max {
                candidates.push(map);
            }
        }
        if let Some(map) = pick_random_in(&mut g.world.rng, &candidates) {
            portal.map = map.clone();
            maps.retain(|m| *m != map);
        }
    }
}

// port of mini-game.ts:getNbOfType (inner helper of pickRandomSynergySymbols)
fn get_nb_of_type(candidates: &[Synergy], t: Synergy) -> usize {
    candidates.iter().filter(|s| **s == t).count()
}

// port of mini-game.ts:applyVector(id, x, y) — the town decision (lab: townSteeringAction)
pub fn apply_vector(g: &mut Game, avatar_id: &str, x: f64, y: f64) {
    if let Some(a) = g
        .state
        .avatars
        .iter_mut()
        .find(|a| a.id == avatar_id && a.timer <= 0.0)
    {
        a.target_x = a.x + x;
        a.target_y = a.y - y;
        update_player_vector(g, avatar_id);
    }
}

// port of mini-game.ts:updatePlayerVector(id)
pub fn update_player_vector(g: &mut Game, avatar_id: &str) {
    let Some(a) = g
        .state
        .avatars
        .iter_mut()
        .find(|a| a.id == avatar_id && a.timer <= 0.0)
    else {
        return;
    };
    let mg = &mut g.room.mini_game;
    let Some(&(_, id)) = mg.bodies.iter().find(|(label, _)| label == avatar_id) else {
        return;
    };
    if a.item_id.is_empty() {
        mg.engine.bodies[id.0 as usize].collision_filter.mask = 1.0;
    }
    let v = vector::create(a.target_x - a.x, a.target_y - a.y);
    let velocity = if vector::magnitude(v) > PLAYER_VELOCITY {
        a.action = PokemonActionState::WALK;
        a.orientation = crate::utils::orientation::get_orientation(0.0, 0.0, v.x, -v.y);
        vector::mult(vector::normalise(v), PLAYER_VELOCITY)
    } else {
        a.action = PokemonActionState::IDLE;
        Vector::default()
    };
    body::set_velocity(&mut mg.engine, id, velocity);
}

// port of mini-game.ts:stop(state) (gives carried items / portal choices, clears bodies)
pub fn stop(g: &mut Game) {
    let mg = &mut g.room.mini_game;
    for (_, id) in mg.bodies.drain(..) {
        engine::remove_body(&mut mg.engine, id);
    }
    let encounter = g.state.town_encounter;
    let price_shop = encounter.and_then(encounter_price).is_some()
        && g.state.special_game_rule != Some(SpecialGameRule::TOWN_FESTIVAL);
    while !g.state.avatars.is_empty() {
        let mut a = g.state.avatars.remove(0);
        let Some(seat) = g.seat_of(&a.id) else {
            continue;
        };
        if a.item_id.is_empty() && !g.world.players[seat].is_bot && !price_shop {
            let remaining: Vec<_> = g
                .state
                .floating_items
                .iter()
                .filter(|i| i.avatar_id.is_empty())
                .map(|i| i.id.clone())
                .collect();
            if !remaining.is_empty() {
                a.item_id = pick_random_in(&mut g.world.rng, &remaining).unwrap_or_default();
                if let Some(item) = g.state.floating_items.iter_mut().find(|i| i.id == a.item_id) {
                    item.avatar_id = a.id.clone();
                }
            }
        }
        if a.portal_id.is_empty() {
            a.portal_id = "random".into();
            if g.state.stage_level == 0.0 {
                let remaining: Vec<_> = g
                    .state
                    .portals
                    .iter()
                    .filter(|p| p.avatar_id.is_empty())
                    .map(|p| p.id.clone())
                    .collect();
                if let Some(id) = pick_random_in(&mut g.world.rng, &remaining) {
                    a.portal_id = id;
                } else {
                    g.unsupported("game:mini-game:noAvailableStarterPortal");
                }
            }
        }
        if let Some(item) = g
            .state
            .floating_items
            .iter()
            .find(|i| i.id == a.item_id)
            .map(|i| i.name)
            && !g.world.players[seat].is_bot
        {
            if item == Item::EGG_FOR_SELL {
                side::eggs::give_random_egg(g, seat, false);
            } else if item == Item::EMERA {
                g.world.players[seat].atlas.emera += 1.0;
            } else if item == Item::GIMMIGHOUL_COIN {
                g.world.players[seat].items.push(item);
                models::player::add_money(g, seat, 5.0, true);
            } else if SYNERGY_GEMS.contains(&item) {
                if let Some(s) = game_data().synergy_given_by_gem(item) {
                    let bonuses = &mut g.world.players[seat].bonus_synergies;
                    if let Some((_, v)) = bonuses.iter_mut().find(|(t, _)| *t == s) {
                        *v += 1.0;
                    } else {
                        bonuses.push((s, 1.0));
                    }
                }
                g.world.players[seat].items.push(item);
                models::player::update_synergies(g, seat);
            } else {
                g.world.players[seat].items.push(item);
                if item == Item::SILK_SCARF {
                    g.world.players[seat].extra_scarves += 1.0;
                }
            }
        }
        if game_data()
            .portal_carousel_stages
            .contains(&g.state.stage_level)
        {
            if let Some(portal) = g.state.portals.iter().find(|p| p.id == a.portal_id)
                && portal.map != g.world.players[seat].map
            {
                let previous =
                    std::mem::replace(&mut g.world.players[seat].map, portal.map.clone());
                g.state.players[seat].regions.push(portal.map.clone());
                models::player::update_regional_pool_from(g, seat, true, Some(&previous));
                let types = pick_n_random_in(&mut g.world.rng, &NON_SPECIAL_BERRIES, 3);
                let p = &mut g.world.players[seat];
                for (i, (current, new)) in p.berry_trees_type.iter_mut().zip(types).enumerate() {
                    *current = new;
                    p.berry_trees_stages[i] = 0.0;
                }
            }
            let group = g
                .room
                .mini_game
                .symbols_by_portal
                .iter()
                .find(|(k, _)| *k == a.portal_id);
            let synergies: Vec<_> = group
                .into_iter()
                .flat_map(|(_, list)| list)
                .filter_map(|id| {
                    g.state
                        .symbols
                        .iter()
                        .find(|s| s.id == *id)
                        .map(|s| s.synergy)
                })
                .collect();
            if g.state.special_game_rule == Some(SpecialGameRule::DO_IT_ALL_YOURSELF)
                && g.state.stage_level == 0.0
            {
                if let Some(pid) = side::scribbles::spawn_diay_avatar(g, seat) {
                    g.world.players[seat].board.set(pid, ());
                    crate::game::pokemon::hooks::on_acquired(g, pid, seat);
                }
            } else if Some(&g.state.stage_level) == game_data().portal_carousel_stages.get(2) {
                crate::game::atlas::assign_legendaries(g, seat, &synergies);
            } else if Some(&g.state.stage_level) == game_data().portal_carousel_stages.get(1) {
                crate::game::pools::assign_unique_propositions(g, seat, &synergies);
            } else {
                crate::game::pools::assign_starters(g, seat, &synergies);
            }
        }
    }
    g.state.floating_items.clear();
    g.state.portals.clear();
    g.state.symbols.clear();
    if encounter == Some(Pkm::WIGGLYTUFF) {
        let candidates: Vec<_> = MISSION_ORDERS
        .into_iter()
        .filter(|i| *i != Item::MISSION_ORDER_BLACK && (!g.state.shiny_encounter || *i != Item::MISSION_ORDER_GOLD))
        .collect();
        for seat in g.room.mini_game.alive_players.clone() {
            let items = pick_n_random_in(&mut g.world.rng, &candidates, 3);
            let choice = models::schema::new_player_choice(
                g,
                PlayerChoiceType::MISSION_ORDER,
                items,
                vec![],
                vec![],
            );
            g.state.players[seat].choices.push(choice);
        }
    }
    if g.state.stage_level == 17.0 && encounter == Some(Pkm::GROVYLE) {
        g.state.stage_level += 2.0;
    }
}

// port of floating-item.ts:FloatingItem.constructor(name, x, y, index) (draws a uuid)
pub fn new_floating_item(
    g: &mut Game,
    name: Item,
    x: f64,
    y: f64,
    index: f64,
) -> crate::game::state::FloatingItem {
    let id = g.next_uuid();
    crate::game::state::FloatingItem {
        id,
        name,
        x,
        y,
        avatar_id: String::new(),
        index,
    }
}

// port of portal.ts:Portal.constructor(x, y, index) (draws a uuid; map = TinyWoods)
pub fn new_portal(g: &mut Game, x: f64, y: f64, index: f64) -> crate::game::state::Portal {
    let id = g.next_uuid();
    crate::game::state::Portal {
        id,
        x,
        y,
        avatar_id: String::new(),
        map: "TinyWoods".to_string(),
        index,
    }
}

// port of portal.ts:SynergySymbol.constructor(x, y, synergy, index) (draws a uuid)
pub fn new_synergy_symbol(
    g: &mut Game,
    x: f64,
    y: f64,
    synergy: Synergy,
    index: f64,
) -> crate::game::state::SynergySymbol {
    let id = g.next_uuid();
    crate::game::state::SynergySymbol {
        id,
        x,
        y,
        synergy,
        portal_id: String::new(),
        index,
    }
}

// port of pokemon-avatar.ts:PokemonAvatarModel.constructor(id, avatar, x, y, timer)
pub fn new_avatar(
    g: &mut Game,
    id: &str,
    avatar: &str,
    x: f64,
    y: f64,
    timer: f64,
) -> crate::game::state::PokemonAvatarModel {
    let (name, shiny, _) = crate::game::models::customs::get_pokemon_custom_from_avatar(g, avatar);
    crate::game::state::PokemonAvatarModel {
        id: id.to_string(),
        name,
        shiny,
        x,
        y,
        target_x: x,
        target_y: y,
        action: crate::game::enums::PokemonActionState::IDLE,
        orientation: Orientation::DOWNLEFT,
        timer,
        item_id: String::new(),
        portal_id: String::new(),
        constraint: None,
    }
}

/// The engine event handlers registered in the MiniGame constructor.
// port of town-encounters.ts:TownEncounterSellPrice
fn encounter_price(p: Pkm) -> Option<f64> {
    game_data()
        .config("TownEncounterSellPrice")?
        .get(p.as_str())?
        .as_f64()
}

pub struct TownEvents<'a> {
    pub alive_players: &'a [Seat],
    pub center_x: f64,
    pub center_y: f64,
    pub state: &'a mut crate::game::state::GameState,
    pub world: &'a mut crate::core::simulation::Simulation,
    pub symbols_by_portal: &'a mut Vec<(String, Vec<String>)>,
    pub bodies: &'a mut Vec<(String, matter::BodyId)>,
    pub time_elapsed: f64,
}

impl matter::engine::EngineEvents for TownEvents<'_> {
    // port of mini-game.ts constructor: Events.on(engine, "beforeUpdate", ..) (carousel rotation)
    fn before_update(&mut self, engine: &mut matter::Engine) {
        let items = self
            .state
            .floating_items
            .iter()
            .filter(|i| i.avatar_id.is_empty())
            .map(|i| {
                (
                    &i.id,
                    i.index,
                    self.state.floating_items.len(),
                    ITEM_ROTATION_SPEED,
                )
            });
        let portals = self
            .state
            .portals
            .iter()
            .filter(|p| p.avatar_id.is_empty())
            .map(|p| {
                (
                    &p.id,
                    p.index,
                    self.state.portals.len(),
                    PORTAL_ROTATION_SPEED,
                )
            });
        for (id, index, count, speed) in items.chain(portals) {
            if let Some((_, handle)) = self.bodies.iter().find(|(label, _)| label == id) {
                let angle = self.time_elapsed * speed + TAU * index / count as f64;
                body::set_position(
                    engine,
                    *handle,
                    Vector {
                        x: self.center_x + js::cos(angle) * CAROUSEL_RADIUS_X,
                        y: self.center_y + js::sin(angle) * CAROUSEL_RADIUS_Y,
                    },
                    false,
                );
            }
        }
    }
    // port of mini-game.ts constructor: Events.on(engine, "collisionStart", ..) (pick item/portal)
    fn collision_start(&mut self, engine: &mut matter::Engine, pairs: &[matter::PairId]) {
        for pair_id in pairs {
            let Some(pair) = engine.pairs.get(pair_id.0 as usize) else {
                continue;
            };
            let (Some(a), Some(b)) = (pair.body_a, pair.body_b) else {
                continue;
            };
            let avatar_index = |id: matter::BodyId| {
                self.state
                    .avatars
                    .iter()
                    .position(|v| v.id == engine.bodies[id.0 as usize].label)
            };
            let (idx, avatar_id, other) = if let Some(i) = avatar_index(a) {
                (i, a, b)
            } else if let Some(i) = avatar_index(b) {
                (i, b, a)
            } else {
                continue;
            };
            let avatar = &mut self.state.avatars[idx];
            let other_id = &engine.bodies[other.0 as usize].label;
            if let Some(item) = self
                .state
                .floating_items
                .iter_mut()
                .find(|i| &i.id == other_id)
                && avatar.item_id.is_empty()
                && item.avatar_id.is_empty()
            {
                let player = self.world.players.iter().position(|p| p.id == avatar.id);
                if let Some(price) = self.state.town_encounter.and_then(encounter_price) {
                    let price =
                        if self.state.special_game_rule == Some(SpecialGameRule::TOWN_FESTIVAL) {
                            0.0
                        } else {
                            price
                        };
                    if player.map(|i| self.world.players[i].money).unwrap_or(0.0) < price {
                        continue;
                    }
                    if let Some(seat) = player {
                        self.world.players[seat].money -= price;
                    }
                }
                matter::constraint::create(engine, Some(avatar_id), Some(other), None, None);
                avatar.item_id = item.id.clone();
                item.avatar_id = avatar.id.clone();
                engine.bodies[other.0 as usize].collision_filter.mask = 0.0;
                engine.bodies[avatar_id.0 as usize].collision_filter.mask = 0.0;
                if let Some(seat) = player
                    && self.world.players[seat].is_bot
                    && let Some(i) = self.alive_players.iter().position(|p| *p == seat)
                {
                    let angle = TAU * i as f64 / self.alive_players.len() as f64;
                    avatar.target_x = self.center_x + js::cos(angle) * 300.0;
                    avatar.target_y = self.center_y + js::sin(angle) * 250.0;
                }
            } else if let Some(p) = self.state.portals.iter_mut().find(|p| &p.id == other_id)
                && avatar.portal_id.is_empty()
                && p.avatar_id.is_empty()
            {
                p.avatar_id = avatar.id.clone();
                avatar.portal_id = p.id.clone();
                engine::remove_body(engine, avatar_id);
                engine::remove_body(engine, other);
                self.bodies
                    .retain(|(_, id)| *id != avatar_id && *id != other);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::player::Player;
    use serde_json::{Value, json};

    #[test]
    fn carousel_rewards_symbols_and_timers_match_oracle() {
        let rows: Vec<Value> =
            serde_json::from_str(include_str!("../../../game-parity/town/expected.json")).unwrap();
        for case in rows {
            let stage = case["stage"].as_f64().unwrap();
            let j = case["j"].as_u64().unwrap() as usize;
            let mut g = Game::blank(case["seed"].as_i64().unwrap() as i32, None);
            new_mini_game(&mut g);
            g.state.stage_level = stage;
            g.state.town_encounter = case["encounter"].as_str().and_then(Pkm::parse);
            for i in 0..5 {
                let id = format!("p{i}");
                let seat = Player::pseudo(&mut g.world, &id, &[]);
                g.state.players.push(Default::default());
                for (k, s) in SYNERGY_ARRAY.into_iter().enumerate() {
                    g.world.players[seat]
                        .synergies
                        .set(s, ((k * 3 + i * j + stage as usize) % 7) as f64);
                }
                g.room.mini_game.alive_players.push(seat);
                let avatar = new_avatar(
                    &mut g,
                    &id,
                    "0258/Normal",
                    (i * 10) as f64,
                    (i * 7) as f64,
                    0.0,
                );
                g.state.avatars.push(avatar);
            }
            let items = pick_random_items(&mut g);
            assert_eq!(
                json!(items.iter().map(|i| i.as_str()).collect::<Vec<_>>()),
                case["items"]
            );
            initialize_portal_carousel(&mut g);
            let timers: Vec<_> = g.clock.delayed.iter().map(|t| t.time).collect();
            for (a, b) in timers.iter().zip(case["timers"].as_array().unwrap()) {
                assert_eq!(*a, b.as_f64().unwrap());
            }
            assert_eq!(timers.len(), case["timers"].as_array().unwrap().len());
            crate::game::clock::advance(&mut g, 2000.0);
            assert_eq!(g.world.rng.calls, case["calls"].as_u64().unwrap());
            assert_eq!(g.world.uuid_counter as u64, case["uuid"].as_u64().unwrap());
            assert_eq!(json!(g.room.mini_game.symbols_by_portal), case["groups"]);
            let portals: Vec<_> = g
                .state
                .portals
                .iter()
                .map(|p| json!([p.id, p.map]))
                .collect();
            assert_eq!(json!(portals), case["portals"]);
            for (s, expected) in g
                .state
                .symbols
                .iter()
                .zip(case["symbols"].as_array().unwrap())
            {
                assert_eq!(s.id, expected[0].as_str().unwrap());
                assert_eq!(s.synergy.as_str(), expected[1].as_str().unwrap());
                assert_eq!(Some(s.x), expected[2].as_f64());
                assert_eq!(Some(s.y), expected[3].as_f64());
                assert_eq!(Some(s.index), expected[4].as_f64());
                assert_eq!(s.portal_id, expected[5].as_str().unwrap());
            }
        }
    }
}
