use super::scoring::{active, family};
use crate::{
    enums::*,
    game::{Game, Seat, pokemon},
};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
#[derive(Deserialize)]
struct Record {
    elo: f64,
    place: f64,
    units: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    name: String,
    items: Vec<String>,
}
type Example = HashMap<Pkm, HashSet<Item>>;
static EXAMPLES: LazyLock<Vec<Example>> = LazyLock::new(|| {
    serde_json::from_str::<Vec<Record>>(include_str!(
        "../../../full-match/benchmark/elite-coach-lineups.json"
    ))
    .unwrap()
    .into_iter()
    .filter(|r| r.elo < 1450. && r.place <= 4.)
    .map(|r| {
        r.units
            .into_iter()
            .filter_map(|u| {
                Some((
                    family(Pkm::parse(&u.name)?),
                    u.items.iter().filter_map(|i| Item::parse(i)).collect(),
                ))
            })
            .collect()
    })
    .collect()
});
pub(super) fn match_board(g: &Game, s: Seat) -> Vec<usize> {
    if g.state.stage_level < 12. {
        return vec![];
    }
    let owned = g.world.players[s].board.keys();
    let field: HashSet<_> = active(g, s)
        .iter()
        .map(|id| family(g.world[*id].name))
        .collect();
    let bench: HashSet<_> = owned
        .iter()
        .filter(|&id| g.world[*id].position_y == 0 && pokemon::can_be_placed(g, *id))
        .map(|id| family(g.world[*id].name))
        .collect();
    let mut ranked = vec![];
    for (i, example) in EXAMPLES.iter().enumerate() {
        let matches = example.keys().filter(|f| field.contains(f)).count();
        if matches < 3 {
            continue;
        }
        let score = matches * 3
            + example
                .keys()
                .filter(|f| !field.contains(f) && bench.contains(f))
                .count();
        let items = owned
            .iter()
            .filter(|id| g.world[**id].position_y > 0)
            .map(|id| {
                let u = &g.world[*id];
                example.get(&family(u.name)).map_or(0, |items| {
                    u.items
                        .values()
                        .iter()
                        .filter(|i| items.contains(i))
                        .count()
                })
            })
            .sum::<usize>();
        ranked.push((i, score as f64 + items as f64 * 0.5))
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.into_iter().take(3).map(|(i, _)| i).collect()
}
pub(super) fn votes(g: &Game, s: Seat, n: Pkm, item: Option<Item>) -> f64 {
    g.state.players[s]
        .policy_archetype
        .iter()
        .filter(|&&i| {
            EXAMPLES[i]
                .get(&family(n))
                .is_some_and(|items| item.is_none_or(|i| items.contains(&i)))
        })
        .count() as f64
}
