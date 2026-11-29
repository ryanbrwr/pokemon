//! Post-preparation board and per-round opponent diagnostics from native lobbies.
use crate::{
    data::data,
    enums::synergy_given_by_item,
    enums::{ITEM_COMPONENTS, Rarity},
    game::{Game, Seat, room, utils::max_team_size},
    policy::Policy,
};
use serde_json::{Map, Value, json};
#[derive(Default, Clone, Copy)]
pub struct Options {
    pub craft_parity:bool,pub craft_probe:bool,pub craft_targets:bool,pub craft_trajectory:bool,pub craft_units:bool,pub fight_stops:bool,pub craft_from:Option<u32>,pub craft_through:Option<u32>,pub craft_prelude:u32,
    /// Also label Craft's carousel steering and its idle fight and timer states, and write craft-units.jsonl.gz.
    pub craft_clone: bool,
    /// DAgger: the learner plays, and Craft labels every state it reaches (actors.rs, control.rs craft_choice).
    pub dagger: bool,
    pub rounds: bool,
    pub stage_matched: bool,
    /// Bit n set: fight real boards at stage n only. Zero: every stage.
    pub matched_stages: u64,
    pub context_effects:bool,pub item_effects:bool,pub unit_effects:bool,pub item_study:bool,
    pub diagnostics: bool,
    pub gold: bool,
    pub actions: bool,
    pub visits: bool,
    pub critic: bool,
    pub critic_features: bool,
    pub finals: bool,
    pub stages: bool,
    pub anchor_training: bool,
    pub anchor_boards: bool,
    pub ablation: bool,
    pub graded: bool,
    pub final_brackets: bool,
    pub boards: bool,
    pub both: bool,
}
impl Options {
    pub fn validate_craft(&self,full_evaluation:bool,fixed_opponent:bool,participation:f64,actor_start:u32)->Result<(),String>{
        let from=self.craft_from.unwrap_or(1);let through=self.craft_through.unwrap_or(60);
        if from<1||from>through||through>60{return Err("Craft trajectory capture requires ordered stages from 1 to 60".into());}
        if self.craft_units&&!self.craft_trajectory{return Err("Unit context requires Craft trajectory capture".into());}
        if self.craft_trajectory&&(!full_evaluation||!fixed_opponent||participation!=1.||actor_start==0&&!self.dagger){return Err("Craft trajectory capture requires direct checkpoint evaluation with a fixed scripted opening".into());}
        if self.craft_prelude>16||self.craft_prelude>0&&(!self.craft_trajectory||through>=actor_start){return Err("Craft trajectory prelude must precede actor takeover and use at most 16 decisions".into());}Ok(())
    }

    pub fn argument(&mut self, flag: &str) -> bool {
        if let Some(list) = flag.strip_prefix("--stage-matched-stages=") {
            self.stage_matched = true;
            // '/' separates stages inside an arena arm, where commas separate the arm's options.
            for stage in list.split([',', '/']) {
                let Ok(n) = stage.parse::<u32>() else { return false };
                if n >= 64 { return false }
                self.matched_stages |= 1 << n;
            }
            return true;
        }
        if let Some((k,v))=flag.split_once('=') && let Ok(n)=v.parse::<u32>(){match k{"--capture-craft-trajectory-from-stage"=>self.craft_from=Some(n),"--capture-craft-trajectory-through-stage"=>self.craft_through=Some(n),"--capture-craft-trajectory-prelude-actions"=>self.craft_prelude=n,_=>return false};return true;}
        match flag {
            "--capture-craft-parity"=>self.craft_parity=true,
            "--capture-craft-probe"=>{self.craft_parity=true;self.craft_probe=true;},
            "--capture-craft-targets"=>{self.craft_parity=true;self.craft_probe=true;self.craft_targets=true;},
            "--capture-craft-trajectory"=>self.craft_trajectory=true,
            "--capture-craft-clone"=>{self.craft_trajectory=true;self.craft_clone=true;},
            "--capture-dagger"=>{self.craft_trajectory=true;self.craft_clone=true;self.dagger=true;},
            "--capture-craft-units"=>self.craft_units=true,
            "--capture-fight-stops"=>self.fight_stops=true,
            "--anchor-ablation" => {
                self.ablation = true;
                self.anchor_boards = true;
            }
            "--anchor-graded" => {
                self.graded = true;
                self.anchor_boards = true;
            }
            "--capture-anchor-boards" => self.anchor_boards = true,
            "--final-brackets" => self.final_brackets = true,
            "--capture-action-audit" => self.actions = true,
            "--capture-prep-state-visits" => self.visits = true,
            "--capture-critic" => self.critic = true,
            "--capture-critic-features" => {
                self.critic = true;
                self.critic_features = true;
            }
            "--capture-gold" => self.gold = true,
            "--diagnostics" => self.diagnostics = true,
            "--capture-finals" => self.finals = true,
            "--capture-stages" => self.stages = true,
            "--item-study"=>self.item_study=true,"--item-effects"=>self.item_effects=true,"--context-effects"=>self.context_effects=true,"--unit-effects"=>self.unit_effects=true,
            "--stage-matched" => self.stage_matched = true,
            "--capture-opponent-rounds" => self.rounds = true,
            "--capture-board-audit" => self.boards = true,
            "--capture-both-board-audits" => {
                self.boards = true;
                self.both = true;
            }
            _ => return false,
        }
        true
    }
}
#[derive(Default)]
pub struct Capture {
    boards: Map<String, Value>,
    rounds: Vec<Value>,
    history: [usize; 8],
    stages: Map<String, Value>,
    pve: Map<String, Value>,
    stage_boards: Map<String, Value>,
    finals: [Option<Value>; 8],
}
pub(super) fn board(g: &mut Game, s: Seat, policy: &str) -> Value {
    let count = room::get_team_size(g, s);
    let p = &g.world.players[s];
    let active = p
        .board
        .keys()
        .into_iter()
        .filter(|&id| g.world[id].position_y > 0)
        .collect::<Vec<_>>();
    let items = active
        .iter()
        .flat_map(|&id| g.world[id].items.values())
        .collect::<Vec<_>>();
    let components = items.iter().filter(|i| ITEM_COMPONENTS.contains(i)).count();
    let depths = p
        .synergies
        .entries()
        .into_iter()
        .map(|(t, n)| {
            data()
                .synergy_thresholds
                .get(&t)
                .map_or(0, |v| v.iter().filter(|t| **t <= n).count())
        })
        .collect::<Vec<_>>();
    json!({"policy":policy,"life":p.life,"level":p.level,"xp":p.experience,"gold":p.money,"field":active.len(),"stars":active.iter().map(|&id|g.world[id].stars).sum::<f64>(),"legendary":active.iter().filter(|&&id|g.world[id].rarity==Rarity::LEGENDARY).count(),"completedItems":items.len()-components,"fieldComponents":components,"traitItems":items.iter().filter(|&&i|synergy_given_by_item(i).is_some()).count(),"unequipped":p.items.len(),"bench":p.board.keys().len()-active.len(),"tiers":depths.iter().sum::<usize>(),"deepTraits":depths.iter().filter(|&&d|d>=3).count(),"seat":s,"countedField":count,"capacity":max_team_size(p.level,g.state.special_game_rule)})
}
impl Capture {
    pub fn prepared(&mut self, g: &mut Game, entrants: &[(&str, &Policy); 8], options: &Options) {
        let stage = g.state.stage_level as u32;
        if !options.boards
            || ![4, 5, 6, 7, 8, 9, 10, 13, 17, 18, 20, 21, 22, 23].contains(&stage)
            || self.boards.contains_key(&stage.to_string())
        {
            return;
        }
        let mut rows = vec![];
        for (s, (id, _)) in entrants.iter().enumerate() {
            if g.state.players[s].alive && (options.both || *id == "challenger") {
                rows.push(board(g, s, id));
            }
        }
        self.boards.insert(stage.to_string(), json!(rows));
    }
    pub fn rounds(&mut self, g: &Game, entrants: &[(&str, &Policy); 8], stage: u32) {
        for (s, (id, _)) in entrants.iter().enumerate() {
            if *id != "challenger" {
                continue;
            }
            let h = &g.world.players[s].history;
            if h.len() == self.history[s] {
                continue;
            }
            self.history[s] = h.len();
            if let Some(h) = h.last()
                && g.seat_of(&h.id)
                    .is_some_and(|o| entrants[o].0 == "incumbent")
                && !h.name.starts_with("Ghost of ")
            {
                self.rounds.push(json!({"stage":stage,"result":h.result}));
            }
        }
    }
    pub fn finish_rounds(&mut self, extra: &mut Map<String, Value>, opt: &Options) {
        if opt.rounds {
            extra.insert(
                "opponentRounds".into(),
                Value::Array(std::mem::take(&mut self.rounds)),
            );
        }
    }
    pub fn finish_boards(&mut self, extra: &mut Map<String, Value>, opt: &Options) {
        if opt.boards {
            extra.insert(
                "preFightBoards".into(),
                Value::Object(std::mem::take(&mut self.boards)),
            );
        }
    }
}

pub(super) fn side(g: &Game, s: Seat) -> Value {
    let captured = crate::policy::capture_side(g, s);
    let units=captured.units.iter().map(|u|json!({"id":u.id,"name":u.name,"x":u.x,"y":u.y,"stars":u.stars,"items":u.items,"types":u.types,"dishes":u.dishes,"skill":u.skill,"passive":u.passive,"stats":u.stats,"values":u.values})).collect::<Vec<_>>();
    let mut result = json!({"name":captured.name,"elo":captured.elo});
    if let Some(role) = g.state.players[s].role {
        result["role"] = json!(role.as_str());
    }
    result.as_object_mut().unwrap().extend(json!({"items":captured.items,"lightX":captured.light_x,"lightY":captured.light_y,"level":captured.level,"region":g.world.players[s].map,"fairyWands":captured.fairy_wands,"bonuses":captured.bonuses,"units":units}).as_object().unwrap().clone());
    result
}
impl Capture {
    pub fn first_prep(&mut self, g: &mut Game, entrants: &[(&str, &Policy); 8], opt: &Options) {
        let stage = g.state.stage_level as u32;
        if opt.diagnostics && [16, 20, 24, 28].contains(&stage) {
            let rows = (0..g.seats())
                .filter(|&s| g.state.players[s].alive)
                .collect::<Vec<_>>()
                .into_iter()
                .map(|s| {
                    let mut metrics = board(g, s, entrants[s].0);
                    for k in ["seat", "countedField", "capacity"] {
                        metrics.as_object_mut().unwrap().shift_remove(k);
                    }
                    metrics
                })
                .collect::<Vec<_>>();
            self.stages.insert(stage.to_string(), json!(rows));
        }
        if opt.stages && [24, 28].contains(&stage) {
            self.stage_boards.insert(
                stage.to_string(),
                json!(
                    (0..g.seats())
                        .filter(|&s| g.state.players[s].alive)
                        .map(|s| json!({"policy":entrants[s].0,"side":side(g,s)}))
                        .collect::<Vec<_>>()
                ),
            );
        }
    }
    pub fn final_prep(&mut self, g: &Game, entrants: &[(&str, &Policy); 8], opt: &Options) {
        if !opt.finals {
            return;
        }
        for (s, (id, _)) in entrants.iter().enumerate() {
            if !g.state.players[s].alive {
                continue;
            }
            let p = &g.world.players[s];
            let units = p
                .board
                .keys()
                .into_iter()
                .filter(|&id| crate::game::pokemon::does_count_for_team_size(g, id))
                .collect::<Vec<_>>();
            let capacity = max_team_size(p.level, g.state.special_game_rule);
            let empty = (capacity
                - units
                    .iter()
                    .filter(|&&id| g.world[id].position_y > 0)
                    .count() as f64)
                .max(0.);
            let ready = units
                .iter()
                .filter(|&&id| {
                    g.world[id].position_y == 0 && crate::game::pokemon::can_be_placed(g, id)
                })
                .count() as f64;
            self.finals[s] = Some(
                json!({"stage":g.state.stage_level,"side":side(g,s),"emptySlots":empty,"fillableSlots":empty.min(ready),"policy":id}),
            );
        }
    }
    pub fn pve_result(
        &mut self,
        g: &Game,
        entrants: &[(&str, &Policy); 8],
        stage: u32,
        alive: &[Seat],
    ) {
        if self.pve.contains_key(&stage.to_string())
            || crate::game::data::game_data()
                .pve_stages
                .get(stage.to_string())
                .is_none()
        {
            return;
        }
        self.pve.insert(stage.to_string(),json!(alive.iter().filter_map(|&s|Some(json!({"policy":entrants[s].0,"outcome":g.world.players[s].history.last()?.result}))).collect::<Vec<_>>()));
    }
    pub fn diagnostics(&mut self, opt: &Options) -> Map<String, Value> {
        let mut m = Map::new();
        if opt.diagnostics {
            m.insert(
                "stages".into(),
                Value::Object(std::mem::take(&mut self.stages)),
            );
            m.insert(
                "pveResults".into(),
                Value::Object(std::mem::take(&mut self.pve)),
            );
        }
        m
    }
    pub fn finish_stages(&mut self, out: &mut Map<String, Value>, opt: &Options) {
        if opt.stages {
            out.insert(
                "stageBoards".into(),
                Value::Object(std::mem::take(&mut self.stage_boards)),
            );
        }
    }
    pub fn finish_finals(&mut self, out: &mut Map<String, Value>, opt: &Options, g: &Game) {
        if !opt.finals {
            return;
        }
        let finals = self
            .finals
            .iter_mut()
            .enumerate()
            .filter_map(|(s, slot)| {
                let mut row = slot.take()?;
                row["place"] = json!(g.state.players[s].rank);
                Some(row)
            })
            .collect::<Vec<_>>();
        out.insert("finalBoards".into(), json!(finals));
        out.insert("finalCaptureTiming".into(), json!("pre-combat"));
        out.insert(
            "finalRule".into(),
            json!(g.state.special_game_rule.map(|r| r.as_str())),
        );
    }
}
