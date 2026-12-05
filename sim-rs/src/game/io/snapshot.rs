//! port of game-parity/common.ts:snapshot. Object insertion order is part of the trace.
use crate::enums::Pkm;
use crate::game::enums::PkmProposition;
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::OnceLock;

macro_rules! record {
    ($($key:literal : $expr:expr),* $(,)?) => {{
        let mut map = Map::new();
        $(map.insert($key.to_owned(),json!($expr));)*
        Value::Object(map)
    }};
}

// port of common.ts:num
fn number(x: f64) -> Value {
    if x.is_nan() {
        json!("NaN")
    } else if x == f64::INFINITY {
        json!("Inf")
    } else if x == f64::NEG_INFINITY {
        json!("-Inf")
    } else if x == 0.0 && x.is_sign_negative() {
        json!("-0")
    } else {
        json!(x)
    }
}

// port of common.ts:rle
fn rle(pool: &[Pkm]) -> Value {
    let mut runs: Vec<(&str, usize)> = vec![];
    for p in pool {
        if let Some((name, count)) = runs.last_mut()
            && *name == p.as_str()
        {
            *count += 1;
        } else {
            runs.push((p.as_str(), 1));
        }
    }
    json!(runs)
}

macro_rules! names {
    ($values:expr) => {
        $values.iter().map(|x| x.as_str()).collect::<Vec<_>>()
    };
}

// port of common.ts:canon (Map / MapSchema)
fn object<K: Into<String>>(rows: impl IntoIterator<Item = (K, Value)>) -> Value {
    Value::Object(rows.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

// port of common.ts:canon (Pokemon schema + own fields)
fn pokemon(g: &Game, pid: Pid) -> Value {
    static STATIC_FIELDS: OnceLock<HashMap<String, Value>> = OnceLock::new();
    let tables = STATIC_FIELDS.get_or_init(|| {
        let rows: Vec<Value> =
            serde_json::from_str(include_str!("../../../data/units.json")).expect("exported units");
        rows.into_iter()
            .map(|v| (v["name"].as_str().expect("unit name").to_owned(), v))
            .collect()
    });
    let p = &g.world.pokemons[pid.0 as usize];
    let baseline = &tables[p.name.as_str()];
    let rule = if baseline["evolutionRule"]["type"].as_str() == Some(&p.evolution_rule) {
        baseline["evolutionRule"].clone()
    } else {
        // A dojo substitute stores its source species with a STATE rule and a function condition.
        json!({"type":p.evolution_rule})
    };
    let mut state = record!(
        "id":p.id,"name":p.name.as_str(),"types":names!(p.types.values()),"rarity":p.rarity.as_str(),"index":p.index,
        "evolution":p.evolution.as_str(),"evolutions":names!(p.evolutions),"positionX":p.position_x,"positionY":p.position_y,"speed":number(p.speed),
        "def":number(p.def),"speDef":number(p.spe_def),"atk":number(p.atk),"hp":number(p.hp),"maxHP":number(p.max_hp),
        "shield":number(p.shield),"critChance":number(p.crit_chance),"critPower":number(p.crit_power),"range":number(p.range),
        "stars":number(p.stars),"pp":number(p.pp),"maxPP":number(p.max_pp),"ap":number(p.ap),"luck":number(p.luck),
        "skill":p.skill.as_str(),"tm":p.tm.as_str(),"passive":p.passive.as_str(),"items":names!(p.items.values()),"dishes":names!(p.dishes.values()),
        "shiny":p.shiny,"emotion":p.emotion,"action":p.action,"stacks":number(p.stacks),"stacksRequired":number(p.stacks_required),
        "supercharged":p.supercharged,"dodge":number(p.dodge),"deathCount":number(p.death_count),"killCount":number(p.kill_count),
        "evolutionRule":rule,"additional":p.additional,"regional":p.regional,
        "canHoldItems":p.can_hold_items,"canBeBenched":baseline["canBeBenched"],"canBeSold":baseline["canBeSold"],
        "baseSkill":p.base_skill.as_str(),"baseMaxPP":number(p.base_max_pp),"baseAtk":baseline["atk"]
    );
    if !p.original_map.is_empty() {
        state["originalMap"] = json!(p.original_map);
    }
    if let Some(cook) = g.state.cooks.get(&pid) {
        let (active, paused, elapsed, time) = g.clock.handle_state(cook.cooking_process).unwrap_or((false, false, 0.0, 500.0));
        state["cook"] = json!({"dishesMade":names!(cook.dishes_made),
            "fedPokemonsId":cook.fed_pokemons_id.iter().map(|f| &g.world.pokemons[f.0 as usize].id).collect::<Vec<_>>(),
            "cookingProcess":{"active":active,"paused":paused,"elapsedTime":number(elapsed),"args":[],"time":number(time),"type":0}});
    }
    state
}

// port of pokemon.ts:Pokemon getters used by live policies.
fn board_unit(g: &Game, pid: Pid, policy: bool) -> Value {
    let mut unit = pokemon(g, pid);
    if policy {
        use crate::game::pokemon as model;
        unit["final"] = json!(model::is_final(g, pid));
        unit["canBePlaced"] = json!(model::can_be_placed(g, pid));
        unit["canBeCloned"] = json!(model::can_be_cloned(g, pid));
        unit["canEat"] = json!(model::can_eat(g, pid));
        unit["hasEvolution"] = json!(g.world.pokemons[pid.0 as usize].has_evolution());
        unit["doesCountForTeamSize"] = json!(model::does_count_for_team_size(g, pid));
    }
    unit
}

// port of common.ts:canon (Player)
fn player(g: &Game, seat: Seat, policy: bool) -> Value {
    let p = &g.world.players[seat];
    let gp = &g.state.players[seat];
    let xp = &gp.experience_manager;
    let stats = &gp.game_stats;
    let game_stats = json!({
        "maxHP": number(stats.max_hp), "maxAttack":number(stats.max_attack), "maxDefense":number(stats.max_defense),
        "maxAP":number(stats.max_ap), "maxSpecialDefense":number(stats.max_special_defense),"maxSpeed":number(stats.max_speed),
        "maxPhysicalDamage":number(stats.max_physical_damage), "maxSpecialDamage":number(stats.max_special_damage),
        "maxTrueDamage":number(stats.max_true_damage), "maxShield":number(stats.max_shield), "maxHeal":number(stats.max_heal),
        "maxWinStreak":number(stats.max_win_streak),"dittosUsed":number(stats.dittos_used),"rerollCount":number(stats.reroll_count),
        "totalMoneyEarned":number(p.total_money_earned),"totalInterestsEarned":number(p.total_interests_earned),"totalPlayerDamageDealt":number(p.total_player_damage_dealt),
        "rerollCountSinceLastDitto":number(stats.reroll_count_since_last_ditto)
    });
    let choices: Vec<_> = gp.choices.iter().map(|c| (json!({
        "id":c.id, "type":c.kind.as_str(),"items":names!(c.items),"pokemons":c.pokemons.iter().map(|p| match p {
            PkmProposition::Pkm(name) => name.as_str(), PkmProposition::Duo(duo) => duo.as_str()
        }).collect::<Vec<_>>(),"costs":c.costs.iter().copied().map(number).collect::<Vec<_>>()
    }), c)).map(|(mut v, c)| { if c.on_choice.is_none() { v["onChoice"] = Value::Null; } v }).collect();
    let history: Vec<_> = p.history.iter().map(|h| json!({"id":h.id,"name":h.name,"result":h.result,"avatar":h.avatar,"weather":h.weather.as_str()})).collect();
    let wanderers = object(gp.wanderers.iter().map(|w| (w.id.clone(),json!({"id":w.id,"pkm":w.pkm.as_str(),"shiny":w.shiny,"type":w.kind.as_str(),"behavior":w.behavior.as_str(),"data":w.data}))));
    let mut out = Map::new();
    macro_rules! fields { ($($k:literal => $e:expr),+ $(,)?) => {$(out.insert($k.into(),json!($e));)+}; }
    fields!(
        "id"=>p.id, "simulationId"=>p.simulation_id,"team"=>number(p.team),"name"=>p.name,"avatar"=>gp.avatar
    );
    out.insert("board".into(), object(p.board.keys().into_iter().map(|id|
        (&g.world.pokemons[id.0 as usize].id, board_unit(g, id, policy)))));
    fields!(
        "shop"=>names!(gp.shop),"experienceManager"=>json!({"level":number(p.level),"experience":number(p.experience),"expNeeded":number(xp.exp_needed),"maxLevel":number(xp.max_level)}),
        "atlasManager"=>json!({"emera":number(p.atlas.emera),"unlockedNodes":p.atlas.unlocked_nodes,"legendaries":p.atlas.legendaries,
            "symbols":names!(p.atlas.symbols),"grovyleRewardStage":p.atlas.grovyle_reward_stage.map(number)}),
        "synergies"=>object(p.synergies.entries().into_iter().map(|(s,v)| (s.as_str(),number(v)))),
        "money"=>number(p.money),"life"=>number(p.life),"shopLocked"=>gp.shop_locked,"shopFreeRolls"=>number(p.shop_free_rolls),
        "streak"=>number(p.streak),"maxInterest"=>number(p.max_interest),"interest"=>number(gp.interest),
        "opponentId"=>p.opponent_id,"opponentName"=>p.opponent_name,"opponentAvatar"=>p.opponent_avatar,"opponentTitle"=>gp.opponent_title,
        "doubleUpPartnerId"=>p.double_up_partner_id,"doubleUpTeamId"=>gp.double_up_team_id,"tradeCooldown"=>number(gp.trade_cooldown),
        "tradeStatus"=>number(gp.trade_status),"spectatedPlayerId"=>gp.spectated_player_id,"boardSize"=>number(gp.board_size),
        "items"=>names!(p.items),"scarvesItems"=>names!(p.scarves_items),"fairyWands"=>names!(p.fairy_wands),
        "rank"=>number(gp.rank),"elo"=>number(p.elo),"games"=>number(gp.games),"alive"=>gp.alive,"history"=>history,
        "pokemonCustoms"=>object(gp.pokemon_customs.iter().map(|(k,v)| (k,number(*v)))),"emotesUnlocked"=>gp.emotes_unlocked,
        "title"=>gp.title,"role"=>gp.role.map(|r|r.as_str()),"choices"=>choices,"pveRewards"=>names!(gp.pve_rewards),
        "pveRewardsPropositions"=>names!(gp.pve_rewards_propositions),"loadingProgress"=>number(gp.loading_progress),
        "berryTreesType"=>names!(p.berry_trees_type),"berryTreesStages"=>p.berry_trees_stages.iter().copied().map(number).collect::<Vec<_>>(),
        "flowerPots"=>p.flower_pots.iter().map(|&pid| pokemon(g,pid)).collect::<Vec<_>>(),"mulch"=>number(gp.mulch),"mulchCap"=>number(gp.mulch_cap),
        "groundHoles"=>p.ground_holes.iter().copied().map(number).collect::<Vec<_>>(),"map"=>p.map,"effects"=>names!(p.effects.values()),
        "regionalPokemons"=>names!(p.regional_pokemons),"eggChance"=>number(gp.egg_chance),"goldenEggChance"=>number(gp.golden_egg_chance),
        "cellBattery"=>number(p.cell_battery),"wanderers"=>wanderers,"gameStats"=>game_stats,"isBot"=>p.is_bot,
        "commonRegionalPool"=>names!(gp.common_regional_pool),"uncommonRegionalPool"=>names!(gp.uncommon_regional_pool),
        "rareRegionalPool"=>names!(gp.rare_regional_pool),"epicRegionalPool"=>names!(gp.epic_regional_pool),"ultraRegionalPool"=>names!(gp.ultra_regional_pool),
        "pendingPokemonsToGive"=>p.pending_pokemons_to_give.iter().map(|&pid| pokemon(g,pid)).collect::<Vec<_>>(),
        "opponents"=>object(gp.opponents.iter().map(|(k,v)|(k,number(*v)))),"titles"=>p.titles,"artificialItems"=>names!(p.artificial_items),
        "fairyWandsOptions"=>p.fairy_wands_options.iter().map(|v| names!(v)).collect::<Vec<_>>(),
        "buriedItems"=>p.buried_items.iter().map(|x|x.map(|v|v.as_str())).collect::<Vec<_>>(),"tms"=>names!(p.tms),
        "weatherRocks"=>names!(p.weather_rocks),"randomComponentsGiven"=>names!(gp.random_components_given),"randomEggsGiven"=>names!(p.random_eggs_given),
        "giftsGiven"=>names!(gp.gifts_given),"flowerPotsSpawnOrder"=>names!(p.flower_pots_spawn_order),"ghost"=>gp.ghost,"hasLeftGame"=>gp.has_left_game,
        "bonusSynergies"=>object(p.bonus_synergies.iter().map(|(s,v)|(s.as_str(),number(*v)))),"pokemonsPlayed"=>p.pokemons_played,
        "pokemonsTrainingInDojo"=>gp.pokemons_training_in_dojo.iter().map(|t| json!({"pokemon":pokemon(g,t.pokemon),"ticketLevel":number(t.ticket_level),"returnStage":number(t.return_stage)})).collect::<Vec<_>>(),
        "specialGameRule"=>p.special_game_rule.map(|x|x.as_str()),"shopsSinceLastUnownShop"=>number(gp.shops_since_last_unown_shop),
        "regions"=>gp.regions,"extraScarves"=>number(p.extra_scarves),"unownReminiscences"=>number(gp.unown_reminiscences),"doubleUpEliminationRound"=>number(gp.double_up_elimination_round),
        "lifeByStage"=>p.life_by_stage.iter().map(|x| x.map(number)).collect::<Vec<_>>(),"lightX"=>p.light_x,"lightY"=>p.light_y
    );
    if let Some(pkm) = gp.first_partner {
        fields!("firstPartner"=>pkm.as_str());
    }
    Value::Object(out)
}

// port of common.ts:snapshot (room state shared by both observation formats)
pub(crate) fn room_state(g: &Game) -> Value {
    let s = &g.state;
    let avatars = object(s.avatars.iter().map(|a| (&a.id,json!({"id":a.id,"name":a.name.as_str(),"shiny":a.shiny,
        "x":number(a.x),"y":number(a.y),"targetX":number(a.target_x),"targetY":number(a.target_y),
        "action":a.action.as_str(),"orientation":a.orientation.as_str(),"timer":number(a.timer),"itemId":a.item_id,"portalId":a.portal_id}))));
    let items = object(s.floating_items.iter().map(|a| (&a.id,json!({"id":a.id,"name":a.name.as_str(),"x":number(a.x),"y":number(a.y),"avatarId":a.avatar_id,"index":number(a.index)}))));
    let portals = object(s.portals.iter().map(|a| (&a.id,json!({"id":a.id,"x":number(a.x),"y":number(a.y),"avatarId":a.avatar_id,"map":a.map,"index":number(a.index)}))));
    let symbols = object(s.symbols.iter().map(|a| (&a.id,json!({"id":a.id,"x":number(a.x),"y":number(a.y),"synergy":a.synergy.as_str(),"portalId":a.portal_id,"index":number(a.index)}))));
    record!("roundTime":number(s.round_time),"phase":if s.phase_unset { serde_json::Value::Null } else { serde_json::json!(s.phase as i32) },"avatars":avatars,"floatingItems":items,"portals":portals,
        "symbols":symbols,"additionalPokemons":names!(s.additional_pokemons),"stageLevel":number(s.stage_level),"weather":s.weather.as_str(),
        "shinyEncounter":s.shiny_encounter,"gameMode":s.game_mode.as_str(),"lightX":number(s.light_x),"lightY":number(s.light_y),
        "specialGameRule":s.special_game_rule.map(|r|r.as_str()),"townEncounter":s.town_encounter.map(|p|p.as_str()),
        "time":number(s.time),"updatePhaseNeeded":s.update_phase_needed,"simulationPaused":s.simulation_paused,"gameFinished":s.game_finished,"gameLoaded":s.game_loaded,
        "townEncounters":names!(s.town_encounters),"pveRewards":names!(s.pve_rewards),"pveRewardsPropositions":names!(s.pve_rewards_propositions),
        "minRank":s.min_rank,"maxRank":s.max_rank,"outlawStage":s.outlaw_stage.map(number),"treasureBoxRewardGiven":s.treasure_box_reward_given)
}

/// Read the room and live board models without walking simulations, shop pools or Matter bodies.
pub fn policy_observation(g: &Game, seat: Option<Seat>) -> Value {
    let players = object(
        (0..g.seats())
            .filter(|i| seat.is_none_or(|s| *i == s))
            .map(|i| (&g.world.players[i].id, player(g, i, true))),
    );
    object([("state", room_state(g)), ("players", players)])
}

// port of common.ts:snapshot
pub fn snapshot(g: &Game, _label: &str) -> Value {
    let s = &g.state;
    let shop = &s.shop;
    let mg = &g.room.mini_game;
    let state = room_state(g);
    let simulations = object(g.fights.iter().map(|f| {
        let sim=&f.sim;
        let team=|team| sim.team_values(team).into_iter().map(|id| {
            let e=&sim[id]; json!([e.id,e.name.as_str(),number(e.hp),number(e.shield),number(e.pp),e.position_x,e.position_y])
        }).collect::<Vec<_>>();
        (&f.id,json!({"bluePlayerId":sim.blue_player_id,"redPlayerId":sim.red_player_id,"started":sim.started,
            "finished":sim.finished,"winnerId":sim.winner_id,"weather":sim.weather.as_str(),"isGhostBattle":sim.is_ghost_battle,"stageLevel":number(sim.stage_level),
            "blue":team(crate::core::pokemon_entity::Team::BLUE_TEAM),"red":team(crate::core::pokemon_entity::Team::RED_TEAM)}))
    }));
    let bodies = object(mg.bodies.iter().filter_map(|(label, id)| {
        mg.engine.bodies.get(id.0 as usize).map(|b| {
            (
                label,
                json!([
                    number(b.position.x),
                    number(b.position.y),
                    number(b.velocity.x),
                    number(b.velocity.y),
                    number(b.angle),
                    number(b.angular_velocity),
                    number(b.collision_filter.mask)
                ]),
            )
        })
    }));
    let pools = object([
        ("common", rle(&shop.common_pool)), ("uncommon", rle(&shop.uncommon_pool)),
        ("rare", rle(&shop.rare_pool)), ("epic", rle(&shop.epic_pool)), ("ultra", rle(&shop.ultra_pool)),
    ]);
    let players = object((0..g.seats()).map(|i| (&g.world.players[i].id, player(g, i, false))));
    let mini_game = object([
        ("timeElapsed", number(mg.time_elapsed)), ("centerX", number(mg.center_x)), ("centerY", number(mg.center_y)),
        ("rotationDirection", number(mg.rotation_direction)),
        ("symbolsByPortal", object(mg.symbols_by_portal.iter().map(|(k,v)| (k,json!(v))))),
        ("alivePlayers", json!(mg.alive_players.iter().map(|&i| &g.world.players[i].id).collect::<Vec<_>>())),
        ("bodies", bodies),
    ]);
    object([("state", state), ("shop", pools), ("players", players), ("simulations", simulations), ("miniGame", mini_game)])
}
