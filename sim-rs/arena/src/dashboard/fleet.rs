use pac_fleet::{live::timestamp, process::Result};
use serde_json::{Value, json};
use std::{fs, io::ErrorKind, path::Path};

pub fn snapshot(root: &Path) -> Result<Value> {
    let now = timestamp();
    let directory = root.join(".full-build/fleet-live");
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Ok(json!({"updated":now,"jobs":archived_evaluation(root, now)}));
        }
        Err(e) => return Err(e.to_string()),
    };
    let mut jobs = vec![];
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().extension().is_none_or(|e| e != "json") {
            continue;
        }
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .map_err(|e| e.to_string())?
            .elapsed()
            .unwrap_or_default();
        if age.as_secs() > 86400 {
            continue;
        }
        let mut job: Value =
            serde_json::from_slice(&fs::read(entry.path()).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if job["state"] == "Running"
            && now.saturating_sub(job["updated"].as_u64().unwrap_or(0)) > 10
        {
            job["state"] = "Heartbeat lost".into();
            job["workers"] = Value::Null;
            job["rate"] = Value::Null;
            job["eta"] = Value::Null;
        }
        jobs.push(job);
    }
    if !jobs.iter().any(|j| j["kind"] == "Evaluation") {
        jobs.extend(archived_evaluation(root, now));
    }
    jobs.sort_by_key(|j| {
        (
            j["state"] != "Running",
            std::cmp::Reverse(j["updated"].as_u64()),
        )
    });
    Ok(json!({"updated":now,"jobs":jobs}))
}

// Older arena controllers printed their final paired-game report to the campaign log.
fn archived_evaluation(root: &Path, now: u64) -> Vec<Value> {
    use std::time::UNIX_EPOCH;
    let dir = std::env::var_os("PAC_EXPERIMENT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join(".full-build/experiments"));
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut candidates = vec![];
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name
            .to_str()
            .and_then(|s| s.strip_prefix("arena-"))
            .and_then(|s| s.strip_suffix(".log"))
        else {
            continue;
        };
        let Ok(meta) = entry.metadata() else { continue };
        if meta.len() == 0 || meta.len() > 1024 * 1024 {
            continue;
        }
        let Some(stamp) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        else {
            continue;
        };
        if now.saturating_sub(stamp.as_secs()) <= 86400 {
            candidates.push((stamp.as_secs(), name.to_owned(), entry.path()));
        }
    }
    candidates.sort_by_key(|r| std::cmp::Reverse(r.0));
    for (updated, name, path) in candidates {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let Some(row) = text
            .lines()
            .rev()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| v["experiment"] == name)
        else {
            continue;
        };
        let (Some(arms), Some(seconds)) = (row["arms"].as_object(), row["seconds"].as_f64()) else {
            continue;
        };
        let Some(pairs) = arms.values().map(|v| v["n"].as_u64()).sum::<Option<u64>>() else {
            continue;
        };
        if pairs > 0 && seconds > 0. {
            return vec![
                json!({"kind":"Evaluation","name":name,"state":"Complete","archived":true,"updated":updated,"games":pairs*2,"target":pairs*2,"seconds":seconds,"workers":0,"eta":0}),
            ];
        }
    }
    vec![]
}
