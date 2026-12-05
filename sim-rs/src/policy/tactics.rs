//! Capture live boards and apply simulated preparation layouts.
use super::scoring::{active, benchable, move_unit};
use crate::{
    game::{Game, Seat, pokemon, pve},
    models::{
        player::{Side, Unit},
        pokemon::Pid,
    },
    trace::{FightCase, run_case_opts},
};
use serde_json::json;
fn capture(g: &Game, id: Pid) -> Unit {
    let u = &g.world[id];
    let stats = json!({"hp":u.hp,"maxHP":u.max_hp,"atk":u.atk,"def":u.def,"speDef":u.spe_def,"speed":u.speed,"ap":u.ap,"luck":u.luck,"range":u.range,"maxPP":u.max_pp,"critChance":u.crit_chance,"critPower":u.crit_power,"shield":u.shield,"pp":u.pp});
    let values = json!({"shiny":u.shiny,"emotion":u.emotion,"tm":u.tm.as_str(),"stacks":u.stacks,"additional":u.additional,"action":u.action});
    Unit {
        id: u.id.clone(),
        name: u.name.as_str().into(),
        x: u.position_x as f64,
        y: u.position_y as f64,
        stars: Some(u.stars),
        items: u.items.values().iter().map(|v| v.as_str().into()).collect(),
        types: Some(u.types.values().iter().map(|v| v.as_str().into()).collect()),
        dishes: Some(
            u.dishes
                .values()
                .iter()
                .map(|v| v.as_str().into())
                .collect(),
        ),
        skill: Some(u.skill.as_str().into()),
        passive: Some(u.passive.as_str().into()),
        stats: stats.as_object().cloned(),
        values: values.as_object().cloned(),
    }
}
pub fn capture_side(g: &Game, s: Seat) -> Side {
    let p = &g.world.players[s];
    Side {
        name: p.name.clone(),
        elo: Some(p.elo),
        units: p.board.keys().iter().map(|id| capture(g, *id)).collect(),
        items: p.items.iter().map(|i| i.as_str().into()).collect(),
        bonuses: Some(
            p.bonus_synergies
                .iter()
                .map(|(t, n)| (t.as_str().into(), *n))
                .collect(),
        ),
        light_x: Some(p.light_x as f64),
        light_y: Some(p.light_y as f64),
        level: Some(p.level),
        fairy_wands: Some(p.fairy_wands.iter().map(|i| i.as_str().into()).collect()),
        player_state: None,
    }
}
pub fn freeze_lineup_scouts(g: &Game) -> Vec<Option<Side>> {
    (0..g.seats())
        .map(|s| (g.state.players[s].alive && active(g, s).len() >= 5).then(|| capture_side(g, s)))
        .collect()
}
pub(super) fn pid(g: &Game, s: Seat, u: &Unit) -> Option<Pid> {
    g.world.players[s]
        .board
        .keys()
        .into_iter()
        .find(|id| g.world[*id].id == u.id)
}
pub(super) fn stat(u: &Unit, key: &str, default: f64) -> f64 {
    u.stats
        .as_ref()
        .and_then(|v| v.get(key))
        .and_then(|v| v.as_f64())
        .unwrap_or(default)
}
fn strength(u: &Unit, divider: f64) -> f64 {
    stat(u, "maxHP", 0.) / divider + u.stars.unwrap_or(1.) * 5. + u.items.len() as f64 * 6.
}
pub(super) fn apply_move(base: &Side, id: &str, x: f64, y: f64) -> Side {
    let mut side = base.clone();
    let i = side.units.iter().position(|u| u.id == id).unwrap();
    let (ox, oy) = (side.units[i].x, side.units[i].y);
    if let Some(u) = side.units.iter_mut().find(|u| u.x == x && u.y == y) {
        u.x = ox;
        u.y = oy
    }
    side.units[i].x = x;
    side.units[i].y = y;
    side
}
fn remap(base: &Side, mirror: bool, offset: f64) -> Side {
    let mut next = base.clone();
    for u in &mut next.units {
        if u.y > 0. {
            u.x = ((if mirror { 7. - u.x } else { u.x }) + offset + 8.) % 8.
        }
    }
    next
}
fn enact(g: &mut Game, s: Seat, board: &Side, sort: bool) {
    let enter = board
        .units
        .iter()
        .filter(|u| u.y > 0.)
        .find_map(|u| pid(g, s, u).filter(|id| g.world[*id].position_y == 0));
    let leave = board
        .units
        .iter()
        .filter(|u| u.y == 0.)
        .find_map(|u| pid(g, s, u).filter(|id| g.world[*id].position_y > 0));
    if let (Some(e), Some(l)) = (enter, leave) {
        move_unit(g, s, e, g.world[l].position_x, g.world[l].position_y);
        if g.world[e].position_y == 0 {
            return;
        }
    }
    let mut field: Vec<_> = board.units.iter().filter(|u| u.y > 0.).collect();
    if sort {
        field.sort_by_key(|u| {
            [3, 4, 2, 5, 1, 6, 0, 7]
                .iter()
                .position(|&n| n == u.x as i32)
        })
    }
    for u in field {
        if let Some(id) = pid(g, s, u) {
            if (g.world[id].position_x, g.world[id].position_y) != (u.x as i32, u.y as i32) {
                move_unit(g, s, id, u.x as i32, u.y as i32)
            }
        }
    }
}
fn swing(
    board: &Side,
    enemy: &Side,
    stage: f64,
    rule: Option<&str>,
    seed: f64,
    red: bool,
    pve: bool,
    planning: bool,
) -> f64 {
    let (blue, red_side) = if red { (enemy, board) } else { (board, enemy) };
    let fight = FightCase {
        id: "formation".into(),
        stage,
        seed,
        blue: blue.clone(),
        red: red_side.clone(),
        pve: Some(pve),
        ghost: None,
        rule: rule.map(str::to_owned),
        tick_ms: Some(25.),
    };
    let output = if pve || planning { crate::trace::value_fight(&fight, red) } else { run_case_opts(&fight, false) };
    match (output.winner, red) {
        ("blue", false) => output.round_damage[0],
        ("blue", true) => -output.round_damage[0],
        ("red", true) => output.round_damage[1],
        ("red", false) => -output.round_damage[1],
        _ => -(stage / 2.).ceil(),
    }
}
fn bench_options<'a>(g: &Game, s: Seat, base: &'a Side, divider: f64) -> Vec<&'a Unit> {
    let mut bench: Vec<_> = base
        .units
        .iter()
        .filter(|u| {
            u.y == 0.
                && pid(g, s, u).is_some_and(|id| {
                    pokemon::can_be_placed(g, id) && pokemon::does_count_for_team_size(g, id)
                })
        })
        .collect();
    bench.sort_by(|a, b| strength(b, divider).total_cmp(&strength(a, divider)));
    bench.truncate(2);
    bench
}
pub fn prepare_neutral_encounter(g: &mut Game, s: Seat) -> bool {
    let stage = g.state.stage_level;
    if stage < 9. {
        return false;
    }
    let Some(neutral) = pve::pve_stage(g, stage) else {
        return false;
    };
    let base = capture_side(g, s);
    let field: Vec<_> = base.units.iter().filter(|u| u.y > 0.).collect();
    if field.len() < 3 {
        return false;
    }
    let ids = pve::make_pve_board(g, &neutral, g.state.shiny_encounter, g.state.town_encounter == Some(crate::enums::Pkm::MAROWAK));
    let enemy = Side {
        name: "Neutral encounter".into(),
        units: ids.into_iter().map(|id| capture(g, id)).collect(),
        elo: None,
        items: vec![],
        bonuses: Some(vec![]),
        light_x: None,
        light_y: None,
        level: None,
        fairy_wands: Some(vec![]),
        player_state: None,
    };
    let rule = g.state.special_game_rule.map(|r| r.as_str());
    let score = |b: &Side| {
        [13., 443.]
            .into_iter()
            .filter(|offset| {
                swing(b, &enemy, stage, rule, stage * 7823. + offset, false, true, true) > 0.
            })
            .count()
    };
    let mut best = score(&base);
    if best == 2 {
        return true;
    }
    let mut boards = vec![
        remap(&base, true, 0.),
        remap(&base, false, -2.),
        remap(&base, false, 2.),
    ];
    let mut carries: Vec<_> = field
        .iter()
        .copied()
        .filter(|u| stat(u, "range", 1.) > 1.)
        .collect();
    carries.sort_by(|a, b| strength(b, 27.).total_cmp(&strength(a, 27.)));
    if let Some(c) = carries.first() {
        for x in [0., 7.] {
            boards.push(apply_move(&base, &c.id, x, 1.))
        }
    }
    let mut exits: Vec<_> = field
        .into_iter()
        .filter(|u| u.items.is_empty() && pid(g, s, u).is_some_and(|id| benchable(g, id)))
        .collect();
    exits.sort_by(|a, b| strength(a, 27.).total_cmp(&strength(b, 27.)));
    for enter in bench_options(g, s, &base, 27.) {
        if let Some(exit) = exits
            .iter()
            .find(|u| (stat(u, "range", 1.) > 1.) == (stat(enter, "range", 1.) > 1.))
        {
            boards.push(apply_move(&base, &enter.id, exit.x, exit.y))
        }
    }
    let mut chosen = None;
    for board in boards {
        let wins = score(&board);
        if wins > best {
            best = wins;
            chosen = Some(board);
            if wins == 2 {
                break;
            }
        }
    }
    if let Some(board) = chosen {
        enact(g, s, &board, true)
    }
    true
}
pub fn improve_formation(g: &mut Game, s: Seat, depth: u32) { improve_formation_with(g,s,depth,false) }
pub(crate) fn improve_formation_with(g:&mut Game,s:Seat,depth:u32,legacy:bool) {
    if depth == 4 {
        return super::late_combat::search_bench(g, s);
    }
    let stage = g.state.stage_level;
    if stage < 10. || active(g, s).len() < 4 {
        return;
    }
    let late = depth >= 3 && stage >= 19.;
    let mut enemies: Vec<_> = (0..g.seats())
        .filter(|&i| i != s && g.state.players[i].alive && active(g, i).len() >= 4)
        .collect();
    if enemies.is_empty() || (!late && enemies.len() < 2) {
        return;
    }
    let opp = |i: Seat| {
        g.state.players[s]
            .opponents
            .iter()
            .find(|(id, _)| id == &g.world.players[i].id)
            .map_or(0., |(_, n)| *n)
    };
    enemies.sort_by(|&a, &b| {
        opp(a)
            .total_cmp(&opp(b))
            .then_with(|| g.world.players[b].life.total_cmp(&g.world.players[a].life))
    });
    let base = capture_side(g, s);
    let mut samples = vec![];
    for (i, &e) in enemies.iter().take(2).enumerate() {
        let side = capture_side(g, e);
        let seed = stage * 83. + i as f64;
        samples.push((side.clone(), seed, !late && i == 1));
        if late {
            samples.push((side, seed + 233., true))
        }
    }
    let rule = g.state.special_game_rule.map(|r| r.as_str());
    let value = |board: &Side| {
        samples
            .iter()
            .map(|(e, seed, red)| swing(board, e, stage, rule, *seed, *red, false, legacy))
            .sum::<f64>()
            / samples.len() as f64
    };
    let mut best = base.clone();
    let mut score = value(&base);
    let mut changed = false;
    for (mirror, offset) in [(true, 0.), (false, -1.), (false, 1.)] {
        let board = remap(&base, mirror, offset);
        let v = value(&board);
        if v >= score + 2. {
            best = board;
            score = v;
            changed = true
        }
    }
    if depth > 0 && stage >= 13. {
        let mut candidates = vec![];
        let mut cols: Vec<_> = best
            .units
            .iter()
            .filter(|u| u.y > 0.)
            .map(|u| u.x as i32)
            .collect();
        cols.sort();
        cols.dedup();
        for right in [false, true] {
            let mut board = best.clone();
            for u in &mut board.units {
                if u.y > 0. {
                    let idx = cols.iter().position(|x| *x == u.x as i32).unwrap() as f64;
                    u.x = if right { 7. - idx } else { idx }
                }
            }
            candidates.push(board)
        }
        let mut carries: Vec<_> = best
            .units
            .iter()
            .filter(|u| u.y > 0. && stat(u, "range", 1.) > 1.)
            .collect();
        carries.sort_by_key(|u| std::cmp::Reverse(u.items.len()));
        if let Some(c) = carries.first() {
            for x in [0., 7.] {
                if x != c.x {
                    candidates.push(apply_move(&best, &c.id, x, 1.))
                }
            }
        }
        for board in candidates {
            let v = value(&board);
            if v >= score + 2. {
                best = board;
                score = v;
                changed = true
            }
        }
        if depth > 1 {
            let mut swaps = vec![];
            for enter in bench_options(g, s, &best, 22.) {
                let exit = best
                    .units
                    .iter()
                    .filter(|u| {
                        u.y > 0.
                            && pid(g, s, u).is_some_and(|id| benchable(g, id))
                            && (stat(u, "range", 1.) > 1.) == (stat(enter, "range", 1.) > 1.)
                    })
                    .min_by(|a, b| strength(a, 22.).total_cmp(&strength(b, 22.)));
                if let Some(exit) = exit {
                    if strength(enter, 22.) + 6. >= strength(exit, 22.) {
                        swaps.push(apply_move(&best, &enter.id, exit.x, exit.y))
                    }
                }
            }
            for board in swaps {
                let v = value(&board);
                if v >= score + 2. {
                    best = board;
                    score = v;
                    changed = true
                }
            }
        }
    }
    if changed {
        enact(g, s, &best, false)
    }
}
