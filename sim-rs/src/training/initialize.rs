//! Port of self-play.ts:initializeNetwork. Existing checkpoints can add new heads without changing old predictions.
use super::*;
use std::collections::HashSet;
const MODES: [&str; 12] = [
    "critic",
    "actor",
    "entities",
    "action-effects",
    "preparation-history",
    "factorized-actions",
    "kind-options",
    "move-intents",
    "late-board-effects",
    "preparation-revisit",
    "stage20-town-economy",
    "early-market",
];
fn grow(v: &mut Value, size: usize) -> Result<(), String> {
    let rows = v.as_array_mut().ok_or("invalid matrix")?;
    for r in rows {
        let r = r.as_array_mut().ok_or("invalid parameter row")?;
        if r.len() < size {
            r.resize(size, json!(0));
        }
    }
    Ok(())
}
pub fn initialize_cli(args: &[String]) -> Result<Value, String> {
    let mut modes = HashSet::new();
    let mut base = None;
    let mut dir = None;
    for arg in args {
        if let Some(path) = arg.strip_prefix("--output=") {
            dir = Some(path);
            continue;
        }
        let (mode, path) = arg
            .strip_prefix("--initialize-")
            .and_then(|s| s.split_once('='))
            .ok_or("invalid initialization argument")?;
        if !MODES.contains(&mode) || path.is_empty() || base.is_some_and(|p| p != path) {
            return Err("initializers require a common input checkpoint".into());
        }
        base = Some(path);
        modes.insert(mode);
    }
    let mut doc = Learner::load(Path::new(base.ok_or("missing checkpoint")?))?.document;
    let dir = Path::new(dir.ok_or("missing output folder")?);
    for mode in MODES {
        if !modes.contains(mode) {
            continue;
        }
        match mode {
            "critic" => doc["critic"].as_array_mut().unwrap().resize(54, json!(0)),
            "actor" => grow(&mut doc["encoder"], 30)?,
            "entities" => {
                grow(&mut doc["actor"], 122)?;
                grow(&mut doc["steering"], 122)?
            }
            "action-effects" => doc["actionEffects"] = json!(true),
            "preparation-history" => {
                doc["preparationHistory"] = json!(true);
                grow(&mut doc["encoder"], 38)?
            }
            "factorized-actions" => doc["factorizedActions"] = json!(true),
            "kind-options" => {
                doc["factorizedActions"] = json!(true);
                if doc.get("kindOptions").is_none() {
                    doc["kindOptions"] = json!(vec![vec![0; 49]; 16])
                }
            }
            _ => {
                let (key, rows, cols) = match mode {
                    "move-intents" => ("moveIntents", 6, 42),
                    "late-board-effects" => ("lateBoardEffects", 4, 12),
                    "preparation-revisit" => ("moveVisitReadout", 2, 11),
                    "stage20-town-economy" => ("stage20TownEconomy", 3, 10),
                    _ => ("earlyMarket", 0, 0),
                };
                if rows <= 3 && doc["factorizedActions"] != true {
                    return Err("this policy head requires factorized actions".into());
                }
                if doc.get(key).is_none() {
                    doc[key] = if cols == 0 {
                        json!({"buy":{"kind":[0,0,0,0,0,0,0,0,0],"target":[0,0,0,0,0,0,0,0,0,0,0,0]},"remove":{"kind":[0,0,0,0,0,0,0,0,0],"target":[0,0,0,0,0,0,0,0,0,0,0,0]}})
                    } else {
                        json!(vec![vec![0; cols]; rows])
                    };
                }
            }
        }
    }
    Learner::from_value(doc.clone())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    write_json_file(&dir.join("checkpoint.json"), &doc, false)?;
    Ok(json!({"checkpointHash":checkpoint_digest(&doc)?}))
}
