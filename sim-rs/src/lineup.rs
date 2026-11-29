//! Combat evaluation and confirmation for full-match/combat-lineup.ts.
use crate::models::player::Side;
use crate::trace::{FightCase, TICK_MS, run_case_opts};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct Lineup {
    pub(crate) player: Side,
    pub(crate) layouts: Vec<Layout>,
    pub(crate) trials: Vec<Trial>,
    pub(crate) stage: f64,
    pub(crate) life: f64,
    pub(crate) rule: Option<String>,
    pub(crate) joint: bool,
    pub(crate) select: bool,
}

#[derive(Deserialize)]
pub(crate) struct Layout {
    // Every candidate comes from applyMove and item reclamation on the same captured side.
    pub(crate) changes: Vec<(usize, f64, f64, Option<Vec<String>>)>,
    pub(crate) legal: bool,
    pub(crate) signature: usize,
}

#[derive(Deserialize)]
pub(crate) struct Trial {
    pub(crate) opponent: Side,
    pub(crate) seed: f64,
    pub(crate) red: bool,
    pub(crate) ghost: bool,
    pub(crate) probability: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub(crate) index: usize,
    pub(crate) initial_gain: f64,
    pub(crate) confirmation_gain: f64,
}

#[derive(Default, Serialize)]
pub struct Decision {
    pub(crate) fights: usize,
    pub(crate) proposals: Vec<Proposal>,
}

struct Result {
    outcome: f64,
    lethal: bool,
    margin: f64,
}

// port of combat-lineup.ts:planCombatLineup score (sides, ghost result and lethal damage).
fn score(req: &Lineup, team: &Side, confirmation: bool, fights: &mut usize, legacy: bool) -> Option<Vec<Result>> {
    let mut mine = team.clone();
    if req.joint {
        mine.player_state.get_or_insert_with(Default::default).life = Some(req.life);
    }
    req.trials
        .iter()
        .map(|trial| {
            let red = if confirmation {
                !trial.ghost && !trial.red
            } else {
                trial.red
            };
            let ghost = req.joint && trial.ghost;
            let (blue, red_side) = if red {
                (&trial.opponent, &mine)
            } else {
                (&mine, &trial.opponent)
            };
            let case = FightCase {
                id: "bench-replacement".into(),
                stage: req.stage,
                seed: trial.seed + if confirmation { 307.0 } else { 0.0 },
                blue: blue.clone(),
                red: red_side.clone(),
                pve: None,
                ghost: Some(ghost),
                rule: req.rule.clone(),
                tick_ms: Some(if req.joint { 16.0 } else { TICK_MS }),
            };
            *fights += 1;
            let result = if legacy { crate::trace::value_fight_with_life(&case, red, req.joint.then_some(req.life)) } else { run_case_opts(&case, false) };
            if !result.unsupported.is_empty() {
                return None;
            }
            let side = usize::from(red);
            let other = 1 - side;
            let (outcome, hp_swing) = match result.winner {
                "draw" => (0., -(req.stage / 2.).ceil()),
                winner if (winner == "red") == red => (1., result.round_damage[side]),
                _ => (-1., -result.round_damage[other]),
            };
            let margin = if ghost && outcome == 1. { 2. } else { hp_swing };
            Some(Result {
                margin: margin
                    + (result.remaining[side] as f64 - result.remaining[other] as f64) * 0.35,
                outcome,
                lethal: outcome != 1. && -hp_swing >= req.life,
            })
        })
        .collect()
}

// port of combat-lineup.ts:margin / planCombatLineup.weighted. Keep JS operation order.
fn improvement(req: &Lineup, before: &[Result], after: &[Result]) -> f64 {
    let mut gain = 0.;
    let mut outcomes = 0.;
    let mut knockouts = 0.;
    for ((base, result), trial) in before.iter().zip(after).zip(&req.trials) {
        if req.joint {
            knockouts += trial.probability * (f64::from(result.lethal) - f64::from(base.lethal));
            gain += trial.probability
                * (result.margin - base.margin + (result.outcome - base.outcome) * 1.2);
        } else {
            if result.lethal && !base.lethal {
                return f64::NEG_INFINITY;
            }
            outcomes = outcomes + result.outcome - base.outcome;
            gain = gain + result.margin - base.margin
                + if base.lethal && !result.lethal {
                    9.
                } else {
                    0.
                };
        }
    }
    if req.joint {
        if knockouts > 0.05 {
            f64::NEG_INFINITY
        } else {
            gain - 18. * knockouts
        }
    } else if outcomes < 0. {
        f64::NEG_INFINITY
    } else {
        gain / after.len() as f64
    }
}

// port of combat-lineup.ts:planCombatLineup initial ranking and confirmation.
pub fn choose(req: &Lineup) -> Option<Decision> {
    choose_inner(req, false, false)
}
pub(crate) fn choose_live(req: &Lineup, legacy:bool) -> Option<Decision> {
    choose_inner(req, true, legacy)
}
fn choose_inner(req: &Lineup, skip_unsupported: bool, legacy:bool) -> Option<Decision> {
    if req.trials.is_empty() {
        return None;
    }
    let mut decision = Decision::default();
    let before = score(req, &req.player, false, &mut decision.fights, legacy)?;
    let mut ranked = vec![];
    for (index, layout) in req.layouts.iter().enumerate() {
        let mut board = req.player.clone();
        for (i, x, y, items) in &layout.changes {
            let unit = board.units.get_mut(*i)?;
            unit.x = *x;
            unit.y = *y;
            if let Some(items) = items {
                unit.items.clone_from(items);
            }
        }
        let Some(results) = score(req, &board, false, &mut decision.fights, legacy) else {
            if skip_unsupported {
                continue;
            }
            return None;
        };
        let gain = improvement(req, &before, &results);
        if gain >= 2.7 {
            ranked.push((index, gain, board));
        }
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    if ranked.is_empty() {
        return Some(decision);
    }
    let baseline = score(req, &req.player, true, &mut decision.fights, legacy)?;
    let mut signatures = vec![0]; // zero identifies the prepared board
    for (index, initial_gain, board) in ranked {
        let layout = &req.layouts[index];
        if req.select && (!layout.legal || signatures.contains(&layout.signature)) {
            continue;
        }
        signatures.push(layout.signature);
        let checked = score(req, &board, true, &mut decision.fights, legacy);
        if checked.is_none() && !skip_unsupported {
            return None;
        }
        let confirmation_gain =
            checked.map_or(f64::NEG_INFINITY, |v| improvement(req, &baseline, &v));
        if confirmation_gain >= 1.5 && layout.legal {
            decision.proposals.push(Proposal {
                index,
                initial_gain,
                confirmation_gain,
            });
        }
        if !req.select || decision.proposals.len() == 2 || signatures.len() == 5 {
            break;
        }
    }
    Some(decision)
}
