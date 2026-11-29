//! port of utils/weather.ts:getWeather
use crate::core::simulation::Simulation;
use crate::data::data;
use crate::enums::*;

fn add(m: &mut Vec<(Weather, f64)>, w: Weather, v: f64) {
    if let Some(e) = m.iter_mut().find(|(k, _)| *k == w) {
        e.1 += v;
    } else {
        m.push((w, v));
    }
}
fn get(m: &[(Weather, f64)], w: Weather) -> f64 {
    m.iter().find(|(k, _)| *k == w).map(|(_, v)| *v).unwrap_or(0.0)
}

// getDominantWeather (stable sort by count desc; tie between the top two -> none)
fn dominant(count: &[(Weather, f64)], weathers: Option<&[Weather]>) -> Option<Weather> {
    let ws: Vec<Weather> = match weathers {
        Some(w) => w.to_vec(),
        None => count.iter().map(|(k, _)| *k).collect(),
    };
    let mut sorted: Vec<(Weather, f64)> = ws.iter().map(|w| (*w, get(count, *w))).collect();
    sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    if sorted.is_empty() {
        return None;
    }
    if sorted.len() == 1 {
        return Some(sorted[0].0);
    }
    if sorted[0].1 == sorted[1].1 {
        return None;
    }
    Some(sorted[0].0)
}

/// JS `arrayA >= arrayB` for arrays of objects (compares "[object Object],..." strings)
fn js_array_ge(a: usize, b: usize) -> bool {
    let s = |n: usize| vec!["[object Object]"; n].join(",");
    s(a) >= s(b)
}

// port of weather.ts:getWeather (players are indices; red None for PvE)
pub fn get_weather(sim: &Simulation, blue: usize, red: Option<usize>, red_board_player: usize, is_ghost_battle: bool) -> Weather {
    let mut board_score: Vec<(Weather, f64)> = vec![];
    for player in [Some(blue), red].into_iter().flatten() {
        for item in &sim.players[player].items {
            if let Some(w) = weather_by_weather_rocks(*item) {
                add(&mut board_score, w, 3.0);
            }
        }
    }
    for (bi, bp) in [blue, red_board_player].into_iter().enumerate() {
        let is_red_board = bi == 1;
        let mut player_score: Vec<(Weather, f64)> = vec![];
        let board = sim.players[bp].board.keys();
        for pid in &board {
            let p = &sim.pokemons[pid.0 as usize];
            if p.position_y == 0 {
                continue;
            }
            if let Some((w, _)) = PASSIVES_ASSOCIATED_TO_WEATHER.iter().find(|(_, ps)| ps.contains(&p.passive)) {
                add(&mut board_score, *w, 100.0);
                add(&mut player_score, *w, 100.0);
            }
            for t in p.types.values() {
                if let Some(weather) = weather_associated_to_synergy(t) {
                    add(&mut board_score, weather, 1.0);
                    if p.passive == Passive::SAND_STREAM && weather == Weather::SANDSTORM {
                        add(&mut board_score, Weather::SANDSTORM, 2.0);
                        add(&mut player_score, Weather::SANDSTORM, 2.0);
                    }
                    if p.passive == Passive::DRIZZLE && weather == Weather::RAIN {
                        add(&mut board_score, Weather::RAIN, 2.0);
                        add(&mut player_score, Weather::RAIN, 2.0);
                    }
                    if p.passive == Passive::WIND_POWER && weather == Weather::STORM {
                        add(&mut board_score, Weather::STORM, 2.0);
                        add(&mut player_score, Weather::STORM, 2.0);
                    }
                    if p.passive != Passive::CASTFORM {
                        add(&mut player_score, weather, 1.0);
                    }
                }
            }
        }
        for pid in &board {
            let p = &sim.pokemons[pid.0 as usize];
            if p.position_y == 0 {
                continue;
            }
            use Weather::*;
            let mut bump = |w: Weather| add(&mut board_score, w, 100.0);
            match p.passive {
                Passive::CASTFORM if !(is_ghost_battle && is_red_board) => {
                    if let Some(d) = dominant(&player_score, Some(&[DROUGHT, ZENITH, RAIN, SNOW])) {
                        bump(d);
                    }
                }
                Passive::TORNADUS => bump(dominant(&player_score, Some(&[WINDY, SNOW])).unwrap_or(WINDY)),
                Passive::THUNDURUS => bump(dominant(&player_score, Some(&[WINDY, STORM])).unwrap_or(STORM)),
                Passive::LANDORUS => bump(dominant(&player_score, Some(&[WINDY, SANDSTORM])).unwrap_or(SANDSTORM)),
                Passive::ENAMORUS => bump(dominant(&player_score, Some(&[WINDY, MISTY])).unwrap_or(MISTY)),
                Passive::RAIN_OR_STORM => bump(dominant(&player_score, Some(&[RAIN, STORM])).unwrap_or(RAIN)),
                Passive::DROUGHT_OR_SANDSTORM => bump(dominant(&player_score, Some(&[DROUGHT, SANDSTORM])).unwrap_or(DROUGHT)),
                Passive::DROUGHT_OR_ZENITH => {
                    let nb_light = board.iter().filter(|q| sim.pokemons[q.0 as usize].types.has(Synergy::LIGHT)).count();
                    let nb_fire = board.iter().filter(|q| sim.pokemons[q.0 as usize].types.has(Synergy::FIRE)).count();
                    bump(if js_array_ge(nb_light, nb_fire) { ZENITH } else { DROUGHT });
                }
                _ => {}
            }
        }
    }
    if let Some(d) = dominant(&board_score, None) {
        if get(&board_score, d) >= data().weather_threshold.get(&d).copied().unwrap_or(f64::INFINITY) {
            return d;
        }
    }
    Weather::NEUTRAL
}
