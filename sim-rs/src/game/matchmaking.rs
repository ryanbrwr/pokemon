//! port of core/matchmaking.ts.

use crate::game::{Game, Seat};
use crate::utils::random::{pick_random_in, shuffle_array};

#[derive(Clone, Debug, PartialEq)]
pub struct Matchup {
    pub blue_player: Seat,
    pub red_player: Seat,
    pub count: f64,
    pub distance: f64,
    pub ghost: bool,
}

// port of matchmaking.ts:getAllPossibleMatchups
pub fn get_all_possible_matchups(g: &mut Game, players: &[Seat]) -> Vec<Matchup> {
    let mut pairs = Vec::new();
    for (i, &blue) in players.iter().enumerate() {
        for &red in &players[i + 1..] {
            pairs.push(pair(g, blue, red, false));
        }
    }
    pairs
}

// port of matchmaking.ts:getAllPossibleMatchups and completeMatchupCombination (ghost branch)
fn pair(g: &mut Game, blue: Seat, red: Seat, ghost: bool) -> Matchup {
    Matchup {
        blue_player: blue,
        red_player: red,
        count: get_count(g, blue, red, ghost),
        distance: get_distance(g, blue, red, ghost),
        ghost,
    }
}

// port of matchmaking.ts:completeMatchupCombination
pub fn complete_matchup_combination(g: &mut Game, combination: &[Matchup], matchups: &[Matchup]) -> Vec<Vec<Matchup>> {
    let players = (0..g.seats()).filter(|&p| g.state.players[p].alive).collect::<Vec<_>>();
    enumerate(g, combination, matchups, &players)
}

// port of matchmaking.ts:completeMatchupCombination (preserve flatMap order, including permutations)
fn enumerate(g: &mut Game, combination: &[Matchup], pairs: &[Matchup], players: &[Seat]) -> Vec<Vec<Matchup>> {
    let remaining: Vec<_> = players.iter().copied().filter(|&p| {
        !combination.iter().any(|m| m.blue_player == p || m.red_player == p)
    }).collect();
    if remaining.is_empty() {
        return vec![combination.to_vec()];
    }
    let mut results = Vec::new();
    for m in pairs {
        if let [p] = remaining.as_slice() {
            let other = if m.blue_player == *p { m.red_player } else if m.red_player == *p { m.blue_player } else { continue };
            let mut completed = combination.to_vec();
            completed.push(pair(g, *p, other, true));
            results.push(completed);
        } else if remaining.contains(&m.blue_player) && remaining.contains(&m.red_player) {
            let mut next = combination.to_vec();
            next.push(m.clone());
            results.extend(enumerate(g, &next, pairs, &remaining));
        }
    }
    results
}

// port of matchmaking.ts:selectMatchups
pub fn select_matchups(g: &mut Game) -> Vec<Matchup> {
    select(g, false)
}

// port of matchmaking.ts:selectDoubleUpMatchups
pub fn select_double_up_matchups(g: &mut Game) -> Vec<Matchup> {
    select(g, true)
}

// port of matchmaking.ts:selectMatchups / selectDoubleUpMatchups
fn select(g: &mut Game, double_up: bool) -> Vec<Matchup> {
    let mut players: Vec<_> = (0..g.seats()).filter(|&p| g.state.players[p].alive).collect();
    shuffle_array(&mut g.world.rng, &mut players);
    if players.len() <= 1 { return vec![]; }
    let mut pairs = get_all_possible_matchups(g, &players);
    if double_up {
        pairs.retain(|m| g.state.players[m.blue_player].double_up_team_id != g.state.players[m.red_player].double_up_team_id);
    }
    let combinations = enumerate(g, &[], &pairs, &players);
    let mut best = Vec::new();
    let mut min_count = f64::INFINITY;
    let mut max_distance = f64::NEG_INFINITY;
    for combination in combinations {
        let count = combination.iter().fold(0.0, |s,m| s+m.count);
        let distance = combination.iter().fold(0.0, |s,m| s+m.distance);
        if count < min_count || (count == min_count && distance > max_distance) {
            min_count = count;
            max_distance = distance;
            best.clear();
        }
        if count == min_count && distance == max_distance {
            best.push(combination);
        }
    }
    // The Rust API represents an empty result as an empty vector. pickRandomIn still draws.
    pick_random_in(&mut g.world.rng, &best).unwrap_or_default()
}

// port of matchmaking.ts:getCount
pub fn get_count(g: &mut Game, a: Seat, b: Seat, ghost: bool) -> f64 {
    let count = |x: Seat, y: Seat| {
        let id = &g.world.players[y].id;
        let opponents = &g.state.players[x].opponents;
        let get = |key: &str| opponents.iter().find(|(k,_)| k == key).map_or(0.0, |(_,v)| *v);
        get(id) + get(&format!("ghost-{id}"))
    };
    if ghost { count(a,b) } else { count(a,b) + count(b,a) }
}

// port of matchmaking.ts:getDistance
pub fn get_distance(g: &mut Game, a: Seat, b: Seat, ghost: bool) -> f64 {
    let distance = |x: Seat, y: Seat| {
        let id = &g.world.players[y].id;
        let ghost_id = format!("ghost-{id}");
        let history = &g.world.players[x].history;
        let index = history.iter().rposition(|h| &h.id == id || h.id == ghost_id);
        history.len() as f64 - index.map_or(-1.0, |i| i as f64)
    };
    if ghost { distance(a,b) } else { distance(a,b) + distance(b,a) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::Weather;
    use crate::models::player::HistoryItem;
    use crate::game::state::GamePlayer;
    use crate::models::player::Player;
    use serde::Deserialize;
    type Pair = (String, String, f64, f64, bool);

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct InputPlayer {
        id: String,
        alive: bool,
        double_up_team_id: String,
        opponents: Vec<(String, f64)>,
        history: Vec<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixture {
        seed: i32,
        players: Vec<InputPlayer>,
        double_up: bool,
        calls: u64,
        pairs: Vec<Pair>,
    }

    #[test]
    fn upstream_matchups_on_lobby_histories() {
        for line in include_str!("../../game-parity/matchmaking/fixtures.jsonl").lines() {
            let f: Fixture = serde_json::from_str(line).unwrap();
            let mut g = Game::blank(f.seed, None);
            for p in f.players {
                let seat = Player::pseudo(&mut g.world, &p.id, &[]);
                g.world.players[seat].history = p.history.into_iter().map(|id| HistoryItem {
                    id, name: String::new(), result: "DRAW".into(),
                    avatar: String::new(), weather: Weather::NEUTRAL
                }).collect();
                g.state.players.push(GamePlayer {
                    alive: p.alive, double_up_team_id: p.double_up_team_id, opponents: p.opponents,
                    ..Default::default()
                });
            }
            let result = if f.double_up { select_double_up_matchups(&mut g) } else { select_matchups(&mut g) };
            let actual: Vec<Pair> = result.into_iter().map(|m| (
                g.world.players[m.blue_player].id.clone(), g.world.players[m.red_player].id.clone(),
                m.count, m.distance, m.ghost
            )).collect();
            assert_eq!(f.pairs, actual);
            assert_eq!(f.calls, g.world.rng.calls);
        }
    }
}
