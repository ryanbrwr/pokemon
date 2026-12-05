//! port of rooms/game-room.ts (room creation, the room methods commands and fights call) and
//! rooms/states/game-state.ts:constructor. Owner: batch `room`.
//! Transport / DB / lobby / after-game code (onAuth, onJoin, onLeave, onDispose,
//! updatePlayerAfterGame, transformToSimplePlayer, presence) is out of scope.

mod gifts;
use crate::enums::*;
use crate::game::driver::GameConfig;
use crate::game::enums::*;
use crate::game::{Game, Seat};
pub use gifts::open_gift;

use crate::game::evolution::manager::{self, EvolveArgs};
use crate::game::pokemon::factory::{Custom, create_pokemon_from_name};
use crate::game::{mini_game, models, pokemon, precomputed, shop, utils};
use crate::models::pokemon::Pid;
use crate::utils::random::{pick_random_in, random_between, random_weighted, shuffle_array};

// port of game-state.ts:GameState.constructor (field initializers draw lightX, lightY,
// treasureBoxRewardGiven in declaration order; SCRIBBLE picks the special rule)
pub fn new_game_state(g: &mut Game, config: &GameConfig) {
    g.state.round_time = crate::game::data::game_data().stage_duration(0.0);
    g.state.time = g.state.round_time * 1000.0;
    g.state.light_x = random_between(&mut g.world.rng, 0.0, 7.0);
    g.state.light_y = random_between(&mut g.world.rng, 1.0, 3.0);
    g.state.shop = shop::new_shop(g);
    let rewards = [
        ("gold", 0.2),
        ("mushrooms", 0.1),
        ("sweets", 0.1),
        ("itemComponents", 0.1),
        ("componentsAndTickets", 0.1),
        ("craftableItems", 0.15),
        ("goldBow", 0.05),
    ];
    g.state.treasure_box_reward_given =
        random_weighted(&mut g.world.rng, &rewards, None, 0.0, 1.0, 0.0)
            .unwrap_or("itemComponents")
            .into();
    g.state.name = "Local practice".into();
    g.state.preparation_id = "local".into();
    g.state.no_elo = true;
    g.state.start_time = 1_800_000_000_000.0;
    g.state.game_mode = config.game_mode;
    g.world.game_mode = config.game_mode;
    g.state.special_game_rule = if config.game_mode == GameMode::SCRIBBLE {
        pick_random_in(&mut g.world.rng, &SpecialGameRule::ALL)
    } else {
        config.special_game_rule
    };
    g.world.room.special_game_rule = g.state.special_game_rule;
    g.world.room.light_x = g.state.light_x as i32;
    g.world.room.light_y = g.state.light_y as i32;
}

// port of game-room.ts:GameRoom.constructor + onCreate (state, miniGame.create, additional pools)
// followed by the harness seating (full-match/room.ts TrainingRoom.onCreate: one `new Player(...)`
// + `shop.assignShop(p, false, state)` per seat, in seat order) and `startGame` when headless.
pub fn on_create(g: &mut Game, config: &GameConfig) {
    g.room.mini_game.engine.common_next_id = config.matter_next_id;
    g.room.mini_game.engine.common_seed = config.matter_seed;
    mini_game::new_mini_game(g);
    new_game_state(g, config);
    mini_game::create(g);
    let everyone = g.state.special_game_rule == Some(SpecialGameRule::EVERYONE_IS_HERE);
    let mut pools = [Rarity::UNCOMMON, Rarity::RARE, Rarity::EPIC].map(|rarity| {
        let all = precomputed::pokemons_per_rarity(g, rarity);
        precomputed::get_additionals_tier1(g, &all)
    });
    if !everyone {
        pools[1].retain(|p| {
            !matches!(
                p,
                Pkm::DEERLING_SPRING
                    | Pkm::DEERLING_SUMMER
                    | Pkm::DEERLING_AUTUMN
                    | Pkm::DEERLING_WINTER
            ) || *p == config.seasonal_deerling
        });
    }
    for pool in &mut pools {
        shuffle_array(&mut g.world.rng, pool);
    }
    if everyone {
        for &pkm in pools.iter().flatten() {
            shop::add_additional_pokemon(g, &PkmProposition::Pkm(pkm));
        }
    }
    [
        g.room.additional_uncommon_pool,
        g.room.additional_rare_pool,
        g.room.additional_epic_pool,
    ] = pools;
    // GameRoom.onCreate registers the loading deadline before TrainingRoom adds its seats.
    g.clock.set_timeout(180_000.0, start_game);
    for seat in &config.seats {
        let player = new_player(
            g,
            &seat.id,
            &seat.name,
            seat.elo,
            1.0,
            &seat.avatar,
            seat.is_bot,
            seat.rank,
            "",
            if seat.is_bot { Role::BOT } else { seat.role },
        );
        g.state.players[player].loading_progress = if !seat.is_bot && seat.id == "local-player" {
            0.0
        } else {
            100.0
        };
        if seat.is_bot {
            crate::game::side::bots::add_bot(g, player);
        } else {
            shop::assign_shop(g, player, false);
        }
    }
    // TrainingRoom.onCreate installs its idle-client heartbeat immediately before startGame.
    // Self-play has no transport clients, but the deadline affects resolvePreparationTimers.
    g.clock.set_interval(60_000.0, |_| {});
    if config.headless {
        start_game(g);
    }
}

// port of full-match/room.ts:TrainingRoom.startGame (gameLoaded, miniGame.initialize)
// v7: upstream startGame dispatches OnUpdatePhaseCommand (phase null -> initializeTownPhase)
// instead of calling miniGame.initialize; the training room mirrors it without updateBots.
pub fn start_game(g: &mut Game) {
    if !g.state.game_loaded {
        g.state.game_loaded = true;
        crate::game::commands::dispatch(g, crate::game::commands::Command::UpdatePhase);
    }
}

// port of player.ts:Player.constructor (game-only fields) — the core half is
// `crate::models::player::Player::new(&mut g.world, ..)`, which replays the field-initializer
// draws; call it first, then build the `GamePlayer`.
pub fn new_player(
    g: &mut Game,
    id: &str,
    name: &str,
    elo: f64,
    games: f64,
    avatar: &str,
    is_bot: bool,
    rank: f64,
    title: &str,
    role: Role,
) -> Seat {
    let seat = crate::models::player::Player::new(&mut g.world, id, name, elo);
    let p = &mut g.world.players[seat];
    for &pid in &p.flower_pots {
        g.world.pokemons[pid.0 as usize].action = PokemonActionState::SLEEP.as_str().into();
    }
    p.is_bot = is_bot;
    p.light_x = if is_bot { 3 } else { g.state.light_x as i32 };
    p.light_y = if is_bot { 2 } else { g.state.light_y as i32 };
    g.state.players.push(crate::game::state::GamePlayer {
        avatar: avatar.into(),
        games,
        rank,
        role: Some(role),
        title: title.into(),
        spectated_player_id: id.into(),
        alive: true,
        mulch_cap: 5.0,
        double_up_elimination_round: 999.0,
        loading_progress: if is_bot { 100.0 } else { 0.0 },
        ..Default::default()
    });
    models::experience::init(g, seat);
    models::player::update_regional_pool(g, seat, true);
    seat
}

// port of game-room.ts:spawnOnBench(player, pkm, anim = "spawn")
pub fn spawn_on_bench(g: &mut Game, player: Seat, pkm: Pkm, anim: SpawnAnim) {
    let pid = create_pokemon_from_name(g, pkm, Custom::Player(player));
    if let Some(x) = utils::get_first_available_position_in_bench(g, player) {
        let pk = &mut g.world.pokemons[pid.0 as usize];
        pk.position_x = x;
        pk.position_y = 0;
        match anim {
            SpawnAnim::FISHING => pk.action = PokemonActionState::FISH.as_str().into(),
            SpawnAnim::NEST => pk.action = PokemonActionState::NEST.as_str().into(),
            SpawnAnim::SPAWN => {}
        }
        g.world.players[player].board.set(pid, ());
        g.clock.set_timeout(1000.0, move |g| {
            g.world.pokemons[pid.0 as usize].action = PokemonActionState::IDLE.as_str().into();
            check_evolutions_after_pokemon_acquired(g, player);
        });
    }
}

// port of game-room.ts:checkEvolutionsAfterPokemonAcquired(playerId)
pub fn check_evolutions_after_pokemon_acquired(g: &mut Game, player: Seat) -> bool {
    if player >= g.seats() {
        return false;
    }
    let mut evolved = false;
    let mut i = 0;
    while i < g.world.players[player].board.slot_count() {
        if let Some((pid, ())) = g.world.players[player].board.slot(i) {
            let pk = &g.world.pokemons[pid.0 as usize];
            if pk.has_evolution() && pk.evolution_rule == "count" {
                evolved |= manager::try_evolve(g, pid, player, EvolveArgs::default()).is_some();
            }
        }
        i += 1;
    }
    g.state.players[player].board_size = get_team_size(g, player);
    give_pending_pokemons(g, player);
    evolved
}

// port of game-room.ts:givePokemons(pokemonsObtained, player)
pub fn give_pokemons(g: &mut Game, pokemons_obtained: &[Pid], player: Seat) {
    for &pid in pokemons_obtained {
        give_pending_pokemons(g, player);
        let free = utils::get_first_available_position_in_bench(g, player);
        let is_evolution = g.world[pid].evolution_rule == "count" && manager::can_evolve_if_getting_one(g, pid, player);
        if is_evolution {
            g.world[pid].position_x = free.unwrap_or(-1);
            g.world[pid].position_y = 0;
            g.world.players[player].board.set(pid, ());
            pokemon::hooks::on_acquired(g, pid, player);
            check_evolutions_after_pokemon_acquired(g, player);
        } else if let Some(x) = free {
            g.world[pid].position_x = x;
            g.world[pid].position_y = 0;
            g.world.players[player].board.set(pid, ());
            pokemon::hooks::on_acquired(g, pid, player);
        } else {
            g.world.players[player].pending_pokemons_to_give.push(pid);
        }
    }
}

// port of game-room.ts:givePendingPokemons(player)
pub fn give_pending_pokemons(g: &mut Game, player: Seat) {
    if player >= g.seats() || g.world.players[player].pending_pokemons_to_give.is_empty() {
        return;
    }
    if g.room.pending_giving_in_progress.contains(&player) {
        return;
    }
    if utils::get_free_space_on_bench(g, player) == 0.0 {
        return;
    }
    g.room.pending_giving_in_progress.push(player);
    while !g.world.players[player].pending_pokemons_to_give.is_empty() {
        let Some(x) = utils::get_first_available_position_in_bench(g, player) else { break };
        let pid = g.world.players[player].pending_pokemons_to_give.remove(0);
        g.world[pid].position_x = x;
        g.world[pid].position_y = 0;
        g.world.players[player].board.set(pid, ());
        pokemon::hooks::on_acquired(g, pid, player);
        check_evolutions_after_pokemon_acquired(g, player);
    }
    g.room.pending_giving_in_progress.retain(|p| *p != player);
    models::player::update_synergies(g, player);
    g.state.players[player].board_size = get_team_size(g, player);
}

// port of game-room.ts:checkEvolutionsAfterItemAcquired(playerId, pokemon)
pub fn check_evolutions_after_item_acquired(g: &mut Game, player: Seat, pokemon: Pid) -> bool {
    check_item_evolution(g, player, pokemon, None).is_some()
}

// port of game-room.ts:checkEvolutionsAfterItemAcquired (itemAcquired forwarded to the handler)
pub fn check_item_evolution(
    g: &mut Game,
    player: Seat,
    pokemon: Pid,
    item_given: Option<Item>,
) -> Option<Pid> {
    if player >= g.seats() || g.world.pokemons[pokemon.0 as usize].evolution_rule != "item" {
        return None;
    }
    manager::try_evolve(
        g,
        pokemon,
        player,
        EvolveArgs {
            item_given,
            ..Default::default()
        },
    )
}

// port of game-room.ts:getNumberOfPlayersAlive(players)
pub fn get_number_of_players_alive(g: &Game) -> usize {
    g.state.players.iter().filter(|p| p.alive).count()
}

// port of game-room.ts:getTeamSize(board)
pub fn get_team_size(g: &mut Game, player: Seat) -> f64 {
    g.world.players[player]
        .board
        .keys()
        .into_iter()
        .filter(|pid| {
            g.world.pokemons[pid.0 as usize].position_y != 0
                && pokemon::does_count_for_team_size(g, *pid)
        })
        .count() as f64
}

// port of game-room.ts:pickChoice(playerId, choiceId, choiceIndex, bypassLackOfSpace = false)
pub fn pick_choice(
    g: &mut Game,
    player: Seat,
    choice_id: &str,
    choice_index: usize,
    bypass_lack_of_space: bool,
) {
    if !crate::worker::control::permits_choice(g,player,choice_id,choice_index){return;}
    let craft=if crate::worker::craft_capture::observing(g){crate::worker::craft_capture::before(g,player,&serde_json::json!({"type":"choice","id":choice_id,"index":choice_index}),true)}else{None};
    if crate::worker::foundation::draft_override(g,player,choice_id,choice_index,bypass_lack_of_space){return;}
    let ordinal = g.room.nested_ordinal;
    g.room.nested_ordinal += 1;
    if let Some(picks) = g.room.nested_choices.remove(&ordinal) {
        for (id, choice, index, bypass) in picks {
            if let Some(seat) = g.seat_of(&id) {
                pick_choice_base(g, seat, &choice, index, bypass);
            }
        }
    } else {
        pick_choice_base(g, player, choice_id, choice_index, bypass_lack_of_space);
    }
    crate::worker::craft_capture::after(g,craft);
}

// port of game-room.ts:GameRoom.prototype.pickChoice, bypassing replay's nested-pick override
pub(crate) fn pick_choice_base(
    g: &mut Game,
    player: Seat,
    choice_id: &str,
    choice_index: usize,
    _bypass_lack_of_space: bool,
) {
    let Some(gp) = g.state.players.get(player) else {
        return;
    };
    let Some(choice) = gp.choices.iter().find(|c| c.id == choice_id).cloned() else {
        return;
    };
    let amount = if choice.pokemons.is_empty() {
        choice.items.len()
    } else {
        choice.pokemons.len()
    };
    if choice_index >= amount {
        return;
    }
    let cost = choice.costs.get(choice_index).copied().unwrap_or(0.0);
    if cost != 0.0 && g.world.players[player].money < cost {
        return;
    }
    if let Some(on_choice) = choice.on_choice.clone() {
        match on_choice {
            crate::game::state::OnChoice::FormChange { pokemon, forms } => {
                if g.world.players[player].board.has(pokemon) {
                    if let Some(&form) = forms.get(choice_index) {
                        pokemon::factory::transform_pokemon(g, player, pokemon, form);
                    }
                }
            }
        }
    }
    if let Some(prop) = choice.pokemons.get(choice_index).filter(|_| choice.kind != PlayerChoiceType::FORM_CHANGE) {
        let game_data = crate::game::data::game_data();
        let names = match prop {
            PkmProposition::Pkm(p) => vec![*p],
            PkmProposition::Duo(key) => game_data
                .pkm_duos
                .get(key)
                .into_iter()
                .flatten()
                .filter_map(|name| Pkm::parse(name))
                .collect(),
        };
        let mut units: Vec<_> = names
            .into_iter()
            .map(|p| create_pokemon_from_name(g, p, Custom::Player(player)))
            .collect();
        let Some(&first) = units.first() else {
            g.unsupported("game:pickChoice:unknownDuo");
            return;
        };
        if choice.kind == PlayerChoiceType::ADD_PICK {
            let first_model = &g.world.pokemons[first.0 as usize];
            if first_model.regional {
                let base = game_data
                    .pkm_regional_base_variants
                    .get(first_model.name.as_str())
                    .and_then(|s| Pkm::parse(s))
                    .unwrap_or(first_model.name);
                shop::add_additional_pokemon(g, &PkmProposition::Pkm(base));
                if let PkmProposition::Pkm(pkm) = prop {
                    g.world.players[player].regional_pokemons.push(*pkm);
                }
            } else {
                shop::add_additional_pokemon(g, prop);
            }
            if g.state.special_game_rule == Some(SpecialGameRule::CHOSEN_ONES) {
                for pid in &mut units {
                    let pk = &g.world.pokemons[pid.0 as usize];
                    let magnitude = match pk.rarity {
                        Rarity::RARE => 2.0,
                        Rarity::EPIC => 3.0,
                        _ => 1.0,
                    };
                    let evo = if pk.has_evolution() {
                        manager::get_evolution(g, *pid, player, EvolveArgs::default())
                    } else {
                        pk.name
                    };
                    *pid = create_pokemon_from_name(g, evo, Custom::Player(player));
                    let replacement = &mut g.world.pokemons[pid.0 as usize];
                    replacement.add_max_hp(50.0 * magnitude);
                    replacement.add_attack(5.0 * magnitude);
                    replacement.add_ability_power(15.0 * magnitude);
                }
            }
            for i in 0..g.seats() {
                models::player::update_regional_pool(g, i, false);
            }
        }
        if choice.kind == PlayerChoiceType::STARTER {
            g.state.players[player].first_partner = Some(g.world.pokemons[first.0 as usize].name);
            if g.state.town_encounter == Some(Pkm::AZURILL) {
                let starter = units[0];
                let evo = if g.world[starter].name == Pkm::EEVEE {
                    pick_random_in(&mut g.world.rng, &EEVEELUTIONS).unwrap_or(Pkm::DEFAULT)
                } else {
                    manager::get_evolution(g, starter, player, EvolveArgs { has_state: true, ..Default::default() })
                };
                if evo != Pkm::DEFAULT {
                    let evolution = create_pokemon_from_name(g, evo, Custom::Player(player));
                    give_pokemons(g, &[evolution], player);
                }
            }
        }
        give_pokemons(g, &units, player);
    }
    if let Some(&item) = choice.items.get(choice_index) {
        if is_gift(item) {
            pick_gift(g, item, player);
        } else if Z_CRYSTALS.contains(&item) {
            models::player::pick_z_move(g, player, item);
        } else if WANDS.contains(&item) {
            g.world.players[player].fairy_wands.push(item);
            models::player::update_fairy_wands(g, player);
        } else if SYNERGY_GEMS.contains(&item) {
            if let Some(t) = synergy_given_by_gem(item) {
                let bonuses = &mut g.world.players[player].bonus_synergies;
                if let Some((_, v)) = bonuses.iter_mut().find(|(s, _)| *s == t) {
                    *v += 1.0;
                } else {
                    bonuses.push((t, 1.0));
                }
            }
            g.world.players[player].items.push(item);
            models::player::update_synergies(g, player);
        } else {
            g.world.players[player].items.push(item);
        }
    }
    g.world.players[player].money -= cost;
    if let Some(i) = g.state.players[player]
        .choices
        .iter()
        .position(|c| c.id == choice_id)
    {
        g.state.players[player].choices.remove(i);
    }
    if choice.kind == PlayerChoiceType::WAND {
        let p = &mut g.world.players[player];
        p.pending_wand_choice_ids = g.state.players[player]
            .choices
            .iter()
            .filter(|c| c.kind == PlayerChoiceType::WAND)
            .map(|c| c.id.clone())
            .collect();
        p.wand_choices = p.pending_wand_choice_ids.len();
    }
}

// port of game-room.ts:computeRoundDamage(opponentTeam, stageLevel, opponentPlayer) — game-side
// callers pass the fight index and team (the combat core inlines the classic formula in on_finish)
pub fn compute_round_damage(
    g: &mut Game,
    fight: usize,
    opponent_team: crate::core::pokemon_entity::Team,
    stage_level: f64,
    opponent_player: Option<Seat>,
) -> f64 {
    let base = (stage_level / 2.0).ceil();
    let mut damage = if g.state.game_mode == GameMode::DOUBLE_UP {
        base
    } else {
        let sim = &g.fights[fight].sim;
        base + sim
            .team_values(opponent_team)
            .into_iter()
            .filter(|id| !sim[*id].is_spawn && sim[*id].passive != Passive::INANIMATE)
            .count() as f64
    };
    if opponent_player.is_some_and(|p| g.world.players[p].atlas.has("magnezone")) {
        damage += 3.0;
    }
    damage
}

// port of game-room.ts:rankPlayers (+ sortPlayers)
pub fn rank_players(g: &mut Game) {
    if g.state.game_mode == GameMode::DOUBLE_UP {
        return rank_players_double_up(g);
    }
    let mut seats: Vec<_> = (0..g.seats())
        .filter(|&i| g.state.players[i].alive)
        .collect();
    seats.sort_by(|&a, &b| {
        let a = &g.world.players[a];
        let b = &g.world.players[b];
        b.life
            .total_cmp(&a.life)
            .then_with(|| b.level.total_cmp(&a.level))
    });
    for (i, seat) in seats.into_iter().enumerate() {
        g.state.players[seat].rank = (i + 1) as f64;
    }
}

// port of game-room.ts:rankPlayersDoubleUp
pub fn rank_players_double_up(g: &mut Game) {
    struct TeamRank {
        id: String,
        life: f64,
        level: f64,
        members: Vec<Seat>,
        alive: bool,
        elimination: f64,
    }
    let mut teams: Vec<TeamRank> = vec![];
    for (seat, gp) in g.state.players.iter().enumerate() {
        let p = &g.world.players[seat];
        let idx = teams
            .iter()
            .position(|t| t.id == gp.double_up_team_id)
            .unwrap_or_else(|| {
                teams.push(TeamRank {
                    id: gp.double_up_team_id.clone(),
                    life: f64::INFINITY,
                    level: 0.0,
                    members: vec![],
                    alive: false,
                    elimination: 999.0,
                });
                teams.len() - 1
            });
        let t = &mut teams[idx];
        t.elimination = crate::js::min(t.elimination, gp.double_up_elimination_round);
        t.life = crate::js::min(t.life, p.life);
        t.level += p.level;
        t.members.push(seat);
        t.alive |= gp.alive;
    }
    teams.sort_by(|a, b| {
        b.alive
            .cmp(&a.alive)
            .then_with(|| {
                if !a.alive && !b.alive {
                    b.elimination.total_cmp(&a.elimination)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| b.life.total_cmp(&a.life))
            .then_with(|| b.level.total_cmp(&a.level))
    });
    for (i, t) in teams.into_iter().enumerate() {
        for seat in t.members {
            g.state.players[seat].rank = (i + 1) as f64;
        }
    }
}

// port of game-room.ts:pickGift(gift, player)
pub fn pick_gift(g: &mut Game, gift: Gift, player: Seat) {
    let Some(partner) = g.seat_of(&g.world.players[player].double_up_partner_id) else {
        return;
    };
    if !g.state.players[partner].alive {
        return;
    }
    g.state.players[player].gifts_given.push(gift);
    models::player::spawn_wandering_pokemon(
        g,
        partner,
        models::player::WandererSpawn {
            pkm: Pkm::KECLEON_PURPLE,
            shiny: Some(false),
            kind: WandererType::DIALOG,
            behavior: WandererBehavior::SPECTATE,
            data: Some(gift.as_str().into()),
            delay: Some(3000.0),
        },
    );
    g.clock
        .set_timeout(10000.0, move |g| open_gift(g, gift, partner, player));
}

// port of GiftShop.ts:Gifts
pub fn is_gift(item: Item) -> bool {
    matches!(
        item,
        Item::BERRIES_GIFT
            | Item::SWEETS_GIFT
            | Item::DITTO_GIFT
            | Item::TICKET_BUNDLE
            | Item::HATCH_BUNDLE
            | Item::REGIONAL_TOUR
            | Item::BANQUET
            | Item::SMALL_EXP_GIFT
            | Item::GEMS_BUNDLE
            | Item::POTION
            | Item::FORAGE_BAG
            | Item::PRETTY_BOX
            | Item::COLLECTION_BOX
            | Item::LARGE_EXP_GIFT
            | Item::UNCOMMON_GIFT
            | Item::RARE_GIFT
            | Item::COMMON_GIFT
            | Item::EPIC_GIFT
            | Item::ULTRA_GIFT
            | Item::UNIQUE_GIFT
            | Item::LEGENDARY_GIFT
            | Item::STAR_GIFT
            | Item::TOOLBOX
            | Item::DELUXE_BOX
    )
}
