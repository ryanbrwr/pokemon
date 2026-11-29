//! Supervise the actor's legal action menu with commands issued by the scripted teacher.
use super::{
    actions::legal_actions,
    actors::{Actors, command_state},
    features::action_features,
    history::History,
    metrics::Options,
    observation::{board_observation, observation},
};
use crate::{
    enums::Pkm,
    game::{Game, Seat, enums::GamePhaseState, room, shop, utils},
    js::Rng,
    training::{ActionOption, Learner, js_json},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::HashSet};
thread_local! {static STATE:RefCell<Option<Capture>>=const{RefCell::new(None)};}
#[derive(Default)]
struct Window {
    stage: u32,
    advance: bool,
    seen: HashSet<[u8; 32]>,
}
struct Capture {
    game: usize,
    opt: Options,
    model: Learner,
    eligible: [bool; 8],
    budget: [bool; 8],
    feedback: [[u32; 8]; 8],
    enabled: [bool; 8],
    legacy: Option<Seat>,
    prelude_running: bool,
    window: [Window; 8],
    targets_seen: HashSet<(Seat, u32, String)>,
    stop_seen: HashSet<(Seat, u32, i32)>,
    parity: Value,
    probe: Vec<Value>,
    targets: Vec<Value>,
    trajectory: Vec<Value>,
    counts: Value,
    prelude: Value,
    fights: Vec<Value>,
    error: Option<String>,
    idle_keys: [Option<Value>; 8],
    /// Per seat: [stage, life after, result] for every fight, for value targets.
    rounds: [Vec<Value>; 8],
    history_len: [usize; 8],
    seed: i64,
    /// Clone capture streams its records, gzip-compressed with features rounded to 1e-4, to keep a lobby small.
    encoded: Option<flate2::write::GzEncoder<Vec<u8>>>,
}
pub fn begin(g: &Game, actors: &Actors, ids: &[(&str, &crate::policy::Policy); 8], seed: i64) {
    let opt = actors.captures;
    // Clone capture labels every Craft seat, opponents included; other captures only the challenger's.
    let eligible = std::array::from_fn(|s| {
        // DAgger labels only the learner's seats; Craft's own states are in the plain clone corpus.
        if opt.dagger {
            actors.seats[s].is_some()
        } else {
            opt.craft_clone || ids[s].0 == "challenger" && actors.seats[s].is_some()
        }
    });
    let cap = (opt.craft_parity || opt.craft_trajectory || opt.fight_stops)
        .then(|| eligible.iter().position(|x| *x))
        .flatten()
        // The features follow the challenger's checkpoint (clone capture labels seats without an actor too).
        .and_then(|_| (0..8).find(|&s| ids[s].0 == "challenger" && actors.seats[s].is_some()))
        .map(|s| Capture {
            game: std::ptr::from_ref(g) as usize,
            opt,
            model: actors.seats[s].as_ref().unwrap().model.clone(),
            eligible,
            budget: std::array::from_fn(|s| actors.seats[s].as_ref().is_some_and(|a| a.budget)),
            feedback: [[0; 8]; 8],
            enabled: [false; 8],
            legacy: None,
            prelude_running: false,
            window: Default::default(),
            targets_seen: Default::default(),
            stop_seen: Default::default(),
            parity: json!({}),
            probe: vec![],
            targets: vec![],
            trajectory: vec![],
            counts: json!({}),
            prelude: json!({}),
            fights: vec![],
            error: None,
            idle_keys: Default::default(),
            rounds: Default::default(),
            history_len: [0; 8],
            // Mirrored games share a seed: the record key adds a per-process game counter.
            seed: seed * 1000 + (GAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 1000) as i64,
            encoded: opt.craft_clone.then(|| flate2::write::GzEncoder::new(vec![], flate2::Compression::fast())),
        });
    STATE.with(|s| s.replace(cap));
}
fn turn(counts: &[u32; 8]) -> Vec<f64> {
    counts
        .iter()
        .zip([32., 12., 6., 12., 8., 16., 8., 4.])
        .map(|(&v, scale)| (v as f64 / scale).min(1.))
        .collect()
}
fn count(row: &mut Value, k: &str) {
    row[k] = json!(row[k].as_u64().unwrap_or(0) + 1);
}
fn target(len: usize, chosen: usize) -> Vec<usize> {
    (0..len).map(|n| usize::from(n == chosen)).collect()
}
fn history_slot(kind: &str) -> Option<usize> {
    Some(match kind {
        "reroll" => 1,
        "xp" => 2,
        "buy" => 3,
        "sell" => 4,
        "move" | "switch" => 5,
        "equip" | "combine" => 6,
        "lock" => 7,
        _ => return None,
    })
}
fn extra(g: &mut Game, s: Seat, c: &Capture, required: bool) -> Option<Vec<f64>> {
    if !required {
        return None;
    }
    let mut b = super::observation::learner_board(g, s, &c.model);
    if c.model.document["preparationHistory"] == true {
        b.extend(turn(&c.feedback[s]));
    }
    Some(b)
}
fn unit_context(g: &mut Game, s: Seat) -> Value {
    let p = &g.world.players[s];
    let ps = &g.state.players[s];
    let board=p.board.keys().iter().map(|&id|{let u=&g.world[id];json!({"id":u.id,"name":u.name.as_str(),"stars":u.stars,"x":u.position_x,"y":u.position_y,"items":u.items.values().iter().map(|v|v.as_str()).collect::<Vec<_>>(),"range":u.range,"traits":u.types.values().iter().map(|v|v.as_str()).collect::<Vec<_>>(),"hp":u.hp})}).collect::<Vec<_>>();
    let shop=ps.shop.iter().enumerate().map(|(i,&name)|json!({"name":name.as_str(),"index":i,"cost":if name==Pkm::DEFAULT{0.}else{shop::get_buy_price(g,name,g.state.special_game_rule)},"traits":if name==Pkm::DEFAULT{vec![]}else{crate::data::data().pokemon_data[&name].types.iter().map(|s|s.as_str()).collect()}})).collect::<Vec<_>>();
    let choices=ps.choices.iter().map(|c|json!({"id":c.id,"type":c.kind.as_str(),"pokemon":c.pokemons.iter().map(|n|match n{crate::game::enums::PkmProposition::Pkm(v)=>v.as_str(),crate::game::enums::PkmProposition::Duo(v)=>v.as_str()}).collect::<Vec<_>>(),"items":c.items.iter().map(|v|v.as_str()).collect::<Vec<_>>(),"costs":c.costs})).collect::<Vec<_>>();
    json!({"board":board,"shop":shop,"items":p.items.iter().map(|v|v.as_str()).collect::<Vec<_>>(),"choices":choices})
}
pub fn prepare_start(g: &Game, actors: &Actors, scripted: &[Seat]) {
    STATE.with(|s| {
        if let Some(c) = s.borrow_mut().as_mut() {
            let stage = g.state.stage_level as u32;
            c.feedback = std::array::from_fn(|i| {
                actors.seats[i]
                    .as_ref()
                    .filter(|a| a.counter_stage == stage)
                    .map_or([0; 8], |a| a.counters)
            });
            c.enabled = std::array::from_fn(|i| c.eligible[i] && scripted.contains(&i));
        }
    });
}
pub fn prelude(g: &Game) -> Option<(usize, Vec<Seat>)> {
    STATE.with(|s| {
        s.borrow().as_ref().and_then(|c| {
            (range(c, g) && c.opt.craft_prelude > 0).then(|| {
                (
                    c.opt.craft_prelude as usize,
                    (0..8).filter(|&i| c.enabled[i]).collect(),
                )
            })
        })
    })
}
pub fn prelude_begin() {
    STATE.with(|s| {
        if let Some(c) = s.borrow_mut().as_mut() {
            c.prelude_running = true;
        }
    });
}
pub fn in_prelude() -> bool {
    STATE.with(|s| s.borrow().as_ref().is_some_and(|c| c.prelude_running))
}
pub fn prelude_done(g: &Game, actors: &Actors, seats: usize, decisions: usize) {
    STATE.with(|v| {
        if let Some(c) = v.borrow_mut().as_mut() {
            c.prelude_running = false;
            let stage = g.state.stage_level as u32;
            c.prelude[stage.to_string()] = json!({"seats":seats,"decisions":decisions});
            for (i, a) in actors.seats.iter().enumerate() {
                if let Some(a) = a
                    && a.counter_stage == stage
                {
                    c.feedback[i] = a.counters;
                }
            }
        }
    });
}
fn range(c: &Capture, g: &Game) -> bool {
    c.opt.craft_trajectory
        && (c.opt.craft_from.unwrap_or(1)..=c.opt.craft_through.unwrap_or(60))
            .contains(&(g.state.stage_level as u32))
}
pub fn seat_start(g: &Game, s: Seat) {
    STATE.with(|v| {
        if let Some(c) = v.borrow_mut().as_mut() {
            c.legacy = (c.opt.craft_parity
                && c.enabled[s]
                && [5, 9, 13, 17, 20, 23].contains(&(g.state.stage_level as u32)))
            .then_some(s);
        }
    });
}
pub fn seat_end(g: &mut Game, s: Seat) {
    let probe = STATE.with(|v| {
        v.borrow()
            .as_ref()
            .is_some_and(|c| c.legacy == Some(s) && c.opt.craft_probe)
    });
    if probe {
        let _ = before(g, s, &json!({"type":"advance"}), false);
    }
    STATE.with(|v| {
        if let Some(c) = v.borrow_mut().as_mut() {
            c.legacy = None;
        }
    });
}
pub fn prepare_end(g: &mut Game, actors: &mut Actors, seats: &[Seat]) {
    for &s in seats {
        let pending = before(g, s, &json!({"type":"advance"}), true);
        after(g, pending);
    }
    STATE.with(|v| {
        if let Some(c) = v.borrow_mut().as_mut() {
            if c.opt.craft_clone {
                // The preparation's closing advance is already labelled; later timer changes are idle states.
                for &s in seats {
                    c.idle_keys[s] = Some(idle_key(g, s));
                }
            }
            for (i, a) in actors.seats.iter_mut().enumerate() {
                if let Some(a) = a
                    && c.enabled[i]
                {
                    a.counters = c.feedback[i];
                    a.counter_stage = g.state.stage_level as u32;
                }
            }
            c.enabled = [false; 8];
        }
    });
}
pub struct Pending {
    seat: Seat,
    stage: u32,
    kind: String,
    decision: Option<Value>,
    before: Option<String>,
    missing: Option<(Value, String)>,
}
fn short_state(g: &Game, s: Seat) -> String {
    let p = &g.world.players[s];
    let st = &g.state.players[s];
    json!([
        p.money,
        st.shop.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        st.shop_locked,
        p.items.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        st.choices.iter().map(|c| &c.id).collect::<Vec<_>>(),
        p.board
            .keys()
            .iter()
            .map(|&id| {
                let u = &g.world[id];
                json!([
                    u.name.as_str(),
                    u.position_x,
                    u.position_y,
                    u.stars,
                    u.items
                        .values()
                        .iter()
                        .map(|v| v.as_str())
                        .collect::<Vec<_>>()
                ])
            })
            .collect::<Vec<_>>()
    ])
    .to_string()
}
fn option_values(opts: &[ActionOption]) -> Vec<Value> {
    opts.iter().map(super::trainer::worker_option).collect()
}
fn build(
    c: &mut Capture,
    g: &mut Game,
    s: Seat,
    action: &Value,
    include: bool,
) -> Result<Option<Pending>, String> {
    let legacy = c.legacy == Some(s);
    let trajectory = include && c.enabled[s] && range(c, g);
    if !legacy && !trajectory {
        return Ok(None);
    }
    let stage = g.state.stage_level as u32;
    let kind = action["type"].as_str().unwrap();
    if trajectory {
        if c.counts[kind].is_null() {
            c.counts[kind] = json!({"attempts":0,"offered":0,"accepted":0,"rejected":0,"duplicates":0,"recorded":0});
        }
        count(&mut c.counts[kind], "attempts");
    }
    if legacy {
        if c.parity[kind].is_null() {
            c.parity[kind] = json!({"attempts":0,"offered":0,"missing":{},"compared":0,"topKind":0,"topTargetAmongKind":0,"predictedKinds":{},"missingDetails":[]});
        }
        count(&mut c.parity[kind], "attempts");
    }
    let rng = std::mem::replace(&mut g.world.rng, Rng::new(stage as i32));
    let mut actions = legal_actions(g, s);
    g.world.rng = rng;
    if trajectory && c.budget[s] {
        actions.retain(|a| !History::ordinary_reposition(g, s, a));
    }
    let exact = actions.iter().position(|a| {
        action
            .as_object()
            .unwrap()
            .iter()
            .all(|(k, v)| a.get(k) == Some(v))
    });
    let selected = exact.or_else(|| {
        (trajectory && kind == "combine")
            .then(|| {
                actions.iter().position(|a| {
                    a["type"] == "combine"
                        && a["item"] == action["other"]
                        && a["other"] == action["item"]
                })
            })
            .flatten()
    });
    let mut pending = Pending {
        seat: s,
        stage,
        kind: kind.into(),
        decision: None,
        before: None,
        missing: None,
    };
    if let Some(index) = selected {
        let row = legacy && exact.is_some();
        if row {
            count(&mut c.parity[kind], "offered");
        }
        if trajectory {
            count(&mut c.counts[kind], "offered");
        }
        let state = observation(g, s);
        let probe = row && c.opt.craft_probe;
        let targets = row && c.opt.craft_targets;
        let doc = &c.model.document;
        let expanded = doc["encoder"][0].as_array().is_some_and(|r| r.len() > 18);
        let critic = doc["critic"].as_array().is_some_and(|r| r.len() > 42);
        let board = probe.then(|| board_observation(g, s));
        let contextual = extra(g, s, c, targets || trajectory && (expanded || critic));
        if let Some(board) = board {
            let mut seen = HashSet::new();
            let legal = actions
                .iter()
                .filter_map(|a| a["type"].as_str())
                .filter(|k| seen.insert(*k))
                .collect::<Vec<_>>();
            c.probe.push(json!({"kind":kind,"legal":legal,"state":state,"board":board,"turn":turn(&c.feedback[s])}));
        }
        if (probe || trajectory)
            && (!range(c, g) || kind != "advance")
            && (c.opt.craft_probe || doc["preparationHistory"] == true)
        {
            c.feedback[s][0] += 1;
            if let Some(i) = history_slot(kind) {
                c.feedback[s][i] += 1;
            }
        }
        let opts = action_features(
            g,
            s,
            &actions,
            c.model.uses_entities(),
            doc["actionEffects"] == true,
            !doc["moveIntents"].is_null(),
            !doc["lateBoardEffects"].is_null(),
        )?;
        if trajectory {
            let mut d =
                json!({"state":state,"options":option_values(&opts),"chosen":index,"stage":stage});
            if c.opt.craft_clone {
                d["seat"] = json!(s);
                d["source"] = json!("craft");
            }
            if let Some(extra) = &contextual {
                d["criticInput"] = json!(extra);
            }
            if c.opt.craft_units {
                d["unitContext"] = unit_context(g, s);
                d["actions"] = json!(actions);
                d["repositionIndices"] = json!(
                    actions
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| History::ordinary_reposition(g, s, a))
                        .map(|(i, _)| i)
                        .collect::<Vec<_>>()
                );
            }
            d["actorTarget"] = json!(target(opts.len(), index));
            pending.decision = Some(d);
            pending.before = (kind != "advance").then(|| command_state(g, s));
        }
        let key = (s, stage, kind.to_owned());
        if targets && !c.targets_seen.contains(&key) {
            let same = opts
                .iter()
                .enumerate()
                .filter(|(_, o)| o.kind == kind)
                .collect::<Vec<_>>();
            if same.len() > 1 {
                let chosen = same.iter().position(|(i, _)| *i == index).unwrap();
                c.targets_seen.insert(key);
                c.targets.push(json!({"state":state,"options":same.iter().map(|(_,o)|super::trainer::worker_option(o)).collect::<Vec<_>>(),"chosen":chosen,"stage":stage,"criticInput":contextual,"actorTarget":target(same.len(),chosen)}));
            }
        }
        if row {
            let input = extra(g, s, c, expanded).unwrap_or_default();
            let scores = c.model.search_priors(&state, &opts, &input, stage)?;
            let mut ranks = (0..opts.len()).collect::<Vec<_>>();
            ranks.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
            let mut kinds = vec![];
            for &i in &ranks {
                let name = opts[i].kind.as_str();
                if let Some((_, sum)) = kinds.iter_mut().find(|(k, _)| *k == name) {
                    *sum += scores[i];
                } else {
                    kinds.push((name, scores[i]));
                }
            }
            let predicted = kinds.iter().min_by(|a, b| b.1.total_cmp(&a.1)).unwrap().0;
            let r = &mut c.parity[kind];
            count(r, "compared");
            count(&mut r["predictedKinds"], predicted);
            if predicted == kind {
                count(r, "topKind");
            }
            if ranks.iter().copied().find(|&i| opts[i].kind == kind) == exact {
                count(r, "topTargetAmongKind");
            }
        }
    }
    if legacy && exact.is_none() {
        count(&mut c.parity[kind]["missing"], &stage.to_string());
        let p = &g.world.players[s];
        let source = p
            .board
            .keys()
            .into_iter()
            .find(|&id| action["id"] == g.world[id].id);
        let dest = p.board.keys().into_iter().find(|&id| {
            action["x"].as_i64() == Some(g.world[id].position_x as i64)
                && action["y"].as_i64() == Some(g.world[id].position_y as i64)
        });
        let mut detail = json!({});
        for k in ["item", "x", "y"] {
            if let Some(v) = action.get(k) {
                detail[k] = v.clone();
            }
        }
        if let Some(id) = source {
            detail["source"] = json!(g.world[id].name.as_str());
        }
        if let Some(id) = dest {
            detail["target"] = json!(g.world[id].name.as_str());
            detail["held"] = json!(
                g.world[id]
                    .items
                    .values()
                    .iter()
                    .map(|i| i.as_str())
                    .collect::<Vec<_>>()
            );
        }
        for (label, id) in [("source", source), ("target", dest)] {
            if let Some(id) = id {
                detail[format!("{label}CanBeBenched")] = json!(
                    crate::game::data::game_data().pokemons[g.world[id].name.as_str()]
                        .can_be_benched
                );
                detail[format!("{label}CanBePlaced")] =
                    json!(crate::game::pokemon::can_be_placed(g, id));
            }
        }
        if kind == "choice" {
            detail["choicePosition"] = json!(
                g.state.players[s]
                    .choices
                    .iter()
                    .position(|v| action["id"] == v.id)
                    .map(|i| i as i64)
                    .unwrap_or(-1)
            );
        }
        if let Some(v) = action.get("index") {
            detail["choiceIndex"] = v.clone();
        }
        detail["choices"] = json!(
            g.state.players[s]
                .choices
                .iter()
                .map(|c| c.kind.as_str())
                .collect::<Vec<_>>()
        );
        detail["capacity"] = json!(utils::max_team_size(p.level, g.state.special_game_rule));
        detail["active"] = json!(room::get_team_size(g, s));
        pending.missing = Some((detail, short_state(g, s)));
    }
    Ok(Some(pending))
}
pub fn observing(g: &Game) -> bool {
    STATE.with(|s| {
        s.borrow().as_ref().is_some_and(|c| {
            c.game == std::ptr::from_ref(g) as usize
                && (c.legacy.is_some() || c.enabled.iter().any(|x| *x))
        })
    })
}
pub fn before(g: &mut Game, s: Seat, action: &Value, include: bool) -> Option<Pending> {
    STATE.with(|v| {
        let mut state = v.borrow_mut();
        let c = state.as_mut()?;
        match build(c, g, s, action, include) {
            Ok(p) => p,
            Err(e) => {
                c.error = Some(e);
                None
            }
        }
    })
}
pub fn after(g: &Game, p: Option<Pending>) {
    let Some(p) = p else { return };
    STATE.with(|v|{let mut state=v.borrow_mut();let c=state.as_mut().unwrap();
    if let Some(d)=p.decision{let accepted=p.before.is_none_or(|b|b!=command_state(g,p.seat));let row=&mut c.counts[&p.kind];if !accepted{count(row,"rejected");}else{count(row,"accepted");let window=&mut c.window[p.seat];if window.stage!=p.stage{*window=Window{stage:p.stage,..Default::default()};}
        let key=if c.opt.craft_units{json!([d["state"],d["options"],d["chosen"],d["criticInput"],d["unitContext"]])}else{json!([d["state"],d["options"],d["chosen"],d["criticInput"]])};let hash:[u8;32]=Sha256::digest(js_json(&key,false).unwrap()).into();if p.kind=="advance"&&window.advance||!window.seen.insert(hash){count(row,"duplicates");}else{window.advance|=p.kind=="advance";count(row,"recorded");store(c,d);}
    }}
    if let Some((details,before))=p.missing{c.parity[&p.kind]["missingDetails"].as_array_mut().unwrap().push(json!({"stage":p.stage,"accepted":before!=short_state(g,p.seat),"detail":details}));}
});
}
pub fn fight_stop(
    g: &mut Game,
    s: Seat,
    model: &Learner,
    state: &[f64],
    opts: &[ActionOption],
    extra: &[f64],
) -> Result<(), String> {
    STATE.with(|v| {
        let mut c = v.borrow_mut();
        let Some(c) = c.as_mut() else { return Ok(()) };
        let stage = g.state.stage_level as u32;
        if !c.opt.fight_stops
            || !c.eligible[s]
            || !matches!(g.state.phase, GamePhaseState::PICK | GamePhaseState::FIGHT)
            || ![4, 5, 7, 8, 10, 13].contains(&stage)
            || opts.len() < 2
        {
            return Ok(());
        }
        let Some(i) = opts.iter().position(|o| o.kind == "advance") else {
            return Ok(());
        };
        if !c.stop_seen.insert((s, stage, g.state.phase as i32)) {
            return Ok(());
        }
        let expanded = model.document["encoder"][0]
            .as_array()
            .is_some_and(|r| r.len() > 18);
        let mut d = json!({"state":state,"options":option_values(opts),"chosen":i,"stage":stage});
        if expanded {
            d["criticInput"] = json!(extra);
        }
        d["actorTarget"] = if g.state.phase == GamePhaseState::PICK {
            json!(model.search_priors(state, opts, if expanded { extra } else { &[] }, stage)?)
        } else {
            json!(target(opts.len(), i))
        };
        c.fights.push(d);
        Ok(())
    })
}
pub fn finish(r: &mut super::schedule::MatchResult, opt: &Options) -> Result<(), String> {
    let c = STATE.with(|s| s.take());
    if let Some(e) = c.as_ref().and_then(|c| c.error.as_ref()) {
        return Err(e.clone());
    }
    if opt.craft_parity {
        r.extras.insert(
            "craftParity".into(),
            c.as_ref().map_or_else(|| json!({}), |c| c.parity.clone()),
        );
    }
    if opt.craft_probe {
        r.extras.insert(
            "craftProbe".into(),
            json!(
                c.as_ref()
                    .map(|c| &c.probe)
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
            ),
        );
    }
    if opt.fight_stops {
        r.extras.insert(
            "fightStopExamples".into(),
            json!(
                c.as_ref()
                    .map(|c| &c.fights)
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
            ),
        );
    }
    if opt.craft_targets {
        r.extras.insert(
            "craftTargets".into(),
            json!(
                c.as_ref()
                    .map(|c| &c.targets)
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
            ),
        );
    }
    let mut c = c;
    if let Some(z) = c.as_mut().and_then(|c| c.encoded.take()) {
        let bytes = z.finish().map_err(|e| e.to_string())?;
        let dir = OUTPUT.get().ok_or("clone capture needs an output folder")?;
        let path = dir.join(format!("clone-{}-{}.jsonl.gz", r.seed, c.as_ref().map_or(0, |c| c.seed)));
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if opt.craft_trajectory {
        let (rows, audit, prelude) = c.map_or_else(
            || (vec![], json!({}), json!({})),
            |c| (c.trajectory, c.counts, c.prelude),
        );
        r.extras.insert("craftTrajectory".into(), json!(rows));
        r.extras.insert("craftTrajectoryAudit".into(), audit);
        if opt.craft_prelude > 0 {
            r.extras.insert("craftTrajectoryPrelude".into(), prelude);
        }
    }
    Ok(())
}
pub fn write_units(
    out: &std::path::Path,
    cv: &Value,
    rows: &mut [super::schedule::MatchResult],
) -> Result<(), String> {
    use std::io::{BufWriter, Write};
    let pending = out.join("craft-units.pending");
    let mut zip = flate2::write::GzEncoder::new(
        BufWriter::new(std::fs::File::create(&pending).map_err(|e| e.to_string())?),
        flate2::Compression::fast(),
    );
    let mut line = |v: &Value| -> Result<(), String> {
        zip.write_all(&js_json(v, false)?)
            .and_then(|_| zip.write_all(b"\n"))
            .map_err(|e| e.to_string())
    };
    let mut labels = Vec::with_capacity(rows.len());
    let summaries = rows
        .iter_mut()
        .map(|r| {
            let decisions = r
                .extras
                .shift_remove("craftTrajectory")
                .unwrap_or_else(|| json!([]));
            let mut summary = json!(r);
            summary["labels"] = json!(decisions.as_array().map_or(0, Vec::len));
            labels.push(decisions);
            summary
        })
        .collect::<Vec<_>>();
    line(&json!({"format":1,"intervention":cv["preparationIntervention"],"results":summaries}))?;
    for (game, decisions) in labels.into_iter().enumerate() {
        if let Value::Array(decisions) = decisions {
            for decision in decisions {
                let mut record = json!({"game":game});
                record["decision"] = decision;
                line(&record)?;
            }
        }
    }
    zip.finish()
        .and_then(|mut f| f.flush())
        .map_err(|e| e.to_string())?;
    std::fs::rename(pending, out.join("craft-units.jsonl.gz")).map_err(|e| e.to_string())
}

pub fn prelude_history_before(g: &Game, s: Seat, a: &super::actors::Actor) {
    STATE.with(|v| {
        if let Some(c) = v.borrow_mut().as_mut()
            && c.prelude_running
        {
            c.feedback[s] = if a.counter_stage == g.state.stage_level as u32 {
                a.counters
            } else {
                [0; 8]
            };
        }
    });
}
pub fn prelude_history_after(g: &Game, s: Seat, a: &mut super::actors::Actor) {
    STATE.with(|v| {
        if let Some(c) = v.borrow().as_ref()
            && c.prelude_running
        {
            a.counters = c.feedback[s];
            a.counter_stage = g.state.stage_level as u32;
        }
    });
}

/// After each fight tick: note every seat's new fight result and the life it was left with.
pub fn round_end(g: &Game) {
    STATE.with(|v| {
        let mut state = v.borrow_mut();
        let Some(c) = state
            .as_mut()
            .filter(|c| c.opt.craft_clone && c.game == std::ptr::from_ref(g) as usize)
        else {
            return;
        };
        for s in 0..g.seats().min(8) {
            let h = &g.world.players[s].history;
            if h.len() != c.history_len[s] {
                c.history_len[s] = h.len();
                if let Some(last) = h.last() {
                    c.rounds[s].push(json!([
                        g.state.stage_level as u32,
                        g.world.players[s].life,
                        last.result.as_str()
                    ]));
                }
            }
        }
    })
}
/// At the end of the game: one outcome record with every seat's final place and its fights
/// ([stage, life after, result]); decisions carry their seat and stage, so value targets are joined at fit time.
pub fn outcomes(g: &Game) {
    STATE.with(|v| {
        let mut state = v.borrow_mut();
        let Some(c) = state
            .as_mut()
            .filter(|c| c.opt.craft_clone && c.game == std::ptr::from_ref(g) as usize)
        else {
            return;
        };
        let seats = g.seats().min(8);
        let line = json!({"seed":c.seed,"outcome":{
            "places":(0..seats).map(|s| g.state.players[s].rank).collect::<Vec<_>>(),
            "fights":c.rounds[..seats].to_vec()}});
        if let Err(e) = write_line(c, &line) {
            c.error = Some(e);
        }
    })
}
fn round(v: &mut Value) {
    match v {
        Value::Number(n) if !n.is_i64() && !n.is_u64() => {
            let x = n.as_f64().unwrap_or(0.);
            *v = json!((x * 1e4).round() / 1e4);
        }
        Value::Array(a) => a.iter_mut().for_each(round),
        Value::Object(m) => m.values_mut().for_each(round),
        _ => {}
    }
}
fn write_line(c: &mut Capture, v: &Value) -> Result<(), String> {
    use std::io::Write;
    let z = c.encoded.as_mut().ok_or("clone capture is not streaming")?;
    z.write_all(&js_json(v, false)?).and_then(|_| z.write_all(b"\n")).map_err(|e| e.to_string())
}
fn store(c: &mut Capture, mut d: Value) {
    if c.encoded.is_none() {
        c.trajectory.push(d);
        return;
    }
    round(&mut d);
    let line = json!({"seed":c.seed,"decision":d});
    if let Err(e) = write_line(c, &line) {
        c.error = Some(e);
    }
}
static OUTPUT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
static GAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Folder that receives one clone-SEED.jsonl.gz per game.
pub fn set_output(path: &std::path::Path) {
    let _ = OUTPUT.set(path.to_path_buf());
}

/// The learner's own loop asks again whenever this changes (actors.rs, `timed`).
fn idle_key(g: &Game, s: Seat) -> Value {
    json!([g.state.stage_level, g.state.phase as i32, super::actors::timed_json(g, s)])
}
fn menu(g: &mut Game, s: Seat) -> Vec<Value> {
    let rng = std::mem::replace(&mut g.world.rng, Rng::new(g.state.stage_level as i32));
    let actions = legal_actions(g, s);
    g.world.rng = rng;
    actions
}
/// One menu in the learner's own action format, as its loop would see it; the caller sets the label.
fn decision(c: &Capture, g: &mut Game, s: Seat, actions: &[Value], source: &str) -> Result<Value, String> {
    let stage = g.state.stage_level as u32;
    let doc = &c.model.document;
    let state = observation(g, s);
    let opts = action_features(
        g,
        s,
        actions,
        c.model.uses_entities(),
        doc["actionEffects"] == true,
        !doc["moveIntents"].is_null(),
        !doc["lateBoardEffects"].is_null(),
    )?;
    let mut d = json!({"state":state,"options":option_values(&opts),"chosen":0,"stage":stage,"source":source,"seat":s});
    if doc["encoder"][0].as_array().is_some_and(|r| r.len() > 18)
        || doc["critic"].as_array().is_some_and(|r| r.len() > 42)
    {
        // Version 6 reads the rich observation (observation.rs, learner_board), with no turn counters.
        let mut extra = super::observation::learner_board(g, s, &c.model);
        if doc["preparationHistory"] == true && !c.model.uses_rich_observation() {
            // Outside preparation the learner sees empty counters (actors.rs, board_input).
            extra.extend(if g.state.phase == GamePhaseState::PICK {
                turn(&c.feedback[s])
            } else {
                vec![0.; 8]
            });
        }
        d["criticInput"] = json!(extra);
    }
    Ok(d)
}
/// Record a labelled decision once per seat and stage.
fn push(c: &mut Capture, s: Seat, stage: u32, mut d: Value, index: usize, source: &str) -> Result<(), String> {
    let n = d["options"].as_array().map_or(0, Vec::len);
    d["chosen"] = json!(index);
    d["actorTarget"] = json!(target(n, index));
    if c.counts[source].is_null() {
        c.counts[source] = json!({"recorded":0,"duplicates":0});
    }
    let window = &mut c.window[s];
    if window.stage != stage {
        *window = Window { stage, ..Default::default() };
    }
    let key = json!([d["state"], d["options"], d["chosen"], d["criticInput"]]);
    let hash: [u8; 32] = Sha256::digest(js_json(&key, false)?).into();
    if window.seen.insert(hash) {
        count(&mut c.counts[source], "recorded");
        store(c, d);
    } else {
        count(&mut c.counts[source], "duplicates");
    }
    Ok(())
}
/// A labelled decision built elsewhere (actors.rs, DAgger), recorded with the clone capture's format and dedup.
pub fn record(g: &Game, s: Seat, d: Value, index: usize) {
    STATE.with(|v| {
        let mut state = v.borrow_mut();
        let Some(c) = state.as_mut().filter(|c| labelling(c, g)) else {
            return;
        };
        let source = d["source"].as_str().unwrap_or("dagger").to_string();
        if let Err(e) = push(c, s, g.state.stage_level as u32, d, index, &source) {
            c.error = Some(e);
        }
    })
}
fn labelling(c: &Capture, g: &Game) -> bool {
    c.opt.craft_clone && c.game == std::ptr::from_ref(g) as usize && range(c, g)
}
/// Fight and preparation-timer states where the learner is asked again but Craft does nothing: the label is advance.
pub fn idle(g: &mut Game) {
    STATE.with(|v| {
        let mut state = v.borrow_mut();
        let Some(c) = state.as_mut().filter(|c| labelling(c, g)) else {
            return;
        };
        // Under DAgger the learner's own preparation states are labelled by Craft's probe (actors.rs).
        if c.opt.dagger && g.state.phase == GamePhaseState::PICK {
            return;
        }
        for s in 0..g.seats() {
            if !c.eligible[s] || !g.state.players[s].alive {
                continue;
            }
            let key = idle_key(g, s);
            if c.idle_keys[s].as_ref() == Some(&key) {
                continue;
            }
            c.idle_keys[s] = Some(key);
            let actions = menu(g, s);
            if actions.len() < 2 {
                continue;
            }
            let stage = g.state.stage_level as u32;
            if let Err(e) =
                decision(c, g, s, &actions, "idle").and_then(|d| push(c, s, stage, d, 0, "idle"))
            {
                c.error = Some(e);
            }
        }
    })
}
pub struct TownMenu {
    seat: Seat,
    stage: u32,
    actions: Vec<Value>,
    decision: Value,
}
/// Carousel menus for the labelled seats, taken before Craft steers.
pub fn town_menus(g: &mut Game, scripted: &[Seat]) -> Vec<TownMenu> {
    STATE.with(|v| {
        let mut state = v.borrow_mut();
        let Some(c) = state.as_mut().filter(|c| labelling(c, g)) else {
            return vec![];
        };
        let mut out = vec![];
        for &s in scripted {
            if !c.eligible[s] || !g.state.players[s].alive {
                continue;
            }
            let actions = menu(g, s);
            if actions.len() < 2 {
                continue;
            }
            match decision(c, g, s, &actions, "town") {
                Ok(decision) => out.push(TownMenu {
                    seat: s,
                    stage: g.state.stage_level as u32,
                    actions,
                    decision,
                }),
                Err(e) => c.error = Some(e),
            }
        }
        out
    })
}
/// Label each carousel menu with the target Craft steered toward, or advance when it left its avatar alone.
pub fn town_labels(menus: Vec<TownMenu>, steered: &[(Seat, f64, f64)]) {
    if menus.is_empty() {
        return;
    }
    STATE.with(|v| {
        let mut state = v.borrow_mut();
        let Some(c) = state.as_mut() else { return };
        for m in menus {
            let index = steered
                .iter()
                .find(|(s, _, _)| *s == m.seat)
                .and_then(|(_, x, y)| {
                    m.actions.iter().position(|a| {
                        a["type"] == "town"
                            && a["x"].as_f64() == Some(*x)
                            && a["y"].as_f64() == Some(*y)
                    })
                })
                .unwrap_or(0);
            if let Err(e) = push(c, m.seat, m.stage, m.decision, index, "town") {
                c.error = Some(e);
            }
        }
    })
}
