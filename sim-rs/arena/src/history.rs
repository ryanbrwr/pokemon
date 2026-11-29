//! Game and stage history in the Parquet format consumed by rl.store and DuckDB.
use arrow_json::reader::{ReaderBuilder, infer_json_schema_from_seekable};
use pac_fleet::process::{Result, write_atomic};
use parquet::{arrow::ArrowWriter, basic::Compression, file::properties::WriterProperties};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufReader, Cursor},
    path::{Path, PathBuf},
    sync::Arc,
};
pub const FIELDS: [&str; 8] = [
    "life",
    "level",
    "gold",
    "stars",
    "completedItems",
    "field",
    "bench",
    "n",
];
pub fn write_rows(root: &Path, table: &str, name: &str, rows: &[Value]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let output = std::env::var_os("PAC_RESULTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(".full-build/results"));
    let mut bytes = vec![];
    for row in rows {
        serde_json::to_writer(&mut bytes, row).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
    }
    let mut input = BufReader::new(Cursor::new(bytes));
    let (schema, _) =
        infer_json_schema_from_seekable(&mut input, None).map_err(|e| e.to_string())?;
    let schema = Arc::new(schema);
    let rows = ReaderBuilder::new(schema.clone())
        .build(input)
        .map_err(|e| e.to_string())?;
    let props = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .build();
    let mut data = Vec::new();
    let mut writer =
        ArrowWriter::try_new(&mut data, schema, Some(props)).map_err(|e| e.to_string())?;
    for batch in rows {
        writer
            .write(&batch.map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    writer.close().map_err(|e| e.to_string())?;
    write_atomic(&output.join(table).join(format!("{name}.parquet")), &data)
}
pub fn compact(game: &Value) -> Result<Value> {
    let mut boards = json!({});
    if let Some(stages) = game["preFightBoards"].as_object() {
        for (stage, rows) in stages {
            // Keep first-seen policy order and add each field in board order.
            let mut policies: Vec<(&str, [f64; FIELDS.len()])> = Vec::new();
            for row in rows.as_array().ok_or("invalid preFightBoards")? {
                let policy = row["policy"].as_str().ok_or("missing board policy")?;
                let totals = match policies.iter().position(|(name, _)| *name == policy) {
                    Some(index) => &mut policies[index].1,
                    None => {
                        policies.push((policy, [0.; FIELDS.len()]));
                        &mut policies.last_mut().unwrap().1
                    }
                };
                for (i, field) in FIELDS[..7].iter().enumerate() {
                    let n = row[*field]
                        .as_f64()
                        .ok_or_else(|| format!("no {field} on captured board"))?;
                    // serde_json represents non-finite totals as null, which resets
                    // the accumulator on the next board for that policy.
                    let previous = if totals[i].is_finite() { totals[i] } else { 0. };
                    totals[i] = previous + n;
                }
                totals[7] += 1.;
            }
            for (policy, totals) in policies {
                boards[stage][policy] = Value::Object(
                    FIELDS
                        .into_iter()
                        .zip(totals)
                        .map(|(field, sum)| (field.to_owned(), Value::from(sum)))
                        .collect(),
                );
            }
        }
    }
    let rounds = game["opponentRounds"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| json!([r["stage"], r["result"]]))
        .collect::<Vec<_>>();
    let replay = game["stageMatched"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["policy"] == "challenger")
        .map(|r| json!([r["stage"], r["wins"], r["fights"]]))
        .collect::<Vec<_>>();
    let mut game_row = json!({"seed":game["seed"],"order":game["order"]});
    game_row["boards"] = boards;
    game_row["rounds"] = Value::Array(rounds);
    if !replay.is_empty() {
        game_row["replay"] = Value::Array(replay);
    }
    let mut contexts = vec![];
    for row in game["stageMatched"].as_array().into_iter().flatten() {
        if let Some(values) = row["context"].as_object() {
            let mut context = json!({"policy":row["policy"],"stage":row["stage"]});
            context.as_object_mut().unwrap().extend(values.clone());
            contexts.push(context);
        }
    }
    if !contexts.is_empty() {
        game_row["context"] = Value::Array(contexts);
    }
    // Each seat's stage-10 state and finishing place, for fitting which trait to build (rl/trait_choice.py).
    let early = game["stageMatched"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["early"].is_object())
        .map(|r| {
            let mut row = json!({"policy":r["policy"],"seat":r["seat"],"place":r["place"]});
            row.as_object_mut().unwrap().extend(r["early"].as_object().unwrap().clone());
            row
        })
        .collect::<Vec<_>>();
    if !early.is_empty() {
        game_row["early"] = Value::Array(early);
    }
    Ok(game_row)
}
pub fn score(game: &Value) -> Result<(f64, Vec<u64>)> {
    let order = game["order"].as_array().ok_or("game lacks order")?;
    let mut places = vec![];
    let mut wins = 0usize;
    let rivals = order
        .iter()
        .filter(|s| s.as_str() == Some("incumbent"))
        .count();
    for (i, k) in order.iter().enumerate() {
        if k == "challenger" {
            places.push(i as u64 + 1);
            wins += order[i + 1..]
                .iter()
                .filter(|s| s.as_str() == Some("incumbent"))
                .count();
        }
    }
    Ok((wins as f64 / (places.len() * rivals).max(1) as f64, places))
}
pub fn pairs(games: &[Value]) -> Result<BTreeMap<u64, f64>> {
    let mut vals = BTreeMap::<u64, (f64, u64)>::new();
    for g in games {
        let key = g["seed"].as_u64().ok_or("game lacks seed")?;
        let e = vals.entry(key).or_default();
        e.0 += score(g)?.0;
        e.1 += 1;
    }
    Ok(vals
        .into_iter()
        .map(|(k, (v, n))| (k, v / n as f64))
        .collect())
}
pub fn record_games(root: &Path, experiment: &str, arm: &str, games: &[Value]) -> Result<[u64; 8]> {
    let mut counts = [0; 8];
    let mut rows = vec![];
    for (i, g) in games.iter().enumerate() {
        let (score, places) = score(g)?;
        for &n in &places {
            if n == 0 || n > 8 {
                return Err("invalid placement".into());
            }
            counts[n as usize - 1] += 1;
        }
        rows.push(json!({"experiment":experiment,"arm":arm,"seed":g["seed"],"game":i,"order":g["order"],"challenger_places":places,"mean_place":places.iter().sum::<u64>()as f64/places.len().max(1)as f64,"score":score}));
    }
    write_rows(root, "games", &format!("{experiment}--{arm}"), &rows)?;
    Ok(counts)
}
pub fn stages(experiment: &str, arm: &str, games: &[Value]) -> Result<Vec<Value>> {
    let mut cells = BTreeMap::<u64, Value>::new();
    for g in games {
        if let Some(boards) = g["boards"].as_object() {
            for (stage, policies) in boards {
                let value = cells
                    .entry(stage.parse().map_err(|_| "invalid stage")?)
                    .or_insert_with(|| json!({}));
                for (policy, cell) in policies.as_object().ok_or("invalid policies")? {
                    for (k, n) in cell.as_object().ok_or("invalid board cell")? {
                        value[policy][k] = (value[policy][k].as_f64().unwrap_or(0.)
                            + n.as_f64().ok_or("invalid board metric")?)
                        .into();
                    }
                }
            }
        }
        for b in g["rounds"].as_array().into_iter().flatten() {
            let cell = cells
                .entry(b[0].as_u64().ok_or("invalid round stage")?)
                .or_insert_with(|| json!({}));
            cell["rounds"] = (cell["rounds"].as_u64().unwrap_or(0) + 1).into();
            cell["wins"] = (cell["wins"].as_u64().unwrap_or(0) + (b[1] == "WIN") as u64).into();
        }
        for b in g["replay"].as_array().into_iter().flatten() {
            let cell = cells
                .entry(b[0].as_u64().ok_or("invalid replay stage")?)
                .or_insert_with(|| json!({}));
            for (i, k) in [(1, "replayWins"), (2, "replayFights")] {
                cell[k] = (cell[k].as_u64().unwrap_or(0)
                    + b[i].as_u64().ok_or("invalid replay count")?)
                .into();
            }
        }
    }
    let mut out = vec![];
    for (stage, c) in cells {
        let mut row = json!({"experiment":experiment,"arm":arm,"stage":stage});
        for (key, label) in [("challenger", "policy"), ("incumbent", "craft")] {
            let n = c[key]["n"].as_f64().unwrap_or(0.);
            if n != 0. {
                row[format!("{label}_seats")] = n.into();
                for field in FIELDS[..7].iter() {
                    row[format!("{label}_{field}")] =
                        (c[key][field].as_f64().unwrap_or(0.) / n).into();
                }
            }
        }
        let n = c["rounds"].as_u64().unwrap_or(0);
        if n > 0 {
            row["rounds"] = n.into();
            row["round_win_rate"] = (c["wins"].as_u64().unwrap_or(0) as f64 / n as f64).into();
        }
        let n = c["replayFights"].as_u64().unwrap_or(0);
        if n > 0 {
            row["replay_win_rate"] =
                (c["replayWins"].as_u64().unwrap_or(0) as f64 / n as f64).into();
        }
        out.push(row);
    }
    Ok(out)
}
pub fn read_rows(path: &Path) -> Result<Vec<Value>> {
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
pub fn parquet_rows(path: &Path) -> Result<Vec<Value>> {
    use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = ParquetRecordBatchReaderBuilder::try_new(file)
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    let mut serializer = arrow_json::ArrayWriter::new(Vec::new());
    for row in reader {
        serializer
            .write(&row.map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    serializer.finish().map_err(|e| e.to_string())?;
    serde_json::from_slice(&serializer.into_inner()).map_err(|e| e.to_string())
}
