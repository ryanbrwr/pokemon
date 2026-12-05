//! port of game-commands.ts: OnUpdateCommand, OnUpdatePhaseCommand and the phase machine
//! (initialize/stop Picking/Fighting/Town phases, income, death, end game, between-stage updates,
//! wanderers, baby eggs) + the exported `onPokemonChangePosition`.

use crate::core::pokemon_entity::Team;
use crate::enums::*;
use crate::game::commands::Command;
use crate::game::enums::*;
use crate::game::evolution::manager::{self, EvolveArgs};
use crate::game::models::player::{self as model, WandererSpawn};
use crate::game::{Game, Seat, lockstep, mini_game};
use crate::game::{data::game_data, fight, matchmaking, models, pokemon, pve, room, shop, utils};
use crate::js;
use crate::models::pokemon::Pid;
use crate::utils::random::{pick_n_random_in, random_between};

// port of game-commands.ts:OnUpdateCommand.execute
pub fn on_update(g: &mut Game, delta_time: f64) -> Vec<Command> {
    if delta_time != 0.0 {
        g.state.time -= delta_time;
        if js::round(g.state.time / 1000.0) != g.state.round_time {
            g.state.round_time = js::round(g.state.time / 1000.0);
        }
        if g.state.time < 0.0 {
            g.state.update_phase_needed = true;
        } else if g.state.phase == GamePhaseState::FIGHT {
            let every_simulation_finished = lockstep::update_fights(g, delta_time);
            if g.state.game_mode == GameMode::DOUBLE_UP {
                check_double_up_reinforcements(g);
            }
            if every_simulation_finished && !g.state.update_phase_needed {
                // wait for 3 seconds victory anim before moving to next stage
                g.state.time = 3000.0;
                g.state.update_phase_needed = true;
            }
        } else if g.state.phase == GamePhaseState::TOWN {
            mini_game::update(g, delta_time);
        }
        if g.state.update_phase_needed && g.state.time < 0.0 {
            return vec![Command::UpdatePhase];
        }
    }
    vec![]
}

// port of game-commands.ts:OnUpdateCommand.checkDoubleUpReinforcements
pub fn check_double_up_reinforcements(g: &mut Game) {
    let now = 1_800_000_000_000.0 + g.clock.current_time;
    for idx in 0..g.fights.len() {
        let f = &g.fights[idx];
        let sim = &f.sim;
        if !sim.finished
            || sim.reinforcements_sent
            || now - sim.finished_at < 3000.0
            || sim.winner_id.is_empty()
            || (f.ghost && sim.winner_id == sim.red_player_id)
        {
            continue;
        }
        let winner = if sim.winner_id == sim.blue_player_id {
            Some(f.blue)
        } else {
            f.red
        };
        let Some(partner) =
            winner.and_then(|w| g.seat_of(&g.world.players[w].double_up_partner_id))
        else {
            continue;
        };
        if !g.state.players[partner].alive {
            continue;
        }
        let Some(target) = fight::fight_of(g, partner) else {
            continue;
        };
        if g.fights[target].sim.finished || !g.fights[target].sim.started {
            continue;
        }
        g.fights[idx].sim.reinforcements_sent = true;
        send_reinforcements(g, idx, target);
    }
}

// port of game-commands.ts:OnUpdateCommand.sendReinforcements
pub fn send_reinforcements(g: &mut Game, source: usize, target: usize) {
    let src = &g.fights[source];
    let winner_team = if src.sim.winner_id == src.sim.blue_player_id {
        Team::BLUE_TEAM
    } else {
        Team::RED_TEAM
    };
    let winner = if winner_team == Team::BLUE_TEAM {
        Some(src.blue)
    } else {
        src.red
    };
    let Some(winner) = winner else {
        return;
    };
    let Some(partner) = g.seat_of(&g.world.players[winner].double_up_partner_id) else {
        return;
    };
    let target_team = if g.fights[target].blue == partner {
        Team::BLUE_TEAM
    } else if g.fights[target].red == Some(partner) {
        Team::RED_TEAM
    } else {
        return;
    };
    let survivors: Vec<_> = src
        .sim
        .team_values(winner_team)
        .into_iter()
        .filter(|e| src.sim[*e].hp > 0.0)
        .collect();
    if survivors.is_empty() || target == source {
        return;
    }
    let curses: Vec<_> = [
        EffectEnum::CURSE_OF_VULNERABILITY,
        EffectEnum::CURSE_OF_WEAKNESS,
        EffectEnum::CURSE_OF_TORMENT,
        EffectEnum::CURSE_OF_FATE,
    ]
    .into_iter()
    .filter(|c| survivors.iter().any(|e| src.sim[*e].effects.has(*c)))
    .collect();
    for eid in survivors {
        let pid = g.fights[source].sim[eid].ref_to_board_pokemon;
        let new = lockstep::with_fight(g, target, |sim| {
            let (x, y) = sim.get_first_free_cell(target_team)?;
            Some(sim.add_pokemon(pid, x, y, target_team, true, true))
        });
        let Some(new) = new else {
            break;
        };
        let (src, dst) = if source < target {
            let (a, b) = g.fights.split_at_mut(target);
            (&a[source], &mut b[0])
        } else {
            let (a, b) = g.fights.split_at_mut(source);
            (&b[0], &mut a[target])
        };
        let before = &src.sim[eid];
        let after = &mut dst.sim[new];
        after.source_player = Some(winner);
        after.items = before.items.clone();
        after.status.light = before.status.light;
        after.status.resurrection = before.status.resurrection;
        after.status.safeguard = before.status.safeguard;
        after.status.safeguard_cooldown = before.status.safeguard_cooldown;
        after.status.tree = before.status.tree;
        after.status.grass_field = before.status.grass_field;
        after.status.fairy_field = before.status.fairy_field;
        after.status.psychic_field = before.status.psychic_field;
        after.status.electric_field = before.status.electric_field;
        after.atk = before.atk;
        after.def = before.def;
        after.spe_def = before.spe_def;
        after.ap = before.ap;
        after.speed = before.speed;
        after.crit_chance = before.crit_chance;
        after.crit_power = before.crit_power;
        after.range = before.range;
        after.luck = before.luck;
        after.dodge = before.dodge;
        after.shield = before.shield;
        after.max_hp = before.max_hp;
        after.hp = js::min(before.hp, after.max_hp);
        after.pp = 0.0;
        after.count.muscle_band_count = before.count.muscle_band_count;
        after.count.mach_ribbon_count = before.count.mach_ribbon_count;
        after.count.upgrade_count = before.count.upgrade_count;
        after.count.soul_dew_count = before.count.soul_dew_count;
        after.count.sound_cry_count = before.count.sound_cry_count;
        after.effects = before.effects.clone();
        after.effects_set = before.effects_set.clone();
    }
    let opponent = if target_team == Team::BLUE_TEAM {
        Team::RED_TEAM
    } else {
        Team::BLUE_TEAM
    };
    lockstep::with_fight(g, target, |sim| {
        for curse in curses {
            sim.apply_curse(curse, opponent);
        }
    });
}

// port of game-commands.ts:OnUpdatePhaseCommand.execute
pub fn on_update_phase(g: &mut Game) {
    g.state.update_phase_needed = false;
    if g.state.phase_unset {
        initialize_town_phase(g);
    } else if g.state.phase == GamePhaseState::TOWN {
        stop_town_phase(g);
        // magikarp is round 1: bump 0 -> 1 to avoid a PVP round 1
        if g.state.stage_level == 0.0 {
            g.state.stage_level = 1.0;
            g.world.rng.set_policy_phase(g.state.stage_level, g.state.phase as i32);
        }
        initialize_picking_phase(g);
    } else if g.state.phase == GamePhaseState::PICK {
        stop_picking_phase(g);
        check_for_lazy_team(g);
        initialize_fighting_phase(g);
    } else if g.state.phase == GamePhaseState::FIGHT {
        stop_fighting_phase(g);
        let stage = g.state.stage_level;
        let d = crate::game::data::game_data();
        if (d.item_carousel_stages.contains(&stage) || d.portal_carousel_stages.contains(&stage))
            && !g.state.game_finished
        {
            initialize_town_phase(g);
        } else {
            initialize_picking_phase(g);
        }
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.computeAchievements
pub fn compute_achievements(g: &mut Game) {
    for seat in 0..g.seats() {
        models::titles::update_player_titles_after_fight(g, seat);
        model::update_game_stats(g, seat);
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.checkEndGame
pub fn check_end_game(g: &mut Game) -> bool {
    if g.state.game_mode == GameMode::DOUBLE_UP {
        return check_end_game_double_up(g);
    }
    let alive = room::get_number_of_players_alive(g);
    if finish_if(g, alive <= 1) {
        return true;
    }
    if alive <= 2 {
        for seat in 0..g.seats() {
            if g.state.players[seat].alive
                && g.world.players[seat].items.contains(&Item::MISSION_ORDER_BLACK)
            {
                model::complete_mission_order(g, seat, Item::MISSION_ORDER_BLACK);
            }
        }
    }
    false
}

// port of game-commands.ts:OnUpdatePhaseCommand.checkEndGameDoubleUp
pub fn check_end_game_double_up(g: &mut Game) -> bool {
    let teams: std::collections::HashSet<_> = g
        .state
        .players
        .iter()
        .filter(|p| p.alive)
        .map(|p| &p.double_up_team_id)
        .collect();
    finish_if(g, teams.len() <= 1)
}

// port of game-commands.ts:OnUpdatePhaseCommand.computeIncome
pub fn compute_income(g: &mut Game, is_pve: bool, special_game_rule: Option<SpecialGameRule>) {
    for seat in 0..g.seats() {
        if !g.state.players[seat].alive || g.world.players[seat].is_bot {
            continue;
        }
        let p = &mut g.world.players[seat];
        let count = |item| p.items.iter().filter(|it| **it == item).count() as f64;
        let held = p
            .board
            .keys()
            .iter()
            .filter(|pid| {
                g.world.pokemons[pid.0 as usize]
                    .items
                    .has(Item::AMULET_COIN)
            })
            .count() as f64;
        let coins = count(Item::GIMMIGHOUL_COIN);
        let amulets = count(Item::AMULET_COIN) + held;
        p.max_interest = 5.0 + coins - amulets;
        let mut income = 0.0;
        if special_game_rule != Some(SpecialGameRule::BLOOD_MONEY) {
            g.state.players[seat].interest = js::at_most(p.max_interest, (p.money / 10.0).floor());
            income += g.state.players[seat].interest;
            if g.state.players[seat].interest > 0.0 {
                p.total_interests_earned += g.state.players[seat].interest;
            }
        }
        if !is_pve {
            income += js::at_most(5.0, p.streak);
        }
        income += 5.0;
        model::add_money(g, seat, income, true);
        model::add_experience(g, seat, 2.0);
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.checkDeath
pub fn check_death(g: &mut Game) {
    let mut dead = false;
    for seat in 0..g.seats() {
        if g.world.players[seat].life > 0.0 || !g.state.players[seat].alive {
            continue;
        }
        if !g.world.players[seat].is_bot {
            for pkm in g.state.players[seat].shop.clone() {
                shop::release_pokemon(g, pkm, seat);
            }
            for pid in g.world.players[seat].board.keys() {
                shop::release_pokemon(g, g.world.pokemons[pid.0 as usize].name, seat);
            }
        }
        let gp = &mut g.state.players[seat];
        gp.alive = false;
        gp.double_up_elimination_round = g.state.stage_level;
        gp.spectated_player_id = g.world.players[seat].id.clone();
        dead = true;
    }
    if dead && g.state.game_mode == GameMode::DOUBLE_UP {
        room::rank_players(g);
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.initializePickingPhase
pub fn initialize_picking_phase(g: &mut Game) {
    let stage = g.state.stage_level;
    g.world.room.stage_level = stage;
    g.state.phase = GamePhaseState::PICK;
    g.state.phase_unset = false;
    g.world.rng.set_policy_phase(g.state.stage_level, g.state.phase as i32);
    let data = game_data();
    g.state.time = data.stage_duration(stage) * 1000.0;
    if [2.0, 4.0].contains(&stage)
        && g.state.special_game_rule == Some(SpecialGameRule::TECHNOLOGIC)
    {
        for seat in 0..g.seats() {
            let pool: Vec<_> = TOOLS
                .iter()
                .copied()
                .filter(|it| !g.world.players[seat].artificial_items.contains(it))
                .collect();
            let items = pick_n_random_in(&mut g.world.rng, &pool, 3);
            give_choice(g, seat, PlayerChoiceType::ITEM, items, vec![], vec![]);
        }
    }
    if let Some(tier) = data
        .additional_picks_stages
        .iter()
        .position(|s| *s == stage)
    {
        let mut remaining: usize = 8;
        let pop = |g: &mut Game| match tier {
            0 => g.room.additional_uncommon_pool.pop(),
            1 => g.room.additional_rare_pool.pop(),
            _ => g.room.additional_epic_pool.pop(),
        };
        for seat in 0..g.seats() {
            if g.world.players[seat].is_bot {
                continue;
            }
            let items: Vec<_> = pick_n_random_in(&mut g.world.rng, &ITEM_COMPONENTS_NO_SCARF, 3)
                .into_iter()
                .map(|item| {
                    if item == Item::FOSSIL_STONE {
                        g.world.pick_random_in(&FOSSIL_STONES).unwrap_or(item)
                    } else {
                        item
                    }
                })
                .collect();
            let mut mons = vec![];
            let map = if g.world.players[seat].map == "town" {
                "AmpPlains".to_owned()
            } else {
                g.world.players[seat].map.clone()
            };
            for _ in 0..3 {
                if let Some(base) = pop(g) {
                    let mut options = vec![];
                    for variant in data
                        .pkm_regional_variants
                        .get(base.as_str())
                        .into_iter()
                        .flatten()
                        .filter_map(|v| Pkm::parse(v))
                    {
                        g.next_uuid(); // new PokemonClasses[pkm](pkm) for the predicate
                        if pokemon::regions::is_in_region(g, variant, &map) {
                            options.push(variant);
                        }
                    }
                    let pkm = if options.is_empty() {
                        base
                    } else {
                        g.world.pick_random_in(&options).unwrap_or(base)
                    };
                    mons.push(PkmProposition::Pkm(pkm));
                }
            }
            give_choice(g, seat, PlayerChoiceType::ADD_PICK, items, mons, vec![]);
            remaining = remaining.saturating_sub(1);
        }
        for _ in 0..remaining {
            if let Some(pkm) = pop(g) {
                shop::add_additional_pokemon(g, &PkmProposition::Pkm(pkm));
            }
        }
        for seat in 0..g.seats() {
            model::update_regional_pool(g, seat, false);
        }
    }
    if g.state.game_mode == GameMode::DOUBLE_UP
        && data
            .config("GiftShopStages")
            .and_then(|s| s.as_array())
            .is_some_and(|s| s.iter().any(|v| v.as_f64() == Some(stage)))
    {
        assign_gifts(g);
    }
    for seat in 0..g.seats() {
        update_player_between_stages(g, seat);
    }
    spawn_wandering_pokemons(g);
    if let Some(stage) = pve::pve_stage(g, stage) {
        g.state.shiny_encounter = (g.state.special_game_rule == Some(SpecialGameRule::SHINY_HUNTER)
                && stage.shiny_chance.is_some())
            || g.world.chance(stage.shiny_chance.unwrap_or(0.0), None);
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.updatePlayerBetweenStages
pub fn update_player_between_stages(g: &mut Game, player: Seat) {
    let stage = g.state.stage_level as usize;
    let life = g.world.players[player].life;
    let lives = &mut g.world.players[player].life_by_stage;
    if lives.len() <= stage {
        lives.resize(stage + 1, None);
    }
    lives[stage] = Some(life);
    let board = g.world.players[player].board.keys();
    if g.world.players[player].life <= 40.0
        && g.world.players[player].items.contains(&Item::TREASURE_BOX)
    {
        let items = &mut g.world.players[player].items;
        if let Some(at) = items.iter().position(|i| *i == Item::TREASURE_BOX) {
            items.remove(at);
        }
        let reward = g.state.treasure_box_reward_given.clone();
        crate::game::atlas::open_treasure_chest(g, player, &reward);
    }
    let p = &mut g.world.players[player];
    for (old, new) in [
        (Item::SIRUPY_APPLE, Item::LEFTOVERS),
        (Item::SWEET_APPLE, Item::SIRUPY_APPLE),
        (Item::TART_APPLE, Item::SWEET_APPLE),
    ] {
        while let Some(i) = p.items.iter().position(|item| *item == old) {
            p.items.remove(i);
            p.items.push(new);
        }
    }
    if g.state.special_game_rule == Some(SpecialGameRule::FIRST_PARTNER)
        && g.state.stage_level > 1.0
        && g.state.stage_level < 10.0
    {
        if let Some(first) = g.state.players[player].first_partner {
            room::spawn_on_bench(g, player, first, SpawnAnim::SPAWN);
        }
    }
    if g.state.special_game_rule == Some(SpecialGameRule::GO_BIG_OR_GO_HOME) {
        for &pid in &board {
            g.world.pokemons[pid.0 as usize].add_max_hp(5.0);
        }
    }
    let returning: Vec<_> = g.state.players[player]
        .pokemons_training_in_dojo
        .iter()
        .filter(|t| t.return_stage <= g.state.stage_level)
        .cloned()
        .collect();
    for entry in returning {
        let original = entry.pokemon;
        let Some(sub) = g.world.players[player].board.keys().into_iter().find(|id| {
            g.world[*id].name == Pkm::SUBSTITUTE && g.world[*id].id == g.world[original].id
        }) else {
            continue;
        };
        let pid = if g.world[original].name == Pkm::PIKACHU {
            pokemon::factory::transform_pokemon(g, player, original, Pkm::PIKACHU_LIBRE)
        } else {
            original
        };
        let (x, y, items) = (
            g.world[sub].position_x,
            g.world[sub].position_y,
            g.world[sub].items.values(),
        );
        let p = &mut g.world[pid];
        let hp = js::by_stars(&[50.0, 100.0, 150.0], entry.ticket_level, 0.0);
        p.hp += hp;
        p.max_hp += hp;
        p.atk += js::by_stars(&[5.0, 10.0, 15.0], entry.ticket_level, 0.0);
        p.ap += js::by_stars(&[15.0, 30.0, 45.0], entry.ticket_level, 0.0);
        p.position_x = x;
        p.position_y = y;
        p.items.clear();
        g.world.players[player].board.delete(sub);
        g.world.players[player].board.set(pid, ());
        pokemon::add_items(g, pid, &items, player);
        g.world[sub].items.clear();
        room::check_evolutions_after_pokemon_acquired(g, player);
        if let Some(i) = g.state.players[player]
            .pokemons_training_in_dojo
            .iter()
            .position(|t| t.pokemon == original)
        {
            g.state.players[player].pokemons_training_in_dojo.remove(i);
            if i < g.world.players[player].dojo_pokemons.len() {
                g.world.players[player].dojo_pokemons.remove(i);
            }
        }
    }
    for tier in models::synergies::get_active_synergy_tiers(g, player) {
        pokemon::effects::on_synergy_stage_start(g, player, tier);
    }
    for pid in board {
        pokemon::effects::on_stage_start(g, player, pid);
        if g.world[pid].evolution_rule == "stack" {
            manager::try_evolve(g, pid, player, EvolveArgs::of(manager::EvolutionType::STACK));
        }
        if g.world[pid].evolution_rule == "state" {
            manager::try_evolve(
                g,
                pid,
                player,
                EvolveArgs { has_state: true, ..EvolveArgs::of(manager::EvolutionType::STATE) },
            );
        }
    }
    let n = g.world.players[player].items.len();
    for i in 0..n {
        if let Some(item) = g.world.players[player].items.get(i).copied() {
            pokemon::effects::on_inventory_stage_start(g, player, item);
        }
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.checkForLazyTeam
pub fn check_for_lazy_team(g: &mut Game) {
    for seat in 0..g.seats() {
        if g.world.players[seat].is_bot {
            continue;
        }
        let size = room::get_team_size(g, seat);
        let max = utils::max_team_size(g.world.players[seat].level, g.state.special_game_rule);
        if size >= max {
            continue;
        }
        for _ in 0..(max - size).ceil() as usize {
            let benched = g.world.players[seat]
                .board
                .keys()
                .into_iter()
                .filter(|pid| g.world[*pid].position_y == 0 && pokemon::can_be_placed(g, *pid))
                .min_by_key(|pid| g.world[*pid].position_x);
            if let Some(pid) = benched {
                let pk = &g.world[pid];
                let range = if pokemon::has_synergy(g, pid, Synergy::DARK) && g.world[pid].range == 1.0 {
                    3.0
                } else {
                    pk.range
                };
                if let Some((x, y)) =
                    utils::get_first_available_position_on_board_range(g, seat, range)
                {
                    let (old_x, old_y) = (pk.position_x, pk.position_y);
                    g.world[pid].position_x = x;
                    g.world[pid].position_y = y;
                    on_pokemon_change_position_from(g, seat, pid, old_x, old_y, x, y, false);
                }
            }
        }
        model::update_synergies(g, seat);
        g.state.players[seat].board_size = room::get_team_size(g, seat);
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.stopPickingPhase
pub fn stop_picking_phase(g: &mut Game) {
    for seat in 0..g.seats() {
        let choices = g.state.players[seat].choices.clone();
        for choice in choices.into_iter().filter(|c| {
            matches!(
                c.kind,
                PlayerChoiceType::ADD_PICK
                    | PlayerChoiceType::ITEM
                    | PlayerChoiceType::STARTER
                    | PlayerChoiceType::UNIQUE
                    | PlayerChoiceType::LEGENDARY
            )
        }) {
            // choice.pokemons is always an ArraySchema, including the empty array on item choices.
            let max = if !choice.pokemons.is_empty() {
                choice.pokemons.len() as f64 - 1.0
            } else {
                choice.items.len() as f64 - 1.0
            };
            let idx = random_between(&mut g.world.rng, 0.0, max) as usize;
            room::pick_choice(g, seat, &choice.id, idx, false);
        }
        for pid in g.world.players[seat].board.keys() {
            if let Some(cook) = g.state.cooks.remove(&pid) {
                g.clock.clear(cook.cooking_process);
            }
        }
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.stopFightingPhase
pub fn stop_fighting_phase(g: &mut Game) {
    let is_pve = pve::pve_stage(g, g.state.stage_level).is_some();
    for i in 0..g.fights.len() {
        if !g.fights[i].sim.finished {
            fight::finish(g, i);
        }
    }
    if g.state.game_mode == GameMode::DOUBLE_UP {
        apply_double_up_round_damage(g);
        sync_team_life(g);
        room::rank_players(g);
        for p in &mut g.state.players {
            if p.alive && p.trade_cooldown > 0.0 {
                p.trade_cooldown -= 1.0;
            }
        }
    }
    for i in 0..g.fights.len() {
        fight::stop(g, i);
    }
    compute_achievements(g);
    check_death(g);
    if check_end_game(g) {
        return;
    }
    g.state.stage_level += 1.0;
    g.world.rng.set_policy_phase(g.state.stage_level, g.state.phase as i32);
    g.world.room.stage_level = g.state.stage_level;
    compute_income(g, is_pve, g.state.special_game_rule);
    for seat in 0..g.seats() {
        let catchables: Vec<_> = g.state.players[seat]
            .wanderers
            .iter()
            .filter(|w| w.kind == WandererType::CATCHABLE)
            .map(|w| w.pkm)
            .collect();
        for pkm in catchables {
            shop::release_pokemon(g, pkm, seat);
        }
        let gp = &mut g.state.players[seat];
        gp.wanderers.clear();
        if !gp.alive {
            continue;
        }
        let p = &mut g.world.players[seat];
        if p.is_bot {
            p.level = js::at_most(9.0, js::round(g.state.stage_level / 2.0));
        }
        if is_pve && p.history.last().is_some_and(|h| h.result == "WIN") {
            while let Some(reward) = gp.pve_rewards.pop() {
                p.items.push(reward);
            }
            if !gp.pve_rewards_propositions.is_empty() {
                let items = std::mem::take(&mut gp.pve_rewards_propositions);
                give_choice(g, seat, PlayerChoiceType::ITEM, items, vec![], vec![]);
            }
        }
        let stage = g.state.stage_level;
        let atlas = &mut g.world.players[seat].atlas;
        if stage > crate::game::atlas::STAGE_ATLAS_UNLOCKED
            && !is_pve
            && !(g.state.town_encounter == Some(Pkm::DUSKNOIR) && stage <= 24.0)
        {
            atlas.emera += 1.0;
        }
        if atlas.has("grovyle") && atlas.grovyle_reward_stage == Some(stage) {
            atlas.emera += 2.0;
        }
        spawn_baby_eggs(g, seat, is_pve);
        let mut slot = 0;
        while slot < g.world.players[seat].board.slot_count() {
            if let Some((pid, _)) = g.world.players[seat].board.slot(slot) {
                if g.world[pid].evolution_rule == "hatch" {
                    manager::update_hatch(g, pid, seat);
                }
                let pk = &mut g.world[pid];
                if pk.action == "Training" {
                    let attack = crate::data::effect_cfg("COACHING", "trainingAttack");
                    let percent = crate::data::effect_cfg("COACHING", "trainingMaxHpPercent");
                    pk.add_attack(attack);
                    pk.add_max_hp((percent / 100.0 * crate::data::get_pokemon_data(pk.name).hp).ceil());
                    pk.action = "Idle".into();
                    if pk.atk >= crate::data::data().units.get(&pk.name).map_or(1.0, |u| u.atk) + 40.0 {
                        model::insert_string(&mut g.world.players[seat].titles, "BODYBUILDER");
                    }
                }
            }
            slot += 1;
        }
        model::update_synergies(g, seat);
        if !g.world.players[seat].is_bot {
            if !g.state.players[seat].shop_locked {
                if g.state.players[seat]
                    .shop
                    .iter()
                    .all(|p| UNOWNS.contains(p))
                {
                    g.world.players[seat].shop_free_rolls -= 1.0;
                }
                shop::assign_shop(g, seat, false);
            } else {
                shop::refill_shop(g, seat, None);
                g.state.players[seat].shop_locked = false;
                g.state.players[seat].unown_reminiscences = 0.0;
            }
        }
    }
    crate::game::side::bots::update_bots(g);
}

// port of game-commands.ts:OnUpdatePhaseCommand.applyDoubleUpRoundDamage
pub fn apply_double_up_round_damage(g: &mut Game) {
    for idx in 0..g.fights.len() {
        let f = &g.fights[idx];
        let Some(red) = f.red else {
            continue;
        };
        if f.ghost {
            continue;
        }
        let (loser, winner, team) = if f.sim.winner_id == g.world.players[red].id {
            (f.blue, red, Team::RED_TEAM)
        } else if f.sim.winner_id == g.world.players[f.blue].id {
            (red, f.blue, Team::BLUE_TEAM)
        } else {
            continue;
        };
        if g.state.players[loser].alive {
            let amount = room::compute_round_damage(g, idx, team, g.state.stage_level, Some(winner));
            g.world.players[loser].life -= amount;
        }
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.syncTeamLife
pub fn sync_team_life(g: &mut Game) {
    let mut minima = std::collections::HashMap::<String, f64>::new();
    for (i, gp) in g.state.players.iter().enumerate() {
        if gp.alive && !gp.double_up_team_id.is_empty() {
            minima
                .entry(gp.double_up_team_id.clone())
                .and_modify(|m| *m = js::min(*m, g.world.players[i].life))
                .or_insert(g.world.players[i].life);
        }
    }
    for (i, gp) in g.state.players.iter().enumerate() {
        if gp.alive {
            if let Some(m) = minima.get(&gp.double_up_team_id) {
                g.world.players[i].life = *m;
            }
        }
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.stopTownPhase
pub fn stop_town_phase(g: &mut Game) {
    mini_game::stop(g);
    for seat in 0..g.seats() {
        g.state.players[seat].wanderers.clear();
        if g.state.stage_level == crate::game::atlas::STAGE_ATLAS_UNLOCKED {
            g.world.players[seat].atlas.emera += 1.0;
        }
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.initializeTownPhase
pub fn initialize_town_phase(g: &mut Game) {
    g.state.phase = GamePhaseState::TOWN;
    g.state.phase_unset = false;
    g.world.rng.set_policy_phase(g.state.stage_level, g.state.phase as i32);
    mini_game::initialize(g);
    let d = game_data();
    let mut duration = if d.portal_carousel_stages.contains(&g.state.stage_level) {
        23000.0
    } else {
        16000.0
    };
    if !d.portal_carousel_stages.contains(&g.state.stage_level)
        && d.item_carousel_stages.first() != Some(&g.state.stage_level)
    {
        duration += room::get_number_of_players_alive(g) as f64 * 2000.0;
    }
    if g.state.town_encounter.is_some() {
        duration += 5000.0;
    }
    g.state.time = duration;
    for seat in 0..g.seats() {
        if !g.state.players[seat].alive {
            continue;
        }
        let p = &mut g.world.players[seat];
        p.items.retain(|it| {
            if let Some(price) = d
                .config("ItemSellPricesAtTown")
                .and_then(|v| v[it.as_str()].as_f64())
            {
                p.money += price;
                false
            } else {
                true
            }
        });
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.initializeFightingPhase
// (uses fight::create_fight / fight::pve_pseudo_player / matchmaking::select_matchups /
// pve::make_pve_board; PvP `simulation.start()` is a 2500 ms game-clock timer)
pub fn initialize_fighting_phase(g: &mut Game) {
    g.fights.clear();
    fight::clear_pve_pseudo_players(g);
    g.state.phase = GamePhaseState::FIGHT;
    g.state.phase_unset = false;
    g.world.rng.set_policy_phase(g.state.stage_level, g.state.phase as i32);
    g.state.time = crate::models::status::FIGHTING_PHASE_DURATION;
    g.state.round_time = js::round(g.state.time / 1000.0);
    g.world.room.stage_level = g.state.stage_level;
    for seat in 0..g.seats() {
        if g.state.players[seat].alive {
            model::register_played_pokemons(g, seat);
        }
    }
    if let Some(stage) = pve::pve_stage(g, g.state.stage_level) {
        for seat in 0..g.seats() {
            if !g.state.players[seat].alive {
                continue;
            }
            let p = &mut g.world.players[seat];
            p.opponent_id = "pve".to_owned();
            p.opponent_name = stage.name.clone();
            let index = stage
                .avatar
                .and_then(|name| game_data().pkm_index.get(name.as_str()))
                .map(String::as_str)
                .unwrap_or("0129");
            p.opponent_avatar = models::customs::get_avatar_string(
                index,
                g.state.shiny_encounter,
                stage.emotion.as_deref().unwrap_or("Normal"),
            );
            g.state.players[seat].opponent_title = "WILD".into();
            p.team = Team::BLUE_TEAM as i32 as f64;
            g.state.players[seat].pve_rewards =
                pve::get_rewards(g, g.state.stage_level, seat, g.state.shiny_encounter);
            g.state.players[seat].pve_rewards_propositions = pve::get_rewards_propositions(
                g,
                g.state.stage_level,
                seat,
                g.state.shiny_encounter,
            );
            let marowak = g.state.town_encounter == Some(Pkm::MAROWAK)
                || g.world.players[seat].atlas.has("marowak");
            let board = pve::make_pve_board(g, &stage, g.state.shiny_encounter, marowak);
            let opponent = fight::pve_pseudo_player(g, &board);
            let weather = crate::utils::weather::get_weather(&g.world, seat, None, opponent, false);
            let id = g.next_uuid();
            let idx = fight::create_fight(g, id.clone(), seat, None, opponent, weather, false);
            g.world.players[seat].simulation_id = id;
            fight::start(g, idx);
        }
    } else {
        let matchups = if g.state.game_mode == GameMode::DOUBLE_UP {
            matchmaking::select_double_up_matchups(g)
        } else {
            matchmaking::select_matchups(g)
        };
        g.state.simulation_paused = true;
        for m in matchups {
            let (blue, red) = (m.blue_player, m.red_player);
            let weather =
                crate::utils::weather::get_weather(&g.world, blue, Some(red), red, m.ghost);
            let id = g.next_uuid();
            set_opponent(g, blue, red, &id, Team::BLUE_TEAM, m.ghost);
            if !m.ghost {
                set_opponent(g, red, blue, &id, Team::RED_TEAM, false);
            }
            fight::create_fight(g, id.clone(), blue, Some(red), red, weather, m.ghost);
            g.clock.set_timeout(2500.0, move |g| {
                g.state.simulation_paused = false;
                if let Some(idx) = g.fights.iter().position(|f| f.id == id) {
                    fight::start(g, idx);
                }
            });
        }
    }
    if g.state.special_game_rule == Some(SpecialGameRule::UNOWN_SPELL) {
        schedule_unown_spells(g);
    }
}

// port of game-commands.ts:OnUpdatePhaseCommand.spawnWanderingPokemons
pub fn spawn_wandering_pokemons(g: &mut Game) {
    // SelfPlayRoom has no connected clients. The upstream client lookup returns before all draws.
}

// port of game-commands.ts:OnUpdatePhaseCommand.spawnBabyEggs
pub fn spawn_baby_eggs(g: &mut Game, player: Seat, is_pve: bool) {
    let p = &g.world.players[player];
    let hatcher = p.effects.has(EffectEnum::HATCHER);
    let breeder = p.effects.has(EffectEnum::BREEDER);
    let golden = p.effects.has(EffectEnum::GOLDEN_EGGS);
    let lost = p.history.last().is_some_and(|h| h.result == "DEFEAT");
    let mut eggs = 0;
    let mut gold = false;
    if lost && (hatcher || breeder || golden) {
        let egg_chance = crate::data::cfg("effects", "EffectConfigs", &["HATCHER", "eggChance", "value"]) / 100.0;
        let golden_chance =
            crate::data::cfg("effects", "EffectConfigs", &["GOLDEN_EGGS", "goldenEggChance", "value"]) / 100.0;
        let stacked = g.state.players[player].egg_chance;
        let stacked_gold = g.state.players[player].golden_egg_chance;
        let babies: Vec<_> = p
            .board
            .keys()
            .into_iter()
            .filter(|id| g.world[*id].position_y != 0 && pokemon::has_synergy(g, *id, Synergy::BABY))
            .map(|id| g.world[id].luck)
            .collect();
        let gp = &mut g.state.players[player];
        for luck in babies {
            if golden && crate::utils::random::chance(&mut g.world.rng, golden_chance, Some(luck), 1.0) {
                eggs += 1;
                gold = true;
            } else if crate::utils::random::chance(&mut g.world.rng, egg_chance, Some(luck), 1.0) {
                eggs += 1;
            }
            if golden && !gold {
                gp.golden_egg_chance += js::at_most(0.1, js::pow(golden_chance, 1.0 - luck / 200.0));
            } else if hatcher && eggs == 0 {
                gp.egg_chance += js::at_most(0.2, js::pow(egg_chance, 1.0 - luck / 100.0));
            }
        }
        if eggs == 0 && (breeder || golden || g.world.chance(stacked, None)) {
            eggs = 1;
        }
        if !gold && golden && g.world.chance(stacked_gold, None) {
            gold = true;
        }
    } else if !is_pve {
        g.state.players[player].egg_chance = 0.0;
        g.state.players[player].golden_egg_chance = 0.0;
    }
    if g.state.special_game_rule == Some(SpecialGameRule::OMELETTE_COOK)
        && [2.0, 3.0, 4.0].contains(&g.state.stage_level)
    {
        eggs = 1;
    }
    for i in 0..eggs {
        if utils::get_free_space_on_bench(g, player) == 0.0 {
            continue;
        }
        let shiny = gold && i == 0;
        crate::game::side::eggs::give_random_egg(g, player, shiny);
        if hatcher {
            g.state.players[player].egg_chance = 0.0;
        }
        if golden && shiny {
            g.state.players[player].golden_egg_chance = 0.0;
        }
    }
}

// port of game-commands.ts:onPokemonChangePosition({ pokemon, player, x, y, room })
pub fn on_pokemon_change_position(g: &mut Game, player: Seat, pokemon: Pid, x: i32, y: i32) {
    let old = (g.world[pokemon].position_x, g.world[pokemon].position_y);
    g.world[pokemon].position_x = x;
    g.world[pokemon].position_y = y;
    on_pokemon_change_position_from(g, player, pokemon, old.0, old.1, x, y, false);
}

// port of game-commands.ts:checkEndGame (common completion branch)
fn finish_if(g: &mut Game, finished: bool) -> bool {
    if finished {
        g.state.game_finished = true;
        g.clock.set_timeout(30000.0, |_| {});
    }
    finished
}

// port of game-commands.ts:initializePickingPhase (new PlayerChoice)
fn give_choice(
    g: &mut Game,
    seat: Seat,
    kind: PlayerChoiceType,
    items: Vec<Item>,
    pokemons: Vec<PkmProposition>,
    costs: Vec<f64>,
) {
    let choice = models::schema::new_player_choice(g, kind, items, pokemons, costs);
    g.state.players[seat].choices.push(choice);
}

// port of game-commands.ts:initializePickingPhase (gift shop)
fn assign_gifts(g: &mut Game) {
    let mut givers = vec![];
    for seat in 0..g.seats() {
        let p = &g.world.players[seat];
        let Some(partner) = g.seat_of(&p.double_up_partner_id) else {
            continue;
        };
        let a = g.state.players[seat].gifts_given.len();
        let b = g.state.players[partner].gifts_given.len();
        if a < b {
            givers.push(seat);
        }
        if a <= b
            && (p.life > g.world.players[partner].life
                || (p.life == g.world.players[partner].life && p.id < p.double_up_partner_id))
        {
            givers.push(seat);
        }
    }
    for seat in givers {
        let mut items = vec![];
        let stage = g.state.stage_level;
        for (tier, gated) in [
            (&GIFTS_TIER1[..], Item::EMERA),
            (&GIFTS_TIER2[..], Item::GOLDEN_EMERA),
            (&GIFTS_TIER3[..], Item::DELUXE_BOX),
        ] {
            let options: Vec<_> = tier
                .iter()
                .copied()
                .filter(|it| {
                    !g.state.players[seat].gifts_given.contains(it)
                        && (*it != gated || stage > crate::game::atlas::STAGE_ATLAS_UNLOCKED)
                })
                .collect();
            items.extend(g.world.pick_random_in(&options));
        }
        let costs = items
            .iter()
            .map(|it| match it {
                Item::BERRIES_GIFT => 0.0,
                Item::SWEETS_GIFT => 0.0,
                Item::DITTO_GIFT => 0.0,
                Item::TICKET_BUNDLE => 0.0,
                Item::HATCH_BUNDLE => 0.0,
                Item::REGIONAL_TOUR => 0.0,
                Item::BANQUET => 0.0,
                Item::SMALL_EXP_GIFT => 0.0,
                Item::EMERA => 0.0,
                Item::GOLDEN_EMERA => 10.0,
                Item::POTION => 5.0,
                Item::GEMS_BUNDLE => 5.0,
                Item::LARGE_EXP_GIFT => 10.0,
                Item::FORAGE_BAG => 15.0,
                Item::STAR_GIFT => 15.0,
                Item::PRETTY_BOX => 15.0,
                Item::COLLECTION_BOX => 20.0,
                Item::DELUXE_BOX => 40.0,
                Item::TOOLBOX => 20.0,
                Item::COMMON_GIFT => 15.0,
                Item::UNCOMMON_GIFT => 8.0,
                Item::RARE_GIFT => 10.0,
                Item::EPIC_GIFT => 15.0,
                Item::ULTRA_GIFT => 10.0,
                Item::UNIQUE_GIFT => 15.0,
                Item::LEGENDARY_GIFT => 40.0,
                _ => 0.0,
            })
            .collect();
        give_choice(g, seat, PlayerChoiceType::GIFTS, items, vec![], costs);
    }
}

// port of game-commands.ts:onPokemonChangePosition
pub fn on_pokemon_change_position_from(
    g: &mut Game,
    player: Seat,
    pid: Pid,
    old_x: i32,
    old_y: i32,
    x: i32,
    y: i32,
    do_not_remove_items: bool,
) {
    if y == 0 && !do_not_remove_items {
        let list = game_data()
            .config("RemovableItems")
            .and_then(|v| v.as_array());
        let items: Vec<_> = g.world[pid]
            .items
            .values()
            .into_iter()
            .filter(|it| {
                list.is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(it.as_str())))
                    || (g.state.special_game_rule == Some(SpecialGameRule::SLAMINGO)
                        && *it != Item::RARE_CANDY)
            })
            .collect();
        g.world.players[player].items.extend(&items);
        pokemon::remove_items(g, pid, &items, player);
        let pk = &mut g.world[pid];
        if pk.items.has(Item::Z_RING) && pk.tm == Ability::KNOWLEDGE_IS_POWER {
            pk.skill = Ability::KNOWLEDGE_IS_POWER;
        }
        if pk.tm != Ability::DEFAULT {
            if let Some(tm) = tm_per_ability(pk.tm) {
                pk.tm = Ability::DEFAULT;
                pk.skill = pk.base_skill;
                pk.max_pp = pk.base_max_pp;
                g.world.players[player].items.push(tm);
            }
        }
    }
    if g.world[pid].passive != Passive::NONE {
        let p = &g.world.players[player];
        let lit = p.has_synergy_active(Synergy::LIGHT)
            && x == p.light_x
            && y == p.light_y;
        pokemon::effects::on_change_position(g, player, pid);
        pokemon::effects::on_spotlight_change(g, player, pid, lit);
    }
    if matches!(g.world[pid].name, Pkm::MANTYKE | Pkm::REMORAID) {
        let mut i = 0;
        while i < g.world.players[player].board.slot_count() {
            if let Some((id, _)) = g.world.players[player].board.slot(i) {
                if g.world[id].name == Pkm::MANTYKE {
                    manager::try_evolve(
                        g,
                        id,
                        player,
                        EvolveArgs {
                            has_board: true,
                            ..EvolveArgs::of(manager::EvolutionType::PLACEMENT)
                        },
                    );
                }
            }
            i += 1;
        }
    }
    let partner = &g.world.players[player].double_up_partner_id;
    if (!partner.is_empty() && y == 0 && x == 7) || (old_y == 0 && old_x == 7) {
        let partner = g.seat_of(partner);
        g.state.players[player].trade_status = 0.0;
        if let Some(seat) = partner {
            g.state.players[seat].trade_status = 0.0;
        }
    }
}

// port of game-commands.ts:initializeFightingPhase (PvP opponent fields)
fn set_opponent(g: &mut Game, seat: Seat, other: Seat, simulation: &str, team: Team, ghost: bool) {
    let id = g.world.players[other].id.clone();
    let name = g.world.players[other].name.clone();
    g.state.players[seat].opponent_title = g.state.players[other].title.clone();
    let p = &mut g.world.players[seat];
    p.simulation_id = simulation.to_owned();
    p.team = team as i32 as f64;
    p.opponent_id = id.clone();
    p.opponent_name = if ghost {
        format!("Ghost of {name}")
    } else {
        name
    };
    p.opponent_avatar = g.state.players[other].avatar.clone();
    let opponents = &mut g.state.players[seat].opponents;
    if let Some((_, count)) = opponents.iter_mut().find(|(opp, _)| *opp == id) {
        *count += 1.0;
    } else {
        opponents.push((id, 1.0));
    }
}

// port of game-commands.ts:initializeFightingPhase (UNOWN_SPELL)
fn schedule_unown_spells(g: &mut Game) {
    use crate::core::pokemon_entity::Eid;
    const LETTERS: &[Pkm] = &[
        Pkm::UNOWN_B,
        Pkm::UNOWN_C,
        Pkm::UNOWN_D,
        Pkm::UNOWN_G,
        Pkm::UNOWN_H,
        Pkm::UNOWN_I,
        Pkm::UNOWN_M,
        Pkm::UNOWN_N,
        Pkm::UNOWN_O,
        Pkm::UNOWN_R,
        Pkm::UNOWN_S,
        Pkm::UNOWN_T,
        Pkm::UNOWN_V,
        Pkm::UNOWN_W,
        Pkm::UNOWN_X,
        Pkm::UNOWN_Y,
        Pkm::UNOWN_Z,
        Pkm::UNOWN_EXCLAMATION,
        Pkm::UNOWN_QUESTION,
    ];
    for idx in 0..g.fights.len() {
        let Some(unown) = g.world.pick_random_in(LETTERS) else {
            continue;
        };
        let f = &g.fights[idx];
        let seats = [Some(f.blue), f.red.filter(|_| !f.ghost)];
        for seat in seats.into_iter().flatten() {
            let w = model::spawn_wandering_pokemon(
                g,
                seat,
                WandererSpawn {
                    pkm: unown,
                    shiny: Some(false),
                    kind: WandererType::UNOWN_SPELL,
                    behavior: WandererBehavior::SPECTATE,
                    delay: None,
                    data: None,
                },
            );
            let fight = g.fights[idx].id.clone();
            g.clock.set_timeout(10000.0, move |g| {
                g.state.players[seat].wanderers.retain(|v| v.id != w.id);
                let Some(idx) = g
                    .fights
                    .iter()
                    .position(|f| f.id == fight && !f.sim.finished)
                else {
                    return;
                };
                lockstep::with_fight(g, idx, |sim| {
                    let pid = crate::models::pokemon_factory::create_pokemon_from_name(sim, unown);
                    let team = if sim.players[seat].team == 0.0 {
                        Team::BLUE_TEAM
                    } else {
                        Team::RED_TEAM
                    };
                    let caster = Eid::new_entity(sim, pid, 9, 2, team);
                    crate::abilities::cast::cast_ability(
                        sim,
                        sim[caster].skill,
                        caster,
                        None,
                        false,
                        false,
                    );
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    // port of game-parity/phase/oracle.ts: seeded phase-command scenarios
    #[test]
    fn phase_commands_match_upstream() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../game-parity/phase/expected.json")).unwrap();
        for case in cases {
            let mut g = Game::blank(54321, None);
            room::new_game_state(&mut g, &Default::default());
            let stage = case["stage"].as_f64().unwrap();
            let rule = case["rule"].as_str().and_then(SpecialGameRule::parse);
            g.state.stage_level = stage;
            g.state.special_game_rule = rule;
            g.world.room.special_game_rule = rule;
            g.state.light_x = 3.0;
            g.state.light_y = 2.0;
            g.room.additional_uncommon_pool = vec![Pkm::MEOWTH, Pkm::SANDSHREW];
            let seat = room::new_player(
                &mut g,
                "p",
                "p",
                0.0,
                0.0,
                "0001/Normal",
                false,
                1.0,
                "",
                Role::BASIC,
            );
            let p = &mut g.world.players[seat];
            p.money = 43.0;
            p.streak = 3.0;
            p.items.extend([
                Item::GIMMIGHOUL_COIN,
                Item::AMULET_COIN,
                Item::RED_SCALE,
                Item::TART_APPLE,
                Item::SWEET_APPLE,
            ]);
            for (i, name) in [Pkm::BULBASAUR, Pkm::RATTATA, Pkm::MAGIKARP]
                .into_iter()
                .enumerate()
            {
                let pid = pokemon::factory::create_pokemon_from_name(
                    &mut g,
                    name,
                    pokemon::factory::Custom::Player(seat),
                );
                g.world[pid].position_x = i as i32;
                g.world[pid].position_y = 0;
                if i == 0 {
                    g.world[pid].items.add(Item::AMULET_COIN);
                }
                g.world.players[seat].board.set(pid, ());
            }
            let before = (g.world.rng.calls, g.world.uuid_counter);
            initialize_picking_phase(&mut g);
            check_for_lazy_team(&mut g);
            compute_income(&mut g, stage == 1.0, rule);
            spawn_baby_eggs(&mut g, seat, stage == 1.0);
            let p = &g.world.players[seat];
            let gp = &g.state.players[seat];
            for (k, v) in [
                ("time", g.state.time),
                ("phase", g.state.phase as i32 as f64),
                ("level", p.level),
                ("experience", p.experience),
                ("expNeeded", gp.experience_manager.exp_needed),
                ("money", p.money),
                ("interest", gp.interest),
                ("maxInterest", p.max_interest),
                ("boardSize", gp.board_size),
            ] {
                assert_eq!(v, case[k].as_f64().unwrap(), "{stage} {rule:?} {k}");
            }
            let item_names = |items: &[Item]| items.iter().map(|i| i.as_str()).collect::<Vec<_>>();
            let choices: Vec<_> = gp
                .choices
                .iter()
                .map(|c| {
                    json!([
                        c.kind.as_str(),
                        item_names(&c.items),
                        c.pokemons
                            .iter()
                            .map(|p| match p {
                                PkmProposition::Pkm(name) => name.as_str(),
                                PkmProposition::Duo(d) => d.as_str(),
                            })
                            .collect::<Vec<_>>()
                    ])
                })
                .collect();
            for (k, v) in [
                ("shiny", json!(g.state.shiny_encounter)),
                ("items", json!(item_names(&p.items))),
                ("draws", json!(g.world.rng.calls - before.0)),
                ("ids", json!(g.world.uuid_counter - before.1)),
                ("choices", json!(choices)),
            ] {
                assert_eq!(v, case[k], "{stage} {rule:?} {k}");
            }
            let cells = case["board"].as_array().unwrap();
            assert_eq!(cells.len(), p.board.len());
            for (pid, cell) in p.board.keys().iter().zip(cells) {
                let u = &g.world[*pid];
                assert_eq!(u.name.as_str(), cell[0].as_str().unwrap());
                for (i, v) in [
                    (1, u.position_x as f64),
                    (2, u.position_y as f64),
                    (3, u.hp),
                    (4, u.atk),
                ] {
                    assert_eq!(v, cell[i].as_f64().unwrap());
                }
            }
            assert!(
                g.world.unsupported_features.is_empty(),
                "{:?}",
                g.world.unsupported_features
            );
        }
    }
    // port of game-parity/phase/oracle.ts: constructing, starting and stopping PvE/PvP rounds
    #[test]
    fn round_lifecycle_matches_upstream() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../game-parity/phase/rounds.json")).unwrap();
        for case in cases {
            let stage = case["stage"].as_f64().unwrap();
            let mut g = Game::blank(65432, None);
            room::new_game_state(&mut g, &Default::default());
            g.state.stage_level = stage;
            g.state.shiny_encounter = true;
            g.state.light_x = 3.0;
            g.state.light_y = 2.0;
            for (i, name) in [Pkm::BULBASAUR, Pkm::RATTATA, Pkm::MAGIKARP]
                .into_iter()
                .enumerate()
            {
                let id = format!("p{i}");
                let seat = room::new_player(
                    &mut g,
                    &id,
                    &id,
                    0.0,
                    0.0,
                    "0001/Normal",
                    false,
                    i as f64 + 1.0,
                    "",
                    Role::BASIC,
                );
                let pid = pokemon::factory::create_pokemon_from_name(
                    &mut g,
                    name,
                    pokemon::factory::Custom::Player(seat),
                );
                g.world[pid].position_x = i as i32;
                g.world[pid].position_y = i as i32 + 1;
                g.world.players[seat].board.set(pid, ());
                model::update_synergies(&mut g, seat);
            }
            let before = (g.world.rng.calls, g.world.uuid_counter);
            initialize_fighting_phase(&mut g);
            if g.state.simulation_paused {
                crate::game::clock::advance(&mut g, 2500.0);
            }
            for phase in ["started", "stopped"] {
                if phase == "stopped" {
                    stop_fighting_phase(&mut g);
                }
                let oracle = &case[phase];
                assert_eq!(
                    g.world.rng.calls - before.0,
                    oracle["draws"].as_u64().unwrap(),
                    "{stage} {phase} draws"
                );
                assert_eq!(
                    (g.world.uuid_counter - before.1) as u64,
                    oracle["ids"].as_u64().unwrap(),
                    "{stage} {phase} ids"
                );
                assert_eq!(
                    g.state.simulation_paused,
                    oracle["paused"].as_bool().unwrap()
                );
                for (k, v) in [
                    ("stage", g.state.stage_level),
                    ("time", g.state.time),
                    ("phase", g.state.phase as i32 as f64),
                    ("roundTime", g.state.round_time),
                ] {
                    assert_eq!(v, oracle[k].as_f64().unwrap(), "{stage} {phase} {k}");
                }
                let fights: Vec<_> = g
                    .fights
                    .iter()
                    .map(|f| {
                        let s = &f.sim;
                        json!([
                            s.blue_player_id,
                            s.red_player_id,
                            s.weather.as_str(),
                            f.ghost,
                            s.started,
                            s.finished,
                            s.blue_team.size(),
                            s.red_team.size()
                        ])
                    })
                    .collect();
                assert_eq!(json!(fights), oracle["fights"], "{stage} {phase} fights");
                for (seat, op) in oracle["players"].as_array().unwrap().iter().enumerate() {
                    let p = &g.world.players[seat];
                    let gp = &g.state.players[seat];
                    for (k, v) in [
                        ("id", p.id.as_str()),
                        ("opponent", p.opponent_id.as_str()),
                        ("name", p.opponent_name.as_str()),
                        ("avatar", p.opponent_avatar.as_str()),
                        ("title", gp.opponent_title.as_str()),
                    ] {
                        assert_eq!(v, op[k].as_str().unwrap(), "{stage} {phase} {seat} {k}");
                    }
                    for (k, v) in [
                        ("team", p.team),
                        ("rank", gp.rank),
                        ("life", p.life),
                        ("money", p.money),
                        ("level", p.level),
                    ] {
                        assert_eq!(v, op[k].as_f64().unwrap(), "{stage} {phase} {seat} {k}");
                    }
                    let items =
                        |v: &[Item]| json!(v.iter().map(|i| i.as_str()).collect::<Vec<_>>());
                    for (k, v) in [
                        ("items", items(&p.items)),
                        ("proposals", items(&gp.pve_rewards_propositions)),
                        ("rewards", items(&gp.pve_rewards)),
                        (
                            "shop",
                            json!(gp.shop.iter().map(|n| n.as_str()).collect::<Vec<_>>()),
                        ),
                        (
                            "history",
                            json!(
                                p.history
                                    .iter()
                                    .map(|h| [h.id.as_str(), h.result.as_str(), h.weather.as_str()])
                                    .collect::<Vec<_>>()
                            ),
                        ),
                        (
                            "opponents",
                            json!(
                                gp.opponents
                                    .iter()
                                    .map(|(id, n)| json!([id, *n as i64]))
                                    .collect::<Vec<_>>()
                            ),
                        ),
                    ] {
                        assert_eq!(v, op[k], "{stage} {phase} {seat} {k}");
                    }
                }
            }
        }
    }
}
