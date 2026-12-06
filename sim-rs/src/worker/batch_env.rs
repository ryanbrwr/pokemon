//! Multi-threaded, zero-copy batched full-match environment for external RL policies.
//!
//! Each worker thread owns its assigned `!Send` `Game` rooms. `BatchEnv` dispatches actions
//! across threads in parallel and writes compact `f32`/`i32`/`u8` tensors directly into
//! caller-provided contiguous buffers (e.g., NumPy arrays via C ABI).

use crate::{
    enums::Pkm,
    game::{
        Game, Seat,
        driver::{GameConfig, new_game},
        enums::GamePhaseState,
        live_tick, mini_game, pokemon,
    },
    policy::{Plan, Policy},
    training::{
        KINDS,
        rich::{GLOBAL as RICH_GLOBAL, GROUP_LIMITS, GROUPS, UNIT as RICH_UNIT},
    },
    worker::{
        actions::{Action, ActionView, legal_action_list},
        actors::{Actors, perform},
        control::{craft_choice, craft_choice_stage},
        features::action_features,
        lobby::{deal, drive, prepare, steer},
        observation::observation,
        rich_observation::rich_observation,
    },
};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

/// Core state (18) + rich global features (354).
pub const GLOBAL_DIM: usize = 18 + RICH_GLOBAL;
/// Maximum entity tokens per observation (own board + bench + shop + 7 rival boards).
pub const MAX_ENTITIES: usize = 128;
/// Features per entity token (61 static + 30 dynamic from `rich_observation`).
pub const ENTITY_DIM: usize = RICH_UNIT;
/// Maximum legal actions exposed per decision.
pub const MAX_ACTIONS: usize = 384;
/// Continuous features per legal action (24 details + 16 entity deltas).
pub const ACTION_FEAT_DIM: usize = 56;
/// Number of native action kinds (`training::KINDS`).
pub const NUM_ACTION_KINDS: usize = KINDS.len();

/// Packed per-slot observation + step result written by each worker thread.
#[derive(Clone, Debug)]
pub struct SlotOutput {
    pub global: [f32; GLOBAL_DIM],
    pub entities: Vec<f32>,          // MAX_ENTITIES * ENTITY_DIM
    pub entity_group: [i32; MAX_ENTITIES],
    pub entity_count: i32,
    pub action_feats: Vec<f32>,      // MAX_ACTIONS * ACTION_FEAT_DIM
    pub action_kind: [i32; MAX_ACTIONS],
    pub action_entity_idx: [i32; MAX_ACTIONS],
    pub action_target_hex: [i32; MAX_ACTIONS],
    pub action_count: i32,
    pub stage: i32,
    pub phase: i32,
    pub seat: i32,
    pub life: f32,
    pub done: u8,
    pub placement: i32,
    pub reward: f32,
    pub round_hp_delta: f32,
    pub round_result: i32,
    pub teacher_action: i32,
    pub teacher_steer: [f32; 2],
    pub all_placements: [i32; 8],
}

impl SlotOutput {
    pub fn empty() -> Self {
        Self {
            global: [0.0; GLOBAL_DIM],
            entities: vec![0.0; MAX_ENTITIES * ENTITY_DIM],
            entity_group: [-1; MAX_ENTITIES],
            entity_count: 0,
            action_feats: vec![0.0; MAX_ACTIONS * ACTION_FEAT_DIM],
            action_kind: [-1; MAX_ACTIONS],
            action_entity_idx: [-1; MAX_ACTIONS],
            action_target_hex: [-1; MAX_ACTIONS],
            action_count: 0,
            stage: 0,
            phase: 0,
            seat: 0,
            life: 0.0,
            done: 0,
            placement: 0,
            reward: 0.0,
            round_hp_delta: 0.0,
            round_result: 0,
            teacher_action: -1,
            teacher_steer: [0.0, 0.0],
            all_placements: [0; 8],
        }
    }
}

/// Contiguous batch buffers matching the C ABI / NumPy layout.
pub struct BatchBuffers<'a> {
    pub global: &'a mut [f32],            // [B * GLOBAL_DIM]
    pub entities: &'a mut [f32],          // [B * MAX_ENTITIES * ENTITY_DIM]
    pub entity_group: &'a mut [i32],      // [B * MAX_ENTITIES]
    pub entity_count: &'a mut [i32],      // [B]
    pub action_feats: &'a mut [f32],      // [B * MAX_ACTIONS * ACTION_FEAT_DIM]
    pub action_kind: &'a mut [i32],       // [B * MAX_ACTIONS]
    pub action_entity_idx: &'a mut [i32], // [B * MAX_ACTIONS]
    pub action_target_hex: &'a mut [i32], // [B * MAX_ACTIONS]
    pub action_count: &'a mut [i32],      // [B]
    pub stage: &'a mut [i32],             // [B]
    pub phase: &'a mut [i32],             // [B]
    pub seat: &'a mut [i32],              // [B]
    pub life: &'a mut [f32],              // [B]
    pub done: &'a mut [u8],               // [B]
    pub placement: &'a mut [i32],         // [B]
    pub reward: &'a mut [f32],            // [B]
    pub round_hp_delta: &'a mut [f32],    // [B]
    pub round_result: &'a mut [i32],      // [B]
    pub teacher_action: &'a mut [i32],    // [B]
    pub teacher_steer: &'a mut [f32],     // [B * 2]
    pub all_placements: &'a mut [i32],    // [B * 8]
}

impl<'a> BatchBuffers<'a> {
    fn write_slot(&mut self, idx: usize, slot: &SlotOutput) {
        self.global[idx * GLOBAL_DIM..(idx + 1) * GLOBAL_DIM].copy_from_slice(&slot.global);
        let ent_stride = MAX_ENTITIES * ENTITY_DIM;
        self.entities[idx * ent_stride..(idx + 1) * ent_stride].copy_from_slice(&slot.entities);
        self.entity_group[idx * MAX_ENTITIES..(idx + 1) * MAX_ENTITIES]
            .copy_from_slice(&slot.entity_group);
        self.entity_count[idx] = slot.entity_count;
        let act_stride = MAX_ACTIONS * ACTION_FEAT_DIM;
        self.action_feats[idx * act_stride..(idx + 1) * act_stride]
            .copy_from_slice(&slot.action_feats);
        self.action_kind[idx * MAX_ACTIONS..(idx + 1) * MAX_ACTIONS]
            .copy_from_slice(&slot.action_kind);
        self.action_entity_idx[idx * MAX_ACTIONS..(idx + 1) * MAX_ACTIONS]
            .copy_from_slice(&slot.action_entity_idx);
        self.action_target_hex[idx * MAX_ACTIONS..(idx + 1) * MAX_ACTIONS]
            .copy_from_slice(&slot.action_target_hex);
        self.action_count[idx] = slot.action_count;
        self.stage[idx] = slot.stage;
        self.phase[idx] = slot.phase;
        self.seat[idx] = slot.seat;
        self.life[idx] = slot.life;
        self.done[idx] = slot.done;
        self.placement[idx] = slot.placement;
        self.reward[idx] = slot.reward;
        self.round_hp_delta[idx] = slot.round_hp_delta;
        self.round_result[idx] = slot.round_result;
        self.teacher_action[idx] = slot.teacher_action;
        self.teacher_steer[idx * 2] = slot.teacher_steer[0];
        self.teacher_steer[idx * 2 + 1] = slot.teacher_steer[1];
        self.all_placements[idx * 8..(idx + 1) * 8].copy_from_slice(&slot.all_placements);
    }
}

fn kind_index(kind: &str) -> i32 {
    KINDS.iter().position(|&k| k == kind).map_or(-1, |i| i as i32)
}

fn f32_bounded(v: f64) -> f32 {
    if v.is_finite() { v as f32 } else { 0.0 }
}

fn timed_signature(g: &Game, seat: Seat) -> u64 {
    let p = &g.world.players[seat];
    let ps = &g.state.players[seat];
    let mut h: u64 = 14695981039346656037;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(1099511628211);
    };
    mix(&mut h, p.money.to_bits());
    mix(&mut h, p.items.len() as u64);
    mix(&mut h, p.board.len() as u64);
    mix(&mut h, ps.choices.len() as u64);
    mix(&mut h, p.experience.to_bits());
    h
}

/// One full-match simulation slot driven step-by-step by an external policy on `seat`.
struct EnvSlot {
    g: Game,
    config: GameConfig,
    seed: i64,
    seat: Seat,
    opponent_policy: Policy,
    teacher_policy: Policy,
    auto_reset: bool,
    record_teacher: bool,
    all_seats: bool,
    plans: Vec<Plan>,
    policies: [Policy; 8],
    last_prep: f64,
    last_town: Option<(i32, i64)>,
    fast: bool,
    prep_remaining: usize,
    seat_queue: VecDeque<(Seat, usize)>,
    fight_key: Option<(u32, u64)>,
    pending_actions: Vec<Action>,
    last_life: [f64; 8],
    last_history_len: [usize; 8],
    pending_hp_delta: [f32; 8],
    pending_round_result: [i32; 8],
    finished: bool,
    last_placement: i32,
    all_placements: [i32; 8],
    anti_loop_stage: [i32; 8],
    stage_lock_count: [u8; 8],
    stage_visited_pos: [std::collections::HashSet<(String, i32, i32)>; 8],
    teacher_stage_id: [i32; 8],
    teacher_stage_phase: [u8; 8],
    teacher_phase_steps: [u8; 8],
    teacher_route: [Option<Plan>; 8],
    combat_search: bool,
    macro_only: bool,
    macro_fielding: bool,
    neural_lineup: bool,
    user_fielded_stage: [i32; 8],
    mplan: u8,
}

impl EnvSlot {
    fn new(opponent_policy: Policy, auto_reset: bool, record_teacher: bool, all_seats: bool) -> Self {
        Self::new_with_teacher(opponent_policy.clone(), opponent_policy, auto_reset, record_teacher, all_seats)
    }

    fn new_with_teacher(
        opponent_policy: Policy,
        teacher_policy: Policy,
        auto_reset: bool,
        record_teacher: bool,
        all_seats: bool,
    ) -> Self {
        let mut config = GameConfig::default();
        config.seed = 1;
        let g = new_game(&mut config);
        let plans = deal(1);
        let policies = std::array::from_fn(|_| opponent_policy.clone());
        let last_life = std::array::from_fn(|s| g.world.players[s].life);
        Self {
            g,
            config,
            seed: 1,
            seat: 0,
            opponent_policy,
            teacher_policy,
            auto_reset,
            record_teacher,
            all_seats,
            plans,
            policies,
            last_prep: 0.0,
            last_town: None,
            fast: false,
            prep_remaining: 0,
            seat_queue: VecDeque::new(),
            fight_key: None,
            pending_actions: Vec::new(),
            last_life,
            last_history_len: [0; 8],
            pending_hp_delta: [0.0; 8],
            pending_round_result: [0; 8],
            finished: false,
            last_placement: 0,
            all_placements: [0; 8],
            anti_loop_stage: [-1; 8],
            stage_lock_count: [0; 8],
            stage_visited_pos: std::array::from_fn(|_| std::collections::HashSet::new()),
            teacher_stage_id: [-1; 8],
            teacher_stage_phase: [0; 8],
            teacher_phase_steps: [0; 8],
            teacher_route: std::array::from_fn(|_| None),
            combat_search: std::env::var("PAC_COMBAT_SEARCH").as_deref() == Ok("1"),
            macro_only: matches!(std::env::var("PAC_MACRO_ONLY").as_deref(), Ok("1") | Ok("2") | Ok("3")),
            macro_fielding: matches!(std::env::var("PAC_MACRO_ONLY").as_deref(), Ok("2") | Ok("3")),
            neural_lineup: std::env::var("PAC_MACRO_ONLY").as_deref() == Ok("3"),
            user_fielded_stage: [-1; 8],
            mplan: 0,
        }
    }

    fn reset(&mut self, seed: i64, seat: Seat) -> Result<SlotOutput, String> {
        if seat >= 8 {
            return Err(format!("seat {seat} out of range 0..8"));
        }
        self.seed = seed;
        self.seat = seat;
        self.config.seed = seed as i32;
        let ghosts = crate::worker::ghost::config()
            .and_then(|cfg| crate::worker::ghost::draw(cfg, seed, seat).map(|d| (cfg, d)));
        for (i, sc) in self.config.seats.iter_mut().enumerate() {
            sc.is_bot = ghosts.as_ref().is_some_and(|(_, d)| d.iter().any(|&(s, _)| s == i));
        }
        self.g = new_game(&mut self.config);
        let fix = crate::policy::v7fix::mask();
        for s in 0..self.g.seats() {
            if s == seat || self.all_seats {
                self.g.state.players[s].v7fix = fix;
            }
        }
        if let Some((cfg, d)) = &ghosts {
            for &(s, b) in d {
                let steps = crate::worker::ghost::steps(&cfg.boards[b], &cfg.schedule);
                crate::game::side::bots::initialize(&mut self.g, s, &steps);
            }
        }
        self.plans = deal(seed);
        self.policies = std::array::from_fn(|s| {
            if self.record_teacher && (self.all_seats || s == seat) {
                self.teacher_policy.clone()
            } else {
                self.opponent_policy.clone()
            }
        });
        self.last_prep = 0.0;
        self.last_town = None;
        self.fast = false;
        self.prep_remaining = 0;
        self.seat_queue.clear();
        self.fight_key = None;
        self.pending_actions.clear();
        for s in 0..8 {
            self.last_life[s] = self.g.world.players[s].life;
            self.last_history_len[s] = self.g.world.players[s].history.len();
            self.pending_hp_delta[s] = 0.0;
            self.pending_round_result[s] = 0;
            self.anti_loop_stage[s] = -1;
            self.stage_lock_count[s] = 0;
            self.stage_visited_pos[s].clear();
            self.teacher_stage_id[s] = -1;
            self.teacher_stage_phase[s] = 0;
            self.teacher_phase_steps[s] = 0;
            self.teacher_route[s] = None;
            self.user_fielded_stage[s] = -1;
        }
        self.finished = false;
        self.mplan = 0;
        self.last_placement = 0;
        self.all_placements = [0; 8];
        self.advance_to_decision()?;
        self.build_output(false, 0, 0.0)
    }

    fn step(&mut self, action_idx: i32, steer_dx: f32, steer_dy: f32) -> Result<SlotOutput, String> {
        if self.finished {
            if self.auto_reset {
                let next_seed = self.seed.wrapping_add(1);
                let next_seat = (self.seat + 1) % 8;
                return self.reset(next_seed, next_seat);
            }
            return self.build_output(true, self.last_placement, (4.5 - self.last_placement as f32) / 3.5);
        }

        let idx = usize::try_from(action_idx)
            .ok()
            .filter(|&i| i < self.pending_actions.len())
            .ok_or_else(|| {
                format!(
                    "action index {action_idx} out of range (legal count {})",
                    self.pending_actions.len()
                )
            })?;
        let chosen = self.pending_actions[idx].clone();
        self.pending_actions.clear();
        if self.macro_fielding
            && self.g.state.phase == GamePhaseState::PICK
            && matches!(chosen, Action::Switch { .. } | Action::Move { .. })
        {
            self.user_fielded_stage[self.seat.min(7)] = self.g.state.stage_level as i32;
        }

        match chosen {
            Action::Advance => {
                if (self.combat_search || self.macro_only)
                    && self.g.state.phase == GamePhaseState::PICK
                    && self.g.state.players[self.seat].alive
                {
                    if self.macro_only && !self.neural_lineup {
                        let arch = crate::policy::archetype_commit::committed(&mut self.g, self.seat);
                        if let Some(a) = arch {
                            crate::policy::archetype_commit::shop_toward(&mut self.g, self.seat, a);
                        }
                        crate::policy::spend_down(&mut self.g, self.seat);
                        let l9_acted = crate::policy::l9roll::apply(&mut self.g, self.seat);
                        crate::policy::mplan::apply(&mut self.g, self.seat, self.mplan);
                        let should_deploy = if l9_acted {
                            true
                        } else if self.macro_fielding {
                            let s = self.seat.min(7);
                            let cur_stage = self.g.state.stage_level as i32;
                            if self.user_fielded_stage[s] != cur_stage {
                                true
                            } else {
                                let p = &self.g.world.players[self.seat];
                                let mut on_board = 0usize;
                                let mut on_bench = 0usize;
                                for id in p.board.keys() {
                                    let u = &self.g.world[id];
                                    if u.position_y > 0 {
                                        if pokemon::does_count_for_team_size(&self.g, id) {
                                            on_board += 1;
                                        }
                                    } else {
                                        on_bench += 1;
                                    }
                                }
                                let cap = p.level.max(1.0) as usize;
                                on_board < cap && on_bench > 0
                            }
                        } else {
                            true
                        };
                        if should_deploy {
                            let plan_copy = self.plans[self.seat].clone();
                            let pol_copy = self.opponent_policy.clone();
                            crate::policy::deploy_craft_lineup(&mut self.g, self.seat, &plan_copy, &pol_copy);
                        }
                        let pol_copy = self.opponent_policy.clone();
                        if let Some(a) = arch {
                            crate::policy::archetype_commit::field_toward(&mut self.g, self.seat, a, &pol_copy);
                        }
                        crate::policy::route::field(&mut self.g, self.seat, &pol_copy);
                        crate::policy::l9roll::field(&mut self.g, self.seat);
                        crate::policy::v7fix::recycle(&mut self.g, self.seat);
                        crate::policy::v7fix::exchange(&mut self.g, self.seat);
                        crate::policy::assemble_meta_items(&mut self.g, self.seat, &pol_copy);
                    }
                    let stage = self.g.state.stage_level;
                    let neutral = crate::game::pve::pve_stage(&mut self.g, stage).is_some();
                    if !neutral {
                        crate::policy::improve_formation_with(&mut self.g, self.seat, 0, false);
                    }
                    if stage >= 13. {
                        let scouts = crate::policy::freeze_lineup_scouts(&self.g);
                        let alive = (0..self.g.seats())
                            .filter(|&i| self.g.state.players[i].alive)
                            .collect::<Vec<_>>();
                        let forecast = crate::policy::forecast_opponents(&mut self.g, &alive);
                        if let Some(lp) = crate::policy::plan_combat_lineup_with(
                            &mut self.g,
                            self.seat,
                            &scouts,
                            2,
                            &forecast[self.seat],
                            false,
                            false,
                        ) {
                            crate::policy::apply_combat_lineup(&mut self.g, self.seat, &lp, 1);
                        }
                    }
                    if !neutral && stage >= 20.0 {
                        elite_search_lineup(&mut self.g, self.seat);
                    }
                }
                self.prep_remaining = 0;
            }
            Action::Steer => {
                let id = self.g.world.players[self.seat].id.clone();
                let dx = if steer_dx.is_finite() { steer_dx as f64 } else { 0.0 };
                let dy = if steer_dy.is_finite() { steer_dy as f64 } else { 0.0 };
                mini_game::apply_vector(&mut self.g, &id, dx * 100.0, -dy * 100.0);
                self.prep_remaining = self.prep_remaining.saturating_sub(1);
            }
            other => {
                let s = self.seat.min(7);
                let cur_stage = self.g.state.stage_level as i32;
                if self.anti_loop_stage[s] != cur_stage {
                    self.anti_loop_stage[s] = cur_stage;
                    self.stage_lock_count[s] = 0;
                    self.stage_visited_pos[s].clear();
                }
                match &other {
                    Action::Lock => {
                        self.stage_lock_count[s] = self.stage_lock_count[s].saturating_add(1);
                    }
                    Action::Move { id, .. } | Action::Switch { id, .. } => {
                        for pid in self.g.world.players[s].board.keys() {
                            let u = &self.g.world[pid];
                            if u.id == id.as_ref() {
                                self.stage_visited_pos[s].insert((u.id.clone(), u.position_x, u.position_y));
                                break;
                            }
                        }
                    }
                    _ => {}
                }
                let val = other.to_value();
                perform(&mut self.g, self.seat, &val)?;
                self.prep_remaining = self.prep_remaining.saturating_sub(1);
            }
        }

        self.advance_to_decision()?;

        if self.finished {
            let placement = self.last_placement;
            let all_p = self.all_placements;
            let reward = (4.5 - placement as f32) / 3.5;
            let hp_delta = self.pending_hp_delta[self.seat];
            let round_res = self.pending_round_result[self.seat];
            if self.auto_reset {
                let next_seed = self.seed.wrapping_add(1);
                let next_seat = (self.seat + 1) % 8;
                let mut out = self.reset(next_seed, next_seat)?;
                out.done = 1;
                out.placement = placement;
                out.all_placements = all_p;
                out.reward = reward;
                out.round_hp_delta = hp_delta;
                out.round_result = round_res;
                return Ok(out);
            }
            return self.build_output(true, placement, reward);
        }

        self.build_output(false, 0, 0.0)
    }

    fn update_round_feedback(&mut self) {
        let range = if self.all_seats { 0..8 } else { self.seat..self.seat + 1 };
        for s in range {
            let p = &self.g.world.players[s];
            if p.history.len() > self.last_history_len[s] {
                self.last_history_len[s] = p.history.len();
                self.pending_hp_delta[s] += (p.life - self.last_life[s]) as f32;
                self.last_life[s] = p.life;
                if let Some(last) = p.history.last() {
                    self.pending_round_result[s] = match last.result.as_str() {
                        "WIN" => 1,
                        "DEFEAT" => -1,
                        _ => 0,
                    };
                }
            }
        }
    }

    fn check_terminal(&mut self) -> bool {
        if self.all_seats {
            if self.g.state.game_finished {
                self.update_round_feedback();
                self.finished = true;
                for s in 0..self.g.seats().min(8) {
                    let r = self.g.state.players[s].rank;
                    self.all_placements[s] = if r >= 1.0 { r.round() as i32 } else { 8 };
                }
                self.last_placement = self.all_placements[self.seat];
                return true;
            }
            return false;
        }
        let seat_alive = self.g.state.players[self.seat].alive;
        let seat_rank = self.g.state.players[self.seat].rank;
        if self.g.state.game_finished || (!seat_alive && seat_rank >= 1.0) {
            self.update_round_feedback();
            self.finished = true;
            self.last_placement = if seat_rank >= 1.0 {
                seat_rank.round() as i32
            } else {
                let better = (0..self.g.seats())
                    .filter(|&s| s != self.seat && self.g.world.players[s].life > self.g.world.players[self.seat].life)
                    .count();
                (better + 1) as i32
            };
            self.all_placements[self.seat] = self.last_placement;
            return true;
        }
        false
    }

    fn capture_actions(&mut self, require_non_trivial: bool) -> bool {
        let mut actions = legal_action_list(&mut self.g, self.seat);
        if self.macro_only && self.g.state.phase == GamePhaseState::PICK {
            if self.macro_fielding {
                let mut is_bench_id = std::collections::HashSet::new();
                for uid in self.g.world.players[self.seat].board.keys() {
                    let u = &self.g.world[uid];
                    if u.position_y <= 0 {
                        is_bench_id.insert(u.id.clone());
                    }
                }
                let mut seen_bench_move = std::collections::HashSet::new();
                let mut seen_bench_row = std::collections::HashSet::new();
                let neural_lineup = self.neural_lineup;
                actions.retain(|a| match a {
                    Action::Lock => false,
                    Action::Move { id, y, .. } => {
                        if *y <= 0 || !is_bench_id.contains(id.as_ref()) {
                            false
                        } else if neural_lineup {
                            // Up to 3 discrete in-distribution row slots (y=1 back, y=2 mid, y=3 front) per bench unit
                            seen_bench_row.insert((id.clone(), *y))
                        } else {
                            seen_bench_move.insert(id.clone())
                        }
                    }
                    Action::Switch { id, y, .. } => {
                        let src_bench = is_bench_id.contains(id.as_ref());
                        let dst_bench = *y <= 0;
                        src_bench != dst_bench
                    }
                    _ => true,
                });
            } else {
                actions.retain(|a| !matches!(a, Action::Move { .. } | Action::Switch { .. } | Action::Lock));
            }
        }
        if self.g.state.players[self.seat].item_picker && self.g.state.phase == GamePhaseState::PICK {
            let picks: Vec<(String, usize)> = self.g.state.players[self.seat]
                .choices
                .iter()
                .filter(|c| c.kind == crate::game::enums::PlayerChoiceType::ITEM && !c.items.is_empty())
                .map(|c| {
                    let best = (0..c.items.len())
                        .max_by(|&a, &b| {
                            let va = crate::policy::item_pick_value(&self.g, self.seat, c.items[a]);
                            let vb = crate::policy::item_pick_value(&self.g, self.seat, c.items[b]);
                            va.total_cmp(&vb)
                        })
                        .unwrap_or(0);
                    (c.id.clone(), best)
                })
                .collect();
            actions.retain(|a| match a {
                Action::Choice { id, index } => picks.iter().all(|(pid, best)| pid.as_str() != id.as_ref() || best == index),
                _ => true,
            });
        }
        if self.g.state.phase == GamePhaseState::PICK && crate::policy::l9roll::saving(&self.g, self.seat) {
            actions.retain(|a| !matches!(a, Action::Reroll | Action::Xp));
        }
        if crate::policy::item_planner_enabled() && self.macro_only && !self.neural_lineup && self.g.state.phase == GamePhaseState::PICK {
            actions.retain(|a| match a {
                Action::Equip { item, .. } => !crate::enums::ITEM_COMPONENTS.contains(item),
                Action::Combine { .. } => false,
                _ => true,
            });
        }
        if !self.record_teacher && self.g.state.phase == GamePhaseState::PICK {
            let s = self.seat.min(7);
            let cur_stage = self.g.state.stage_level as i32;
            if self.anti_loop_stage[s] != cur_stage {
                self.anti_loop_stage[s] = cur_stage;
                self.stage_lock_count[s] = 0;
                self.stage_visited_pos[s].clear();
            }
            // Allow at most 2 lock toggles per stage (lock + unlock if needed, never 50x toggle loop).
            let lock_capped = self.stage_lock_count[s] >= 2;
            let visited = &self.stage_visited_pos[s];
            if lock_capped || !visited.is_empty() {
                actions.retain(|a| match a {
                    Action::Lock => !lock_capped,
                    Action::Move { id, x, y } | Action::Switch { id, x, y } => {
                        !visited.contains(&(id.to_string(), *x, *y))
                    }
                    _ => true,
                });
            }
        }
        if actions.len() > MAX_ACTIONS {
            // Preserve all non-move actions before filling remaining slots with moves.
            let mut non_moves = Vec::with_capacity(actions.len());
            let mut moves = Vec::new();
            for a in actions {
                if matches!(a, Action::Move { .. }) {
                    moves.push(a);
                } else {
                    non_moves.push(a);
                }
            }
            let remaining = MAX_ACTIONS.saturating_sub(non_moves.len());
            non_moves.extend(moves.into_iter().take(remaining));
            non_moves.truncate(MAX_ACTIONS);
            actions = non_moves;
        }
        let non_trivial = actions.len() > 1
            || actions.first().is_some_and(|a| !matches!(a, Action::Advance));
        if actions.is_empty() || (require_non_trivial && !non_trivial) {
            return false;
        }
        self.pending_actions = actions;
        true
    }

    fn pop_next_queued_seat(&mut self, require_non_trivial: bool) -> bool {
        while let Some((s, budget)) = self.seat_queue.pop_front() {
            if self.g.state.players[s].alive {
                self.seat = s;
                if self.capture_actions(require_non_trivial) {
                    self.prep_remaining = budget;
                    return true;
                }
            }
        }
        false
    }

    fn advance_to_decision(&mut self) -> Result<(), String> {
        if self.check_terminal() {
            return Ok(());
        }
        // If we still have budget in the current prep/fight decision window, yield next menu.
        if self.prep_remaining > 0 && self.g.state.players[self.seat].alive {
            let require_non_trivial = self.g.state.phase != GamePhaseState::PICK;
            if self.capture_actions(require_non_trivial) {
                return Ok(());
            }
            self.prep_remaining = 0;
        }
        if self.all_seats && !self.seat_queue.is_empty() {
            let require_non_trivial = self.g.state.phase != GamePhaseState::PICK;
            if self.pop_next_queued_seat(require_non_trivial) {
                return Ok(());
            }
        }

        let mut dummy_actors = Actors::default();

        for _ in 0..24000 {
            if self.check_terminal() {
                return Ok(());
            }
            let phase = self.g.state.phase;
            let stage = self.g.state.stage_level;
            let scripted: Vec<Seat> = if self.all_seats {
                Vec::new()
            } else {
                (0..self.g.seats())
                    .filter(|&s| s != self.seat && self.g.state.players[s].alive && !self.g.world.players[s].is_bot)
                    .collect()
            };

            if phase == GamePhaseState::FIGHT {
                self.fast = true;
                if !self.all_seats
                    && !self.record_teacher
                    && !self.g.state.simulation_paused
                    && self.g.state.players[self.seat].alive
                {
                    let key = (stage as u32, timed_signature(&self.g, self.seat));
                    if self.fight_key != Some(key) {
                        self.fight_key = Some(key);
                        if self.capture_actions(true) {
                            self.prep_remaining = 16;
                            return Ok(());
                        }
                    }
                }
            }

            if phase == GamePhaseState::PICK && self.last_prep != stage {
                self.last_prep = stage;
                self.fast = false;
                crate::policy::atlas::spend_all(&mut self.g);
                if self.all_seats {
                    self.seat_queue.clear();
                    for s in 0..self.g.seats() {
                        if self.g.state.players[s].alive && !self.g.world.players[s].is_bot {
                            self.seat_queue.push_back((s, 32));
                        }
                    }
                    if self.pop_next_queued_seat(false) {
                        return Ok(());
                    }
                } else {
                    let base_refs: [&Policy; 8] = std::array::from_fn(|_| &self.opponent_policy);
                    prepare(
                        &mut self.g,
                        &scripted,
                        &mut self.plans,
                        &base_refs,
                        &mut self.policies,
                        &mut (),
                        &mut dummy_actors,
                        false,
                    )?;
                    if self.g.state.players[self.seat].alive && self.capture_actions(false) {
                        self.prep_remaining = 32;
                        return Ok(());
                    }
                }
            }

            if phase == GamePhaseState::TOWN {
                let key = (stage as i32, (self.g.state.time / 500.0).floor() as i64);
                if self.last_town != Some(key) {
                    self.last_town = Some(key);
                    if self.macro_only {
                        let pol_refs: Vec<&Policy> =
                            (0..self.g.seats()).map(|s| &self.policies[s]).collect();
                        let all_alive: Vec<Seat> = (0..self.g.seats())
                            .filter(|&s| self.g.state.players[s].alive && !self.g.world.players[s].is_bot)
                            .collect();
                        drive(&mut self.g, &all_alive, &self.plans, &pol_refs);
                    } else if self.all_seats {
                        self.seat_queue.clear();
                        for s in 0..self.g.seats() {
                            if self.g.state.players[s].alive && !self.g.world.players[s].is_bot {
                                self.seat_queue.push_back((s, 1));
                            }
                        }
                        if self.pop_next_queued_seat(true) {
                            return Ok(());
                        }
                    } else {
                        let pol_refs: Vec<&Policy> =
                            (0..self.g.seats()).map(|s| &self.policies[s]).collect();
                        drive(&mut self.g, &scripted, &self.plans, &pol_refs);
                        if self.g.state.players[self.seat].alive && self.capture_actions(true) {
                            self.prep_remaining = 1;
                            return Ok(());
                        }
                    }
                }
            }

            live_tick::tick(&mut self.g, 16.0, self.fast, phase == GamePhaseState::PICK, 2500.0);
            self.update_round_feedback();
        }

        Err(format!(
            "batch_env game {} timed out at stage {}",
            self.seed, self.g.state.stage_level
        ))
    }

    fn build_output(&mut self, done: bool, placement: i32, reward: f32) -> Result<SlotOutput, String> {
        let mut out = SlotOutput::empty();
        let state = observation(&self.g, self.seat);
        let rich = rich_observation(&self.g, self.seat);

        // 1. Global vector: 18 core + 354 rich global.
        for (i, &v) in state.iter().take(18).enumerate() {
            out.global[i] = f32_bounded(v);
        }
        for (i, &v) in rich.iter().take(RICH_GLOBAL).enumerate() {
            out.global[18 + i] = f32_bounded(v);
        }

        // 2. Entity tokens from the 10 groups of `rich_observation` + unit/shop lookup tables
        //    so pointer indices (`action_entity_idx`) map directly to entity rows.
        let p = &self.g.world.players[self.seat];
        let ps = &self.g.state.players[self.seat];
        let mut unit_id_to_entity: HashMap<String, i32> = HashMap::new();
        let mut hex_to_entity: HashMap<(i32, i32), i32> = HashMap::new();
        let mut shop_slot_to_entity: HashMap<usize, i32> = HashMap::new();

        let mut field_ids = Vec::new();
        let mut bench_ids = Vec::new();
        for id in p.board.keys() {
            let u = &self.g.world[id];
            if pokemon::does_count_for_team_size(&self.g, id) {
                if u.position_y > 0 {
                    field_ids.push(id);
                } else if u.position_y == 0 && pokemon::can_be_placed(&self.g, id) {
                    bench_ids.push(id);
                }
            }
        }
        let shop_slots: Vec<usize> = ps
            .shop
            .iter()
            .enumerate()
            .filter_map(|(i, &n)| (n != Pkm::DEFAULT).then_some(i))
            .collect();

        let mut offset = RICH_GLOBAL + GROUPS;
        let mut ent_idx: usize = 0;
        for group in 0..GROUPS {
            let count = (rich[RICH_GLOBAL + group] as usize).min(GROUP_LIMITS[group]);
            for local in 0..count {
                let row_start = offset + local * RICH_UNIT;
                let row_end = row_start + RICH_UNIT;
                if ent_idx < MAX_ENTITIES && row_end <= rich.len() {
                    let dst = ent_idx * ENTITY_DIM;
                    for (j, &v) in rich[row_start..row_end].iter().enumerate() {
                        out.entities[dst + j] = f32_bounded(v);
                    }
                    out.entity_group[ent_idx] = group as i32;
                    match group {
                        0 => {
                            if let Some(&pid) = field_ids.get(local) {
                                let u = &self.g.world[pid];
                                unit_id_to_entity.insert(u.id.clone(), ent_idx as i32);
                                hex_to_entity.insert((u.position_x, u.position_y), ent_idx as i32);
                            }
                        }
                        1 => {
                            if let Some(&pid) = bench_ids.get(local) {
                                let u = &self.g.world[pid];
                                unit_id_to_entity.insert(u.id.clone(), ent_idx as i32);
                                hex_to_entity.insert((u.position_x, u.position_y), ent_idx as i32);
                            }
                        }
                        2 => {
                            if let Some(&slot) = shop_slots.get(local) {
                                shop_slot_to_entity.insert(slot, ent_idx as i32);
                            }
                        }
                        _ => {}
                    }
                    ent_idx += 1;
                }
            }
            offset += count * RICH_UNIT;
        }
        out.entity_count = ent_idx as i32;

        // 3. Legal actions: kind + pointer indices + 40 continuous features (with effects=true for move/advance/lock deltas).
        let opts = if self.pending_actions.is_empty() {
            Vec::new()
        } else {
            action_features(&self.g, self.seat, &self.pending_actions, true, true, false, false)?
        };
        // Precompute macro/econ context once per decision for explicit action_feats[40..48].
        let family_of = |name: Pkm| -> Pkm {
            crate::game::data::game_data()
                .pokemons
                .get(name.as_str())
                .and_then(|d| d.family.as_deref())
                .and_then(Pkm::parse)
                .unwrap_or(name)
        };
        let gold_now = p.money;
        let free_rolls_now = p.shop_free_rolls;
        let exp_now = p.experience;
        let exp_needed_now = ps.experience_manager.exp_needed.max(1.0);
        let shop_snapshot: Vec<Pkm> = ps.shop.clone();
        let special_rule = self.g.state.special_game_rule;
        let interest_before = (gold_now / 10.0).floor().clamp(0.0, 5.0);
        let bench_free_norm = ((8.0 - bench_ids.len() as f64) / 8.0).clamp(-1.0, 1.0) as f32;
        let mut owned_copies: HashMap<Pkm, u32> = HashMap::new();
        let mut unit_sell_refund: HashMap<String, f64> = HashMap::new();
        for &pid in field_ids.iter().chain(bench_ids.iter()) {
            let u = &self.g.world[pid];
            let fam = family_of(u.name);
            let copies = if u.stars >= 3.0 {
                9
            } else if u.stars >= 2.0 {
                3
            } else {
                1
            };
            *owned_copies.entry(fam).or_insert(0) += copies;
            let base_cost = crate::game::shop::get_buy_price(&self.g, u.name, special_rule);
            let est_refund = (base_cost * copies as f64).max(1.0);
            unit_sell_refund.insert(u.id.clone(), est_refund);
        }

        // Shared-pool scouting features: how many copies & distinct opponents hold each family.
        let mut opp_family_copies: HashMap<Pkm, u32> = HashMap::new();
        let mut opp_family_players: HashMap<Pkm, u32> = HashMap::new();
        let mut alive_count: u32 = 0;
        for s_idx in 0..self.g.seats().min(8) {
            if !self.g.state.players[s_idx].alive {
                continue;
            }
            alive_count += 1;
            if s_idx == self.seat {
                continue;
            }
            let mut seen_fams = std::collections::HashSet::new();
            for uid in self.g.world.players[s_idx].board.keys() {
                let u = &self.g.world[uid];
                let fam = family_of(u.name);
                let copies = match u.stars.round() as i32 {
                    3 => 9u32,
                    2 => 3u32,
                    _ => 1u32,
                };
                *opp_family_copies.entry(fam).or_insert(0) += copies;
                if seen_fams.insert(fam) {
                    *opp_family_players.entry(fam).or_insert(0) += 1;
                }
            }
        }
        let mut unit_id_to_fam: HashMap<String, Pkm> = HashMap::new();
        for uid in self.g.world.players[self.seat].board.keys() {
            let u = &self.g.world[uid];
            unit_id_to_fam.insert(u.id.clone(), family_of(u.name));
        }
        let alive_norm = (alive_count as f32 / 8.0).clamp(0.0, 1.0);

        let n_actions = self.pending_actions.len().min(MAX_ACTIONS);
        out.action_count = n_actions as i32;
        for (i, (act, opt)) in self.pending_actions.iter().zip(opts.iter()).take(n_actions).enumerate() {
            out.action_kind[i] = kind_index(&opt.kind);
            let dst = i * ACTION_FEAT_DIM;
            for (j, &v) in opt.details.iter().take(24).enumerate() {
                out.action_feats[dst + j] = f32_bounded(v);
            }
            for (j, &v) in opt.entities.iter().take(16).enumerate() {
                out.action_feats[dst + 24 + j] = f32_bounded(v);
            }
            let (gold_after, completes_upgrade, levels_up_on_xp) = match act {
                Action::Buy(slot) => {
                    let name = shop_snapshot.get(*slot).copied().unwrap_or(Pkm::DEFAULT);
                    let cost = crate::game::shop::get_buy_price(&self.g, name, special_rule);
                    let fam = family_of(name);
                    let c = owned_copies.get(&fam).copied().unwrap_or(0) + 1;
                    let upg = if c == 3 || c == 6 || c >= 9 {
                        1.0f32
                    } else if c == 2 || c == 5 || c == 8 {
                        0.5f32
                    } else {
                        0.0f32
                    };
                    ((gold_now - cost).max(0.0), upg, 0.0f32)
                }
                Action::Sell(id) => {
                    let refund = unit_sell_refund.get(id.as_ref()).copied().unwrap_or(1.0);
                    (gold_now + refund, 0.0f32, 0.0f32)
                }
                Action::Reroll => {
                    let cost = if free_rolls_now > 0.0 { 0.0 } else { 2.0 };
                    ((gold_now - cost).max(0.0), 0.0f32, 0.0f32)
                }
                Action::Xp => {
                    let cost = 4.0;
                    let lvl_up = if exp_now + 4.0 >= exp_needed_now {
                        1.0f32
                    } else {
                        ((exp_now + 4.0) / exp_needed_now * 0.5).clamp(0.0, 0.5) as f32
                    };
                    ((gold_now - cost).max(0.0), 0.0f32, lvl_up)
                }
                _ => (gold_now, 0.0f32, 0.0f32),
            };
            let interest_after = (gold_after / 10.0).floor().clamp(0.0, 5.0);
            out.action_feats[dst + 40] = f32_bounded((gold_after / 50.0).clamp(0.0, 2.0));
            out.action_feats[dst + 41] = (interest_before / 5.0) as f32;
            out.action_feats[dst + 42] = (interest_after / 5.0) as f32;
            out.action_feats[dst + 43] = ((interest_after - interest_before) as f32).clamp(-2.0, 2.0);
            out.action_feats[dst + 44] = ((gold_after.max(0.0) % 10.0) / 10.0) as f32;
            out.action_feats[dst + 45] = completes_upgrade;
            out.action_feats[dst + 46] = levels_up_on_xp;
            out.action_feats[dst + 47] = bench_free_norm;
            let scout_fam: Option<Pkm> = match act {
                Action::Buy(slot) | Action::Remove(slot) => {
                    shop_snapshot.get(*slot).copied().map(family_of)
                }
                Action::Sell(id) | Action::Move { id, .. } | Action::Switch { id, .. } => {
                    unit_id_to_fam.get(id.as_ref()).copied()
                }
                _ => None,
            };
            let (opp_c, opp_p, self_c) = if let Some(fam) = scout_fam {
                (
                    (opp_family_copies.get(&fam).copied().unwrap_or(0) as f32 / 9.0).clamp(0.0, 2.0),
                    (opp_family_players.get(&fam).copied().unwrap_or(0) as f32 / 7.0).clamp(0.0, 1.0),
                    (owned_copies.get(&fam).copied().unwrap_or(0) as f32 / 9.0).clamp(0.0, 1.0),
                )
            } else {
                (0.0, 0.0, 0.0)
            };
            out.action_feats[dst + 48] = opp_c;
            out.action_feats[dst + 49] = opp_p;
            out.action_feats[dst + 50] = self_c;
            out.action_feats[dst + 51] = alive_norm;
            // S6 Human-Meta action features [52..56] (non-holdout 1450-1530 Elo priors)
            let hm = crate::worker::human_meta::human_meta_prior();
            let board_names: Vec<&str> = field_ids.iter().map(|&uid| self.g.world[uid].name.as_str()).collect();
            let unit_by_id = |uid_str: &str| -> Option<(&str, f32, bool)> {
                for &pid in field_ids.iter().chain(bench_ids.iter()) {
                    let u = &self.g.world[pid];
                    if u.id == uid_str {
                        return Some((u.name.as_str(), u.stars as f32, u.position_y > 0));
                    }
                }
                None
            };
            let unit_by_hex = |hx: i32, hy: i32| -> Option<(&str, f32, bool, usize)> {
                for &pid in field_ids.iter().chain(bench_ids.iter()) {
                    let u = &self.g.world[pid];
                    if u.position_x == hx && u.position_y == hy {
                        return Some((u.name.as_str(), u.stars as f32, u.position_y > 0, u.items.values().len()));
                    }
                }
                None
            };
            let avg_pair_syn = |uname: &str| -> f32 {
                if board_names.is_empty() {
                    return 0.0;
                }
                let sum: f32 = board_names.iter().map(|&bn| hm.pair_synergy(uname, bn)).sum();
                (sum / board_names.len() as f32).clamp(0.0, 1.0)
            };
            let (m_unit, m_syn, m_bis, m_delta) = match act {
                Action::Buy(slot) => {
                    if let Some(pkm) = shop_snapshot.get(*slot) {
                        let un = pkm.as_str();
                        (hm.unit_score(un), avg_pair_syn(un), 0.0, 0.0)
                    } else {
                        (0.0, 0.0, 0.0, 0.0)
                    }
                }
                Action::Equip { item, x, y } => {
                    if let Some((un, stars, on_b, n_it)) = unit_by_hex(*x, *y) {
                        let us = hm.unit_score(un);
                        let bis = hm.bis_item_score(un, item.as_str());
                        // Strongly prefer fielded board units and stacking carries (1-2 existing items)
                        let stack_bonus = if n_it == 1 || n_it == 2 { 0.22 } else { 0.0 };
                        let dlt = if on_b {
                            bis + 0.35 * (stars / 3.0) + 0.25 * us + stack_bonus
                        } else {
                            -0.5
                        };
                        (us, avg_pair_syn(un), bis, dlt.clamp(-1.0, 2.0))
                    } else {
                        (0.0, 0.0, 0.0, 0.0)
                    }
                }
                Action::Move { id, y, .. } => {
                    if let Some((un, stars, _)) = unit_by_id(id.as_ref()) {
                        let us = hm.unit_score(un);
                        let syn = avg_pair_syn(un);
                        let (rng, n_it, max_hp) = field_ids.iter().chain(bench_ids.iter())
                            .find(|&&pid| self.g.world[pid].id == id.as_ref())
                            .map_or((1.0, 0usize, 100.0), |&pid| {
                                let u = &self.g.world[pid];
                                (u.range, u.items.values().len(), u.max_hp)
                            });
                        let row_ok = if (rng <= 1.0 && *y == 3) || (rng > 1.0 && *y == 1) { 0.35 } else if *y == 2 { 0.12 } else { -0.10 };
                        let pwr = (stars * 0.45) + (n_it as f32 * 0.30) + (max_hp as f32 / 800.0).min(0.6);
                        let dlt = pwr + 0.45 * us + 0.45 * syn + row_ok;
                        (us, syn, 0.0, dlt.clamp(-1.0, 3.0))
                    } else {
                        (0.0, 0.0, 0.0, 0.0)
                    }
                }
                Action::Switch { id, x, y } => {
                    if let (Some((u_src, s_src, b_src)), Some((u_dst, s_dst, b_dst, it_dst))) =
                        (unit_by_id(id.as_ref()), unit_by_hex(*x, *y))
                    {
                        let it_src = field_ids.iter().chain(bench_ids.iter())
                            .find(|&&pid| self.g.world[pid].id == id.as_ref())
                            .map_or(0usize, |&pid| self.g.world[pid].items.values().len());
                        let (enter_u, enter_s, enter_it, exit_u, exit_s, exit_it) = if !b_src && b_dst {
                            (u_src, s_src, it_src, u_dst, s_dst, it_dst)
                        } else {
                            (u_dst, s_dst, it_dst, u_src, s_src, it_src)
                        };
                        let us_in = hm.unit_score(enter_u);
                        let syn_in = avg_pair_syn(enter_u);
                        let us_out = hm.unit_score(exit_u);
                        let syn_out = avg_pair_syn(exit_u);
                        let pwr_in = enter_s * 0.65 + enter_it as f32 * 0.45 + 0.40 * (us_in + syn_in);
                        let pwr_out = exit_s * 0.65 + exit_it as f32 * 0.45 + 0.40 * (us_out + syn_out);
                        let dlt = pwr_in - pwr_out;
                        (us_in, syn_in, 0.0, dlt.clamp(-2.0, 2.0))
                    } else {
                        (0.0, 0.0, 0.0, 0.0)
                    }
                }
                _ => (0.0, 0.0, 0.0, 0.0),
            };
            out.action_feats[dst + 52] = m_unit;
            out.action_feats[dst + 53] = m_syn;
            out.action_feats[dst + 54] = m_bis;
            out.action_feats[dst + 55] = m_delta;
            let (e_idx, hex) = match act {
                Action::Buy(slot) | Action::Remove(slot) => {
                    (shop_slot_to_entity.get(slot).copied().unwrap_or(-1), -1)
                }
                Action::Sell(id) => (unit_id_to_entity.get(id.as_ref()).copied().unwrap_or(-1), -1),
                Action::Move { id, x, y } | Action::Switch { id, x, y } => (
                    unit_id_to_entity.get(id.as_ref()).copied().unwrap_or(-1),
                    if (0..8).contains(x) && (0..4).contains(y) {
                        y * 8 + x
                    } else {
                        -1
                    },
                ),
                Action::Equip { x, y, .. } => (
                    hex_to_entity.get(&(*x, *y)).copied().unwrap_or(-1),
                    if (0..8).contains(x) && (0..4).contains(y) {
                        y * 8 + x
                    } else {
                        -1
                    },
                ),
                _ => (-1, -1),
            };
            out.action_entity_idx[i] = e_idx;
            out.action_target_hex[i] = hex;
        }

        out.stage = self.g.state.stage_level as i32;
        out.phase = match self.g.state.phase {
            GamePhaseState::PICK => 0,
            GamePhaseState::FIGHT => 1,
            GamePhaseState::TOWN => 2,
        };
        out.seat = self.seat as i32;
        out.life = self.g.world.players[self.seat].life as f32;
        out.done = u8::from(done);
        out.placement = placement;
        out.reward = reward;
        out.round_hp_delta = self.pending_hp_delta[self.seat];
        out.round_result = self.pending_round_result[self.seat];
        out.all_placements = self.all_placements;
        self.pending_hp_delta[self.seat] = 0.0;
        self.pending_round_result[self.seat] = 0;

        if self.record_teacher && !done && n_actions > 0 {
            let advance_idx = self
                .pending_actions
                .iter()
                .take(n_actions)
                .position(|a| matches!(a, Action::Advance))
                .unwrap_or(0) as i32;
            match self.g.state.phase {
                GamePhaseState::PICK => {
                    let s = self.seat.min(7);
                    let cur_stage = self.g.state.stage_level as i32;
                    if self.teacher_stage_id[s] != cur_stage {
                        self.teacher_stage_id[s] = cur_stage;
                        self.teacher_stage_phase[s] = 0;
                        self.teacher_phase_steps[s] = 0;
                        let p = &mut self.policies[self.seat];
                        if p.favor_late > 0. && p.favor_trait == 0. && self.g.state.stage_level >= 10. {
                            p.favor_trait = p.favor_late;
                        }
                        if p.trait_choice > 0. && p.favor_trait == 0. && self.g.state.stage_level >= 10. {
                            p.favor_trait = crate::policy::trait_choice::choose(&self.g, self.seat, p).unwrap_or(-1.);
                        }
                        if p.vertical_plan != 0. {
                            let route = crate::policy::apply_vertical_plan_with(
                                &mut self.g,
                                self.seat,
                                &self.plans[self.seat],
                                Some(p),
                            );
                            if route.vertical_target.is_none() {
                                self.plans[self.seat] = route.clone();
                            }
                            self.teacher_route[s] = Some(route);
                        } else {
                            self.teacher_route[s] = Some(self.plans[self.seat].clone());
                        }
                    }
                    let menu_vals = Action::values(&self.pending_actions[..n_actions]);
                    let pol = self.policies[self.seat].clone();
                    let mut plan_ref = self.teacher_route[s]
                        .clone()
                        .unwrap_or_else(|| self.plans[self.seat].clone());
                    let prev_phase = self.teacher_stage_phase[s];
                    if prev_phase >= 1 && self.teacher_phase_steps[s] >= 8 {
                        self.teacher_stage_phase[s] = prev_phase.saturating_add(1).min(4);
                        self.teacher_phase_steps[s] = 0;
                    }
                    let mut phase = self.teacher_stage_phase[s];
                    let chosen = if self.macro_only && !self.macro_fielding {
                        craft_choice(&mut self.g, self.seat, &menu_vals, &pol, &mut plan_ref)
                    } else {
                        craft_choice_stage(
                            &mut self.g,
                            self.seat,
                            &menu_vals,
                            &pol,
                            &mut plan_ref,
                            &mut phase,
                        )
                    };
                    if phase != self.teacher_stage_phase[s] {
                        self.teacher_stage_phase[s] = phase;
                        self.teacher_phase_steps[s] = 0;
                    }
                    if chosen.is_some() && phase >= 1 {
                        self.teacher_phase_steps[s] = self.teacher_phase_steps[s].saturating_add(1);
                    }
                    self.teacher_route[s] = Some(plan_ref);
                    out.teacher_action = chosen.map_or(advance_idx, |i| i as i32);
                }
                GamePhaseState::TOWN => {
                    let pol_refs: Vec<&Policy> =
                        (0..self.g.seats()).map(|s| &self.policies[s]).collect();
                    let steered = steer(&mut self.g, &[self.seat], &self.plans, &pol_refs, false);
                    if let Some(&(_, tx, ty)) = steered.first() {
                        if let Some(pos) = self
                            .pending_actions
                            .iter()
                            .take(n_actions)
                            .position(|a| matches!(a, Action::Town { x, y } if *x == tx && *y == ty))
                        {
                            out.teacher_action = pos as i32;
                        } else if let Some(pos) = self
                            .pending_actions
                            .iter()
                            .take(n_actions)
                            .position(|a| matches!(a, Action::Steer))
                        {
                            out.teacher_action = pos as i32;
                            if let Some(av) = self
                                .g
                                .state
                                .avatars
                                .iter()
                                .find(|a| a.id == self.g.world.players[self.seat].id)
                            {
                                let dx = (tx - av.x) / 100.0;
                                let dy = (ty - av.y) / 100.0;
                                let norm = dx.hypot(dy).max(1e-6);
                                out.teacher_steer = [(dx / norm) as f32, (dy / norm) as f32];
                            }
                        } else {
                            out.teacher_action = advance_idx;
                        }
                    } else {
                        out.teacher_action = advance_idx;
                    }
                }
                GamePhaseState::FIGHT => {
                    out.teacher_action = advance_idx;
                }
            }
        }
        Ok(out)
    }
}

enum WorkerCmd {
    Reset {
        items: Vec<(usize, i64, Seat)>,
        reply: Sender<Result<Vec<(usize, SlotOutput)>, String>>,
    },
    Step {
        items: Vec<(usize, i32, f32, f32)>,
        reply: Sender<Result<Vec<(usize, SlotOutput)>, String>>,
    },
    Shutdown,
}

struct WorkerHandle {
    tx: Sender<WorkerCmd>,
    join: Option<JoinHandle<()>>,
}

/// Multi-threaded pool of `EnvSlot` instances. `Send + Sync`-safe wrapper around `!Send` `Game`s.
pub struct BatchEnv {
    num_envs: usize,
    workers: Vec<WorkerHandle>,
}

impl BatchEnv {
    pub fn new(
        num_envs: usize,
        num_threads: usize,
        opponent_policy: Policy,
        auto_reset: bool,
        record_teacher: bool,
        all_seats: bool,
    ) -> Result<Self, String> {
        if num_envs == 0 {
            return Err("num_envs must be >= 1".into());
        }
        let threads = num_threads.max(1).min(num_envs);
        let mut workers = Vec::with_capacity(threads);
        for tid in 0..threads {
            let owned: Vec<usize> = (0..num_envs).filter(|i| i % threads == tid).collect();
            let pol = opponent_policy.clone();
            let (tx, rx): (Sender<WorkerCmd>, Receiver<WorkerCmd>) = mpsc::channel();
            let join = thread::Builder::new()
                .name(format!("pac-batch-{tid}"))
                .spawn(move || {
                    let mut slots: HashMap<usize, EnvSlot> = owned
                        .into_iter()
                        .map(|idx| (idx, EnvSlot::new(pol.clone(), auto_reset, record_teacher, all_seats)))
                        .collect();
                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            WorkerCmd::Reset { items, reply } => {
                                let res = items
                                    .into_iter()
                                    .map(|(idx, seed, seat)| {
                                        slots
                                            .get_mut(&idx)
                                            .ok_or_else(|| format!("missing slot {idx}"))?
                                            .reset(seed, seat)
                                            .map(|out| (idx, out))
                                    })
                                    .collect();
                                let _ = reply.send(res);
                            }
                            WorkerCmd::Step { items, reply } => {
                                let res = items
                                    .into_iter()
                                    .map(|(idx, act, dx, dy)| {
                                        slots
                                            .get_mut(&idx)
                                            .ok_or_else(|| format!("missing slot {idx}"))?
                                            .step(act, dx, dy)
                                            .map(|out| (idx, out))
                                    })
                                    .collect();
                                let _ = reply.send(res);
                            }
                            WorkerCmd::Shutdown => break,
                        }
                    }
                })
                .map_err(|e| format!("failed to spawn batch worker thread: {e}"))?;
            workers.push(WorkerHandle { tx, join: Some(join) });
        }
        Ok(Self { num_envs, workers })
    }

    pub fn num_envs(&self) -> usize {
        self.num_envs
    }

    pub fn reset(
        &self,
        seeds: &[i64],
        seats: &[i32],
        out: &mut BatchBuffers<'_>,
    ) -> Result<(), String> {
        if seeds.len() != self.num_envs || seats.len() != self.num_envs {
            return Err("seeds/seats length mismatch".into());
        }
        let n_workers = self.workers.len();
        let mut per_worker: Vec<Vec<(usize, i64, Seat)>> = vec![Vec::new(); n_workers];
        for i in 0..self.num_envs {
            let seat = usize::try_from(seats[i]).map_err(|_| format!("invalid seat {}", seats[i]))?;
            per_worker[i % n_workers].push((i, seeds[i], seat));
        }
        let mut rxs = Vec::with_capacity(n_workers);
        for (w, items) in per_worker.into_iter().enumerate() {
            let (tx, rx) = mpsc::channel();
            self.workers[w]
                .tx
                .send(WorkerCmd::Reset { items, reply: tx })
                .map_err(|_| "batch worker thread exited".to_string())?;
            rxs.push(rx);
        }
        for rx in rxs {
            let batch = rx
                .recv()
                .map_err(|_| "batch worker failed to reply".to_string())??;
            for (idx, slot) in batch {
                out.write_slot(idx, &slot);
            }
        }
        Ok(())
    }

    pub fn step(
        &self,
        actions: &[i32],
        steer: &[[f32; 2]],
        out: &mut BatchBuffers<'_>,
    ) -> Result<(), String> {
        if actions.len() != self.num_envs || steer.len() != self.num_envs {
            return Err("actions/steer length mismatch".into());
        }
        let n_workers = self.workers.len();
        let mut per_worker: Vec<Vec<(usize, i32, f32, f32)>> = vec![Vec::new(); n_workers];
        for i in 0..self.num_envs {
            per_worker[i % n_workers].push((i, actions[i], steer[i][0], steer[i][1]));
        }
        let mut rxs = Vec::with_capacity(n_workers);
        for (w, items) in per_worker.into_iter().enumerate() {
            let (tx, rx) = mpsc::channel();
            self.workers[w]
                .tx
                .send(WorkerCmd::Step { items, reply: tx })
                .map_err(|_| "batch worker thread exited".to_string())?;
            rxs.push(rx);
        }
        for rx in rxs {
            let batch = rx
                .recv()
                .map_err(|_| "batch worker failed to reply".to_string())??;
            for (idx, slot) in batch {
                out.write_slot(idx, &slot);
            }
        }
        Ok(())
    }
}

impl Drop for BatchEnv {
    fn drop(&mut self) {
        for w in &mut self.workers {
            let _ = w.tx.send(WorkerCmd::Shutdown);
            if let Some(join) = w.join.take() {
                let _ = join.join();
            }
        }
    }
}

/// Convert IEEE-754 f32 to IEEE-754 binary16 (f16) bits with round-to-nearest-even.
#[inline]
pub(crate) fn f32_to_f16_bits(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 255 {
        return sign | 0x7c00 | if mant != 0 { 0x0200 } else { 0 };
    }
    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        return sign | 0x7c00;
    }
    if new_exp <= 0 {
        if new_exp < -10 {
            return sign;
        }
        let m = (mant | 0x0080_0000) >> (14 - new_exp);
        return sign | ((m + 1) >> 1) as u16;
    }
    let half_mant = (mant + 0x0000_0fff + ((mant >> 13) & 1)) >> 13;
    if half_mant == 0x0400 {
        sign | (((new_exp + 1) as u16) << 10)
    } else {
        sign | ((new_exp as u16) << 10) | (half_mant as u16)
    }
}

#[inline]
fn f16_bits_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let mant = (h & 0x03ff) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut e = 127 - 15 + 1;
            let mut m = mant;
            while m & 0x0400 == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((m & 0x03ff) << 13)
        }
    } else if exp == 31 {
        sign | 0x7f80_0000 | (mant << 13)
    } else {
        sign | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

fn write_npy_bytes(
    path: &std::path::Path,
    descr: &str,
    shape: &[usize],
    bytes: &[u8],
) -> Result<(), String> {
    use std::io::Write;
    let shape_str = match shape.len() {
        1 => format!("({},)", shape[0]),
        _ => format!(
            "({})",
            shape.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", ")
        ),
    };
    let mut header = format!(
        "{{'descr': '{descr}', 'fortran_order': False, 'shape': {shape_str}, }}"
    );
    // Pad header so 10 + header_len is a multiple of 64 bytes (NumPy v1.0 spec).
    let base_len = 10 + header.len() + 1;
    let pad = (64 - (base_len % 64)) % 64;
    for _ in 0..pad {
        header.push(' ');
    }
    header.push('\n');
    let hlen = u16::try_from(header.len()).map_err(|_| "npy header too large".to_string())?;
    let mut f = std::fs::File::create(path)
        .map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut prefix = [0u8; 10];
    prefix[0..6].copy_from_slice(b"\x93NUMPY");
    prefix[6] = 1;
    prefix[7] = 0;
    prefix[8..10].copy_from_slice(&hlen.to_le_bytes());
    let mut bw = std::io::BufWriter::with_capacity(4 * 1024 * 1024, &mut f);
    bw.write_all(&prefix)
        .and_then(|_| bw.write_all(header.as_bytes()))
        .and_then(|_| bw.write_all(bytes))
        .and_then(|_| bw.flush())
        .map_err(|e| format!("write {}: {e}", path.display()))
}

#[inline]
fn as_le_bytes<T>(slice: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(slice.as_ptr() as *const u8, std::mem::size_of_val(slice)) }
}

#[derive(Default)]
struct CsrShard {
    global_obs: Vec<f32>,
    entities_flat: Vec<u16>,
    entity_group_flat: Vec<i8>,
    entity_count: Vec<i16>,
    action_feats_flat: Vec<u16>,
    action_kind_flat: Vec<i8>,
    action_entity_idx_flat: Vec<i16>,
    action_target_hex_flat: Vec<i8>,
    action_count: Vec<i16>,
    teacher_action: Vec<i16>,
    teacher_steer: Vec<f32>,
    placement: Vec<i8>,
    round_result: Vec<i8>,
    round_hp_delta: Vec<f32>,
    episode_id: Vec<i32>,
    episodes: usize,
    lobbies: usize,
    placement_sum: u64,
}

impl CsrShard {
    fn append_step(&mut self, out: &SlotOutput) {
        let n_ent = (out.entity_count.max(0) as usize).min(MAX_ENTITIES);
        let n_act = (out.action_count.max(0) as usize).min(MAX_ACTIONS);
        self.global_obs.extend_from_slice(&out.global);
        for &v in &out.entities[..n_ent * ENTITY_DIM] {
            self.entities_flat.push(f32_to_f16_bits(v));
        }
        for &g in &out.entity_group[..n_ent] {
            self.entity_group_flat.push(g as i8);
        }
        self.entity_count.push(n_ent as i16);
        for &v in &out.action_feats[..n_act * ACTION_FEAT_DIM] {
            self.action_feats_flat.push(f32_to_f16_bits(v));
        }
        for &k in &out.action_kind[..n_act] {
            self.action_kind_flat.push(k as i8);
        }
        for &e in &out.action_entity_idx[..n_act] {
            self.action_entity_idx_flat.push(e as i16);
        }
        for &h in &out.action_target_hex[..n_act] {
            self.action_target_hex_flat.push(h as i8);
        }
        self.action_count.push(n_act as i16);
        self.teacher_action.push(out.teacher_action as i16);
        self.teacher_steer.extend_from_slice(&out.teacher_steer);
        self.round_result.push(out.round_result as i8);
        self.round_hp_delta.push(out.round_hp_delta);
    }

    fn merge_from(&mut self, other: &CsrShard, ep_id_offset: i32) {
        self.global_obs.extend_from_slice(&other.global_obs);
        self.entities_flat.extend_from_slice(&other.entities_flat);
        self.entity_group_flat.extend_from_slice(&other.entity_group_flat);
        self.entity_count.extend_from_slice(&other.entity_count);
        self.action_feats_flat.extend_from_slice(&other.action_feats_flat);
        self.action_kind_flat.extend_from_slice(&other.action_kind_flat);
        self.action_entity_idx_flat.extend_from_slice(&other.action_entity_idx_flat);
        self.action_target_hex_flat.extend_from_slice(&other.action_target_hex_flat);
        self.action_count.extend_from_slice(&other.action_count);
        self.teacher_action.extend_from_slice(&other.teacher_action);
        self.teacher_steer.extend_from_slice(&other.teacher_steer);
        self.placement.extend_from_slice(&other.placement);
        self.round_result.extend_from_slice(&other.round_result);
        self.round_hp_delta.extend_from_slice(&other.round_hp_delta);
        self.episode_id
            .extend(other.episode_id.iter().map(|&id| id + ep_id_offset));
        self.episodes += other.episodes;
        self.lobbies += other.lobbies;
        self.placement_sum += other.placement_sum;
    }
}

#[path = "synth.rs"]
pub mod synth;

pub struct CollectSummary {
    pub episodes: usize,
    pub lobbies: usize,
    pub decisions: usize,
    pub avg_entities: f64,
    pub avg_actions: f64,
    pub mean_placement: f64,
    pub elapsed_secs: f64,
    pub total_bytes: u64,
}

/// Pure-Rust multi-threaded teacher BC collector.
/// Runs all worker threads in parallel with zero Python/GIL overhead and writes flat CSR `.npy`
/// arrays into `out_dir` ready for instant memory-mapped loading by `bc_train.py train`.
pub fn collect_teacher_bc(
    games: usize,
    threads: usize,
    seed_start: i64,
    teacher_policy: &Policy,
    all_seats: bool,
    out_dir: &std::path::Path,
) -> Result<CollectSummary, String> {
    collect_dagger_bc(
        games,
        threads,
        seed_start,
        teacher_policy,
        teacher_policy,
        all_seats,
        None,
        None,
        1.0,
        out_dir,
    )
}

/// Pure-Rust multi-threaded teacher BC / DAgger / distillation collector.
/// When `teacher_net` is `Some`, uses that frozen `.pacnet` (with recurrent GRU) as the
/// supervised teacher instead of `teacher_policy`.
pub fn collect_dagger_bc(
    games: usize,
    threads: usize,
    seed_start: i64,
    teacher_policy: &Policy,
    opponent_policy: &Policy,
    all_seats: bool,
    student: Option<std::sync::Arc<crate::worker::entity_net::EntityNet>>,
    teacher_net: Option<std::sync::Arc<crate::worker::entity_net::EntityNet>>,
    beta: f32,
    out_dir: &std::path::Path,
) -> Result<CollectSummary, String> {
    use crate::worker::entity_net::NetScratch;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Instant;

    let seats_per_lobby = if all_seats { 8usize } else { 1usize };
    let target_lobbies = games.div_ceil(seats_per_lobby).max(1);
    let n_threads = threads.max(1).min(target_lobbies);
    let next_lobby = Arc::new(AtomicUsize::new(0));
    let done_lobbies = Arc::new(AtomicUsize::new(0));
    let t0 = Instant::now();

    let mut handles = Vec::with_capacity(n_threads);
    for tid in 0..n_threads {
        let t_pol = teacher_policy.clone();
        let o_pol = opponent_policy.clone();
        let stu = student.as_ref().map(Arc::clone);
        let tnet = teacher_net.as_ref().map(Arc::clone);
        let next_lobby = Arc::clone(&next_lobby);
        let done_lobbies = Arc::clone(&done_lobbies);
        handles.push(
            thread::Builder::new()
                .name(format!("pac-collect-{tid}"))
                .spawn(move || -> Result<CsrShard, String> {
                    let record_scripted = tnet.is_none();
                    let mut slot = EnvSlot::new_with_teacher(o_pol, t_pol, false, record_scripted, all_seats);
                    let mut shard = CsrShard::default();
                    let mut seat_bufs: [CsrShard; 8] = std::array::from_fn(|_| CsrShard::default());
                    let d_model = stu.as_ref().map_or(128, |n| n.d_model);
                    let td_model = tnet.as_ref().map_or(128, |n| n.d_model);
                    let mut scratch = NetScratch::new(d_model);
                    let mut hidden = vec![0.0f32; d_model];
                    let mut t_scratch = NetScratch::new(td_model);
                    let mut t_hiddens: [Vec<f32>; 8] = std::array::from_fn(|_| vec![0.0f32; td_model]);
                    let mut rng = (seed_start as u64).wrapping_add((tid as u64 + 1) * 0x9E37_79B9_7F4A_7C15) | 1;
                    loop {
                        let lobby_idx = next_lobby.fetch_add(1, Ordering::Relaxed);
                        if lobby_idx >= target_lobbies {
                            break;
                        }
                        for h in &mut t_hiddens {
                            h.fill(0.0);
                        }
                        let seed = seed_start.wrapping_add(lobby_idx as i64);
                        let seat0 = if all_seats { 0 } else { lobby_idx % 8 };
                        let mut out = slot.reset(seed, seat0)?;
                        for p in 0..8 {
                            slot.g.state.players[p].route =
                                crate::policy::route::route_enabled() && record_scripted && (all_seats || p == seat0);
                        }
                        let mut last_stage = [out.stage; 8];
                        let mut move_budget = [0i32; 8];
                        while out.done == 0 {
                            let n_act = out.action_count;
                            let s = (out.seat as usize).min(7);
                            if out.stage != last_stage[s] {
                                move_budget[s] = 0;
                                last_stage[s] = out.stage;
                            }
                            if let Some(ref tn) = tnet {
                                let mask_move = move_budget[s] >= 4;
                                let net_out = tn.forward(&out, &mut t_hiddens[s], false, mask_move, &mut t_scratch);
                                let na = (n_act.max(0) as usize).min(MAX_ACTIONS);
                                let hm_teacher = std::env::var("PAC_HUMAN_META_TEACHER").as_deref() == Ok("1");
                                let mut chosen_a: Option<usize> = None;
                                if hm_teacher && out.phase == 0 && na > 0 {
                                    // Gentle human-meta comp & BiS equip nudge on Buy/Equip logits
                                    for i in 0..na {
                                        match slot.pending_actions.get(i) {
                                            Some(Action::Buy(_)) => {
                                                let us = out.action_feats[i * ACTION_FEAT_DIM + 52];
                                                let syn = out.action_feats[i * ACTION_FEAT_DIM + 53];
                                                t_scratch.joint_log_probs[i] += 0.15 * us + 0.25 * syn;
                                            }
                                            Some(Action::Equip { .. }) => {
                                                let bis = out.action_feats[i * ACTION_FEAT_DIM + 54];
                                                t_scratch.joint_log_probs[i] += 0.35 * bis;
                                            }
                                            _ => {}
                                        }
                                    }
                                    // Once teacher finishes shopping/combining (wants to Advance), handle lineup deployment cleanly
                                    let (top_a, _) = sample_action(&t_scratch.joint_log_probs, na, true, 1.0, &mut rng);
                                    if matches!(slot.pending_actions.get(top_a), Some(Action::Advance)) {
                                        let p_cur = &slot.g.world.players[s];
                                        let cap = p_cur.level.max(1.0) as usize;
                                        let on_b = p_cur.board.keys().into_iter().filter(|&id| {
                                            slot.g.world[id].position_y > 0 && pokemon::does_count_for_team_size(&slot.g, id)
                                        }).count();
                                        if on_b < cap {
                                            let mut best_mv: Option<(usize, f32)> = None;
                                            for i in 0..na {
                                                if matches!(slot.pending_actions.get(i), Some(Action::Move { y, .. }) if *y > 0) {
                                                    let sc = out.action_feats[i * ACTION_FEAT_DIM + 55];
                                                    if best_mv.map_or(true, |(_, bs)| sc > bs) {
                                                        best_mv = Some((i, sc));
                                                    }
                                                }
                                            }
                                            if let Some((idx, _)) = best_mv {
                                                chosen_a = Some(idx);
                                            }
                                        } else if move_budget[s] < 3 {
                                            let mut best_sw: Option<(usize, f32)> = None;
                                            for i in 0..na {
                                                if matches!(slot.pending_actions.get(i), Some(Action::Switch { .. })) {
                                                    let sc = out.action_feats[i * ACTION_FEAT_DIM + 55];
                                                    if sc > 0.30 && best_sw.map_or(true, |(_, bs)| sc > bs) {
                                                        best_sw = Some((i, sc));
                                                    }
                                                }
                                            }
                                            if let Some((idx, _)) = best_sw {
                                                chosen_a = Some(idx);
                                            }
                                        }
                                    }
                                }
                                let a = if let Some(ca) = chosen_a {
                                    ca
                                } else {
                                    sample_action(&t_scratch.joint_log_probs, na, hm_teacher, 0.35, &mut rng).0
                                };
                                out.teacher_action = a as i32;
                                out.teacher_steer = net_out.steer;
                                if out.action_kind[a] == 5 {
                                    move_budget[s] += 1;
                                }
                            }
                            let t_act = out.teacher_action;
                            if n_act > 0 && t_act >= 0 && t_act < n_act {
                                seat_bufs[s].append_step(&out);
                            }
                            let mut use_teacher = true;
                            if stu.is_some() && beta < 1.0 {
                                rng ^= rng << 13;
                                rng ^= rng >> 7;
                                rng ^= rng << 17;
                                let u = ((rng >> 11) as f64) * (1.0 / ((1u64 << 53) as f64));
                                if (u as f32) >= beta {
                                    use_teacher = false;
                                }
                            }
                            let (act, sdx, sdy) = if !use_teacher {
                                if let Some(ref net) = stu {
                                    let mask_move = move_budget[s] >= 4;
                                    let net_out = net.forward(&out, &mut hidden, true, mask_move, &mut scratch);
                                    let na = (n_act.max(0) as usize).min(MAX_ACTIONS);
                                    let (a, _) = sample_action(&scratch.joint_log_probs, na, true, 1.0, &mut rng);
                                    if out.action_kind[a] == 5 {
                                        move_budget[s] += 1;
                                    }
                                    (a as i32, net_out.steer[0], net_out.steer[1])
                                } else {
                                    (if t_act >= 0 && t_act < n_act { t_act } else { 0 }, out.teacher_steer[0], out.teacher_steer[1])
                                }
                            } else {
                                (if t_act >= 0 && t_act < n_act { t_act } else { 0 }, out.teacher_steer[0], out.teacher_steer[1])
                            };
                            out = slot.step(act, sdx, sdy)?;
                        }
                        let seat_range = if all_seats { 0..8 } else { seat0..seat0 + 1 };
                        for s in seat_range {
                            let sb = &mut seat_bufs[s];
                            let n_steps = sb.entity_count.len();
                            if n_steps == 0 {
                                continue;
                            }
                            let place = if all_seats {
                                out.all_placements[s]
                            } else {
                                out.placement
                            }
                            .clamp(1, 8) as i8;
                            let ep_id = shard.episodes as i32;
                            sb.placement.resize(n_steps, place);
                            sb.episode_id.resize(n_steps, ep_id);
                            sb.episodes = 1;
                            sb.placement_sum = place as u64;
                            shard.merge_from(sb, 0);
                            *sb = CsrShard::default();
                        }
                        shard.lobbies += 1;
                        let completed = done_lobbies.fetch_add(1, Ordering::Relaxed) + 1;
                        if completed % 25 == 0 || completed == target_lobbies {
                            let dt = t0.elapsed().as_secs_f64().max(1e-6);
                            let eps = (completed * seats_per_lobby).min(games);
                            eprintln!(
                                "[collect_bc] lobbies {completed}/{target_lobbies} (~{eps}/{games} eps) | {:.1} ep/s | {dt:.1}s",
                                (completed * seats_per_lobby) as f64 / dt
                            );
                        }
                    }
                    Ok(shard)
                })
                .map_err(|e| format!("spawn worker {tid}: {e}"))?,
        );
    }

    let mut shards = Vec::with_capacity(n_threads);
    for h in handles {
        let s = h
            .join()
            .map_err(|_| "collect worker thread panicked".to_string())??;
        shards.push(s);
    }

    // Merge shards into one contiguous CSR dataset.
    let mut merged = CsrShard::default();
    let mut ep_offset = 0i32;
    for s in shards {
        let eps = s.episodes as i32;
        merged.merge_from(&s, ep_offset);
        ep_offset += eps;
    }

    let n = merged.entity_count.len();
    if n == 0 {
        return Err("No training decisions collected.".into());
    }
    let total_bytes = write_csr(&merged, out_dir)?;
    let e_total = merged.entities_flat.len() / ENTITY_DIM;
    let a_total = merged.action_kind_flat.len();
    let elapsed_secs = t0.elapsed().as_secs_f64();
    Ok(CollectSummary {
        episodes: merged.episodes,
        lobbies: merged.lobbies,
        decisions: n,
        avg_entities: e_total as f64 / n as f64,
        avg_actions: a_total as f64 / n as f64,
        mean_placement: merged.placement_sum as f64 / merged.episodes.max(1) as f64,
        elapsed_secs,
        total_bytes,
    })
}

/// Writes a CSR dataset as the flat `.npy` files `bc_train.py train` memory-maps; returns the bytes written.
fn write_csr(merged: &CsrShard, out_dir: &std::path::Path) -> Result<u64, String> {
    let n = merged.entity_count.len();
    let mut entity_offsets = Vec::with_capacity(n + 1);
    let mut action_offsets = Vec::with_capacity(n + 1);
    entity_offsets.push(0i64);
    action_offsets.push(0i64);
    let mut e_acc = 0i64;
    let mut a_acc = 0i64;
    for i in 0..n {
        e_acc += merged.entity_count[i] as i64;
        a_acc += merged.action_count[i] as i64;
        entity_offsets.push(e_acc);
        action_offsets.push(a_acc);
    }

    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("create dir {}: {e}", out_dir.display()))?;

    let e_total = e_acc as usize;
    let a_total = a_acc as usize;
    let files: &[(&str, &str, &[usize], &[u8])] = &[
        ("global_obs.npy", "<f4", &[n, GLOBAL_DIM], as_le_bytes(&merged.global_obs)),
        ("entities_flat.npy", "<f2", &[e_total, ENTITY_DIM], as_le_bytes(&merged.entities_flat)),
        ("entity_group_flat.npy", "|i1", &[e_total], as_le_bytes(&merged.entity_group_flat)),
        ("entity_offsets.npy", "<i8", &[n + 1], as_le_bytes(&entity_offsets)),
        ("entity_count.npy", "<i2", &[n], as_le_bytes(&merged.entity_count)),
        ("action_feats_flat.npy", "<f2", &[a_total, ACTION_FEAT_DIM], as_le_bytes(&merged.action_feats_flat)),
        ("action_kind_flat.npy", "|i1", &[a_total], as_le_bytes(&merged.action_kind_flat)),
        ("action_entity_idx_flat.npy", "<i2", &[a_total], as_le_bytes(&merged.action_entity_idx_flat)),
        ("action_target_hex_flat.npy", "|i1", &[a_total], as_le_bytes(&merged.action_target_hex_flat)),
        ("action_offsets.npy", "<i8", &[n + 1], as_le_bytes(&action_offsets)),
        ("action_count.npy", "<i2", &[n], as_le_bytes(&merged.action_count)),
        ("teacher_action.npy", "<i2", &[n], as_le_bytes(&merged.teacher_action)),
        ("teacher_steer.npy", "<f4", &[n, 2], as_le_bytes(&merged.teacher_steer)),
        ("placement.npy", "|i1", &[n], as_le_bytes(&merged.placement)),
        ("round_result.npy", "|i1", &[n], as_le_bytes(&merged.round_result)),
        ("round_hp_delta.npy", "<f4", &[n], as_le_bytes(&merged.round_hp_delta)),
        ("episode_id.npy", "<i4", &[n], as_le_bytes(&merged.episode_id)),
    ];

    let mut total_bytes = 0u64;
    for (name, descr, shape, bytes) in files {
        let p = out_dir.join(name);
        write_npy_bytes(&p, descr, shape, bytes)?;
        total_bytes += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    }

    Ok(total_bytes)
}

/// Deterministic xorshift64* PRNG for lock-free per-thread categorical sampling.
#[inline]
fn rng_f32(state: &mut u64) -> f32 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    let v = x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40;
    (v as f32) / ((1u32 << 24) as f32)
}

#[inline]
fn sample_action(
    joint_lp: &[f32],
    n_act: usize,
    greedy: bool,
    temperature: f32,
    rng: &mut u64,
) -> (usize, f32) {
    if n_act == 0 {
        return (0, 0.0);
    }
    if greedy {
        let mut best_i = 0usize;
        let mut best_v = joint_lp[0];
        for i in 1..n_act {
            if joint_lp[i] > best_v {
                best_v = joint_lp[i];
                best_i = i;
            }
        }
        return (best_i, best_v);
    }
    let inv_t = 1.0 / temperature.max(1e-4);
    let mut max_v = f32::NEG_INFINITY;
    for &v in &joint_lp[..n_act] {
        let s = v * inv_t;
        if s > max_v {
            max_v = s;
        }
    }
    let mut sum = 0.0f32;
    for &v in &joint_lp[..n_act] {
        sum += (v * inv_t - max_v).exp();
    }
    let mut u = rng_f32(rng) * sum;
    for i in 0..n_act {
        u -= (joint_lp[i] * inv_t - max_v).exp();
        if u <= 0.0 {
            return (i, joint_lp[i]);
        }
    }
    (n_act - 1, joint_lp[n_act - 1])
}

pub struct EvalNetSummary {
    pub games: usize,
    pub decisions: usize,
    pub mean_place: f64,
    pub pairwise_winrate: f64,
    pub top4_rate: f64,
    pub first_rate: f64,
    pub elapsed_secs: f64,
}

/// Pure-Rust multi-threaded evaluation of an `EntityNet` (`.pacnet`) against an opponent policy.
pub fn eval_entity_net(
    net: std::sync::Arc<crate::worker::entity_net::EntityNet>,
    opponent: &Policy,
    opp_net: Option<std::sync::Arc<crate::worker::entity_net::EntityNet>>,
    opp_temperature: f32,
    games: usize,
    threads: usize,
    seed_start: i64,
    greedy: bool,
    temperature: f32,
    stateless: bool,
    max_moves_per_stage: i32,
) -> Result<EvalNetSummary, String> {
    use crate::worker::entity_net::NetScratch;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Instant;

    let n_threads = threads.max(1).min(games.max(1));
    let next_game = Arc::new(AtomicUsize::new(0));
    let t0 = Instant::now();
    let d_model = net.d_model;
    let opp_d_model = opp_net.as_ref().map(|n| n.d_model).unwrap_or(d_model);

    let mut handles = Vec::with_capacity(n_threads);
    for tid in 0..n_threads {
        let net = Arc::clone(&net);
        let opp = opponent.clone();
        let opp_net = opp_net.clone();
        let next_game = Arc::clone(&next_game);
        handles.push(
            thread::Builder::new()
                .name(format!("pac-eval-{tid}"))
                .spawn(move || -> Result<(Vec<i32>, usize), String> {
                    let has_opp_net = opp_net.is_some();
                    let mut slot = EnvSlot::new(opp, false, false, has_opp_net);
                    let mut scratch = NetScratch::new(d_model);
                    let mut opp_scratch = NetScratch::new(opp_d_model);
                    let mut hidden = vec![0.0f32; d_model];
                    let mut opp_hiddens: [Vec<f32>; 8] = std::array::from_fn(|_| vec![0.0f32; opp_d_model]);
                    let mut places = Vec::new();
                    let mut decisions = 0usize;
                    let mut rng: u64;
                    loop {
                        let g_idx = next_game.fetch_add(1, Ordering::Relaxed);
                        if g_idx >= games {
                            break;
                        }
                        hidden.fill(0.0);
                        for h in &mut opp_hiddens {
                            h.fill(0.0);
                        }
                        let seed = seed_start.wrapping_add(g_idx as i64);
                        rng = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
                        let hero_seat = g_idx % 8;
                        let mut out = slot.reset(seed, if has_opp_net { 0 } else { hero_seat })?;
                        slot.g.state.players[hero_seat].item_picker = crate::policy::item_picker_enabled();
                        slot.g.state.players[hero_seat].archetype_commit = crate::policy::archetype_commit::archetype_enabled();
                        slot.g.state.players[hero_seat].route = crate::policy::route::route_enabled();
                        let mut last_stage = [out.stage; 8];
                        let mut move_budget = [0i32; 8];
                        while out.done == 0 {
                            let s = if has_opp_net { (out.seat as usize).min(7) } else { hero_seat };
                            if out.stage != last_stage[s] {
                                move_budget[s] = 0;
                                last_stage[s] = out.stage;
                            }
                            let mask_move = max_moves_per_stage > 0 && move_budget[s] >= max_moves_per_stage;
                            let n_act = (out.action_count.max(0) as usize).min(MAX_ACTIONS);
                            let (act, steer) = if !has_opp_net || s == hero_seat {
                                let net_out = net.forward(&out, &mut hidden, stateless, mask_move, &mut scratch);
                                let (a, _) = sample_action(&scratch.joint_log_probs, n_act, greedy, temperature, &mut rng);
                                decisions += 1;
                                (a, net_out.steer)
                            } else {
                                let on = opp_net.as_ref().unwrap();
                                let net_out = on.forward(&out, &mut opp_hiddens[s], stateless, mask_move, &mut opp_scratch);
                                let (a, _) = sample_action(&opp_scratch.joint_log_probs, n_act, greedy, opp_temperature, &mut rng);
                                (a, net_out.steer)
                            };
                            if max_moves_per_stage > 0 && out.action_kind[act] == 5 {
                                move_budget[s] += 1;
                            }
                            out = slot.step(act as i32, steer[0], steer[1])?;
                        }
                        let place = if has_opp_net { out.all_placements[hero_seat] } else { out.placement };
                        places.push(place.clamp(1, 8));
                    }
                    Ok((places, decisions))
                })
                .map_err(|e| format!("spawn eval worker {tid}: {e}"))?,
        );
    }

    let mut all_places = Vec::with_capacity(games);
    let mut total_decisions = 0usize;
    for h in handles {
        let (p, d) = h.join().map_err(|_| "eval worker panicked".to_string())??;
        all_places.extend_from_slice(&p);
        total_decisions += d;
    }

    let n = all_places.len().max(1) as f64;
    let mean_place = all_places.iter().map(|&p| p as f64).sum::<f64>() / n;
    let pairwise_winrate = all_places.iter().map(|&p| (8.0 - p as f64) / 7.0).sum::<f64>() / n;
    let top4_rate = all_places.iter().filter(|&&p| p <= 4).count() as f64 / n;
    let first_rate = all_places.iter().filter(|&&p| p == 1).count() as f64 / n;

    Ok(EvalNetSummary {
        games: all_places.len(),
        decisions: total_decisions,
        mean_place,
        pairwise_winrate,
        top4_rate,
        first_rate,
        elapsed_secs: t0.elapsed().as_secs_f64(),
    })
}

#[derive(Default)]
struct RlShard {
    global_obs: Vec<f32>,
    entities_flat: Vec<u16>,
    entity_group_flat: Vec<i8>,
    entity_count: Vec<i16>,
    action_feats_flat: Vec<u16>,
    action_kind_flat: Vec<i8>,
    action_entity_idx_flat: Vec<i16>,
    action_target_hex_flat: Vec<i8>,
    action_count: Vec<i16>,
    action: Vec<i16>,
    old_log_prob: Vec<f32>,
    value: Vec<f32>,
    reward: Vec<f32>,
    returns: Vec<f32>,
    advantages: Vec<f32>,
    upgo_adv: Vec<f32>,
    placement: Vec<i8>,
    round_result: Vec<i8>,
    round_hp_delta: Vec<f32>,
    move_capped: Vec<u8>,
    chosen_kind: Vec<i8>,
    episode_id: Vec<i32>,
    hidden_flat: Vec<u16>,
    hidden_dim: usize,
    episodes: usize,
    lobbies: usize,
    placement_sum: u64,
    bq_sum: f64,
    bq_n: usize,
    stage: Vec<i8>,
    priv_flat: Vec<u16>,
    ep_bq: Vec<f32>,
    pending_bq: f32,
    board_value: Vec<f32>,
    ckpt_phi: Vec<f32>,
    ckpt_stage: Vec<f32>,
}

/// Future stages whose opening shop and held items feed the privileged critic (`PAC_PRIV_STAGES`, 0 = off).
pub fn priv_stages() -> usize {
    std::env::var("PAC_PRIV_STAGES").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}

const PRIV_STATIC: usize = 61;
const PRIV_ITEMS_AT: usize = 18 + 18 + 10;
const PRIV_ITEMS: usize = 22;
/// Per future stage: shop static-descriptor mean and max, held items, present flag.
pub const PRIV_PER_STAGE: usize = 2 * PRIV_STATIC + PRIV_ITEMS + 1;

impl RlShard {
    fn append_step(
        &mut self,
        out: &SlotOutput,
        act: i16,
        log_prob: f32,
        value: f32,
        move_capped: bool,
        hidden_in: &[f32],
    ) {
        let n_ent = (out.entity_count.max(0) as usize).min(MAX_ENTITIES);
        let n_act = (out.action_count.max(0) as usize).min(MAX_ACTIONS);
        self.global_obs.extend_from_slice(&out.global);
        for &v in &out.entities[..n_ent * ENTITY_DIM] {
            self.entities_flat.push(f32_to_f16_bits(v));
        }
        for &g in &out.entity_group[..n_ent] {
            self.entity_group_flat.push(g as i8);
        }
        self.entity_count.push(n_ent as i16);
        for &v in &out.action_feats[..n_act * ACTION_FEAT_DIM] {
            self.action_feats_flat.push(f32_to_f16_bits(v));
        }
        for &k in &out.action_kind[..n_act] {
            self.action_kind_flat.push(k as i8);
        }
        for &e in &out.action_entity_idx[..n_act] {
            self.action_entity_idx_flat.push(e as i16);
        }
        for &h in &out.action_target_hex[..n_act] {
            self.action_target_hex_flat.push(h as i8);
        }
        self.action_count.push(n_act as i16);
        self.action.push(act);
        self.old_log_prob.push(log_prob);
        self.value.push(value);
        self.round_result.push(out.round_result as i8);
        self.round_hp_delta.push(out.round_hp_delta);
        self.move_capped.push(u8::from(move_capped));
        let ck = if (act as usize) < n_act { out.action_kind[act as usize] as i8 } else { 0 };
        self.chosen_kind.push(ck);
        self.stage.push(out.stage.clamp(0, 127) as i8);
        if !hidden_in.is_empty() {
            self.hidden_dim = hidden_in.len();
            for &v in hidden_in {
                self.hidden_flat.push(f32_to_f16_bits(v));
            }
        }
    }

    fn finalize_episode(
        &mut self,
        place: i32,
        ep_id: i32,
        gamma: f32,
        lam: f32,
        shape_scale: f32,
        step_penalty: f32,
        terminal_bonus: f32,
    ) {
        let n = self.entity_count.len();
        if n == 0 {
            return;
        }
        let term_r = (4.5 - place as f32) / 3.5 + terminal_bonus;
        let ckpt_pot: Vec<f32> = match crate::worker::resources::ckpt() {
            Some(c) if self.ckpt_phi.len() == n => {
                let mut held = 0.0f32;
                (0..n)
                    .map(|t| {
                        let st = self.ckpt_stage[t] as f64;
                        if st < c.from {
                            0.0
                        } else if st <= c.to {
                            held = self.ckpt_phi[t];
                            held
                        } else if c.hold {
                            held
                        } else {
                            0.0
                        }
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        self.reward.resize(n, 0.0);
        for t in 0..n {
            // Round feedback arrives on the step AFTER combat; attribute shaping to step t.
            let next_hp = if t + 1 < n { self.round_hp_delta[t + 1] } else { 0.0 };
            let next_res = if t + 1 < n { self.round_result[t + 1] as f32 } else { 0.0 };
            let mut shp = shape_scale * (0.003 * next_hp.clamp(-30.0, 30.0) + 0.01 * next_res);
            if self.ckpt_phi.len() == n {
                let phi_next = if t + 1 < n {
                    ckpt_pot[t + 1]
                } else if crate::worker::resources::ckpt().is_some_and(|c| c.hold) {
                    ckpt_pot[t]
                } else {
                    0.0
                };
                shp += phi_next - ckpt_pot[t];
            }
            if self.board_value.len() == n && t + 1 < n {
                shp += crate::worker::resources::value_shape() * (self.board_value[t + 1] - self.board_value[t]) / 100.0;
            }
            let pen = if step_penalty > 0.0 {
                match self.chosen_kind[t] {
                    4 | 5 => -step_penalty,
                    10 => -2.0 * step_penalty,
                    _ => 0.0,
                }
            } else {
                0.0
            };
            self.reward[t] = shp + pen + if t + 1 == n { term_r } else { 0.0 };
        }
        self.returns.resize(n, 0.0);
        self.advantages.resize(n, 0.0);
        self.upgo_adv.resize(n, 0.0);
        let mut gae = 0.0f32;
        let mut upgo_g = 0.0f32;
        for t in (0..n).rev() {
            let next_v = if t + 1 < n { self.value[t + 1] } else { 0.0 };
            let delta = self.reward[t] + gamma * next_v - self.value[t];
            gae = delta + gamma * lam * gae;
            self.advantages[t] = gae;
            self.returns[t] = gae + self.value[t];
            let upgo_next = if t + 1 < n { next_v.max(upgo_g) } else { 0.0 };
            upgo_g = self.reward[t] + gamma * upgo_next;
            self.upgo_adv[t] = (upgo_g - self.value[t]).max(0.0);
        }
        self.placement.resize(n, place.clamp(1, 8) as i8);
        self.episode_id.resize(n, ep_id);
        self.ep_bq.resize(n, self.pending_bq);
        let k = priv_stages();
        if k > 0 {
            self.build_privileged(k);
        }
        self.episodes = 1;
        self.placement_sum = place.clamp(1, 8) as u64;
    }

    /// Hindsight features for each step: the opening shop and held items of the next `k` stages
    /// this seat reaches. Only a critic may read them; the actor never sees them.
    fn build_privileged(&mut self, k: usize) {
        let n = self.entity_count.len();
        let mut ent_off = Vec::with_capacity(n + 1);
        ent_off.push(0usize);
        for &c in &self.entity_count {
            ent_off.push(ent_off.last().unwrap() + c as usize);
        }
        let mut openers: Vec<(i8, usize)> = Vec::new();
        for t in 0..n {
            if openers.last().map_or(true, |&(s, _)| s != self.stage[t]) {
                openers.push((self.stage[t], t));
            }
        }
        let mut per_opener = vec![0.0f32; openers.len() * PRIV_PER_STAGE];
        for (j, &(_, t)) in openers.iter().enumerate() {
            let row = &mut per_opener[j * PRIV_PER_STAGE..(j + 1) * PRIV_PER_STAGE];
            let mut cnt = 0usize;
            for e in ent_off[t]..ent_off[t + 1] {
                if self.entity_group_flat[e] != 2 {
                    continue;
                }
                cnt += 1;
                for d in 0..PRIV_STATIC {
                    let v = f16_bits_to_f32(self.entities_flat[e * ENTITY_DIM + d]);
                    row[d] += v;
                    if cnt == 1 || v > row[PRIV_STATIC + d] {
                        row[PRIV_STATIC + d] = v;
                    }
                }
            }
            if cnt > 0 {
                for d in 0..PRIV_STATIC {
                    row[d] /= cnt as f32;
                }
            }
            let g = &self.global_obs[t * GLOBAL_DIM..(t + 1) * GLOBAL_DIM];
            row[2 * PRIV_STATIC..2 * PRIV_STATIC + PRIV_ITEMS]
                .copy_from_slice(&g[PRIV_ITEMS_AT..PRIV_ITEMS_AT + PRIV_ITEMS]);
            row[PRIV_PER_STAGE - 1] = 1.0;
        }
        let dim = k * PRIV_PER_STAGE;
        self.priv_flat.clear();
        self.priv_flat.reserve(n * dim);
        let mut j = 0usize;
        for t in 0..n {
            while j + 1 < openers.len() && openers[j + 1].1 <= t {
                j += 1;
            }
            for f in 1..=k {
                if j + f < openers.len() {
                    let row = &per_opener[(j + f) * PRIV_PER_STAGE..(j + f + 1) * PRIV_PER_STAGE];
                    self.priv_flat.extend(row.iter().map(|&v| f32_to_f16_bits(v)));
                } else {
                    self.priv_flat.extend(std::iter::repeat(0u16).take(PRIV_PER_STAGE));
                }
            }
        }
    }

    fn merge_from(&mut self, other: &RlShard, ep_id_offset: i32) {
        self.global_obs.extend_from_slice(&other.global_obs);
        self.entities_flat.extend_from_slice(&other.entities_flat);
        self.entity_group_flat.extend_from_slice(&other.entity_group_flat);
        self.entity_count.extend_from_slice(&other.entity_count);
        self.action_feats_flat.extend_from_slice(&other.action_feats_flat);
        self.action_kind_flat.extend_from_slice(&other.action_kind_flat);
        self.action_entity_idx_flat.extend_from_slice(&other.action_entity_idx_flat);
        self.action_target_hex_flat.extend_from_slice(&other.action_target_hex_flat);
        self.action_count.extend_from_slice(&other.action_count);
        self.action.extend_from_slice(&other.action);
        self.old_log_prob.extend_from_slice(&other.old_log_prob);
        self.value.extend_from_slice(&other.value);
        self.reward.extend_from_slice(&other.reward);
        self.returns.extend_from_slice(&other.returns);
        self.advantages.extend_from_slice(&other.advantages);
        self.upgo_adv.extend_from_slice(&other.upgo_adv);
        self.placement.extend_from_slice(&other.placement);
        self.round_result.extend_from_slice(&other.round_result);
        self.round_hp_delta.extend_from_slice(&other.round_hp_delta);
        self.move_capped.extend_from_slice(&other.move_capped);
        self.episode_id
            .extend(other.episode_id.iter().map(|&id| id + ep_id_offset));
        if other.hidden_dim > 0 {
            self.hidden_dim = other.hidden_dim;
            self.hidden_flat.extend_from_slice(&other.hidden_flat);
        }
        self.episodes += other.episodes;
        self.lobbies += other.lobbies;
        self.placement_sum += other.placement_sum;
        self.bq_sum += other.bq_sum;
        self.bq_n += other.bq_n;
        self.stage.extend_from_slice(&other.stage);
        self.priv_flat.extend_from_slice(&other.priv_flat);
        self.ep_bq.extend_from_slice(&other.ep_bq);
    }
}

/// Pure-Rust multi-threaded full-episode RL rollout collector (1-seat vs opponent OR 8-seat self-play).
/// Computes exact full-episode GAE + UPGO returns in Rust and writes CSR `.npy` arrays to `out_dir`.
pub fn rollout_entity_net(
    net: std::sync::Arc<crate::worker::entity_net::EntityNet>,
    opponent: &Policy,
    opp_net: Option<std::sync::Arc<crate::worker::entity_net::EntityNet>>,
    opp_temperature: f32,
    games: usize,
    threads: usize,
    seed_start: i64,
    all_seats: bool,
    temperature: f32,
    stateless: bool,
    max_moves_per_stage: i32,
    gamma: f32,
    lam: f32,
    shape_scale: f32,
    step_penalty: f32,
    elite_boards: Option<std::sync::Arc<Vec<crate::models::player::Side>>>,
    elite_board_bonus: f32,
    board_quality_bonus: f32,
    out_dir: &std::path::Path,
) -> Result<CollectSummary, String> {
    use crate::policy::tactics::capture_side;
    use crate::trace::{FightCase, value_fight};
    use crate::worker::entity_net::NetScratch;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Instant;

    let has_opp_net = opp_net.is_some();
    let record_all = all_seats && !has_opp_net;
    let seats_per_lobby = if record_all { 8usize } else { 1usize };
    let target_lobbies = games.div_ceil(seats_per_lobby).max(1);
    let n_threads = threads.max(1).min(target_lobbies);
    let next_lobby = Arc::new(AtomicUsize::new(0));
    let t0 = Instant::now();
    let d_model = net.d_model;
    let opp_d_model = opp_net.as_ref().map(|n| n.d_model).unwrap_or(d_model);

    let mut handles = Vec::with_capacity(n_threads);
    for tid in 0..n_threads {
        let net = Arc::clone(&net);
        let opp = opponent.clone();
        let opp_net = opp_net.clone();
        let elite_boards = elite_boards.clone();
        let next_lobby = Arc::clone(&next_lobby);
        handles.push(
            thread::Builder::new()
                .name(format!("pac-rl-{tid}"))
                .spawn(move || -> Result<RlShard, String> {
                    let mut slot = EnvSlot::new(opp, false, false, record_all || has_opp_net);
                    let mut scratch = NetScratch::new(d_model);
                    let mut opp_scratch = NetScratch::new(opp_d_model);
                    let mut hiddens: [Vec<f32>; 8] = std::array::from_fn(|_| vec![0.0f32; d_model]);
                    let mut opp_hiddens: [Vec<f32>; 8] = std::array::from_fn(|_| vec![0.0f32; opp_d_model]);
                    let mut seat_bufs: [RlShard; 8] = std::array::from_fn(|_| RlShard::default());
                    let mut shard = RlShard::default();
                    let mut rng = (seed_start as u64).wrapping_add((tid as u64 + 1) * 0x9E37_79B9_7F4A_7C15);
                    if rng == 0 {
                        rng = 1;
                    }
                    loop {
                        let lobby_idx = next_lobby.fetch_add(1, Ordering::Relaxed);
                        if lobby_idx >= target_lobbies {
                            break;
                        }
                        for h in &mut hiddens {
                            h.fill(0.0);
                        }
                        for h in &mut opp_hiddens {
                            h.fill(0.0);
                        }
                        let seed = seed_start.wrapping_add(lobby_idx as i64);
                        let hero_seat = lobby_idx % 8;
                        let seat0 = if record_all || has_opp_net { 0 } else { hero_seat };
                        let mut out = slot.reset(seed, seat0)?;
                        let mut last_stage = [out.stage; 8];
                        let mut move_budget = [0i32; 8];
                        while out.done == 0 {
                            let s = (out.seat as usize).min(7);
                            if out.stage != last_stage[s] {
                                move_budget[s] = 0;
                                last_stage[s] = out.stage;
                            }
                            let mask_move = max_moves_per_stage > 0 && move_budget[s] >= max_moves_per_stage;
                            let n_act = (out.action_count.max(0) as usize).min(MAX_ACTIONS);
                            let (act, steer) = if !has_opp_net || s == hero_seat {
                                let mut h_prev = [0.0f32; 512];
                                if !stateless {
                                    h_prev[..d_model].copy_from_slice(&hiddens[s]);
                                }
                                let net_out = net.forward(&out, &mut hiddens[s], stateless, mask_move, &mut scratch);
                                let (a, lp) = sample_action(&scratch.joint_log_probs, n_act, false, temperature, &mut rng);
                                seat_bufs[s].append_step(&out, a as i16, lp, net_out.value, mask_move, &h_prev[..d_model]);
                                if crate::worker::resources::value_shape() > 0.0 {
                                    seat_bufs[s].board_value.push(crate::worker::resources::fielded_gold(&slot.g, s) as f32);
                                }
                                if let Some(c) = crate::worker::resources::ckpt() {
                                    seat_bufs[s].ckpt_phi.push(crate::worker::resources::ckpt_phi(&slot.g, s, c));
                                    seat_bufs[s].ckpt_stage.push(slot.g.state.stage_level as f32);
                                }
                                (a, net_out.steer)
                            } else {
                                let on = opp_net.as_ref().unwrap();
                                let net_out = on.forward(&out, &mut opp_hiddens[s], stateless, mask_move, &mut opp_scratch);
                                let (a, _) = sample_action(&opp_scratch.joint_log_probs, n_act, false, opp_temperature, &mut rng);
                                (a, net_out.steer)
                            };
                            if max_moves_per_stage > 0 && out.action_kind[act] == 5 {
                                move_budget[s] += 1;
                            }
                            out = slot.step(act as i32, steer[0], steer[1])?;
                        }
                        let seat_range = if record_all { 0..8 } else { hero_seat..hero_seat + 1 };
                        for s in seat_range {
                            let sb = &mut seat_bufs[s];
                            if sb.entity_count.is_empty() {
                                continue;
                            }
                            let place = if record_all || has_opp_net {
                                out.all_placements[s]
                            } else {
                                out.placement
                            };
                            let mut elite_bonus = 0.0f32;
                            if elite_board_bonus > 0.0 {
                                if let Some(ref eb) = elite_boards {
                                    if !eb.is_empty() {
                                        let hero_side = capture_side(&slot.g, s);
                                        let stg = (out.stage.max(20) as f64).min(36.0);
                                        let mut wins = 0.0f64;
                                        let mut dmg_sum = 0.0f64;
                                        let n_b = 4usize.min(eb.len());
                                        for k in 0..n_b {
                                            let r_idx = (lobby_idx * 4 + s * 3 + k) % eb.len();
                                            let red = (k & 1) == 1;
                                            let (blue, right) = if red { (&eb[r_idx], &hero_side) } else { (&hero_side, &eb[r_idx]) };
                                            let case = FightCase {
                                                id: "elite-bonus".into(),
                                                seed: (seed + (k as i64) * 17) as f64,
                                                stage: stg,
                                                blue: blue.clone(),
                                                red: right.clone(),
                                                ghost: None,
                                                pve: None,
                                                rule: None,
                                                tick_ms: Some(25.0),
                                            };
                                            let r = value_fight(&case, red);
                                            let (w, d) = match (r.winner, red) {
                                                ("blue", false) => (1.0, r.round_damage[0]),
                                                ("red", true) => (1.0, r.round_damage[1]),
                                                ("red", false) => (0.0, -r.round_damage[1]),
                                                ("blue", true) => (0.0, -r.round_damage[0]),
                                                _ => (0.5, -(stg / 2.0).ceil()),
                                            };
                                            wins += w;
                                            dmg_sum += d;
                                        }
                                        let wr = wins / n_b as f64;
                                        let dmg_norm = (dmg_sum / n_b as f64 / 20.0).clamp(-1.0, 1.0);
                                        let bag_pen = (hero_side.items.len() as f32).min(4.0) * 0.03;
                                        elite_bonus = elite_board_bonus * (wr as f32 + 0.35 * dmg_norm as f32) - bag_pen;
                                    }
                                }
                            }
                            if board_quality_bonus > 0.0 {
                                if let Some(ref eb) = elite_boards {
                                    if !eb.is_empty() {
                                        let hero_side = capture_side(&slot.g, s);
                                        let stg = (out.stage.max(20) as f64).min(36.0);
                                        let n_b = 8usize.min(eb.len());
                                        let mut wins = 0.0f64;
                                        for k in 0..n_b {
                                            let r_idx = (lobby_idx * 8 + s * 5 + k * 31) % eb.len();
                                            let red = (k & 1) == 1;
                                            let (blue, right) = if red { (&eb[r_idx], &hero_side) } else { (&hero_side, &eb[r_idx]) };
                                            let case = FightCase {
                                                id: "board-quality".into(),
                                                seed: (seed + (k as i64) * 23) as f64,
                                                stage: stg,
                                                blue: blue.clone(),
                                                red: right.clone(),
                                                ghost: None,
                                                pve: None,
                                                rule: None,
                                                tick_ms: Some(25.0),
                                            };
                                            wins += match (value_fight(&case, red).winner, red) {
                                                ("blue", false) | ("red", true) => 1.0,
                                                ("red", false) | ("blue", true) => 0.0,
                                                _ => 0.5,
                                            };
                                        }
                                        let bq_wr = wins / n_b as f64;
                                        sb.pending_bq = bq_wr as f32;
                                        shard.bq_sum += bq_wr;
                                        shard.bq_n += 1;
                                        elite_bonus += board_quality_bonus * (2.0 * bq_wr as f32 - 1.0);
                                    }
                                }
                            }
                            let ep_id = shard.episodes as i32;
                            sb.finalize_episode(place, ep_id, gamma, lam, shape_scale, step_penalty, elite_bonus);
                            shard.merge_from(sb, 0);
                            *sb = RlShard::default();
                        }
                        shard.lobbies += 1;
                    }
                    Ok(shard)
                })
                .map_err(|e| format!("spawn rl worker {tid}: {e}"))?,
        );
    }

    let mut merged = RlShard::default();
    let mut ep_offset = 0i32;
    for h in handles {
        let s = h.join().map_err(|_| "rl worker panicked".to_string())??;
        let eps = s.episodes as i32;
        merged.merge_from(&s, ep_offset);
        ep_offset += eps;
    }

    write_rl_shard_npy(&merged, out_dir, t0.elapsed().as_secs_f64())
}

fn write_rl_shard_npy(
    merged: &RlShard,
    out_dir: &std::path::Path,
    elapsed_secs: f64,
) -> Result<CollectSummary, String> {
    let n = merged.entity_count.len();
    if n == 0 {
        return Err("No RL transitions collected.".into());
    }
    let mut entity_offsets = Vec::with_capacity(n + 1);
    let mut action_offsets = Vec::with_capacity(n + 1);
    entity_offsets.push(0i64);
    action_offsets.push(0i64);
    let mut e_acc = 0i64;
    let mut a_acc = 0i64;
    for i in 0..n {
        e_acc += merged.entity_count[i] as i64;
        a_acc += merged.action_count[i] as i64;
        entity_offsets.push(e_acc);
        action_offsets.push(a_acc);
    }

    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("create dir {}: {e}", out_dir.display()))?;

    let e_total = e_acc as usize;
    let a_total = a_acc as usize;
    let files: &[(&str, &str, &[usize], &[u8])] = &[
        ("global_obs.npy", "<f4", &[n, GLOBAL_DIM], as_le_bytes(&merged.global_obs)),
        ("entities_flat.npy", "<f2", &[e_total, ENTITY_DIM], as_le_bytes(&merged.entities_flat)),
        ("entity_group_flat.npy", "|i1", &[e_total], as_le_bytes(&merged.entity_group_flat)),
        ("entity_offsets.npy", "<i8", &[n + 1], as_le_bytes(&entity_offsets)),
        ("entity_count.npy", "<i2", &[n], as_le_bytes(&merged.entity_count)),
        ("action_feats_flat.npy", "<f2", &[a_total, ACTION_FEAT_DIM], as_le_bytes(&merged.action_feats_flat)),
        ("action_kind_flat.npy", "|i1", &[a_total], as_le_bytes(&merged.action_kind_flat)),
        ("action_entity_idx_flat.npy", "<i2", &[a_total], as_le_bytes(&merged.action_entity_idx_flat)),
        ("action_target_hex_flat.npy", "|i1", &[a_total], as_le_bytes(&merged.action_target_hex_flat)),
        ("action_offsets.npy", "<i8", &[n + 1], as_le_bytes(&action_offsets)),
        ("action_count.npy", "<i2", &[n], as_le_bytes(&merged.action_count)),
        ("action.npy", "<i2", &[n], as_le_bytes(&merged.action)),
        ("old_log_prob.npy", "<f4", &[n], as_le_bytes(&merged.old_log_prob)),
        ("value.npy", "<f4", &[n], as_le_bytes(&merged.value)),
        ("returns.npy", "<f4", &[n], as_le_bytes(&merged.returns)),
        ("advantages.npy", "<f4", &[n], as_le_bytes(&merged.advantages)),
        ("upgo_adv.npy", "<f4", &[n], as_le_bytes(&merged.upgo_adv)),
        ("placement.npy", "|i1", &[n], as_le_bytes(&merged.placement)),
        ("round_result.npy", "|i1", &[n], as_le_bytes(&merged.round_result)),
        ("round_hp_delta.npy", "<f4", &[n], as_le_bytes(&merged.round_hp_delta)),
        ("move_capped.npy", "|u1", &[n], as_le_bytes(&merged.move_capped)),
        ("episode_id.npy", "<i4", &[n], as_le_bytes(&merged.episode_id)),
    ];

    let mut total_bytes = 0u64;
    for (name, descr, shape, bytes) in files {
        let p = out_dir.join(name);
        write_npy_bytes(&p, descr, shape, bytes)?;
        total_bytes += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    }
    if merged.hidden_dim > 0 && merged.hidden_flat.len() == n * merged.hidden_dim {
        let p = out_dir.join("hidden.npy");
        write_npy_bytes(&p, "<f2", &[n, merged.hidden_dim], as_le_bytes(&merged.hidden_flat))?;
        total_bytes += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    }

    let k = priv_stages();
    if k > 0 && merged.priv_flat.len() == n * k * PRIV_PER_STAGE {
        write_npy_bytes(&out_dir.join("priv.npy"), "<f2", &[n, k * PRIV_PER_STAGE], as_le_bytes(&merged.priv_flat))?;
        write_npy_bytes(&out_dir.join("stage.npy"), "|i1", &[n], as_le_bytes(&merged.stage))?;
        write_npy_bytes(&out_dir.join("ep_bq.npy"), "<f4", &[n], as_le_bytes(&merged.ep_bq))?;
        for f in ["priv.npy", "stage.npy", "ep_bq.npy"] {
            total_bytes += std::fs::metadata(out_dir.join(f)).map(|m| m.len()).unwrap_or(0);
        }
    }
    if merged.bq_n > 0 {
        std::fs::write(out_dir.join("bq.txt"), format!("{} {}", merged.bq_sum, merged.bq_n))
            .map_err(|e| format!("write bq.txt: {e}"))?;
    }
    Ok(CollectSummary {
        episodes: merged.episodes,
        lobbies: merged.lobbies,
        decisions: n,
        avg_entities: e_total as f64 / n as f64,
        avg_actions: a_total as f64 / n as f64,
        mean_placement: merged.placement_sum as f64 / merged.episodes.max(1) as f64,
        elapsed_secs,
        total_bytes,
    })
}

/// Multi-threaded evaluation backed by one or more `/dev/shm` GPU inference servers.
pub struct HoldoutSummary {
    pub games: usize,
    pub ref_boards: usize,
    pub bouts: usize,
    pub holdout_wr: f64,
    pub mean_dmg: f64,
    pub top2_games: usize,
    pub top2_wr: f64,
    pub top2_dmg: f64,
    pub mean_place: f64,
    pub elapsed_secs: f64,
    /// 95% bootstrap interval for `top2_wr`, resampling whole games (bouts against one board are not independent).
    pub top2_ci: (f64, f64),
    pub holdout_ci: (f64, f64),
    pub per_game: Vec<HoldoutGame>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct HoldoutGame {
    pub seed: i64,
    pub seat: usize,
    pub place: i32,
    pub stage: i32,
    pub wins: f64,
    pub dmg: f64,
    pub bouts: usize,
}

/// Percentile bootstrap over games of sum(wins)/sum(bouts), restricted to games passing `keep`.
pub fn clustered_ci(games: &[HoldoutGame], keep: impl Fn(&HoldoutGame) -> bool, draws: usize) -> (f64, f64) {
    let sel: Vec<&HoldoutGame> = games.iter().filter(|g| keep(g)).collect();
    if sel.is_empty() {
        return (0.0, 0.0);
    }
    let mut rng = 0x9E37_79B9_7F4A_7C15u64;
    let mut stats: Vec<f64> = (0..draws)
        .map(|_| {
            let (mut w, mut n) = (0.0, 0usize);
            for _ in 0..sel.len() {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                let g = sel[(rng % sel.len() as u64) as usize];
                w += g.wins;
                n += g.bouts;
            }
            w / n.max(1) as f64
        })
        .collect();
    stats.sort_by(|a, b| a.total_cmp(b));
    (stats[draws * 25 / 1000], stats[draws * 975 / 1000])
}

pub fn read_board_rows(path: &std::path::Path) -> Result<Vec<serde_json::Value>, String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_slice(&raw).map_err(|e| e.to_string())
}

/// Reference boards for evaluation, loaded as-is. Never use this for training inputs or priors.
pub fn load_elite_boards(path: &std::path::Path, max_place: u64) -> Result<Vec<crate::models::player::Side>, String> {
    sides_from_rows(read_board_rows(path)?, path, max_place)
}

/// Boards for training inputs and priors, with every holdout board removed by content.
pub fn load_training_boards(path: &std::path::Path, max_place: u64) -> Result<Vec<crate::models::player::Side>, String> {
    sides_from_rows(crate::worker::holdout_guard::strip_holdout(read_board_rows(path)?), path, max_place)
}

pub(crate) fn sides_from_rows(rows: Vec<serde_json::Value>, path: &std::path::Path, max_place: u64) -> Result<Vec<crate::models::player::Side>, String> {
    let mut boards = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if max_place > 0 {
            let p = row["place"].as_u64().or_else(|| row["placement"].as_u64()).unwrap_or(1);
            if p > max_place {
                continue;
            }
        }
        let Some(units) = row["units"].as_array() else { continue; };
        if !(5..=10).contains(&units.len()) {
            continue;
        }
        let mut roster = Vec::new();
        let mut ok = true;
        for (id, u) in units.iter().enumerate() {
            let Some(p) = u["name"].as_str().and_then(Pkm::parse) else { ok = false; break; };
            let Some(items) = u["items"].as_array() else { ok = false; break; };
            if items.iter().any(|it| it.as_str().and_then(crate::enums::Item::parse).is_none()) {
                ok = false;
                break;
            }
            let m = &crate::data::data().units[&p];
            roster.push((m.max_hp, m.range <= 1.0, id, u));
        }
        if !ok || roster.len() != units.len() {
            continue;
        }
        roster.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut counters = [0usize; 4];
        let columns = [3, 4, 2, 5, 1, 6, 0, 7];
        let mut team = Vec::with_capacity(roster.len());
        for (_, front, id, u) in roster {
            let y = if front { 3 } else { 1 };
            let k = counters[y];
            counters[y] += 1;
            let mut unit = u.clone();
            unit["id"] = id.to_string().into();
            unit["x"] = columns[k % 8].into();
            unit["y"] = (if k >= 8 { 2 } else { y }).into();
            team.push(unit);
        }
        let side: crate::models::player::Side = serde_json::from_value(serde_json::json!({
            "name": format!("holdout-{i}"),
            "elo": row["elo"].as_f64().unwrap_or(1400.0),
            "units": team,
            "items": [],
            "level": team.len(),
        }))
        .map_err(|e| e.to_string())?;
        boards.push(side);
    }
    if boards.is_empty() {
        return Err(format!("no valid boards in {}", path.display()));
    }
    Ok(boards)
}


fn elite_search_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PAC_ELITE_SEARCH").as_deref() == Ok("1"))
}

fn elite_search_lineup(g: &mut Game, seat: usize) {
    use crate::policy::tactics::capture_side;
    use crate::trace::{FightCase, value_fight};
    if !elite_search_enabled() {
        return;
    }
    let refs = crate::worker::human_meta::public_elite_sample_boards();
    if refs.is_empty() {
        return;
    }
    let stage = g.state.stage_level;
    let p = &g.world.players[seat];
    let mut active_ids: Vec<(crate::models::pokemon::Pid, String, i32, i32, f64)> = Vec::new();
    let mut bench_ids: Vec<(crate::models::pokemon::Pid, String, i32, i32, f64)> = Vec::new();
    let meta = crate::worker::human_meta::human_meta_prior();
    for pid in p.board.keys() {
        let u = &g.world[pid];
        if !pokemon::does_count_for_team_size(g, pid) {
            continue;
        }
        let val = u.stars * 3.0
            + (u.items.len() as f64) * 2.5
            + (meta.unit_score(u.name.as_str()) as f64) * 4.0
            + match u.rarity {
                crate::enums::Rarity::LEGENDARY => 3.5,
                crate::enums::Rarity::UNIQUE => 2.0,
                _ => 0.0,
            };
        if u.position_y > 0 {
            let can_bench = crate::game::data::game_data().pokemons[u.name.as_str()].can_be_benched;
            if can_bench {
                active_ids.push((pid, u.id.clone(), u.position_x, u.position_y, val));
            }
        } else if pokemon::can_be_placed(g, pid) {
            bench_ids.push((pid, u.id.clone(), u.position_x, u.position_y, val));
        }
    }
    if active_ids.is_empty() {
        return;
    }
    active_ids.sort_by(|a, b| a.4.total_cmp(&b.4));
    bench_ids.sort_by(|a, b| b.4.total_cmp(&a.4));

    // Build up to 5 concrete swap/reposition candidates:
    // (bench_uid, target_x, target_y) where swapping bench_uid onto (target_x, target_y) swaps units.
    let mut swaps: Vec<(String, i32, i32)> = Vec::new();
    for b in bench_ids.iter().take(3) {
        for a in active_ids.iter().take(2) {
            swaps.push((b.1.clone(), a.2, a.3));
            if swaps.len() >= 5 {
                break;
            }
        }
        if swaps.len() >= 5 {
            break;
        }
    }
    // Also add 1 horizontal mirror swap of the strongest backline carry (x -> 7-x) to test corner flip
    if let Some(carry) = active_ids.iter().rev().find(|a| a.3 == 1 && a.2 != 7 - a.2) {
        swaps.push((carry.1.clone(), 7 - carry.2, carry.3));
    }
    if swaps.is_empty() {
        return;
    }

    let base_side = capture_side(g, seat);
    let n_opp = 4usize.min(refs.len());
    let base_off = (stage as usize * 3 + seat) % refs.len();
    let score_side = |cand: &crate::models::player::Side| -> f64 {
        let mut total = 0.0f64;
        for k in 0..n_opp {
            let opp = &refs[(base_off + k * 3) % refs.len()];
            let case = FightCase {
                id: "s7-elite-search".into(),
                seed: stage * 131.0 + (k as f64) * 17.0,
                stage,
                blue: cand.clone(),
                red: opp.clone(),
                ghost: None,
                pve: None,
                rule: None,
                tick_ms: Some(25.0),
            };
            let res = value_fight(&case, false);
            let swing = match res.winner {
                "blue" => 15.0 + res.round_damage[0],
                "red" => -res.round_damage[1],
                _ => -(stage / 2.0).ceil(),
            };
            total += swing;
        }
        total / (n_opp as f64)
    };

    let base_score = score_side(&base_side);
    let mut best_score = base_score + 0.5;
    let mut best_swap: Option<(String, i32, i32)> = None;

    for (uid, tx, ty) in swaps {
        let mut cand = base_side.clone();
        if let Some(src_i) = cand.units.iter().position(|u| u.id == uid) {
            let (ox, oy) = (cand.units[src_i].x, cand.units[src_i].y);
            if let Some(dst_u) = cand
                .units
                .iter_mut()
                .find(|u| (u.x as i32) == tx && (u.y as i32) == ty)
            {
                dst_u.x = ox;
                dst_u.y = oy;
            }
            cand.units[src_i].x = tx as f64;
            cand.units[src_i].y = ty as f64;
        } else {
            continue;
        }
        let sc = score_side(&cand);
        if sc > best_score {
            best_score = sc;
            best_swap = Some((uid, tx, ty));
        }
    }

    if let Some((uid, tx, ty)) = best_swap {
        crate::game::commands::dispatch(
            g,
            crate::game::commands::Command::DragDropPokemon {
                player: seat,
                id: uid,
                x: tx,
                y: ty,
            },
        );
    }
}

fn rerank_equip_switch_action(
    slot: &EnvSlot,
    seat: usize,
    log_probs: &[f32],
    n_act: usize,
    default_act: usize,
    k: usize,
) -> usize {
    use crate::policy::tactics::capture_side;
    use crate::trace::{FightCase, value_fight};
    if k <= 1 || slot.g.state.stage_level < 15.0 || slot.g.state.phase != GamePhaseState::PICK {
        return default_act;
    }
    let best_lp = log_probs[default_act];
    // Collect top-k indices within 2.5 nats of best_lp
    let mut top: Vec<(usize, f32)> = (0..n_act)
        .filter(|&i| log_probs[i] >= best_lp - 2.5)
        .map(|i| (i, log_probs[i]))
        .collect();
    top.sort_by(|a, b| b.1.total_cmp(&a.1));
    top.truncate(k);
    if top.len() < 2 {
        return default_act;
    }
    // Only rerank if at least one candidate is Equip/Switch/Move-to-board AND at least 2 candidates are board/Advance
    let is_board_act = |idx: usize| -> bool {
        match slot.pending_actions.get(idx) {
            Some(Action::Equip { .. }) | Some(Action::Switch { .. }) => true,
            Some(Action::Move { y, .. }) => *y > 0,
            _ => false,
        }
    };
    let n_board = top.iter().filter(|&&(idx, _)| is_board_act(idx)).count();
    if n_board == 0 {
        return default_act;
    }
    // Find highest-HP alive opponent as scout target
    let threat_seat = (0..slot.g.seats())
        .filter(|&i| i != seat && slot.g.state.players[i].alive)
        .max_by(|&a, &b| slot.g.world.players[a].life.total_cmp(&slot.g.world.players[b].life));
    let Some(t_seat) = threat_seat else {
        return default_act;
    };
    let base_side = capture_side(&slot.g, seat);
    let enemy_side = capture_side(&slot.g, t_seat);
    let stage = slot.g.state.stage_level;
    let seed = stage * 97.0 + seat as f64;

    let mut best_idx = default_act;
    let mut best_score = f64::NEG_INFINITY;
    for &(idx, lp) in &top {
        let Some(act) = slot.pending_actions.get(idx) else {
            continue;
        };
        if !matches!(
            act,
            Action::Equip { .. } | Action::Switch { .. } | Action::Move { .. } | Action::Advance
        ) {
            continue;
        }
        let mut cand = base_side.clone();
        match act {
            Action::Equip { item, x, y } => {
                if let Some(u) = cand
                    .units
                    .iter_mut()
                    .find(|u| (u.x as i32) == *x && (u.y as i32) == *y)
                {
                    if u.items.len() < 3 {
                        u.items.push(item.as_str().into());
                    }
                }
            }
            Action::Switch { id, x, y } | Action::Move { id, x, y } => {
                if let Some(src_i) = cand.units.iter().position(|u| u.id == id.as_ref()) {
                    let (ox, oy) = (cand.units[src_i].x, cand.units[src_i].y);
                    if let Some(dst_u) = cand
                        .units
                        .iter_mut()
                        .find(|u| (u.x as i32) == *x && (u.y as i32) == *y)
                    {
                        dst_u.x = ox;
                        dst_u.y = oy;
                    }
                    cand.units[src_i].x = *x as f64;
                    cand.units[src_i].y = *y as f64;
                }
            }
            Action::Advance => {}
            _ => continue,
        }
        let case = FightCase {
            id: "s3-rerank".into(),
            seed,
            stage,
            blue: cand,
            red: enemy_side.clone(),
            ghost: None,
            pve: None,
            rule: None,
            tick_ms: Some(25.0),
        };
        let res = value_fight(&case, false);
        let swing = match res.winner {
            "blue" => res.round_damage[0],
            "red" => -res.round_damage[1],
            _ => -(stage / 2.0).ceil(),
        };
        // Blend combat swing (HP units) with neural log-prob tiebreaker
        let score = swing + 0.5 * (lp as f64);
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }
    best_idx
}

pub fn eval_holdout_boards(
    net: Option<std::sync::Arc<crate::worker::entity_net::EntityNet>>,
    opponent: &Policy,
    holdout_path: &std::path::Path,
    games: usize,
    bouts_per_game: usize,
    threads: usize,
    seed_start: i64,
    greedy: bool,
    temperature: f32,
    stateless: bool,
    max_moves_per_stage: i32,
    opp_net: Option<std::sync::Arc<crate::worker::entity_net::EntityNet>>,
    opp_temperature: f32,
) -> Result<HoldoutSummary, String> {
    use crate::policy::tactics::capture_side;
    use crate::trace::{FightCase, value_fight};
    use crate::worker::entity_net::NetScratch;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Instant;

    let ref_boards = Arc::new(load_elite_boards(holdout_path, 0)?);
    let n_ref = ref_boards.len();
    let n_bouts_each = bouts_per_game.max(1).min(n_ref);
    let n_threads = threads.max(1).min(games.max(1));
    let next_game = Arc::new(AtomicUsize::new(0));
    let t0 = Instant::now();
    let d_model = net.as_ref().map(|n| n.d_model).unwrap_or(256);
    let opp_d_model = opp_net.as_ref().map(|n| n.d_model).unwrap_or(d_model);
    let dsearch = crate::worker::decision_search::SearchCfg::from_env()?.map(Arc::new);
    if dsearch.is_some() && n_threads > 1 {
        return Err("PAC_DSEARCH forks rollouts and needs --threads 1; shard games with PAC_HOLDOUT_OFFSET".into());
    }
    let offset: usize = std::env::var("PAC_HOLDOUT_OFFSET").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mplan_mode = std::env::var("PAC_MPLAN").ok().filter(|v| !v.is_empty());
    let mplan_fixed: Option<u8> = match mplan_mode.as_deref() {
        None | Some("search") => None,
        Some(name) => Some(crate::policy::mplan::parse_set(name)?[0]),
    };
    let mplan_search = if mplan_mode.as_deref() == Some("search") {
        if dsearch.is_some() || n_threads > 1 {
            return Err("PAC_MPLAN=search forks rollouts: needs --threads 1 and no PAC_DSEARCH".into());
        }
        let at: Vec<i32> = std::env::var("PAC_MPLAN_AT")
            .unwrap_or_else(|_| "5,11,17".into())
            .split(',')
            .map(|x| x.trim().parse().map_err(|_| format!("bad PAC_MPLAN_AT {x}")))
            .collect::<Result<_, String>>()?;
        let set = crate::policy::mplan::parse_set(
            &std::env::var("PAC_MPLAN_SET").unwrap_or_else(|_| "default,econ50,fast8,reroll6,roll17,tempo".into()),
        )?;
        Some(Arc::new((crate::worker::decision_search::SearchCfg::for_macro()?, at, set)))
    } else {
        None
    };
    let mplan_from: i32 = std::env::var("PAC_MPLAN_FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(5);

    let mut handles = Vec::with_capacity(n_threads);
    for tid in 0..n_threads {
        let net = net.clone();
        let opp = opponent.clone();
        let opp_net = opp_net.clone();
        let dsearch = dsearch.clone();
        let mplan_search = mplan_search.clone();
        let ref_boards = Arc::clone(&ref_boards);
        let next_game = Arc::clone(&next_game);
        handles.push(
            thread::Builder::new()
                .name(format!("pac-holdout-{tid}"))
                .spawn(move || -> Result<(Vec<HoldoutGame>, f64, f64, usize, usize, f64, f64, usize), String> {
                    let record_teacher = net.is_none();
                    let has_opp_net = opp_net.is_some();
                    let mut slot = EnvSlot::new(opp, false, record_teacher, has_opp_net);
                    let mut scratch = NetScratch::new(d_model);
                    let mut opp_scratch = NetScratch::new(opp_d_model);
                    let mut hidden = vec![0.0f32; d_model];
                    let mut opp_hiddens: [Vec<f32>; 8] = std::array::from_fn(|_| vec![0.0f32; opp_d_model]);
                    let mut places: Vec<HoldoutGame> = Vec::new();
                    let mut wr_sum = 0.0f64;
                    let mut dmg_sum = 0.0f64;
                    let mut bouts = 0usize;
                    let mut top2_games = 0usize;
                    let mut top2_wr_sum = 0.0f64;
                    let mut top2_dmg_sum = 0.0f64;
                    let mut top2_bouts = 0usize;
                    let mut rng: u64;
                    let mut child_fd: Option<(i32, usize)> = None;
                    loop {
                        let g_idx = next_game.fetch_add(1, Ordering::Relaxed);
                        if g_idx >= games {
                            break;
                        }
                        let g_idx = g_idx + offset;
                        let mut decision_no = 0usize;
                        let mut stage_searches = (0i32, 0usize);
                        let mut commits_done = 0usize;
                        hidden.fill(0.0);
                        for h in &mut opp_hiddens {
                            h.fill(0.0);
                        }
                        let seed = seed_start.wrapping_add(g_idx as i64);
                        rng = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
                        let seat = g_idx % 8;
                        let mut out = slot.reset(seed, if has_opp_net { 0 } else { seat })?;
                        slot.g.state.players[seat].item_picker = crate::policy::item_picker_enabled();
                        slot.g.state.players[seat].archetype_commit = crate::policy::archetype_commit::archetype_enabled();
                        slot.g.state.players[seat].route = crate::policy::route::route_enabled();
                        let calib = std::env::var("PAC_GHOST_CALIB").is_ok();
                        let mut calib_rows: Vec<serde_json::Value> = Vec::new();
                        let mut calib_counts = (0u32, 0u32);
                        let mut matched_sides: Vec<(i32, crate::models::player::Side)> = Vec::new();
                        let matched_k: usize = std::env::var("PAC_MATCHED_K").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
                        let mut last_stage = [out.stage; 8];
                        let mut move_budget = [0i32; 8];
                        while out.done == 0 {
                            let s = if has_opp_net { (out.seat as usize).min(7) } else { seat };
                            if out.stage != last_stage[s] {
                                if calib && s == seat {
                                    calib_rows.push(crate::worker::ghost::calib_row(&slot.g, seat, last_stage[s], seed, 6, calib_counts));
                                    calib_counts = (0, 0);
                                }
                                if matched_k > 0 && s == seat {
                                    let mut side = capture_side(&slot.g, seat);
                                    side.units.retain(|u| u.y > 0.0);
                                    matched_sides.push((last_stage[s], side));
                                }
                                move_budget[s] = 0;
                                last_stage[s] = out.stage;
                            }
                            let mask_move = max_moves_per_stage > 0 && move_budget[s] >= max_moves_per_stage;
                            let n_act = (out.action_count.max(0) as usize).min(MAX_ACTIONS);
                            let rerank_k: usize = std::env::var("PAC_RERANK_K")
                                .ok()
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(0);
                            let (act, steer) = if s != seat {
                                let on = opp_net.as_ref().unwrap();
                                let net_out = on.forward(&out, &mut opp_hiddens[s], stateless, mask_move, &mut opp_scratch);
                                let (a, _) = sample_action(&opp_scratch.joint_log_probs, n_act, greedy, opp_temperature, &mut rng);
                                (a, net_out.steer)
                            } else if let Some(ref n) = net {
                                if let (Some(id), true) = (mplan_fixed, out.stage >= mplan_from) {
                                    slot.mplan = id;
                                }
                                if let (None, Some(ms)) = (child_fd, mplan_search.as_ref()) {
                                    use crate::worker::decision_search::{Fork, fork, mix};
                                    let (cfg, at, set) = &**ms;
                                    if commits_done < at.len() && out.stage >= at[commits_done] {
                                        while commits_done < at.len() && out.stage >= at[commits_done] {
                                            commits_done += 1;
                                        }
                                        let mut per_plan: Vec<Vec<Option<f64>>> = Vec::with_capacity(set.len());
                                        let mut stats = Vec::with_capacity(set.len());
                                        'plan: for &pid in set.iter() {
                                            let mut vals = Vec::with_capacity(cfg.n);
                                            for j in 0..cfg.n {
                                                match fork(cfg.timeout)? {
                                                    Fork::Child(fd) => {
                                                        child_fd = Some((fd, j));
                                                        slot.mplan = pid;
                                                        let fresh = mix(seed as u64, 1000 + commits_done as u64, j as u64);
                                                        slot.g.world.rng.reseed((fresh & 0x7fff_ffff) as i32);
                                                        rng = fresh | 1;
                                                        break 'plan;
                                                    }
                                                    Fork::Parent(Some(v)) => vals.push((j, v)),
                                                    Fork::Parent(None) => {}
                                                }
                                            }
                                            let mut row = vec![None; cfg.n];
                                            for &(j, v) in &vals {
                                                row[j] = Some(v.0);
                                            }
                                            per_plan.push(row);
                                            let k = vals.len().max(1) as f64;
                                            stats.push((
                                                if vals.is_empty() { f64::NEG_INFINITY } else { vals.iter().map(|v| v.1.0).sum::<f64>() / k },
                                                vals.iter().map(|v| v.1.1).sum::<f64>() / k,
                                                vals.iter().map(|v| v.1.2).sum::<f64>() / k,
                                                vals.len(),
                                            ));
                                        }
                                        if child_fd.is_none() {
                                            let inc = set.iter().position(|&p| p == slot.mplan).unwrap_or(0);
                                            let best = (0..set.len()).fold(inc, |b, i| if stats[i].0 > stats[b].0 { i } else { b });
                                            let before = slot.mplan;
                                            if best != inc && cfg.accepts(&per_plan[inc], &per_plan[best]) {
                                                slot.mplan = set[best];
                                            }
                                            let name = |p: u8| crate::policy::mplan::PLANS[p as usize].name;
                                            cfg.log_decision(serde_json::json!({
                                                "seed": seed, "stage": out.stage, "commit": commits_done,
                                                "incumbent": name(before), "chosen": name(slot.mplan),
                                                "plans": set.iter().zip(&stats).map(|(&p, &(m, pl, wr, n))| serde_json::json!({
                                                    "plan": name(p), "mean": m, "place": pl, "wr": wr, "n": n,
                                                })).collect::<Vec<_>>(),
                                            }));
                                        }
                                    }
                                }
                                let net_out = n.forward(&out, &mut hidden, stateless, mask_move, &mut scratch);
                                if slot.mplan > 0 {
                                    let blocked: Vec<bool> = (0..n_act)
                                        .map(|i| crate::policy::mplan::blocks(&slot.g, seat, slot.mplan, out.action_kind[i]))
                                        .collect();
                                    if blocked.iter().any(|b| !b) {
                                        for i in (0..n_act).filter(|&i| blocked[i]) {
                                            scratch.joint_log_probs[i] = f32::NEG_INFINITY;
                                        }
                                    }
                                }
                                let (mut a, _) = sample_action(&scratch.joint_log_probs, n_act, greedy, temperature, &mut rng);
                                if rerank_k > 1 {
                                    a = rerank_equip_switch_action(&slot, seat, &scratch.joint_log_probs, n_act, a, rerank_k);
                                }
                                if let (None, Some(cfg)) = (child_fd, dsearch.as_ref()) {
                                    use crate::worker::decision_search::{Fork, decision_row, fork, mix};
                                    if stage_searches.0 != out.stage {
                                        stage_searches = (out.stage, 0);
                                    }
                                    let budget_left = stage_searches.1 < cfg.per_stage && decision_no < cfg.max_decisions;
                                    if let Some(cands) = cfg.candidates(out.stage, &scratch.joint_log_probs[..n_act], &out.action_kind[..n_act], a).filter(|_| budget_left) {
                                        decision_no += 1;
                                        stage_searches.1 += 1;
                                        let mut stats = Vec::with_capacity(cands.len());
                                        let mut per_rollout: Vec<Vec<Option<f64>>> = Vec::with_capacity(cands.len());
                                        'cand: for &(c, _) in &cands {
                                            let mut vals = Vec::with_capacity(cfg.n);
                                            for j in 0..cfg.n {
                                                match fork(cfg.timeout)? {
                                                    Fork::Child(fd) => {
                                                        child_fd = Some((fd, j));
                                                        a = c;
                                                        if !cfg.oracle {
                                                            let fresh = mix(seed as u64, decision_no as u64, j as u64);
                                                            slot.g.world.rng.reseed((fresh & 0x7fff_ffff) as i32);
                                                            rng = fresh | 1;
                                                        }
                                                        break 'cand;
                                                    }
                                                    Fork::Parent(Some(v)) => vals.push((j, v)),
                                                    Fork::Parent(None) => {}
                                                }
                                            }
                                            let mut row = vec![None; cfg.n];
                                            for &(j, v) in &vals {
                                                row[j] = Some(v.0);
                                            }
                                            per_rollout.push(row);
                                            let vals: Vec<(f64, f64, f64)> = vals.into_iter().map(|(_, v)| v).collect();
                                            let n = vals.len().max(1) as f64;
                                            stats.push((
                                                if vals.is_empty() { f64::NEG_INFINITY } else { vals.iter().map(|v| v.0).sum::<f64>() / n },
                                                vals.iter().map(|v| v.1).sum::<f64>() / n,
                                                vals.iter().map(|v| v.2).sum::<f64>() / n,
                                                vals.len(),
                                            ));
                                        }
                                        if child_fd.is_none() {
                                            let sampled = a;
                                            let si = cands.iter().position(|c| c.0 == sampled).unwrap_or(0);
                                            let (bi, _) = stats.iter().enumerate().fold((si, f64::NEG_INFINITY), |acc, (i, s)| if s.0 > acc.1 { (i, s.0) } else { acc });
                                            if cfg.vote {
                                                a = cands[cfg.vote_winner(&per_rollout, si)].0;
                                            } else if bi != si && cfg.accepts(&per_rollout[si], &per_rollout[bi]) {
                                                a = cands[bi].0;
                                            }
                                            cfg.log_decision(decision_row(seed, out.stage, decision_no, &out.action_kind[..n_act], &cands, &stats, sampled, a));
                                        }
                                    }
                                }
                                (a, net_out.steer)
                            } else {
                                let t = out.teacher_action;
                                let a = if t >= 0 && (t as usize) < n_act { t as usize } else { 0 };
                                (a, out.teacher_steer)
                            };
                            if calib && s == seat {
                                match out.action_kind[act] {
                                    1 => calib_counts.0 += 1,
                                    2 => calib_counts.1 += 1,
                                    _ => {}
                                }
                            }
                            if max_moves_per_stage > 0 && out.action_kind[act] == 5 {
                                move_budget[s] += 1;
                            }
                            out = slot.step(act as i32, steer[0], steer[1])?;
                        }
                        let place = if has_opp_net { out.all_placements[seat] } else { out.placement }.clamp(1, 8);
                        if let (Some((fd, j)), Some(cfg)) = (child_fd, dsearch.as_ref()) {
                            let (score, wr) = cfg.score(&capture_side(&slot.g, seat), place, out.stage, seed, j);
                            crate::worker::decision_search::report(fd, score, place, wr);
                        }
                        if let (Some((fd, j)), Some(ms)) = (child_fd, mplan_search.as_ref()) {
                            let (score, wr) = ms.0.score(&capture_side(&slot.g, seat), place, out.stage, seed, j);
                            crate::worker::decision_search::report(fd, score, place, wr);
                        }
                        let mut game = HoldoutGame { seed, seat, place, stage: out.stage, wins: 0.0, dmg: 0.0, bouts: 0 };
                        if matched_k > 0 {
                            let mut final_side = capture_side(&slot.g, seat);
                            final_side.units.retain(|u| u.y > 0.0);
                            matched_sides.push((out.stage, final_side));
                            crate::worker::resources::matched_eval(seed, g_idx, place, &matched_sides, matched_k);
                        }
                        if calib {
                            if let Ok(path) = std::env::var("PAC_GHOST_CALIB") {
                                use std::io::Write;
                                let row = serde_json::json!({"seed": seed, "place": place, "stages": calib_rows});
                                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                                    let _ = f.write_all(format!("{}\n", row).as_bytes());
                                }
                            }
                        }
                        let is_top2 = place <= 2;
                        if is_top2 {
                            top2_games += 1;
                        }
                        let hero_side = capture_side(&slot.g, seat);
                        if std::env::var("PAC_AUDIT_BOARDS").as_deref() == Ok("1") {
                            let active: Vec<_> = hero_side.units.iter().filter(|u| u.y > 0.0).collect();
                            let n_u = active.len();
                            let eq_items: usize = active.iter().map(|u| u.items.len()).sum();
                            let bag_items = hero_side.items.len();
                            let c3 = active.iter().filter(|u| u.items.len() >= 3).count();
                            let c2 = active.iter().filter(|u| u.items.len() >= 2).count();
                            let avg_stars = if n_u > 0 {
                                active.iter().map(|u| u.stars.unwrap_or(1.0)).sum::<f64>() / n_u as f64
                            } else { 0.0 };
                            let s3 = active.iter().filter(|u| u.stars.unwrap_or(1.0) >= 3.0).count();
                            let lvl = hero_side.level.unwrap_or(0.0);
                            eprintln!(
                                "AUDIT place={} stage={} level={:.0} units={} eq_items={} bag_items={} c3={} c2={} avg_stars={:.2} stars3={}",
                                place, out.stage, lvl, n_u, eq_items, bag_items, c3, c2, avg_stars, s3
                            );
                        }
                        if let Ok(path) = std::env::var("PAC_DUMP_BOARDS") {
                            use std::io::Write;
                            let p = &slot.g.world.players[seat];
                            let units: Vec<serde_json::Value> = hero_side.units.iter().map(|u| serde_json::json!({
                                "id": u.id, "name": u.name, "items": u.items, "x": u.x, "y": u.y,
                                "stars": u.stars, "types": u.types, "skill": u.skill, "passive": u.passive,
                                "stats": u.stats, "values": u.values,
                            })).collect();
                            let row = serde_json::json!({
                                "seed": seed, "seat": seat, "place": place, "stage": out.stage,
                                "level": hero_side.level, "gold": p.money, "life": p.life,
                                "bag": hero_side.items, "bonuses": hero_side.bonuses, "units": units,
                                "archetype": slot.g.state.players[seat].archetype,
                                "mplan": crate::policy::mplan::PLANS[slot.mplan as usize].name,
                                "coverage": slot.g.state.players[seat].archetype.map(|a| crate::policy::archetype_commit::coverage(&slot.g, seat, a)),
                            });
                            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                                let _ = f.write_all(format!("{}\n", row).as_bytes());
                            }
                        }
                        let stage = (out.stage.max(20) as f64).min(36.0);
                        for k in 0..n_bouts_each {
                            let r_idx = (g_idx * n_bouts_each + k) % n_ref;
                            let ref_side = &ref_boards[r_idx];
                            for &red in &[false, true] {
                                let (blue, right) = if red { (ref_side, &hero_side) } else { (&hero_side, ref_side) };
                                let case = FightCase {
                                    id: "holdout".into(),
                                    seed: (seed_start + (g_idx * 100 + k) as i64 + if red { 1 } else { 0 }) as f64,
                                    stage,
                                    blue: blue.clone(),
                                    red: right.clone(),
                                    ghost: None,
                                    pve: None,
                                    rule: None,
                                    tick_ms: Some(25.0),
                                };
                                let res = value_fight(&case, red);
                                let (w, d) = match (res.winner, red) {
                                    ("blue", false) => (1.0, res.round_damage[0]),
                                    ("red", true) => (1.0, res.round_damage[1]),
                                    ("red", false) => (0.0, -res.round_damage[1]),
                                    ("blue", true) => (0.0, -res.round_damage[0]),
                                    _ => (0.5, -(stage / 2.0).ceil()),
                                };
                                wr_sum += w;
                                dmg_sum += d;
                                bouts += 1;
                                game.wins += w;
                                game.dmg += d;
                                game.bouts += 1;
                                if is_top2 {
                                    top2_wr_sum += w;
                                    top2_dmg_sum += d;
                                    top2_bouts += 1;
                                }
                            }
                        }
                        places.push(game);
                    }
                    Ok((places, wr_sum, dmg_sum, bouts, top2_games, top2_wr_sum, top2_dmg_sum, top2_bouts))
                })
                .map_err(|e| format!("spawn holdout worker {tid}: {e}"))?,
        );
    }

    let mut all_places = Vec::with_capacity(games);
    let mut total_wr = 0.0f64;
    let mut total_dmg = 0.0f64;
    let mut total_bouts = 0usize;
    let mut total_top2_games = 0usize;
    let mut total_top2_wr = 0.0f64;
    let mut total_top2_dmg = 0.0f64;
    let mut total_top2_bouts = 0usize;
    for h in handles {
        let (p, w, d, b, t2g, t2w, t2d, t2b) = h.join().map_err(|_| "holdout worker panicked".to_string())??;
        all_places.extend_from_slice(&p);
        total_wr += w;
        total_dmg += d;
        total_bouts += b;
        total_top2_games += t2g;
        total_top2_wr += t2w;
        total_top2_dmg += t2d;
        total_top2_bouts += t2b;
    }
    let nb = total_bouts.max(1) as f64;
    let nt2 = total_top2_bouts.max(1) as f64;
    let np = all_places.len().max(1) as f64;
    all_places.sort_by_key(|g| g.seed);
    Ok(HoldoutSummary {
        games: all_places.len(),
        ref_boards: n_ref,
        bouts: total_bouts,
        holdout_wr: total_wr / nb,
        mean_dmg: total_dmg / nb,
        top2_games: total_top2_games,
        top2_wr: if total_top2_bouts > 0 { total_top2_wr / nt2 } else { 0.0 },
        top2_dmg: if total_top2_bouts > 0 { total_top2_dmg / nt2 } else { 0.0 },
        mean_place: all_places.iter().map(|g| g.place as f64).sum::<f64>() / np,
        elapsed_secs: t0.elapsed().as_secs_f64(),
        top2_ci: clustered_ci(&all_places, |g| g.place <= 2, 2000),
        holdout_ci: clustered_ci(&all_places, |_| true, 2000),
        per_game: all_places,
    })
}

pub fn eval_entity_net_gpu(
    servers: &[(std::path::PathBuf, std::path::PathBuf)],
    max_batch: usize,
    envs_per_thread: usize,
    opponent: &Policy,
    games: usize,
    threads: usize,
    seed_start: i64,
    greedy: bool,
    temperature: f32,
    max_moves_per_stage: i32,
) -> Result<EvalNetSummary, String> {
    use crate::worker::gpu_client::GpuBatchClient;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Instant;

    if servers.is_empty() {
        return Err("no GPU servers specified".into());
    }
    let n_threads = threads.max(1).min(games.max(1));
    let k_envs = envs_per_thread.max(1);
    let mut workers_per_srv = vec![0usize; servers.len()];
    for tid in 0..n_threads {
        workers_per_srv[tid % servers.len()] += 1;
    }
    let mut clients = Vec::with_capacity(servers.len());
    for (i, (sock, shm)) in servers.iter().enumerate() {
        if workers_per_srv[i] > 0 {
            clients.push(GpuBatchClient::connect(sock, shm, max_batch, workers_per_srv[i])?);
        }
    }

    let next_game = Arc::new(AtomicUsize::new(0));
    let t0 = Instant::now();

    let mut handles = Vec::with_capacity(n_threads);
    for tid in 0..n_threads {
        let client = Arc::clone(&clients[tid % clients.len()]);
        let opp = opponent.clone();
        let next_game = Arc::clone(&next_game);
        handles.push(
            thread::Builder::new()
                .name(format!("pac-geval-{tid}"))
                .spawn(move || -> Result<(Vec<i32>, usize), String> {
                    struct Active {
                        slot: EnvSlot,
                        out: SlotOutput,
                        last_stage: i32,
                        move_budget: i32,
                    }
                    let mut active: Vec<Active> = Vec::with_capacity(k_envs);
                    for _ in 0..k_envs {
                        let g_idx = next_game.fetch_add(1, Ordering::Relaxed);
                        if g_idx >= games {
                            break;
                        }
                        let mut slot = EnvSlot::new(opp.clone(), false, false, false);
                        let out = slot.reset(seed_start.wrapping_add(g_idx as i64), g_idx % 8)?;
                        let st = out.stage;
                        active.push(Active { slot, out, last_stage: st, move_budget: 0 });
                    }
                    let mut places = Vec::new();
                    let mut decisions = 0usize;
                    let mut mask_moves = Vec::with_capacity(k_envs);
                    while !active.is_empty() {
                        mask_moves.clear();
                        for a in &mut active {
                            if a.out.stage != a.last_stage {
                                a.move_budget = 0;
                                a.last_stage = a.out.stage;
                            }
                            mask_moves.push(max_moves_per_stage > 0 && a.move_budget >= max_moves_per_stage);
                        }
                        let refs: Vec<&SlotOutput> = active.iter().map(|a| &a.out).collect();
                        let res = match client.infer_chunk(&refs, &mask_moves, greedy, temperature) {
                            Ok(r) => r,
                            Err(e) => {
                                client.worker_done();
                                return Err(e);
                            }
                        };
                        let mut i = 0;
                        while i < active.len() {
                            let r = res[i];
                            let a = &mut active[i];
                            let n_act = (a.out.action_count.max(0) as usize).min(MAX_ACTIONS);
                            let act = if n_act > 0 { r.action.min(n_act - 1) } else { 0 };
                            if max_moves_per_stage > 0 && a.out.action_kind[act] == 5 {
                                a.move_budget += 1;
                            }
                            decisions += 1;
                            a.out = a.slot.step(act as i32, r.steer[0], r.steer[1])?;
                            if a.out.done != 0 {
                                places.push(a.out.placement.clamp(1, 8));
                                let g_idx = next_game.fetch_add(1, Ordering::Relaxed);
                                if g_idx < games {
                                    a.out = a.slot.reset(seed_start.wrapping_add(g_idx as i64), g_idx % 8)?;
                                    a.last_stage = a.out.stage;
                                    a.move_budget = 0;
                                    i += 1;
                                } else {
                                    active.swap_remove(i);
                                }
                            } else {
                                i += 1;
                            }
                        }
                    }
                    client.worker_done();
                    Ok((places, decisions))
                })
                .map_err(|e| format!("spawn gpu eval worker {tid}: {e}"))?,
        );
    }

    let mut all_places = Vec::with_capacity(games);
    let mut total_decisions = 0usize;
    for h in handles {
        let (p, d) = h.join().map_err(|_| "gpu eval worker panicked".to_string())??;
        all_places.extend_from_slice(&p);
        total_decisions += d;
    }
    for c in &clients {
        c.shutdown();
    }

    let n = all_places.len().max(1) as f64;
    Ok(EvalNetSummary {
        games: all_places.len(),
        decisions: total_decisions,
        mean_place: all_places.iter().map(|&p| p as f64).sum::<f64>() / n,
        pairwise_winrate: all_places.iter().map(|&p| (8.0 - p as f64) / 7.0).sum::<f64>() / n,
        top4_rate: all_places.iter().filter(|&&p| p <= 4).count() as f64 / n,
        first_rate: all_places.iter().filter(|&&p| p == 1).count() as f64 / n,
        elapsed_secs: t0.elapsed().as_secs_f64(),
    })
}

/// Multi-threaded full-episode RL rollout collector backed by `/dev/shm` GPU inference servers.
pub fn rollout_entity_net_gpu(
    servers: &[(std::path::PathBuf, std::path::PathBuf)],
    max_batch: usize,
    envs_per_thread: usize,
    opponent: &Policy,
    games: usize,
    threads: usize,
    seed_start: i64,
    all_seats: bool,
    temperature: f32,
    max_moves_per_stage: i32,
    gamma: f32,
    lam: f32,
    shape_scale: f32,
    step_penalty: f32,
    out_dir: &std::path::Path,
) -> Result<CollectSummary, String> {
    use crate::worker::gpu_client::GpuBatchClient;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Instant;

    if servers.is_empty() {
        return Err("no GPU servers specified".into());
    }
    let seats_per_lobby = if all_seats { 8usize } else { 1usize };
    let target_lobbies = games.div_ceil(seats_per_lobby).max(1);
    let n_threads = threads.max(1).min(target_lobbies);
    let k_envs = envs_per_thread.max(1);

    let mut workers_per_srv = vec![0usize; servers.len()];
    for tid in 0..n_threads {
        workers_per_srv[tid % servers.len()] += 1;
    }
    let mut clients = Vec::with_capacity(servers.len());
    for (i, (sock, shm)) in servers.iter().enumerate() {
        if workers_per_srv[i] > 0 {
            clients.push(GpuBatchClient::connect(sock, shm, max_batch, workers_per_srv[i])?);
        }
    }

    let next_lobby = Arc::new(AtomicUsize::new(0));
    let t0 = Instant::now();

    let mut handles = Vec::with_capacity(n_threads);
    for tid in 0..n_threads {
        let client = Arc::clone(&clients[tid % clients.len()]);
        let opp = opponent.clone();
        let next_lobby = Arc::clone(&next_lobby);
        handles.push(
            thread::Builder::new()
                .name(format!("pac-grl-{tid}"))
                .spawn(move || -> Result<RlShard, String> {
                    struct ActiveLobby {
                        slot: EnvSlot,
                        out: SlotOutput,
                        seat0: usize,
                        last_stage: [i32; 8],
                        move_budget: [i32; 8],
                        seat_bufs: [RlShard; 8],
                    }
                    let mut active: Vec<ActiveLobby> = Vec::with_capacity(k_envs);
                    for _ in 0..k_envs {
                        let lobby_idx = next_lobby.fetch_add(1, Ordering::Relaxed);
                        if lobby_idx >= target_lobbies {
                            break;
                        }
                        let mut slot = EnvSlot::new(opp.clone(), false, false, all_seats);
                        let seat0 = if all_seats { 0 } else { lobby_idx % 8 };
                        let out = slot.reset(seed_start.wrapping_add(lobby_idx as i64), seat0)?;
                        let st = out.stage;
                        active.push(ActiveLobby {
                            slot,
                            out,
                            seat0,
                            last_stage: [st; 8],
                            move_budget: [0; 8],
                            seat_bufs: std::array::from_fn(|_| RlShard::default()),
                        });
                    }

                    let mut shard = RlShard::default();
                    let mut mask_moves = Vec::with_capacity(k_envs);
                    while !active.is_empty() {
                        mask_moves.clear();
                        for a in &mut active {
                            let s = (a.out.seat as usize).min(7);
                            if a.out.stage != a.last_stage[s] {
                                a.move_budget[s] = 0;
                                a.last_stage[s] = a.out.stage;
                            }
                            mask_moves.push(max_moves_per_stage > 0 && a.move_budget[s] >= max_moves_per_stage);
                        }
                        let refs: Vec<&SlotOutput> = active.iter().map(|a| &a.out).collect();
                        let res = match client.infer_chunk(&refs, &mask_moves, false, temperature) {
                            Ok(r) => r,
                            Err(e) => {
                                client.worker_done();
                                return Err(e);
                            }
                        };
                        let mut i = 0;
                        while i < active.len() {
                            let r = res[i];
                            let mm = mask_moves[i];
                            let a = &mut active[i];
                            let s = (a.out.seat as usize).min(7);
                            let n_act = (a.out.action_count.max(0) as usize).min(MAX_ACTIONS);
                            let act = if n_act > 0 { r.action.min(n_act - 1) } else { 0 };
                            a.seat_bufs[s].append_step(&a.out, act as i16, r.log_prob, r.value, mm, &[]);
                            if max_moves_per_stage > 0 && a.out.action_kind[act] == 5 {
                                a.move_budget[s] += 1;
                            }
                            a.out = a.slot.step(act as i32, r.steer[0], r.steer[1])?;
                            if a.out.done != 0 {
                                let seat_range = if all_seats { 0..8 } else { a.seat0..a.seat0 + 1 };
                                for seat in seat_range {
                                    let sb = &mut a.seat_bufs[seat];
                                    if sb.entity_count.is_empty() {
                                        continue;
                                    }
                                    let place = if all_seats {
                                        a.out.all_placements[seat]
                                    } else {
                                        a.out.placement
                                    };
                                    let ep_id = shard.episodes as i32;
                                    sb.finalize_episode(place, ep_id, gamma, lam, shape_scale, step_penalty, 0.0);
                                    shard.merge_from(sb, 0);
                                    *sb = RlShard::default();
                                }
                                shard.lobbies += 1;
                                let lobby_idx = next_lobby.fetch_add(1, Ordering::Relaxed);
                                if lobby_idx < target_lobbies {
                                    let seat0 = if all_seats { 0 } else { lobby_idx % 8 };
                                    a.seat0 = seat0;
                                    a.out = a.slot.reset(seed_start.wrapping_add(lobby_idx as i64), seat0)?;
                                    a.last_stage = [a.out.stage; 8];
                                    a.move_budget = [0; 8];
                                    i += 1;
                                } else {
                                    active.swap_remove(i);
                                }
                            } else {
                                i += 1;
                            }
                        }
                    }
                    client.worker_done();
                    Ok(shard)
                })
                .map_err(|e| format!("spawn gpu rl worker {tid}: {e}"))?,
        );
    }

    let mut merged = RlShard::default();
    let mut ep_offset = 0i32;
    for h in handles {
        let s = h.join().map_err(|_| "gpu rl worker panicked".to_string())??;
        let eps = s.episodes as i32;
        merged.merge_from(&s, ep_offset);
        ep_offset += eps;
    }
    for c in &clients {
        c.shutdown();
    }

    write_rl_shard_npy(&merged, out_dir, t0.elapsed().as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct OwnedBuffers {
        global: Vec<f32>,
        entities: Vec<f32>,
        entity_group: Vec<i32>,
        entity_count: Vec<i32>,
        action_feats: Vec<f32>,
        action_kind: Vec<i32>,
        action_entity_idx: Vec<i32>,
        action_target_hex: Vec<i32>,
        action_count: Vec<i32>,
        stage: Vec<i32>,
        phase: Vec<i32>,
        seat: Vec<i32>,
        life: Vec<f32>,
        done: Vec<u8>,
        placement: Vec<i32>,
        reward: Vec<f32>,
        round_hp_delta: Vec<f32>,
        round_result: Vec<i32>,
        teacher_action: Vec<i32>,
        teacher_steer: Vec<f32>,
        all_placements: Vec<i32>,
    }

    impl OwnedBuffers {
        fn new(b: usize) -> Self {
            Self {
                global: vec![0.0; b * GLOBAL_DIM],
                entities: vec![0.0; b * MAX_ENTITIES * ENTITY_DIM],
                entity_group: vec![-1; b * MAX_ENTITIES],
                entity_count: vec![0; b],
                action_feats: vec![0.0; b * MAX_ACTIONS * ACTION_FEAT_DIM],
                action_kind: vec![-1; b * MAX_ACTIONS],
                action_entity_idx: vec![-1; b * MAX_ACTIONS],
                action_target_hex: vec![-1; b * MAX_ACTIONS],
                action_count: vec![0; b],
                stage: vec![0; b],
                phase: vec![0; b],
                seat: vec![0; b],
                life: vec![0.0; b],
                done: vec![0; b],
                placement: vec![0; b],
                reward: vec![0.0; b],
                round_hp_delta: vec![0.0; b],
                round_result: vec![0; b],
                teacher_action: vec![-1; b],
                teacher_steer: vec![0.0; b * 2],
                all_placements: vec![0; b * 8],
            }
        }
        fn as_mut(&mut self) -> BatchBuffers<'_> {
            BatchBuffers {
                global: &mut self.global,
                entities: &mut self.entities,
                entity_group: &mut self.entity_group,
                entity_count: &mut self.entity_count,
                action_feats: &mut self.action_feats,
                action_kind: &mut self.action_kind,
                action_entity_idx: &mut self.action_entity_idx,
                action_target_hex: &mut self.action_target_hex,
                action_count: &mut self.action_count,
                stage: &mut self.stage,
                phase: &mut self.phase,
                seat: &mut self.seat,
                life: &mut self.life,
                done: &mut self.done,
                placement: &mut self.placement,
                reward: &mut self.reward,
                round_hp_delta: &mut self.round_hp_delta,
                round_result: &mut self.round_result,
                teacher_action: &mut self.teacher_action,
                teacher_steer: &mut self.teacher_steer,
                all_placements: &mut self.all_placements,
            }
        }
    }

    #[test]
    fn batch_env_completes_full_game_and_is_deterministic() {
        let run_once = |threads: usize| -> (i32, f32, usize, Vec<f32>) {
            let env = BatchEnv::new(2, threads, Policy::default(), false, true, false).unwrap();
            let mut buf = OwnedBuffers::new(2);
            env.reset(&[4242, 4243], &[0, 3], &mut buf.as_mut()).unwrap();
            let first_global = buf.global[..GLOBAL_DIM].to_vec();
            let mut steps = 0usize;
            while buf.done[0] == 0 {
                assert!(buf.action_count[0] > 0);
                assert!(buf.global.iter().all(|v| v.is_finite()));
                let ec = buf.entity_count[0];
                for a in 0..(buf.action_count[0] as usize) {
                    let e = buf.action_entity_idx[a];
                    assert!(e >= -1 && e < ec, "entity ptr {e} out of bounds {ec}");
                    let h = buf.action_target_hex[a];
                    assert!(h >= -1 && h < 32, "hex ptr {h} out of bounds");
                }
                // Pick a deterministic non-trivial action when possible, else advance (0).
                let a0 = if buf.action_count[0] > 1 && steps % 3 == 0 {
                    1
                } else {
                    0
                };
                let a1 = 0;
                env.step(&[a0, a1], &[[0.5, -0.25], [0.0, 0.0]], &mut buf.as_mut())
                    .unwrap();
                steps += 1;
                assert!(steps < 5000, "episode did not finish in 5000 steps");
            }
            assert!((1..=8).contains(&buf.placement[0]));
            (buf.placement[0], buf.reward[0], steps, first_global)
        };

        let single = run_once(1);
        let multi = run_once(2);
        assert_eq!(single.0, multi.0, "placement must match across thread counts");
        assert_eq!(single.1.to_bits(), multi.1.to_bits(), "reward must match");
        assert_eq!(single.2, multi.2, "step count must match");
        assert_eq!(single.3, multi.3, "initial observation must be bit-identical");
    }
}
