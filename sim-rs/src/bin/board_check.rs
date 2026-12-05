//! Checks that scraped boards load in this build: every unit and item name parses, every board with
//! 5-10 units becomes a `Side`, and every loaded board fights (board i vs board i+1) without a panic.
//! Reports unknown names, fight errors and the unported features the fights touched.
//!
//! Usage: board_check <boards.json[.gz]> [--version=v7-beta] [--threads=N] [--stage=25]
use flate2::read::GzDecoder;
use pac_sim::enums::{Item, Pkm};
use pac_sim::trace::{FightCase, run_case};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Read;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.iter().find(|a| !a.starts_with("--")).expect("usage: board_check <boards.json[.gz]> [--version=V]");
    let opt = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("--{k}=")).map(str::to_string));
    let version = opt("version");
    let threads: usize = opt("threads").map_or(4, |v| v.parse().unwrap());
    let stage: f64 = opt("stage").map_or(25.0, |v| v.parse().unwrap());

    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let text = if path.ends_with(".gz") {
        let mut s = String::new();
        GzDecoder::new(&raw[..]).read_to_string(&mut s).unwrap();
        s
    } else {
        String::from_utf8(raw).unwrap()
    };
    let rows: Vec<Value> = serde_json::from_str(&text).unwrap();
    let rows: Vec<Value> = rows
        .into_iter()
        .filter(|r| version.as_deref().is_none_or(|v| r["version"].as_str() == Some(v)))
        .collect();

    let mut unknown_units: BTreeMap<String, usize> = BTreeMap::new();
    let mut unknown_items: BTreeMap<String, usize> = BTreeMap::new();
    let mut parsed = Vec::new();
    let mut bad_rows = 0;
    for row in &rows {
        let mut ok = true;
        for u in row["units"].as_array().into_iter().flatten() {
            let name = u["name"].as_str().unwrap_or("");
            if Pkm::parse(name).is_none() {
                *unknown_units.entry(name.to_string()).or_default() += 1;
                ok = false;
            }
            for it in u["items"].as_array().into_iter().flatten() {
                let it = it.as_str().unwrap_or("");
                if Item::parse(it).is_none() {
                    *unknown_items.entry(it.to_string()).or_default() += 1;
                    ok = false;
                }
            }
        }
        if ok {
            parsed.push(row.clone());
        } else {
            bad_rows += 1;
        }
    }
    let tmp = std::env::temp_dir().join(format!("board_check_{}.json", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(&parsed).unwrap()).unwrap();
    let sides = pac_sim::worker::batch_env::load_elite_boards(&tmp, 0).unwrap_or_default();
    let _ = std::fs::remove_file(&tmp);
    let sized = parsed.iter().filter(|r| r["units"].as_array().is_some_and(|u| (5..=10).contains(&u.len()))).count();

    let cases: Vec<FightCase> = (0..sides.len())
        .map(|i| FightCase {
            id: format!("board-{i}"),
            stage,
            seed: 1000.0 + i as f64,
            blue: sides[i].clone(),
            red: sides[(i + 1) % sides.len()].clone(),
            pve: None,
            ghost: None,
            rule: None,
            tick_ms: None,
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<Option<Vec<String>>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(fc) = cases.get(i) else { break };
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_case(fc)));
                        out.push((i, r.ok().map(|t| t.unsupported.into_iter().map(|(f, _)| f).collect::<Vec<_>>())));
                    }
                    out
                })
            })
            .collect();
        let mut all: Vec<(usize, Option<Vec<String>>)> = workers.into_iter().flat_map(|w| w.join().unwrap()).collect();
        all.sort_by_key(|x| x.0);
        all.into_iter().map(|x| x.1).collect()
    });
    let mut errors = 0;
    let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
    let mut clean = 0;
    for r in &results {
        match r {
            None => errors += 1,
            Some(u) => {
                if u.is_empty() {
                    clean += 1;
                }
                for f in u {
                    *unsupported.entry(f.clone()).or_default() += 1;
                }
            }
        }
    }
    let mut top: Vec<_> = unsupported.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1));
    let report = serde_json::json!({
        "rows": rows.len(),
        "rows_with_unknown_names": bad_rows,
        "unknown_units": unknown_units,
        "unknown_items": unknown_items,
        "rows_5_to_10_units": sized,
        "boards_loaded": sides.len(),
        "fights": results.len(),
        "fight_errors": errors,
        "fights_fully_supported": clean,
        "unsupported_top": top.into_iter().take(40).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
