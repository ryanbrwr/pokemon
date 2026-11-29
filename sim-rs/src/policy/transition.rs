//! Evaluate legal transfers of an entire held loadout against forecast opponents.
use super::{
    OpponentForecast,
    combat_lineup::{ordinary, projected_counts},
    prep::can_sell,
    roles::profile,
    scoring::{active, benchable, equip, move_unit},
    tactics::capture_side,
};
use crate::{
    data::{data, synergy_thresholds},
    enums::*,
    game::{Game, Seat, commands::{dispatch,Command}, data::game_data, enums::GamePhaseState, pokemon, pve},
    models::player::{Side, get_pokemon_at},
    trace::{FightCase, value_fight},
};
const EQUIPMENT: [Synergy; 9] = [
    Synergy::NORMAL,
    Synergy::ARTIFICIAL,
    Synergy::HUMAN,
    Synergy::LIGHT,
    Synergy::FAIRY,
    Synergy::BUG,
    Synergy::GOURMET,
    Synergy::WATER,
    Synergy::ROCK,
];
fn transferrable(i: Item) -> bool {
    !ITEM_COMPONENTS.contains(&i)
        && !game_data()
            .config("RemovableItems")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str() == Some(i.as_str()))
        && !UNHOLDABLE_ITEMS.contains(&i)
        && synergy_given_by_item(i).is_none()
        && !matches!(i, Item::SHINY_CHARM | Item::RARE_CANDY)
        && !data()
            .item_effects
            .get(&i)
            .is_some_and(|effects| effects.iter().any(|e| e.base == "OnItemDroppedEffect"))
}
fn tier(t: Synergy, n: f64) -> i32 {
    synergy_thresholds(t).iter().filter(|v| **v <= n).count() as i32
}
pub fn improve_carry_transition(
    g: &mut Game,
    s: Seat,
    scouts: &[Option<Side>],
    forecast: &[OpponentForecast],
) -> bool {
    let stage = g.state.stage_level;
    if g.state.phase != GamePhaseState::PICK
        || stage < 17.
        || pve::pve_stage(g, stage).is_some()
        || active(g, s).len() < 5
    {
        return false;
    }
    let threats: Vec<_> = forecast
        .iter()
        .filter_map(|f| Some((f, scouts[f.player].as_ref()?)))
        .take(2)
        .collect();
    let coverage = threats.iter().map(|(f, _)| f.probability).sum::<f64>();
    if coverage < 0.55 {
        return false;
    }
    let original = capture_side(g, s);
    let roster = g.world.players[s].board.keys();
    let sellable: Vec<_> = roster
        .iter()
        .copied()
        .filter(|&id| {
            let u = &g.world[id];
            u.position_y > 0
                && benchable(g, id)
                && pokemon::does_count_for_team_size(g, id)
                && ordinary(g, id)
                && !u.items.is_empty()
                && u.items.values().iter().all(|i| transferrable(*i))
                && u.tm == Ability::DEFAULT
                && !matches!(
                    u.name,
                    Pkm::PIKACHU_SURFER
                        | Pkm::MELMETAL
                        | Pkm::ROTOM
                        | Pkm::ROTOM_HEAT
                        | Pkm::ROTOM_WASH
                        | Pkm::ROTOM_FROST
                        | Pkm::ROTOM_FAN
                        | Pkm::ROTOM_MOW
                        | Pkm::ROTOM_DRONE
                        | Pkm::DEOXYS
                        | Pkm::DEOXYS_DEFENSE
                        | Pkm::DEOXYS_ATTACK
                        | Pkm::DEOXYS_SPEED
                        | Pkm::TIMBURR
                        | Pkm::GURDURR
                        | Pkm::CONKELDURR
                        | Pkm::CHARCADET
                        | Pkm::FALINKS_BRASS
                        | Pkm::FALINKS_TROOPER
                )
                && !matches!(u.rarity, Rarity::LEGENDARY | Rarity::UNIQUE)
                && can_sell(g, id)
        })
        .collect();
    let replacements: Vec<_> = roster
        .iter()
        .copied()
        .filter(|&id| {
            let u = &g.world[id];
            u.position_y == 0
                && pokemon::can_be_placed(g, id)
                && u.can_hold_items
                && pokemon::does_count_for_team_size(g, id)
                && ordinary(g, id)
                && u.evolution_rule != "item"
                && !data()
                    .passive_effects
                    .get(&u.passive)
                    .is_some_and(|e| e.iter().any(|h| h.base == "OnItemDroppedEffect"))
        })
        .collect();
    let mut options = vec![];
    for &out in &sellable {
        for &input in &replacements {
            let a = &g.world[out];
            let b = &g.world[input];
            let items = a.items.values();
            if (a.range == 1.) != (b.range == 1.)
                || b.items.size() + items.len() > 3
                || items.iter().any(|i| b.items.has(*i))
                || pkm_family(a.name) == pkm_family(b.name)
            {
                continue;
            }
            let value = profile(g, input).base - profile(g, out).base + items.len() as f64 * 1.15;
            if value < -2.5 {
                continue;
            }
            let mut board = original.clone();
            board.units.retain(|u| u.id != a.id);
            let next = board.units.iter_mut().find(|u| u.id == b.id).unwrap();
            next.x = a.position_x as f64;
            next.y = a.position_y as f64;
            next.items
                .extend(items.iter().map(|i| i.as_str().to_string()));
            let counts = projected_counts(g, s, &board);
            let delta =
                |t| tier(t, counts.get(t).unwrap()) - tier(t, g.world.players[s].synergy(t));
            if EQUIPMENT.into_iter().any(|t| delta(t) != 0) {
                continue;
            }
            let trait_gain = counts
                .keys()
                .iter()
                .map(|t| delta(*t) * if *t == Synergy::BABY { 1 } else { 3 })
                .sum::<i32>() as f64;
            options.push((out, input, items, board, value + trait_gain))
        }
    }
    options.sort_by(|a, b| b.4.total_cmp(&a.4));
    options.truncate(3);
    if options.is_empty() {
        return false;
    }
    let life = g.world.players[s].life;
    let rule = g.state.special_game_rule;
    let evaluate = |board: &Side, confirmation: bool| {
        let mut scores = vec![];
        for (i, (f, opponent)) in threats.iter().enumerate() {
            let red = !f.ghost && i % 2 == usize::from(confirmation);
            let mut mine = board.clone();
            mine.player_state.get_or_insert_with(Default::default).life = Some(life);
            let (blue, right) = if red {
                ((*opponent).clone(), mine)
            } else {
                (mine, (*opponent).clone())
            };
            let fight = FightCase {
                id: "carry-transition".into(),
                blue,
                red: right,
                stage,
                seed: stage * 557. + life * 41. + i as f64 * 71. + f64::from(confirmation) * 139.,
                ghost: Some(f.ghost),
                pve: None,
                rule: rule.map(|r| r.as_str().into()),
                tick_ms: Some(16.),
            };
            let result = value_fight(&fight, red);
            if !result.unsupported.is_empty() {
                return None;
            }
            let draw = result.winner == "draw";
            let win = !draw && (result.winner == "red") == red;
            let swing = if win {
                if f.ghost {
                    0.
                } else {
                    result.round_damage[usize::from(red)]
                }
            } else if draw {
                -(stage / 2.).ceil()
            } else {
                -result.round_damage[usize::from(!red)]
            };
            scores.push((swing, !win && !draw && -swing >= life))
        }
        Some(scores)
    };
    let value = |baseline: &[(f64, bool)], scores: &[(f64, bool)]| {
        let mut total = 0.;
        for (i, &(s, dead)) in scores.iter().enumerate() {
            if dead && !baseline[i].1 {
                return f64::NEG_INFINITY;
            }
            total += (s - baseline[i].0) * threats[i].0.probability
        }
        total / coverage
    };
    let Some(baseline) = evaluate(&original, false) else {
        return false;
    };
    let mut ranks = vec![];
    for (i, (_, _, _, b, _)) in options.iter().enumerate() {
        let Some(scores) = evaluate(b, false) else {
            return false;
        };
        ranks.push((i, value(&baseline, &scores)))
    }
    ranks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (idx, gain) = ranks[0];
    if gain < 5. {
        return false;
    }
    let (out, input, items, board, _) = &options[idx];
    let (Some(before), Some(after)) = (evaluate(&original, true), evaluate(board, true)) else {
        return false;
    };
    if value(&before, &after) < 3. {
        return false;
    }
    let (x, y) = (g.world[*out].position_x, g.world[*out].position_y);
    move_unit(g, s, *input, x, y);
    if get_pokemon_at(&g.world, s, x, y) != Some(*input) || g.world[*out].position_y != 0 {
        return false;
    }
    let uid = g.world[*out].id.clone();
    dispatch(g,Command::SellPokemon{player:s,pokemon_id:uid});
    if g.world.players[s].board.has(*out) {
        return false;
    }
    for &i in items {
        equip(g, s, i, *input)
    }
    items.iter().all(|&i| g.world[*input].items.has(i))
}
