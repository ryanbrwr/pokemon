//! Matched-future rollouts from a shared, verified decision point in self-play.
use crate::{
    game::{
        Game, Seat,
        enums::{GamePhaseState, PkmProposition},
    },
    js::PolicyRandom,
    models::player::get_pokemon_at,
    training::{ActionOption, Learner, checkpoint_digest},
};
use serde_json::{Value, json};

pub struct PlanStreams<'a> {
    pub alternate: Option<&'a Learner>,
    stage: u32,
    opened: std::sync::Arc<std::sync::atomic::AtomicBool>,
    preparation: Option<crate::js::Rng>,
    future: crate::js::Rng,
}
impl PlanStreams<'_> {
    pub fn at_root(&self, g: &Game) -> bool {
        g.state.stage_level as u32 == self.stage && g.state.phase == GamePhaseState::PICK
    }
    pub fn rng(&mut self, g: &Game) -> Option<&mut crate::js::Rng> {
        if self.at_root(g) {
            self.preparation.as_mut()
        } else if self.opened.load(std::sync::atomic::Ordering::Relaxed) {
            Some(&mut self.future)
        } else {
            None
        }
    }
}
#[derive(Clone)]
pub struct Branch {
    pub stage: u32,
    pub phase: GamePhaseState,
    pub require: Vec<String>,
    pub option: Option<usize>,
    pub future: i32,
    pub signature: Option<Value>,
    pub candidates: Vec<Value>,
    pub place: f64,
    diagnostic: String,
    field_target: String,
    aligned: bool,
    successor: Option<f64>,
    sampled: usize,
    plan_root: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    commit: bool,
    fielded: usize,
    history_len: usize,
    combat: Option<Value>,
    draft: bool,
}
fn option_json(o: &ActionOption) -> Value {
    let mut v = json!({"kind":o.kind,"details":o.details});
    if !o.tokens.is_empty() {
        v["tokens"] = json!(o.tokens)
    }
    if !o.entities.is_empty() {
        v["entities"] = json!(o.entities)
    }
    if let Some(i) = o.move_intent {
        v["moveIntent"] = json!(i)
    }
    if let Some(x) = &o.late_board_effects {
        v["lateBoardEffects"] = json!(x)
    }
    if let Some(x) = o.imitation_kind {
        v["imitationKind"] = json!(x)
    }
    if let Some(x) = o.imitation_target {
        v["imitationTarget"] = json!(x)
    }
    if let Some(x) = &o.early_market {
        v["earlyMarket"] = json!(x)
    }
    if let Some(x) = &o.stage20_town_economy {
        v["stage20TownEconomy"] = json!(x)
    }
    if let Some(x) = &o.move_visit {
        v["moveVisit"] = json!(x)
    }
    if let Some(x) = o.bias {
        v["bias"] = json!(x)
    }
    if let Some(x) = o.kind_bias {
        v["kindBias"] = json!(x)
    }
    v
}
fn label(g: &Game, s: Seat, a: &Value) -> String {
    let p = &g.world.players[s];
    let gp = &g.state.players[s];
    let k = a["type"].as_str().unwrap_or("");
    let id = a["id"].as_str().unwrap_or_default();
    let index = a["index"].as_u64().unwrap_or(0) as usize;
    let xy = a["x"].as_f64().zip(a["y"].as_f64());
    let unit = p
        .board
        .keys()
        .into_iter()
        .find(|pid| g.world[*pid].id == id)
        .or_else(|| xy.and_then(|(x, y)| get_pokemon_at(&g.world, s, x as i32, y as i32)));
    let name = if k == "buy" || k == "remove" {
        gp.shop.get(index).map(|n| n.as_str())
    } else if let Some(c) = gp.choices.iter().find(|c| c.id == id) {
        c.pokemons
            .get(index)
            .map(|n| match n {
                PkmProposition::Pkm(n) => n.as_str(),
                PkmProposition::Duo(n) => n.as_str(),
            })
            .or_else(|| c.items.get(index).map(|i| i.as_str()))
    } else {
        xy.filter(|_| k == "town")
            .and_then(|(x, y)| {
                g.state
                    .floating_items
                    .iter()
                    .find(|p| p.x == x && p.y == y)
                    .map(|p| p.name.as_str())
                    .or_else(|| {
                        g.state
                            .portals
                            .iter()
                            .find(|p| p.x == x && p.y == y)
                            .map(|p| p.map.as_str())
                    })
            })
            .or_else(|| unit.map(|pid| g.world[pid].name.as_str()))
    };
    let mut words = vec![k.to_owned()];
    for x in [name, a["item"].as_str(), a["other"].as_str()]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
    {
        words.push(x.into())
    }
    if let Some((x, y)) = xy {
        words.push(format!("({x:.1}, {y:.1})"))
    }
    words.join(" ")
}
impl Branch {
    pub fn closes_preparation(&self, g: &Game) -> bool {
        self.commit
            && self.option.is_some()
            && self.signature.is_some()
            && self.stage == g.state.stage_level as u32
            && g.state.phase == GamePhaseState::PICK
    }
    pub fn before_fight(&mut self, g: &Game, seat: Seat) {
        if self.closes_preparation(g) {
            self.fielded = g.world.players[seat]
                .board
                .keys()
                .into_iter()
                .filter(|id| {
                    g.world[*id].position_y > 0
                        && crate::game::pokemon::does_count_for_team_size(g, *id)
                })
                .count();
            self.history_len = g.world.players[seat].history.len()
        }
    }
    pub fn after_fight(&mut self, g: &Game, seat: Seat, stage: u32) {
        let p = &g.world.players[seat];
        if self.commit
            && self.option.is_some()
            && self.signature.is_some()
            && stage == self.stage
            && self.combat.is_none()
            && p.history.len() > self.history_len
        {
            if let Some(last) = p.history.last() {
                self.combat =
                    Some(json!({"result":last.result,"life":p.life,"fielded":self.fielded}))
            }
        }
    }
    pub fn choose(
        &mut self,
        g: &mut Game,
        s: Seat,
        m: &Learner,
        state: &[f64],
        options: &[ActionOption],
        extra: &[f64],
        actions: &[Value],
        sample: usize,
        steering: Option<[f64; 2]>,
    ) -> Result<(usize, Option<[f64; 2]>), String> {
        if !self.diagnostic.is_empty()
            && self.option.is_some()
            && self.signature.is_some()
            && self.successor.is_none()
        {
            self.successor = Some(m.placement_estimate(state, extra)?);
        }
        if self.signature.is_some()
            || self.commit && actions[sample]["type"] != "advance"
            || g.state.stage_level as u32 != self.stage
            || g.state.phase != self.phase
            || self
                .require
                .iter()
                .any(|k| !actions.iter().any(|a| a["type"] == k.as_str()))
        {
            return Ok((sample, steering));
        }
        self.candidates=m.search_priors(state,options,extra,self.stage)?.into_iter().enumerate().map(|(i,p)|json!({"index":i,"kind":options[i].kind,"prior":p,"action":actions[i],"label":label(g,s,&actions[i])})).collect();
        if self.diagnostic == "field" {
            for c in &mut self.candidates {
                let a = &c["action"];
                if !matches!(a["type"].as_str(), Some("move" | "switch"))
                    || a["y"].as_f64().unwrap_or(0.) <= 0.
                {
                    continue;
                }
                let source = g.world.players[s]
                    .board
                    .keys()
                    .into_iter()
                    .find(|pid| a["id"] == g.world[*pid].id);
                if !source.is_some_and(|id| {
                    g.world[id].position_y == 0
                        && crate::game::pokemon::does_count_for_team_size(g, id)
                }) {
                    continue;
                }
                let target = get_pokemon_at(
                    &g.world,
                    s,
                    a["x"].as_i64().unwrap_or(0) as i32,
                    a["y"].as_i64().unwrap_or(0) as i32,
                );
                if target.is_none() {
                    c["boardChange"] = json!("field")
                } else if target
                    .is_some_and(|id| crate::game::pokemon::does_count_for_team_size(g, id))
                {
                    c["boardChange"] = json!("replace")
                }
            }
            if !self.candidates.iter().any(|c| {
                c["boardChange"].is_string()
                    && (self.field_target.is_empty() || c["boardChange"] == self.field_target)
            }) {
                return Ok((sample, steering));
            }
        }
        self.sampled = sample;
        if self.draft {
            for c in &mut self.candidates {
                c["features"] = json!(options[c["index"].as_u64().unwrap() as usize].details)
            }
        }
        self.candidates.sort_by(|a, b| {
            b["prior"]
                .as_f64()
                .unwrap()
                .total_cmp(&a["prior"].as_f64().unwrap())
        });
        let mut sig = vec![
            json!(state),
            json!(options.iter().map(option_json).collect::<Vec<_>>()),
            json!(
                self.candidates
                    .iter()
                    .map(|v| &v["label"])
                    .collect::<Vec<_>>()
            ),
        ];
        if !extra.is_empty() {
            sig.push(json!(extra))
        }
        self.signature = Some(Value::Array(sig));
        if let Some(opened) = &self.plan_root {
            opened.store(true, std::sync::atomic::Ordering::Relaxed);
            g.world
                .rng
                .swap_policy_random(Some(Box::new(PolicyRandom::Phase {
                    future: self.future,
                    primary: Some(self.stage as i32 * 3 + self.phase as i32),
                    states: Default::default(),
                })));
            return Ok((sample, steering));
        }
        let Some(i) = self.option else {
            return Ok((sample, steering));
        };
        if i >= actions.len() {
            return Err("search branch is no longer legal".into());
        }
        g.world
            .rng
            .swap_policy_random(Some(Box::new(if self.aligned {
                PolicyRandom::Phase {
                    future: self.future,
                    primary: None,
                    states: [(self.stage as i32 * 3 + self.phase as i32, self.future)]
                        .into_iter()
                        .collect(),
                }
            } else {
                PolicyRandom::Seed { state: self.future }
            })));
        Ok((
            i,
            if options[i].kind == "steer" {
                Some(m.search_steering(state, options, extra, i)?)
            } else {
                None
            },
        ))
    }
}
struct Draft<'a> {
    branch: Branch,
    model: &'a Learner,
    seat: Seat,
    at_command: bool,
}
impl Draft<'_> {
    fn choose(&mut self, g: &mut Game, s: Seat, id: &str) -> Result<Option<usize>, String> {
        if self.seat != s
            || self.branch.signature.is_some()
            || g.state.stage_level as u32 != self.branch.stage
            || g.state.phase != GamePhaseState::PICK
            || !g.state.players[s]
                .choices
                .iter()
                .any(|c| c.id == id && c.kind.as_str() == "legendary")
        {
            return Ok(None);
        }
        let mut actions = vec![json!({"type":"advance"})];
        actions.extend(
            super::actions::legal_actions(g, s)
                .into_iter()
                .filter(|a| a["type"] == "choice" && a["id"] == id),
        );
        if actions.len() < 3 {
            return Ok(None);
        }
        let options = super::features::action_features(g, s, &actions, false, false, false, false)?;
        let state = super::observation::observation(g, s);
        let doc = &self.model.document;
        let extra = if doc["encoder"][0].as_array().is_some_and(|r| r.len() > 18)
            || doc["critic"].as_array().is_some_and(|r| r.len() > 42)
        {
            super::observation::learner_board(g, s, self.model)
        } else {
            vec![]
        };
        let (i, _) = self.branch.choose(
            g, s, self.model, &state, &options, &extra, &actions, 0, None,
        )?;
        Ok(actions[i]["index"].as_u64().map(|v| v as usize))
    }
}
impl super::lobby::Hooks for Draft<'_> {
    fn finish(&mut self,g:&Game,_:&mut super::schedule::MatchResult)->Result<(),String>{
        self.branch.place=g.state.players[self.seat].rank;Ok(())
    }
    fn spending(&mut self, g: &mut Game, s: Seat) -> Result<crate::policy::SpendingIntent, String> {
        if !self.at_command {
            if let Some(id) = g.state.players[s].choices.first().map(|c| c.id.clone()) {
                if let Some(idx) = self.choose(g, s, &id)? {
                    crate::game::room::pick_choice(g, s, &id, idx, false);
                    if g.state.players[s].choices.iter().any(|c| c.id == id) {
                        return Err("native draft branch did not consume selection".into());
                    }
                }
            }
        }
        Ok(crate::policy::SpendingIntent::Craft)
    }
    fn draft(&mut self, g: &mut Game, s: Seat, id: &str) -> Result<Option<usize>, String> {
        if self.at_command {
            self.choose(g, s, id)
        } else {
            Ok(None)
        }
    }
}
pub struct Settings {
    path: String,
    output: Option<String>,
    seed: i64,
    seat: usize,
    stage: u32,
    phase: GamePhaseState,
    phase_name: String,
    actions: usize,
    futures: usize,
    offset: i64,
    workers: usize,
    require: Vec<String>,
    priority: Vec<String>,
    indices: Vec<usize>,
    ranked: bool,
    training: bool,
    diagnostic: String,
    field_target: String,
    aligned: bool,
    preference: bool,
    commit: bool,
    frozen: Option<String>,
    scripted: Option<String>,
    opening: bool,
    draft: Option<String>,
    at_command: bool,
    plans: usize,
    plan_paths: Vec<String>,
}
impl Settings {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut kv = std::collections::HashMap::new();
        for a in args {
            let (k, v) = a.split_once('=').unwrap_or((a.as_str(), ""));
            match k {
                "--rl-search"
                | "--output"
                | "--seed"
                | "--search-seat"
                | "--search-stage"
                | "--search-phase"
                | "--search-actions"
                | "--search-action-indices"
                | "--search-futures"
                | "--search-future-offset"
                | "--workers"
                | "--search-require-action"
                | "--search-require-actions"
                | "--search-prioritize"
                | "--search-draft-policy"
                | "--search-preparation-plans"
                | "--search-preparation-models"
                | "--search-diagnostic"
                | "--search-fielding-target"
                | "--search-frozen"
                | "--search-scripted"
                    if !v.is_empty() => {}
                "--search-ranked-targets"
                | "--search-training-example"
                | "--search-phase-aligned-futures"
                | "--search-preference-example"
                | "--search-draft-at-command"
                | "--search-audit-field-on-advance"
                | "--search-scripted-opening"
                    if v.is_empty() => {}
                _ => return Err(format!("unsupported live search option {a}")),
            }
            kv.insert(k, v);
        }
        let arg = |k, d| kv.get(k).copied().unwrap_or(d);
        let number = |k, d| arg(k, d).parse::<i64>().map_err(|_| format!("invalid {k}"));
        let nums = |k, d, min, max| {
            number(k, d).and_then(|x| {
                if (min..=max).contains(&x) {
                    Ok(x as usize)
                } else {
                    Err(format!("out of range {k}"))
                }
            })
        };
        let list = |k| {
            arg(k, "")
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let mut require = list("--search-require-actions");
        let mut priority = list("--search-require-action");
        require.extend(priority.clone());
        priority.extend(list("--search-prioritize"));
        let phase_name = arg("--search-phase", "pick");
        let phase = match phase_name {
            "pick" => GamePhaseState::PICK,
            "fight" => GamePhaseState::FIGHT,
            "town" => GamePhaseState::TOWN,
            _ => return Err("invalid search phase".into()),
        };
        let mut indices = vec![];
        for x in list("--search-action-indices") {
            let i = x.parse().map_err(|_| "invalid action index")?;
            if !indices.contains(&i) {
                indices.push(i)
            }
        }
        let diagnostic = arg("--search-diagnostic", "");
        let field_target = arg("--search-fielding-target", "");
        let aligned = kv.contains_key("--search-phase-aligned-futures");
        let preference = kv.contains_key("--search-preference-example");
        let frozen = kv.get("--search-frozen").map(|s| s.to_string());
        let scripted = kv.get("--search-scripted").map(|s| s.to_string());
        let opening = kv.contains_key("--search-scripted-opening");
        let commit = kv.contains_key("--search-audit-field-on-advance");
        if commit
            && (diagnostic != "field"
                || field_target != "field"
                || preference
                || !indices.is_empty()
                || crate::game::data::game_data()
                    .pve_stages
                    .get(number("--search-stage", "1")?.to_string())
                    .is_some())
        {
            return Err("field commit audit requires a PvP empty-slot field target".into());
        }
        let training = kv.contains_key("--search-training-example") || preference;
        let draft = kv.get("--search-draft-policy").map(|s| s.to_string());
        let at_command = kv.contains_key("--search-draft-at-command");
        if at_command && draft.is_none()
            || draft.is_some()
                && (phase != GamePhaseState::PICK || !diagnostic.is_empty() || training)
        {
            return Err(
                "draft search requires scripted preparation and a direct action comparison".into(),
            );
        }
        let plans = nums("--search-preparation-plans", "0", 0, 8)?;
        let plan_paths = list("--search-preparation-models");
        if (plans > 0 && (plans < 2 || !opening || diagnostic != "plans" || preference))
            || (!plan_paths.is_empty() && plan_paths.len() + 1 != plans)
            || (diagnostic == "plans" && plans == 0)
        {
            return Err("invalid preparation plan configuration".into());
        }
        if !matches!(diagnostic, "" | "economy" | "field" | "items" | "plans")
            || !diagnostic.is_empty()
                && (phase != GamePhaseState::PICK
                    || kv.contains_key("--search-training-example")
                    || number("--search-actions", "6")? < if diagnostic == "items" { 3 } else { 5 })
            || (aligned || preference || frozen.is_some()) && diagnostic.is_empty()
            || preference && !indices.is_empty()
            || frozen.is_some() != scripted.is_some()
            || opening && (frozen.is_none() || number("--search-stage", "1")? < 2)
            || !field_target.is_empty()
                && (diagnostic != "field" || !matches!(field_target, "field" | "replace"))
        {
            return Err("invalid diagnostic search options".into());
        }
        let kinds: &[&str] = match diagnostic {
            "economy" => &["reroll", "xp", "advance"],
            "items" => &["equip", "combine", "advance"],
            "field" => &["field", "replace", "advance"],
            _ => &[],
        };
        priority.splice(
            list("--search-require-action").len()..list("--search-require-action").len(),
            kinds.iter().map(|s| s.to_string()),
        );
        if diagnostic == "economy" {
            require.extend(["xp".to_string(), "reroll".to_string()])
        }
        if diagnostic == "items" {
            require.push("equip".into())
        }

        if training && (phase != GamePhaseState::PICK || !kv.contains_key("--output")) {
            return Err("search training requires pick phase and output".into());
        }
        Ok(Self {
            path: kv
                .get("--rl-search")
                .ok_or("missing --rl-search")?
                .to_string(),
            output: kv.get("--output").map(|s| s.to_string()),
            seed: number("--seed", "852079")?,
            seat: nums("--search-seat", "0", 0, 7)?,
            stage: nums("--search-stage", "1", 0, 60)? as u32,
            phase,
            phase_name: phase_name.into(),
            actions: nums("--search-actions", "6", 1, 64)?,
            futures: nums("--search-futures", "6", 2, 128)?,
            offset: nums("--search-future-offset", "0", 0, 9_007_199_254_740_991)? as i64,
            workers: nums("--workers", "8", 1, 24)?,
            require,
            priority,
            indices,
            ranked: kv.contains_key("--search-ranked-targets"),
            training,
            diagnostic: diagnostic.into(),
            field_target: field_target.into(),
            aligned,
            preference,
            commit,
            frozen,
            scripted,
            opening,
            plans,
            plan_paths,
            draft,
            at_command,
        })
    }
}
pub fn run(args: &[String]) -> Result<Value, String> {
    use super::{
        actors::{Actor, Actors},
        lobby,
        schedule::parallel,
        validation::config,
    };
    use crate::{
        policy::Policy,
        training::{Decode, write_checkpoint, write_json_file},
    };
    use std::path::Path;
    let q = Settings::parse(args)?;
    let learner = Learner::load(Path::new(&q.path))?;
    let policy = Policy::default();
    let frozen = q
        .frozen
        .as_ref()
        .map(|p| Learner::load(Path::new(p)))
        .transpose()?;
    let scripted = q
        .scripted
        .as_ref()
        .map(|p| super::validation::entrant(Path::new(p), "craft"))
        .transpose()?;
    let mut roles = [0u8; 8];
    if frozen.is_some() {
        let mut others = vec![1, 1, 1, 2, 2, 2, 2];
        super::schedule::shuffle(
            &mut others,
            &mut crate::js::Rng::new(q.seed as i32 ^ 0x5e6d),
        );
        for (i, slot) in roles.iter_mut().enumerate() {
            if i != q.seat {
                *slot = others.pop().unwrap()
            }
        }
    }
    let seats = std::array::from_fn(|i| match roles[i] {
        1 => ("frozen", &policy),
        2 => ("craft", &scripted.as_ref().unwrap().0),
        _ => (
            "learner",
            if q.opening {
                &scripted.as_ref().unwrap().0
            } else {
                &policy
            },
        ),
    });
    let plan_models = q
        .plan_paths
        .iter()
        .map(|p| Learner::load(Path::new(p)))
        .collect::<Result<Vec<_>, _>>()?;
    let draft = q
        .draft
        .as_ref()
        .map(|p| super::validation::entrant(Path::new(p), "draft-search"))
        .transpose()?;
    let mut cfg = config()?;
    let rollout = |cfg: &mut crate::game::driver::GameConfig,
                   option,
                   future,
                   plan: Option<usize>| {
        let mut actors = Actors::default();
        actors.seats = std::array::from_fn(|s| {
            if roles[s] == 2 {
                return None;
            }
            Some(Actor::new(
                if roles[s] == 1 {
                    frozen.as_ref().unwrap()
                } else {
                    &learner
                },
                Decode {
                    best_within_kind: q.ranked || roles[s] == 1,
                    ..Decode::default()
                },
                q.seed,
                s,
            ))
        });
        let opened = plan.map(|_| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        if let Some(number) = plan {
            for (s, a) in actors.seats.iter_mut().enumerate() {
                let Some(a) = a else { continue };
                let salt = (s as i32 + 1).wrapping_mul(132127);
                let alternate = (s == q.seat && number > 0)
                    .then(|| plan_models.get(number - 1))
                    .flatten();
                a.plan = Some(PlanStreams {
                    alternate,
                    stage: q.stage,
                    opened: opened.clone().unwrap(),
                    preparation: (s == q.seat && number > 0 && alternate.is_none()).then(|| {
                        crate::js::Rng::new(
                            q.seed as i32 ^ salt ^ (number as i32).wrapping_mul(0x6d2b79f5),
                        )
                    }),
                    future: crate::js::Rng::new(future ^ salt),
                });
            }
        }
        if q.opening {
            actors.seats[q.seat]
                .as_mut()
                .unwrap()
                .episode
                .actor_start_stage = Some(q.stage);
        }
        actors.seats[q.seat].as_mut().unwrap().search = Some(Branch {
            stage: q.stage,
            phase: q.phase,
            require: q.require.clone(),
            option,
            future,
            signature: None,
            candidates: vec![],
            place: 0.,
            diagnostic: q.diagnostic.clone(),
            field_target: q.field_target.clone(),
            aligned: q.aligned,
            successor: None,
            sampled: 0,
            plan_root: opened,
            commit: q.commit,
            combat: None,
            draft: q.draft.is_some(),
            fielded: 0,
            history_len: 0,
        });
        if let Some((p, _)) = &draft {
            let mut guard = Draft {
                branch: actors.seats[q.seat]
                    .as_mut()
                    .unwrap()
                    .search
                    .take()
                    .unwrap(),
                model: &learner,
                seat: q.seat,
                at_command: q.at_command,
            };
            let mut scripted_actors = Actors::default();
            lobby::run_with_hooks(cfg,q.seed,[("draft-search",p);8],&mut scripted_actors,&mut guard)?;
            if guard.branch.signature.is_none() {
                return Err(String::from("search decision not reached"));
            }
            return Ok(guard.branch);
        }
        lobby::run(cfg, q.seed, seats, &mut actors)?;
        let a = actors.seats[q.seat].as_mut().unwrap();
        let mut branch = a.search.take().unwrap();
        branch.place = a.episode.place;
        if branch.signature.is_none() {
            return Err(String::from("search decision not reached"));
        }
        Ok(branch)
    };
    let root = rollout(&mut cfg, None, 0, None)?;
    let sig = root.signature.as_ref().unwrap();
    let hash = checkpoint_digest(sig)?;
    let seeds: Vec<_> = (0..q.futures)
        .map(|i| {
            (q.seed as i32).wrapping_add(873211i32.wrapping_mul((q.offset + i as i64 + 1) as i32))
        })
        .collect();
    if q.plans > 0 {
        let places = parallel(q.plans * seeds.len(), q.workers, &cfg, |job, cfg| {
            let b = rollout(cfg, None, seeds[job / q.plans], Some(job % q.plans))?;
            if b.signature.as_ref() != Some(sig) {
                return Err("preparation plans reached different roots".into());
            }
            Ok(b.place)
        })?;
        let placements: Vec<Vec<f64>> = (0..q.plans)
            .map(|i| places.iter().skip(i).step_by(q.plans).copied().collect())
            .collect();
        let split = q.futures / 2;
        let sum = |s: &[f64]| s.iter().sum::<f64>();
        let selected = (0..q.plans)
            .min_by(|&a, &b| sum(&placements[a][..split]).total_cmp(&sum(&placements[b][..split])))
            .unwrap();
        let gain = (sum(&placements[0][split..]) - sum(&placements[selected][split..]))
            / (q.futures - split) as f64;
        use sha2::{Digest, Sha256};
        let hashes = q
            .plan_paths
            .iter()
            .map(|p| {
                std::fs::read(p)
                    .map(|v| format!("{:x}", Sha256::digest(v)))
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let summary = json!({"seed":q.seed,"seat":q.seat,"stage":q.stage,"rootHash":hash,"diagnostic":"plans","scriptedOpening":true,"mixedOpponents":true,"phaseAlignedFutures":true,"futuresPerAction":q.futures,"futureSeeds":seeds,"placements":placements,"selected":selected,"holdoutPlacementGain":gain,"preparationModelHashes":hashes});
        if let Some(out) = &q.output {
            std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
            write_checkpoint(&Path::new(out).join("rl-search.json"), &summary)?
        }
        return Ok(summary);
    }
    let mut selected = vec![];
    if q.commit {
        selected.push(
            root.candidates
                .iter()
                .position(|c| c["kind"] == "advance")
                .ok_or("missing advance")?,
        );
        selected.push(
            root.candidates
                .iter()
                .position(|c| c["boardChange"] == "field")
                .ok_or("missing field action")?,
        )
    } else if !q.indices.is_empty() {
        for &idx in &q.indices {
            selected.push(
                root.candidates
                    .iter()
                    .position(|c| c["index"] == idx)
                    .ok_or("illegal search index")?,
            )
        }
    } else {
        if !q.diagnostic.is_empty() {
            selected.push(
                root.candidates
                    .iter()
                    .position(|c| c["index"] == root.sampled)
                    .unwrap(),
            );
        }
        for k in &q.priority {
            if let Some(i) = root
                .candidates
                .iter()
                .position(|c| c["kind"] == k.as_str() || c["boardChange"] == k.as_str())
            {
                if !selected.contains(&i) {
                    selected.push(i)
                }
            }
        }
        let mut represented = std::collections::HashSet::new();
        for (i, c) in root.candidates.iter().enumerate() {
            let k = if c["kind"] == "town" {
                c["label"].as_str().unwrap().split(" (").next().unwrap()
            } else {
                c["kind"].as_str().unwrap()
            };
            if represented.insert(k) && !selected.contains(&i) {
                selected.push(i)
            }
        }
        for i in 0..root.candidates.len() {
            if !selected.contains(&i) {
                selected.push(i)
            }
        }
        selected.truncate(q.actions)
    }
    let mut scores: Vec<_> = selected
        .iter()
        .map(|&i| root.candidates[i].clone())
        .collect();
    let progress = std::sync::Mutex::new(vec![vec![None; scores.len()]; seeds.len()]);
    if let Some(out) = &q.output {
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    }
    let results = parallel(seeds.len() * scores.len(), q.workers, &cfg, |job, cfg| {
        let i = job % scores.len();
        let b = rollout(
            cfg,
            Some(scores[i]["index"].as_u64().unwrap() as usize),
            seeds[job / scores.len()],
            None,
        )?;
        if b.signature.as_ref() != Some(sig) {
            return Err("branch root signature diverged".into());
        }
        if q.commit && b.combat.is_none() {
            return Err("branch game did not emit combat result".into());
        }
        let result = (b.place as usize, b.successor.unwrap_or(b.place), b.combat);
        if let Some(out) = &q.output {
            let mut rows = progress
                .lock()
                .map_err(|_| "search progress lock poisoned")?;
            let future = job / scores.len();
            rows[future][i] = Some(result.clone());
            if rows[future].iter().all(Option::is_some) {
                let complete: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.iter().all(Option::is_some))
                    .collect();
                let mut partial = scores.clone();
                for (i, c) in partial.iter_mut().enumerate() {
                    c["placements"] = json!(
                        complete
                            .iter()
                            .map(|(_, r)| r[i].as_ref().unwrap().0)
                            .collect::<Vec<_>>()
                    );
                    if q.commit {
                        c["nextCombat"] = json!(
                            complete
                                .iter()
                                .map(|(_, r)| &r[i].as_ref().unwrap().2)
                                .collect::<Vec<_>>()
                        )
                    }
                    if !q.diagnostic.is_empty() {
                        c["successorPlaces"] = json!(
                            complete
                                .iter()
                                .map(|(_, r)| r[i].as_ref().unwrap().1)
                                .collect::<Vec<_>>()
                        )
                    }
                }
                write_checkpoint(
                    &Path::new(out).join("rl-search-progress.json"),
                    &json!({"seed":q.seed,"seat":q.seat,"stage":q.stage,"rootHash":hash,"futureSeeds":complete.iter().map(|(i,_)|seeds[*i]).collect::<Vec<_>>(),"scores":partial}),
                )?;
            }
        }
        Ok(result)
    })?;
    let count = scores.len();
    for (i, c) in scores.iter_mut().enumerate() {
        c["placements"] = json!(
            results
                .iter()
                .skip(i)
                .step_by(count)
                .map(|r| r.0)
                .collect::<Vec<_>>()
        )
    }
    if q.commit {
        for (i, c) in scores.iter_mut().enumerate() {
            c["nextCombat"] = json!(
                results
                    .iter()
                    .skip(i)
                    .step_by(count)
                    .map(|r| &r.2)
                    .collect::<Vec<_>>()
            )
        }
    }
    if !q.diagnostic.is_empty() {
        for (i, c) in scores.iter_mut().enumerate() {
            c["successorPlaces"] = json!(
                results
                    .iter()
                    .skip(i)
                    .step_by(count)
                    .map(|r| r.1)
                    .collect::<Vec<_>>()
            )
        }
    }
    if let Some(out) = &q.output {
        let out = Path::new(out);
        if q.training {
            if scores.len() < 2 {
                return Err("search learning requires two branches".into());
            }
            let mut tape = json!({"version":2,"checkpointHash":checkpoint_digest(&learner.document)?,"rootHash":hash,"stage":q.stage,"state":sig[0],"options":sig[1],"evaluatedIndices":scores.iter().map(|s|&s["index"]).collect::<Vec<_>>(),"futureSeeds":seeds,"placements":scores.iter().map(|s|&s["placements"]).collect::<Vec<_>>(),"futureMode":"sequential"});
            if sig.as_array().unwrap().len() > 3 {
                tape["criticInput"] = sig[3].clone()
            }
            if q.preference {
                tape["baselineOption"] = json!(root.sampled)
            }
            if q.aligned {
                tape["futureMode"] = json!("phase-aligned")
            }
            write_json_file(&out.join("rl-search-training.json"), &tape, false)?
        }
    }
    for c in &mut scores {
        let places = c["placements"].as_array().unwrap();
        let mut counts = [0; 8];
        let mut sum = 0;
        for p in places {
            let n = p.as_u64().unwrap() as usize;
            counts[n - 1] += 1;
            sum += n
        }
        c["placementCounts"] = json!(counts);
        c["meanPlace"] = json!(sum as f64 / q.futures as f64)
    }
    scores.sort_by(|a, b| {
        a["meanPlace"]
            .as_f64()
            .unwrap()
            .total_cmp(&b["meanPlace"].as_f64().unwrap())
            .then_with(|| {
                b["prior"]
                    .as_f64()
                    .unwrap()
                    .total_cmp(&a["prior"].as_f64().unwrap())
            })
    });
    let mut summary = json!({"seed":q.seed,"seat":q.seat,"stage":q.stage,"phase":q.phase_name,"rootHash":hash,"draftAtCommand":q.at_command,"rankedTargets":q.ranked,"legalActions":root.candidates.len(),"futuresPerAction":q.futures,"futureSeeds":seeds,"best":scores[0],"alternatives":scores[1..]});
    if !q.diagnostic.is_empty() {
        summary["diagnostic"] = json!(q.diagnostic);
        summary["policyIndex"] = json!(root.sampled);
        if !q.field_target.is_empty() {
            summary["fieldingTarget"] = json!(q.field_target)
        }
        if q.commit {
            summary["commitFieldAudit"] = json!(true)
        }
        if q.aligned {
            summary["phaseAlignedFutures"] = json!(true)
        }
        if q.frozen.is_some() {
            summary["mixedOpponents"] = json!(true)
        }
        if q.opening {
            summary["scriptedOpening"] = json!(true)
        }
    }
    if let Some(out) = &q.output {
        write_checkpoint(&Path::new(out).join("rl-search.json"), &summary)?
    }
    Ok(summary)
}
