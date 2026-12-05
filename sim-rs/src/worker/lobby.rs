//! Seeded SelfPlayRoom match loop. Simulation and policies share the room's RNG.
use crate::{
    game::{
        Game, Seat,
        driver::{GameConfig, new_game},
        enums::GamePhaseState,
        live_tick, mini_game, pve,
    },
    js::Rng,
    policy::{self, Plan, Policy},
    worker::schedule::{MatchResult, shuffle},
};
use std::collections::HashSet;

pub(super) fn practice_plans() -> Vec<Plan> {
    [
        "WATER", "GROUND", "GHOST", "STEEL", "POISON", "FIELD", "FIRE",
    ]
    .iter()
    .enumerate()
    .map(|(i, t)| Plan {
        traits: vec![t.to_string()],
        reserve: 20.,
        leveling: ["push", "balance", "roll"][i % 3].into(),
        pick: -1,
        style: if i % 2 == 0 { "balanced" } else { "spread" }.into(),
        shop_priorities: vec![],
        vertical_target: None,
    })
    .collect()
}

pub(super) fn deal(seed: i64) -> Vec<Plan> {
    let mut plans = practice_plans();
    plans.push(plans[seed.rem_euclid(7) as usize].clone());
    shuffle(&mut plans, &mut Rng::new(seed as i32 ^ 0x5f1c));
    plans
}

pub trait Hooks {
    fn draft(&mut self, _g: &mut Game, _seat: Seat, _id: &str) -> Result<Option<usize>, String> {
        Ok(None)
    }
    fn before_tick(&mut self, _g: &mut Game) -> Result<(), String> {
        Ok(())
    }
    fn spending(&mut self, _g: &mut Game, _s: Seat) -> Result<policy::SpendingIntent, String> {
        Ok(policy::SpendingIntent::Craft)
    }
    fn finish(&mut self, _g: &Game, _result: &mut MatchResult) -> Result<(), String> {
        Ok(())
    }
}
impl Hooks for () {}
pub(super) fn prepare(
    g: &mut Game,
    seats: &[Seat],
    plans: &mut [Plan],
    base: &[&Policy], policies:&mut [Policy;8],
    hooks: &mut dyn Hooks,
    actors:&mut super::actors::Actors,
    legacy_formation:bool,
) -> Result<(), String> {
    actors.interventions.start(g,seats)?;
    let mut intents=[policy::SpendingIntent::Craft;8];
    // traitChoice: once, at the first preparation from stage 10, each seat picks its favoured trait from the early game.
    for &s in seats {
        let p = &mut policies[s];
        // favorLate: favour one named trait from stage 10, as traitChoice does, so measurement arms share the stage-10 state.
        if p.favor_late > 0. && p.favor_trait == 0. && g.state.stage_level >= 10. {
            p.favor_trait = p.favor_late;
        }
        if p.trait_choice > 0. && p.favor_trait == 0. && g.state.stage_level >= 10. {
            p.favor_trait = policy::trait_choice::choose(g, s, p).unwrap_or(-1.);
        }
    }
    for s in 0..g.seats(){if g.state.players[s].alive && let Some(a)=&mut actors.seats[s] && a.foundation.is_some(){(policies[s],intents[s])=super::foundation::strategy(g,s,a,base[s])?;}}
    for &s in seats {
        actors.interventions.buy(g,s);
        super::craft_capture::seat_start(g,s);
        let intent = if actors.seats[s].as_ref().is_some_and(|a|a.foundation.is_some()){intents[s]}else{hooks.spending(g,s)?};
        let pol = &policies[s];
        if pol.vertical_plan != 0. {
            let mut route = policy::apply_vertical_plan_with(g, s, &plans[s], Some(pol));
            let source = route.vertical_target.is_none();
            policy::play_prep_with_choice(g, s, &mut route, pol, intent, &mut |g, s, id,default| {
                if let Some(a)=&mut actors.seats[s] && a.foundation.is_some(){super::foundation::draft(g,s,id,default,false,a)}else{hooks.draft(g,s,id)}
            })?;
            if source {
                plans[s] = route;
            }
        } else {
            policy::play_prep_with_choice(g, s, &mut plans[s], pol, intent, &mut |g, s, id,default| {
                if let Some(a)=&mut actors.seats[s] && a.foundation.is_some(){super::foundation::draft(g,s,id,default,false,a)}else{hooks.draft(g,s,id)}
            })?;
        }
        super::craft_capture::seat_end(g,s);
    }
    let neutral = pve::pve_stage(g, g.state.stage_level).is_some();
    for &s in seats {
        let pol = &policies[s];
        if pol.pve_tactics != 0. && policy::prepare_neutral_encounter(g, s) {
            continue;
        }
        if pol.formation_trials < 2. && (!neutral || pol.formation_trials == 0.) {
            policy::improve_formation_with(g, s, pol.search_depth as u32,legacy_formation);
        }
    }
    if g.state.stage_level >= 13. && seats.iter().any(|&s| policies[s].combat_lineup != 0.) {
        let scouts = policy::freeze_lineup_scouts(g);
        let forecast = if seats.iter().any(|&s| policies[s].combat_lineup >= 2.) {
            let alive = (0..g.seats())
                .filter(|&s| g.state.players[s].alive)
                .collect::<Vec<_>>();
            policy::forecast_opponents(g, &alive)
        } else {
            vec![vec![]; g.seats()]
        };
        for &s in seats {
            let mode = policies[s].combat_lineup as u32;
            if mode > 0
                && let Some(plan) =
                    policy::plan_combat_lineup_with(g, s, &scouts, mode, &forecast[s], actors.seats[s].as_ref().and_then(|a|a.foundation.as_ref()).is_some_and(|f|f.selector),legacy_formation)
            {
                let choice=if let Some(a)=&mut actors.seats[s] && a.foundation.as_ref().is_some_and(|f|f.lineup){
                    super::foundation::lineup(g,s,a,&plan.proposals,&mut actors.lineups)?
                }else{1};
                if choice>0{policy::apply_combat_lineup(g,s,&plan,choice);}
            }
        }
    }
    if !neutral
        && g.state.stage_level >= 17.
        && seats.iter().any(|&s| policies[s].carry_transition != 0.)
    {
        let scouts = policy::freeze_lineup_scouts(g);
        let alive = (0..g.seats())
            .filter(|&s| g.state.players[s].alive)
            .collect::<Vec<_>>();
        let forecast = policy::forecast_opponents(g, &alive);
        for &s in seats {
            if policies[s].carry_transition != 0. {
                policy::improve_carry_transition(g, s, &scouts, &forecast[s]);
            }
        }
    }
    for &s in seats {actors.interventions.field(g,s);}
    Ok(())
}

/// Steers each scripted avatar toward its carousel target. Returns each steered seat with the target it chose.
pub(super) fn drive(g: &mut Game, seats: &[Seat], plans: &[Plan], policies: &[&Policy]) -> Vec<(Seat, f64, f64)> {
    steer(g, seats, plans, policies, true)
}
/// Craft's carousel targets; `apply` false leaves the avatars where they are.
pub(super) fn steer(g: &mut Game, seats: &[Seat], plans: &[Plan], policies: &[&Policy], apply: bool) -> Vec<(Seat, f64, f64)> {
    let mut reserved = HashSet::new();
    let mut chosen = vec![];
    for (i, &s) in seats.iter().enumerate() {
        let player = &g.world.players[s];
        let Some(avatar) = g.state.avatars.iter().find(|a| a.id == player.id) else {
            continue;
        };
        if !avatar.item_id.is_empty() || !avatar.portal_id.is_empty() || avatar.timer > 0. {
            continue;
        }
        let targets: Vec<_> = g
            .state
            .portals
            .iter()
            .filter(|p| p.avatar_id.is_empty())
            .map(|p| (&p.id, p.x, p.y, None))
            .chain(
                g.state
                    .floating_items
                    .iter()
                    .filter(|p| p.avatar_id.is_empty())
                    .map(|p| (&p.id, p.x, p.y, Some(p.name))),
            )
            .collect();
        if targets.is_empty() {
            continue;
        }
        let preference = if g.state.stage_level >= 17. && policies[s].late_carousel != 0. {
            policies[s].late_carousel
        } else {
            policies[s].carousel_preference
        };
        let mut index = (i + g.state.stage_level as usize) % targets.len();
        if preference != 0. {
            let mut best = f64::NEG_INFINITY;
            for (j, (id, x, y, item)) in targets.iter().enumerate() {
                let value = if let Some(item) = item.filter(|_| g.state.players[s].item_picker) {
                    6. * policy::item_pick_value(g, s, item)
                } else if let Some(item) = item {
                    policy::carousel_item_value(g, s, *item, &plans[s], policies[s])
                } else {
                    g.state
                        .symbols
                        .iter()
                        .filter(|symbol| symbol.portal_id == ***id)
                        .map(|symbol| {
                            let matches =
                                plans[s].traits.iter().any(|t| t == symbol.synergy.as_str());
                            (if matches { 3. } else { 0. })
                                + player.synergies.get(symbol.synergy).unwrap_or(0.).min(4.) * 0.75
                        })
                        .sum()
                };
                let score = preference * value
                    - (x - avatar.x).hypot(y - avatar.y) / 20.
                    - if reserved.contains(id.as_str()) {
                        16.
                    } else {
                        0.
                    };
                if score > best {
                    best = score;
                    index = j;
                }
            }
        }
        let (id, x, y, _) = targets[index];
        reserved.insert(id.clone());
        let id = player.id.clone();
        let dx = x - avatar.x;
        let dy = avatar.y - y;
        if apply {
            super::audit::record(g, || serde_json::json!(["V", id, dx, dy]));
            mini_game::apply_vector(g, &id, dx, dy);
        }
        chosen.push((s, x, y));
    }
    chosen
}

pub fn play(
    config: &mut GameConfig,
    seed: i64,
    entrants: [(&str, &Policy); 8],
) -> Result<MatchResult, String> {
    run(
        config,
        seed,
        entrants,
        &mut super::actors::Actors::default(),
    )
}
pub fn run(
    config: &mut GameConfig,
    seed: i64,
    entrants: [(&str, &Policy); 8],
    actors: &mut super::actors::Actors,
) -> Result<MatchResult, String> {
    run_with_hooks(config, seed, entrants, actors, &mut ())
}
pub fn run_with_hooks(
    config: &mut GameConfig,
    seed: i64,
    entrants: [(&str, &Policy); 8],
    actors: &mut super::actors::Actors,
    hooks: &mut dyn Hooks,
) -> Result<MatchResult, String> {
    let result = run_match(config, seed, entrants, actors, hooks);
    // A search continuation (worker/expert.rs) never leaves the match loop.
    super::expert::abort();
    result
}
fn run_match(
    config: &mut GameConfig,
    seed: i64,
    entrants: [(&str, &Policy); 8],
    actors: &mut super::actors::Actors,
    hooks: &mut dyn Hooks,
) -> Result<MatchResult, String> {
    config.seed = seed as i32;
    super::audit::begin(seed, &entrants)?;
    let mut g = new_game(config);
    super::craft_capture::begin(&g,actors,&entrants,seed);
    let gold = actors.captures.gold.then(|| super::gold::begin(&g));
    super::audit::checkpoint(&g, "ready");
    let mut plans = deal(seed);
    let base = entrants.map(|(_, p)| p);
    let mut policies=base.map(Clone::clone);
    let draft_ticks=actors.seats.iter().flatten().any(|a|a.foundation.as_ref().is_some_and(|f|f.draft));
    let mut last_prep = 0.;
    let mut last_town = None;
    let mut fast = false;
    let mut extras = serde_json::Map::new();
    let mut stages = actors
        .captures
        .stage_matched
        .then(super::stage::StageLineups::load)
        .transpose()?;
    let mut anchors = super::anchors::Anchors::load(&actors.captures)?;
    let mut captures = super::metrics::Capture::default();
    let mut prefix = serde_json::Map::new();
    let mut history_lengths = [0usize; 8];
    for _ in 0..24000 {
        if super::expert::in_child() {
            super::expert::poll(&mut g, actors);
        }
        if g.state.game_finished {
            break;
        }
        hooks.before_tick(&mut g)?;
        let phase = g.state.phase;
        let stage = g.state.stage_level;
        if actors.prefix_hashes
            && [4, 5, 8, 9, 12, 13, 17, 20].contains(&(stage as u32))
            && !prefix.contains_key(&crate::js::json_number(stage))
        {
            prefix.insert(
                crate::js::json_number(stage),
                serde_json::json!(prefix_hash(&g)?),
            );
        }
        let alive = (0..g.seats())
            .filter(|&s| g.state.players[s].alive)
            .collect::<Vec<_>>();
        let scripted = alive
            .iter()
            .copied()
            .filter(|s| actors.scripted(&g, seed, *s))
            .collect::<Vec<_>>();
        if phase == GamePhaseState::FIGHT && !g.state.simulation_paused {
            actors.fight(&mut g)?;
        }
        if phase == GamePhaseState::FIGHT && !g.state.simulation_paused
            || phase == GamePhaseState::PICK && last_prep == stage
        {
            super::craft_capture::idle(&mut g);
        }
        if phase == GamePhaseState::FIGHT {
            fast = true;
        }
        if phase == GamePhaseState::PICK && last_prep != stage {
            super::audit::checkpoint(&g, "prepare");
            last_prep = stage;
            fast = false;
            crate::policy::atlas::spend_all(&mut g);
            super::craft_capture::prepare_start(&g,actors,&scripted);
            if let Some((n,craft))=super::craft_capture::prelude(&g) && !craft.is_empty(){let size=craft.len();let previous=actors.prep_actions;super::craft_capture::prelude_begin();actors.board(&mut g,craft,n)?;super::craft_capture::prelude_done(&g,actors,size,actors.prep_actions-previous);}
            prepare(&mut g, &scripted, &mut plans, &base,&mut policies,hooks,actors,false)?;
            super::craft_capture::prepare_end(&mut g,actors,&scripted);
            let active = actors.active(&g);
            actors.board(&mut g, active, 32)?;
            captures.first_prep(&mut g, &entrants, &actors.captures);
        }
        if phase == GamePhaseState::PICK {
            actors.timers(&mut g)?;
            for s in actors.active(&g) {
                let actor = actors.seats[s].as_ref().unwrap();
                if let Some(d) = actor.dagger.as_ref().filter(|_| actor.craft_formation) {
                    super::control::seeded(&mut g, stage as i32 ^ 0x51ed, |g| {
                        policy::deploy_craft_lineup(g, s, &d.plan, &d.craft);
                        if pve::pve_stage(g, stage).is_none() {
                            policy::improve_formation(g, s, d.craft.search_depth as u32);
                        }
                    });
                } else if let Some(c)=actors.seats[s].as_ref().unwrap().control.as_ref().filter(|c|!c.anchor) {
                    super::control::seeded(&mut g,stage as i32 ^ 0x51ed,|g|{
                        policy::deploy_craft_lineup(g,s,&plans[s],&c.craft);
                        if pve::pve_stage(g,stage).is_none(){policy::improve_formation(g,s,c.craft.search_depth as u32);}
                    });
                } else if actors.seats[s].as_ref().unwrap().formation || actors.seats[s].as_ref().unwrap().control.is_some() {
                    let field: Vec<_> = g.world.players[s]
                        .board
                        .keys()
                        .into_iter()
                        .filter(|&id| g.world[id].position_y > 0)
                        .collect();
                    let movable: Vec<_> = field
                        .iter()
                        .copied()
                        .filter(|&id| {
                            crate::game::pokemon::can_be_placed(&g, id)
                                && crate::game::data::game_data().pokemons
                                    [g.world[id].name.as_str()]
                                .can_be_benched
                                && super::history::reversible_unit(&g, id)
                        })
                        .collect();
                    policy::deploy_lineup(&mut g, s, &movable, &[3, 4, 2, 5, 1, 6, 0, 7], 1);
                    if movable.len() == field.len() && pve::pve_stage(&mut g, stage).is_none() {
                        policy::improve_formation(&mut g, s, 1);
                    }
                }
            }
        }
        if phase == GamePhaseState::PICK {
            if let Some(stages) = &mut stages {
                stages.capture(&mut g, seed, &entrants,&actors.captures);
            }
            if let Some(a) = &mut anchors {
                a.capture(&mut g, seed, &entrants, &actors.captures);
            }
            captures.prepared(&mut g, &entrants, &actors.captures);
            captures.final_prep(&g, &entrants, &actors.captures);
            for (s, actor) in actors.seats.iter_mut().enumerate() {
                if let Some(search) = actor.as_mut().and_then(|a| a.search.as_mut()) {
                    search.before_fight(&g, s)
                }
            }
        }
        if phase == GamePhaseState::TOWN {
            let key = (stage as i32, (g.state.time / 500.).floor() as i64);
            if last_town != Some(key) {
                last_town = Some(key);
                let town_policies:Vec<_>=(0..g.seats()).map(|s|actors.seats[s].as_ref().and_then(|a|a.control.as_ref()).filter(|c|c.anchor).map(|c|&c.craft).unwrap_or(&policies[s])).collect();
                let labels = super::craft_capture::town_menus(&mut g, &scripted);
                let steered = drive(&mut g, &scripted, &plans, &town_policies);
                super::craft_capture::town_labels(labels, &steered);
                actors.town(&mut g)?;
            }
        }
        let advance=|g:&mut Game|{live_tick::tick(g,16.,fast,phase==GamePhaseState::PICK,2500.);};
        if draft_ticks{super::foundation::during_tick(&mut g, actors,advance)?}else{advance(&mut g)}
        if phase == GamePhaseState::FIGHT {
            for (s, actor) in actors.seats.iter_mut().enumerate() {
                if let Some(search) = actor.as_mut().and_then(|a| a.search.as_mut()) {
                    search.after_fight(&g, s, stage as u32)
                }
            }
        }
        if actors.captures.diagnostics
            && phase == GamePhaseState::FIGHT
            && (g.state.phase != phase || g.state.stage_level != stage || g.state.game_finished)
        {
            captures.pve_result(&g, &entrants, stage as u32, &alive);
        }
        if phase == GamePhaseState::FIGHT {
            super::craft_capture::round_end(&g);
        }
        if let Some(log) = &mut actors.round_outcomes {
            if phase == GamePhaseState::PICK {
                for s in 0..g.seats() {
                    log.life_before[s] = g.world.players[s].life;
                }
            } else if phase == GamePhaseState::FIGHT
                && (g.state.phase != phase || g.state.stage_level != stage || g.state.game_finished)
            {
                for &s in &alive {
                    let p = &g.world.players[s];
                    let fought = p.history.len() > log.history[s];
                    log.history[s] = p.history.len();
                    let last = p.history.last().filter(|_| fought);
                    log.seats[s].push(crate::training::RoundOutcome {
                        stage: stage as u32,
                        result: match last.map(|h| h.result.as_str()) {
                            Some("WIN") => 1.,
                            Some("DEFEAT") => -1.,
                            _ => 0.,
                        },
                        hp_lost: log.life_before[s] - p.life,
                        life: p.life,
                        gold: p.money,
                        level: p.level,
                        opponent: last.map(|h| h.id.clone()).unwrap_or_default(),
                    });
                }
            }
        }
        if actors.captures.rounds && phase == GamePhaseState::FIGHT {
            captures.rounds(&g, &entrants, stage as u32);
        }
        if actors.round_feedback && phase == GamePhaseState::FIGHT {
            for s in 0..g.seats() {
                let Some(actor) = actors.seats[s].as_mut().filter(|a| a.decode.record) else {
                    continue;
                };
                let history = &g.world.players[s].history;
                if history.len() == history_lengths[s] {
                    continue;
                }
                history_lengths[s] = history.len();
                if let Some(h) = history.last()
                    && h.id != "pve"
                    && (!actors.round_craft_only
                        || !h.name.starts_with("Ghost of ")
                            && g.seat_of(&h.id)
                                .is_some_and(|opp| entrants[opp].0 == "incumbent"))
                {
                    actor.episode.rounds.push((
                        stage as u32,
                        match h.result.as_str() {
                            "WIN" => 1.,
                            "DEFEAT" => -1.,
                            _ => 0.,
                        },
                    ));
                }
            }
        }
    }
    if !g.state.game_finished {
        return Err(format!(
            "game {seed} timed out at stage {}",
            g.state.stage_level
        ));
    }
    super::audit::checkpoint(&g, "footer");
    super::audit::finish();
    config.matter_next_id = g.room.mini_game.engine.common_next_id;
    config.matter_seed = g.room.mini_game.engine.common_seed;
    let mut seats: Vec<_> = (0..g.seats()).collect();
    seats.sort_by(|&a, &b| g.state.players[a].rank.total_cmp(&g.state.players[b].rank));
    if seats
        .iter()
        .enumerate()
        .any(|(i, &s)| g.state.players[s].rank != (i + 1) as f64)
    {
        return Err(format!("incomplete placements at seed {seed}"));
    }
    for s in 0..g.seats() {
        if let Some(a) = &mut actors.seats[s] {
            a.episode.place = g.state.players[s].rank;
        }
    }
    captures.finish_stages(&mut extras, &actors.captures);
    captures.finish_rounds(&mut extras, &actors.captures);
    if actors.captures.actions {
        extras.insert("actionAudit".into(), actors.action_audit.finish());
    }
    if actors.captures.visits {
        extras.insert(
            "prepStateVisits".into(),
            serde_json::Value::Object(std::mem::take(&mut actors.visit_audit)),
        );
    }
    if actors.prefix_hashes {
        extras.insert("prefixHashes".into(), serde_json::Value::Object(prefix));
    }
    captures.finish_boards(&mut extras, &actors.captures);
    if actors.seats.iter().flatten().any(|a|a.control.is_some()){
        extras.insert("controlActions".into(),serde_json::Value::Object(std::mem::take(&mut actors.control_actions)));
    }
    if actors.captures.critic {
        let mut all = vec![];
        for (s, slot) in actors.seats.iter_mut().enumerate() {
            if let Some(a) = slot {
                for (stage, forecast) in std::mem::take(&mut a.forecasts) {
                    let mut row = serde_json::json!({"stage":stage});
                    row.as_object_mut()
                        .unwrap()
                        .extend(forecast.as_object().unwrap().clone());
                    row["place"] = serde_json::json!(g.state.players[s].rank);
                    all.push(row);
                }
            }
        }
        extras.insert("criticForecasts".into(), serde_json::json!(all));
    }
    if let Some(stages) = &mut stages {
        stages.place(&g);
        extras.insert("stageMatched".into(), stages.finish());
    }
    captures.finish_finals(&mut extras, &actors.captures, &g);
    let mut result=MatchResult {
        seed,after_order:captures.diagnostics(&actors.captures),
        move_visit_audit:actors.seats.iter().flatten().any(|a|!a.model.document["moveVisitReadout"].is_null()).then(||super::history::audit(actors.seats.iter().flatten().map(|a|a.moves.visits),super::history::VISITS)),
        extras,before_order:Default::default(),
        native_rl:actors.seats.iter().any(Option::is_some).then(||{
            let mut v=serde_json::json!({"prepActions":actors.prep_actions,"prepCutoffs":actors.prep_cutoffs});
            if actors.seats.iter().flatten().any(|a|a.moves.penalty.is_some()){v["prepReversals"]=super::history::audit(actors.seats.iter().flatten().map(|a|a.moves.reversals),super::history::REVERSALS);}v
        }),
        order: seats.iter().map(|&s| entrants[s].0.to_owned()).collect(),
    };
    if actors.seats.iter().flatten().any(|a|a.foundation.as_ref().is_some_and(|f|f.lineup)){
        result.after_order.insert("lineupDecisions".into(),actors.lineups.report(actors.seats.iter().flatten().any(|a|a.foundation.as_ref().is_some_and(|f|f.selector))));
    }
    if let Some(a) = anchors {
        a.finish(&mut g, seed, &entrants, &actors.captures, &mut result);
    }
    if gold.is_some() {
        result
            .before_order
            .insert("goldAudit".into(), super::gold::finish(&mut g, &entrants));
    }
    actors.interventions.finish(&mut result);
    super::craft_capture::outcomes(&g);
    super::craft_capture::finish(&mut result,&actors.captures)?;
    hooks.finish(&g, &mut result)?;
    Ok(result)
}

fn prefix_hash(g: &Game) -> Result<String, String> {
    use crate::game::enums::PkmProposition;
    use serde_json::json;
    let snapshot:Vec<_>=(0..g.seats()).map(|s|{
        let p=&g.world.players[s];let state=&g.state.players[s];
        let choices:Vec<_>=state.choices.iter().map(|c|json!([c.kind.as_str(),c.pokemons.iter().map(|n|match n{PkmProposition::Pkm(n)=>n.as_str(),PkmProposition::Duo(n)=>n.as_str()}).collect::<Vec<_>>(),c.items.iter().map(|i|i.as_str()).collect::<Vec<_>>(),c.costs])).collect();
        let board:Vec<_>=p.board.keys().into_iter().map(|id|{let u=&g.world[id];json!([u.name.as_str(),u.position_x,u.position_y,u.stars,u.max_hp,u.atk,u.items.values().iter().map(|i|i.as_str()).collect::<Vec<_>>()])}).collect();
        json!({"life":p.life,"gold":p.money,"rank":state.rank,"alive":state.alive,"level":p.level,"xp":p.experience,"shop":state.shop.iter().map(|n|n.as_str()).collect::<Vec<_>>(),"locked":state.shop_locked,"choices":choices,"items":p.items.iter().map(|i|i.as_str()).collect::<Vec<_>>(),"map":p.map,"board":board})
    }).collect();
    crate::training::checkpoint_digest(&json!([g.state.phase as u8, snapshot]))
}
