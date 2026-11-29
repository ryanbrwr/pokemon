//! Matched public ladder final-board evaluations.
use super::anchors::{fight, human_finals};
use crate::{enums::SpecialGameRule, js::Rng, models::player::Side, training::write_checkpoint};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
#[derive(Deserialize)]
struct Final {
    policy: String,
    place: usize,
    stage: u32,
    side: Side,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Match {
    seed: i64,
    final_boards: Vec<Final>,
    final_rule: Option<String>,
}
#[derive(Deserialize)]
struct Validation {
    results: Vec<Match>,
}
#[derive(Deserialize)]
struct File {
    validation: Vec<Validation>,
}
fn load(path: &str) -> Result<Vec<Match>, String> {
    let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let validations: File = serde_json::from_slice(&data).map_err(|e| format!("{path}: {e}"))?;
    let v = validations
        .validation
        .into_iter()
        .next()
        .ok_or("Missing full-game validation results")?;
    if v.results.iter().any(|m| m.final_boards.len() != 8) {
        return Err("A final board is missing. Run with --capture-finals.".into());
    }
    Ok(v.results)
}
fn print_report(marker: &str, report: &Value) -> Result<(), String> {
    println!(
        "{}={}",
        marker,
        String::from_utf8(crate::training::js_json(report, false)?).map_err(|e| e.to_string())?
    );
    Ok(())
}
pub fn rank(args: &[String]) -> Result<(), String> {
    if args.len() < 5 || (args.len() - 1) % 4 != 0 {
        return Err("Usage: final-rank-holdout VALIDATION.json NAME FINALS.json MIN_ELO MAX_ELO [more bands]".into());
    }
    let matches = load(&args[0])?;
    let mut rows = Vec::new();
    for spec in args[1..].chunks_exact(4) {
        let humans = human_finals(
            &spec[1],
            spec[2].parse().map_err(|_| "Invalid minimum Elo")?,
            spec[3].parse().map_err(|_| "Invalid maximum Elo")?,
        )?;
        if humans.is_empty() {
            return Err(format!("No human finals in {}", spec[0]));
        }
        let mut totals: Vec<(&str, bool, [u64; 6])> = vec![];
        for (game, m) in matches.iter().enumerate() {
            for (seat, player) in m.final_boards.iter().enumerate() {
                let top = player.place <= 4;
                let index = totals
                    .iter()
                    .position(|(p, b, _)| *p == player.policy && *b == top)
                    .unwrap_or_else(|| {
                        totals.push((&player.policy, top, [0; 6]));
                        totals.len() - 1
                    });
                let row = &mut totals[index].2;
                row[4] += 1;
                row[5] += player.stage as u64;
                for (h, (side, place)) in humans.iter().enumerate() {
                    if (*place <= 4) != top {
                        continue;
                    }
                    let seed = m.seed as i32 ^ (game * 37 + seat * 523 + h * 401) as i32;
                    for red in [false, true] {
                        let t = fight(
                            &player.side,
                            side,
                            player.stage,
                            seed,
                            red,
                            m.final_rule.as_deref().and_then(SpecialGameRule::parse),
                        );
                        row[match t {
                            Some(t) if t.win => 0,
                            Some(t) if t.draw => 1,
                            Some(_) => 2,
                            None => 3,
                        }] += 1;
                    }
                }
            }
        }
        let metrics=totals.iter().map(|(p,top,r)|{let bouts=r[0]+r[1]+r[2];json!({"policy":p,"bracket":if *top{"top four"}else{"bottom four"},"wins":r[0],"draws":r[1],"losses":r[2],"errors":r[3],"boards":r[4],"bouts":bouts,"averageFinalStage":r[5] as f64/r[4] as f64,"score":(bouts>0).then(||(r[0] as f64+0.5*r[1] as f64)/bouts as f64)} )}).collect::<Vec<_>>();
        rows.push(json!({"band":spec[0],"humanFinals":humans.len(),"metrics":metrics}));
    }
    print_report(
        "PAC_FINAL_RANK",
        &json!({"method":"Each bot's last prepared board is matched with public human final lineups in the same placement bracket. Each bout runs at the bot's last stage in both orientations. Human final positions and stages are unavailable. Matchups using the same boards are correlated.","fullLobbies":matches.len(),"rows":rows}),
    )
}
fn bracket(place: usize) -> usize {
    if place <= 2 {
        0
    } else if place <= 4 {
        1
    } else {
        2
    }
}
const LABELS: [&str; 3] = ["1–2", "3–4", "5–8"];
struct Row {
    group: usize,
    anchor: usize,
    policy: usize,
    bracket: usize,
    points: f64,
    bouts: u32,
}
fn confidence(mut v: Vec<f64>, pairs: usize) -> Option<[f64; 2]> {
    if pairs < 4 || v.len() < 1000 {
        return None;
    }
    v.sort_unstable_by(f64::total_cmp);
    Some([
        v[(v.len() as f64 * 0.025) as usize],
        v[(v.len() as f64 * 0.975) as usize],
    ])
}
fn weighted(rows: &[&Row], winners: bool, sw: &[u32], aw: &[u32]) -> Option<f64> {
    let mut pts = [0.; 3];
    let mut bouts = [0.; 3];
    for &r in rows {
        let k = if winners { 0 } else { r.bracket };
        let w = (sw[r.group] * aw[r.anchor]) as f64;
        pts[k] += r.points * w;
        bouts[k] += r.bouts as f64 * w;
    }
    let weights: &[f64] = if winners { &[1.] } else { &[0.25, 0.25, 0.5] };
    let mut s = 0.;
    for (k, &w) in weights.iter().enumerate() {
        if bouts[k] == 0. {
            return None;
        }
        s += w * pts[k] / bouts[k];
    }
    Some(s)
}
fn summarize(
    policy: usize,
    name: &str,
    groups: &[(i64, Vec<Match>)],
    anchors: &[(Side, usize)],
    rows: &[Row],
    winners: bool,
) -> (Value, Vec<Option<f64>>) {
    let rows = rows
        .iter()
        .filter(|r| r.policy == policy)
        .collect::<Vec<_>>();
    let mut board_counts = [0usize; 3];
    for (_, ms) in groups {
        for m in ms {
            for p in &m.final_boards {
                if p.policy == name {
                    board_counts[bracket(p.place)] += 1;
                }
            }
        }
    }
    let score = weighted(
        &rows,
        winners,
        &vec![1; groups.len()],
        &vec![1; anchors.len()],
    );
    let mut anchor_ids = vec![Vec::new(); if winners { 1 } else { 3 }];
    for (i, (_, place)) in anchors.iter().enumerate() {
        anchor_ids[if winners { 0 } else { bracket(*place) }].push(i);
    }
    let mut rng = Rng::new(541911);
    let mut values = Vec::with_capacity(3000);
    for _ in 0..3000 {
        let mut seeds = vec![0; groups.len()];
        let mut counts = vec![0; anchors.len()];
        for _ in 0..groups.len() {
            seeds[(rng.next() * groups.len() as f64) as usize] += 1
        }
        for ids in &anchor_ids {
            for _ in ids {
                counts[ids[(rng.next() * ids.len() as f64) as usize]] += 1
            }
        }
        values.push(weighted(&rows, winners, &seeds, &counts));
    }
    let mut bouts = 0;
    let brackets=(0..3).map(|b|{let gr:Vec<_>=rows.iter().copied().filter(|r|r.bracket==b).collect();let n=gr.iter().map(|r|r.bouts).sum::<u32>();bouts+=n;let anchors=if winners{gr.iter().map(|r|r.anchor).collect::<HashSet<_>>().len()}else{anchor_ids[b].len()};
 json!({"label":LABELS[b],"boards":board_counts[b],"anchors":anchors,"bouts":n,"score":(n>0).then(||gr.iter().map(|r|r.points).sum::<f64>()/n as f64)})}).collect::<Vec<_>>();
    (
        json!({"id":name,"score":score,"interval95":confidence(values.iter().flatten().copied().collect(),groups.len()),"boards":board_counts.iter().sum::<usize>(),"bouts":bouts,"brackets":brackets}),
        values,
    )
}
pub fn sidecar(args: &[String]) -> Result<(), String> {
    let option = |key: &str| {
        args.iter()
            .find_map(|v| v.strip_prefix(&format!("--{key}=")))
    };
    let num = |key: &str, default: u64| {
        option(key).map_or(Ok(default), |v| {
            v.parse().map_err(|_| format!("Invalid {key}"))
        })
    };
    let files = args
        .iter()
        .filter(|s| !s.starts_with("--"))
        .collect::<Vec<_>>();
    let winners = args.iter().any(|s| s == "--winners-only");
    let workers = num("workers", 12)? as usize;
    let per = num("winners-per-board", 16)? as usize;
    let safe = 9007199254740991;
    let min = num("min-elo", 1451)?;
    let max = num("max-elo", safe)?;
    if files.len() < 2
        || !(1..=24).contains(&workers)
        || !(1..=256).contains(&per)
        || min > max
        || max > safe
    {
        return Err("Invalid final-board-sidecar arguments".into());
    }
    let mut anchors = human_finals(files[0], min as f64, max as f64)?;
    let mut seen = HashSet::new();
    anchors.retain(|(side, _)| {
        let mut keys = side
            .units
            .iter()
            .map(|u| {
                let mut i = u.items.clone();
                i.sort();
                (u.name.clone(), i)
            })
            .collect::<Vec<_>>();
        keys.sort();
        seen.insert(keys)
    });
    if winners && (anchors.len() != 256 || anchors.iter().any(|(_, p)| *p != 1) || 256 % per != 0) {
        return Err("Winner evaluation requires 256 distinct first-place records and an even assignment of opponents.".into());
    }
    if !winners && (0..3).any(|i| !anchors.iter().any(|(_, p)| bracket(*p) == i)) {
        return Err("The recorded anchor set must cover all finish brackets.".into());
    }
    let mut hash = Sha256::new();
    hash.update(std::fs::read(files[0]).map_err(|e| e.to_string())?);
    if min != 1451 || max != safe {
        hash.update(format!("[{min},{max}]"))
    }
    let mut groups: Vec<(i64, Vec<Match>)> = vec![];
    let mut index = HashMap::new();
    for file in &files[1..] {
        let matches = load(file)?;
        if matches.is_empty() {
            return Err(format!("Missing full-game validation results in {file}"));
        }
        for m in matches {
            let places = m
                .final_boards
                .iter()
                .map(|p| p.place)
                .collect::<HashSet<_>>();
            if m.seed.unsigned_abs() > safe
                || places.len() != 8
                || places.iter().any(|p| !(1..=8).contains(p))
                || ["challenger", "incumbent"]
                    .iter()
                    .any(|n| m.final_boards.iter().filter(|p| &p.policy == n).count() != 4)
            {
                return Err(format!(
                    "A complete four-versus-four final board capture is missing in {file}"
                ));
            }
            let id = *index.entry(m.seed).or_insert_with(|| {
                groups.push((m.seed, vec![]));
                groups.len() - 1
            });
            groups[id].1.push(m);
        }
    }
    if groups.iter().any(|(_, ms)| ms.len() != 2) {
        return Err("Each seed must have two mirrored full matches.".into());
    }
    if winners {
        if groups.len() * 8 * per % 256 != 0 {
            return Err("Use enough seed pairs to balance every recorded winner.".into());
        }
        let mut rng = Rng::new(70621);
        for i in (1..anchors.len()).rev() {
            let j = (rng.next() * (i + 1) as f64) as usize;
            anchors.swap(i, j);
        }
    }
    let jobs = groups.len() * 2;
    let workers = workers.min(jobs);
    let rows = std::thread::scope(|scope| {
        let mut threads = vec![];
        for w in 0..workers {
            let groups = &groups;
            let anchors = &anchors;
            threads.push(scope.spawn(move||{
 let mut rows=vec![];for job in (w..jobs).step_by(workers){let(group,mirror)=(job/2,job%2);let m=&groups[group].1[mirror];for (seat,p) in m.final_boards.iter().enumerate(){let b=bracket(p.place);let targets=if winners{(0..per).map(|n|((group*8+seat)*per+n)%anchors.len()).collect()}else{anchors.iter().enumerate().filter_map(|(i,(_,place))|(bracket(*place)==b).then_some(i)).collect::<Vec<_>>()};
 for i in targets{let mut points=0.;let reps=if winners{1}else{2};for rep in 0..reps{let seed=m.seed as i32^(mirror*65537+seat*523+i*401+rep*8803)as i32;for red in [false,true]{let t=fight(&p.side,&anchors[i].0,28,seed,red,None).ok_or_else(||format!("Final-board combat failed for match {}, mirror {mirror}, seat {seat}, anchor {i}, battle seed {seed}, red={red}",m.seed))?;points+=if t.win{1.}else if t.draw&&!winners{0.5}else{0.};}}
 rows.push(Row{group,anchor:i,policy:usize::from(p.policy=="incumbent"),bracket:b,points,bouts:2*reps as u32});}}}Ok::<_,String>(rows)}));
        }
        let mut rows = vec![];
        for t in threads {
            rows.extend(t.join().map_err(|_| "Final-board worker exited")??)
        }
        Ok::<_, String>(rows)
    })?;
    if winners {
        for p in 0..2 {
            let mut coverage = vec![0; 256];
            for r in rows.iter().filter(|r| r.policy == p) {
                coverage[r.anchor] += r.bouts
            }
            if coverage[0] == 0 || coverage.iter().any(|n| *n != coverage[0]) {
                return Err("Each policy must face all 256 recorded winners equally often.".into());
            }
        }
    }
    let (a, av) = summarize(0, "challenger", &groups, &anchors, &rows, winners);
    let (b, bv) = summarize(1, "incumbent", &groups, &anchors, &rows, winners);
    let gain = a["score"]
        .as_f64()
        .zip(b["score"].as_f64())
        .map(|(a, b)| a - b);
    let ci = confidence(
        av.into_iter()
            .zip(bv)
            .filter_map(|(a, b)| a.zip(b).map(|(a, b)| a - b))
            .collect(),
        groups.len(),
    );
    let elos = anchors.iter().filter_map(|(s, _)| s.elo);
    let mut report = json!({"version":1,"anchorSet":format!("{:x}",hash.finalize()),"anchorCount":anchors.len(),"fullLobbies":jobs,"stage":28,"seedPairs":groups.len(),"anchorElo":[elos.clone().fold(f64::INFINITY,f64::min),elos.fold(f64::NEG_INFINITY,f64::max)]});
    if winners {
        report["winnersOnly"] = json!(true);
        report["opponentsPerBoard"] = json!(per)
    }
    report["methodology"] = json!(if winners {
        "Every captured bot final faces an equally assigned subset of 256 recorded ladder winners in both orientations under standard stage-28 rules. Each policy faces every winner equally often. Scores count outright wins. Human positions are reconstructed."
    } else {
        "Final lineups from mirrored native matches face recorded ladder finals in the same finish bracket. The 1–2, 3–4 and 5–8 brackets weigh 25%, 25% and 50%. Both colors and two seeds are played under standard stage-28 rules. Human positions are reconstructed. Intervals resample mirrored lobbies and recorded boards. This measures final-board combat."
    });
    report["policies"] = json!([a, b]);
    report["challengerGain"] = json!({"score":gain,"interval95":ci});
    if let Some(path) = option("output") {
        let temp = format!("{path}.{}.tmp", std::process::id());
        write_checkpoint(Path::new(&temp), &report)?;
        std::fs::rename(temp, path).map_err(|e| e.to_string())?
    }
    print_report("PAC_HIGH_ELO_FINALS", &report)
}
