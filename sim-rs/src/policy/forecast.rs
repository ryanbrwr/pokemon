//! Enumerate optimal opponent pairings in the stable order of matchup-forecast.ts.
use crate::game::{Game, Seat, matchmaking::get_distance};
#[derive(Clone, Debug)]
pub struct OpponentForecast {
    pub player: Seat,
    pub ghost: bool,
    pub probability: f64,
}
#[derive(Clone, Copy)]
struct Edge {
    a: Seat,
    b: Seat,
    ghost: bool,
    count: usize,
    distance: f64,
}
struct Search {
    best_count: usize,
    best_distance: f64,
    n: usize,
    results: Vec<Vec<OpponentForecast>>,
    pairs: Vec<Vec<Edge>>,
}
impl Search {
    fn visit(&mut self, rest: &[Seat], edges: &mut Vec<Edge>, count: usize, distance: f64) {
        if count > self.best_count {
            return;
        }
        if let Some((&a, others)) = rest.split_first() {
            for &b in others {
                let pair = self.pairs[a][b];
                edges.push(pair);
                let remaining: Vec<_> = others.iter().copied().filter(|&s| s != b).collect();
                self.visit(
                    &remaining,
                    edges,
                    count + pair.count,
                    distance + pair.distance,
                );
                edges.pop();
            }
            return;
        }
        if count == self.best_count && distance < self.best_distance {
            return;
        }
        if count < self.best_count || distance > self.best_distance {
            self.best_count = count;
            self.best_distance = distance;
            self.n = 0;
            for r in &mut self.results {
                r.clear()
            }
        }
        self.n += 1;
        for e in edges {
            for (a, b, ghost) in [(e.a, e.b, e.ghost), (e.b, e.a, false)]
                .into_iter()
                .take(if e.ghost { 1 } else { 2 })
            {
                if let Some(prev) = self.results[a]
                    .iter_mut()
                    .find(|p| p.player == b && p.ghost == ghost)
                {
                    prev.probability += 1.
                } else {
                    self.results[a].push(OpponentForecast {
                        player: b,
                        ghost,
                        probability: 1.,
                    })
                }
            }
        }
    }
}
pub fn forecast_opponents(g: &mut Game, players: &[Seat]) -> Vec<Vec<OpponentForecast>> {
    let size = g.seats();
    let base = Edge {
        a: 0,
        b: 0,
        ghost: false,
        count: 0,
        distance: 0.,
    };
    let mut search = Search {
        best_count: usize::MAX,
        best_distance: f64::NEG_INFINITY,
        n: 0,
        results: vec![vec![]; size],
        pairs: vec![vec![base; size]; size],
    };
    if players.len() < 2 {
        return search.results;
    }
    let make_edge = |g: &mut Game, a, b, ghost| {
        let count = |a: Seat, b: Seat| {
            g.world.players[a]
                .history
                .iter()
                .filter(|h| h.id.strip_prefix("ghost-").unwrap_or(&h.id) == g.world.players[b].id)
                .count()
        };
        Edge {
            a,
            b,
            ghost,
            count: count(a, b) + if ghost { 0 } else { count(b, a) },
            distance: get_distance(g, a, b, ghost),
        }
    };
    for &a in players {
        for &b in players {
            if a != b {
                search.pairs[a][b] = make_edge(g, a, b, false)
            }
        }
    }
    if players.len() % 2 == 0 {
        search.visit(players, &mut vec![], 0, 0.)
    } else {
        for &a in players {
            let others: Vec<_> = players.iter().copied().filter(|&b| a != b).collect();
            for &b in &others {
                let e = make_edge(g, a, b, true);
                search.visit(&others, &mut vec![e], e.count, e.distance)
            }
        }
    }
    for r in &mut search.results {
        for p in r.iter_mut() {
            p.probability /= search.n as f64
        }
        r.sort_by(|a, b| b.probability.total_cmp(&a.probability))
    }
    search.results
}
