//! Formation scoring used by the fleet's depth-zero formation planner.
use crate::models::player::Side;
use crate::trace::{FightCase, run_case_opts};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Formation {
    player: Side,
    threats: [Side; 2],
    stage: f64,
    rule: Option<String>,
}

// port of full-match/formation.ts:chooseFormation's four base layouts and two scouting fights.
pub fn choose(input: &Formation) -> Option<u32> {
    let mut winner = 0;
    let mut best = f64::NEG_INFINITY;
    for (index, (mirror, offset)) in [(false, 0.), (true, 0.), (false, -1.), (false, 1.)]
        .into_iter()
        .enumerate()
    {
        let mut candidate = input.player.clone();
        if index != 0 {
            for unit in candidate.units.iter_mut().filter(|u| u.y > 0.) {
                let column = if mirror { 7. - unit.x } else { unit.x };
                unit.x = (column + offset + 8.) % 8.;
            }
        }
        let mut total = 0.;
        for (scout, threat) in input.threats.iter().enumerate() {
            let red = scout == 1;
            let (blue_side, red_side) = if red {
                (threat, &candidate)
            } else {
                (&candidate, threat)
            };
            let fight = FightCase {
                id: "formation".into(),
                stage: input.stage,
                seed: input.stage * 83. + scout as f64,
                blue: blue_side.clone(),
                red: red_side.clone(),
                pve: None,
                ghost: None,
                rule: input.rule.clone(),
                tick_ms: Some(25.),
            };
            let result = run_case_opts(&fight, false);
            if !result.unsupported.is_empty() {
                return None;
            }
            total += match (result.winner, red) {
                ("blue", false) => result.round_damage[0],
                ("blue", true) => -result.round_damage[0],
                ("red", true) => result.round_damage[1],
                ("red", false) => -result.round_damage[1],
                _ => -(input.stage / 2.).ceil(),
            };
        }
        let score = total / 2.;
        if index == 0 || score >= best + 2. {
            best = score;
            winner = index as u32;
        }
    }
    Some(winner)
}
