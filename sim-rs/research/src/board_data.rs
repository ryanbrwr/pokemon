//! Board edit corpus and feature encoding from board-model.py.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::File,
    io::{BufRead, BufReader},
};
pub const SLOTS: usize = 12;
pub const ITEMS: usize = 4;
pub struct Row {
    pub stage: u32,
    pub parent: usize,
    pub kind: u8,
    pub seed: i64,
    pub halves: [f32; 2],
    pub label: f32,
    pub name: [u32; 12],
    pub star: [u32; 12],
    pub place: [u32; 12],
    pub held: [u32; 48],
    pub traits: Vec<f32>,
    pub edits: Vec<(usize, f64)>,
}
pub struct Data {
    pub rows: Vec<Row>,
    pub names: BTreeMap<String, usize>,
    pub items: BTreeMap<String, usize>,
    pub types: Vec<String>,
    pub table: Vec<Vec<f32>>,
}
struct Unit {
    traits: Vec<usize>,
    family: String,
    stats: Vec<f32>,
}
fn catalog() -> Result<(BTreeMap<String, Unit>, Vec<String>)> {
    let mut reader = csv::Reader::from_path("pokemons-data.csv")?;
    let mut types = BTreeSet::new();
    let mut raw = BTreeMap::new();
    for r in reader.deserialize::<BTreeMap<String, String>>() {
        let r = r?;
        let traits = (1..=4)
            .filter_map(|i| {
                r.get(&format!("Type {i}"))
                    .filter(|s| !s.is_empty())
                    .cloned()
            })
            .collect::<Vec<_>>();
        types.extend(traits.iter().cloned());
        let stats = [
            "HP",
            "Attack",
            "Speed",
            "Defense",
            "Special Defense",
            "Attack Range",
            "Max PP",
        ]
        .map(|k| r[k].parse::<f64>().unwrap_or(0.).ln_1p() as f32);
        raw.insert(r["Name"].clone(), (traits, r["Family"].clone(), stats));
    }
    let types: Vec<_> = types.into_iter().collect();
    let data = raw
        .into_iter()
        .map(|(k, (t, f, s))| {
            (
                k,
                Unit {
                    traits: t.iter().map(|v| types.binary_search(v).unwrap()).collect(),
                    family: f,
                    stats: s.to_vec(),
                },
            )
        })
        .collect();
    Ok((data, types))
}
fn board_after(base: &[Value], edits: &[Value]) -> Result<Vec<Value>> {
    let mut b = base.to_vec();
    for e in edits {
        let e = e
            .as_array()
            .filter(|e| e.len() >= 3)
            .context("invalid board edit")?;
        let idx = e[1].as_u64().context("invalid edit slot")? as usize;
        let u = b
            .get_mut(idx)
            .and_then(Value::as_array_mut)
            .context("missing board slot")?;
        if e[0] == "i" {
            u.push(e[2].clone())
        } else if e[0] == "s" {
            *u = e[2..].to_vec()
        } else {
            ensure!(e.len() >= 6 && u.len() >= 4, "invalid substitution");
            u[..4].clone_from_slice(&e[2..6]);
        }
    }
    Ok(b)
}
impl Data {
    pub fn load() -> Result<Self> {
        let (units, types) = catalog()?;
        let names: BTreeMap<_, _> = units
            .keys()
            .enumerate()
            .map(|(i, s)| (s.clone(), i + 1))
            .collect();
        let mut items = BTreeMap::new();
        let mut table = vec![vec![0.; 7 + types.len()]; names.len() + 1];
        for (k, u) in &units {
            let r = &mut table[names[k]];
            r[..7].copy_from_slice(&u.stats);
            for &t in &u.traits {
                r[7 + t] = 1.;
            }
        }
        for j in 0..7 {
            let mean = table[1..].iter().map(|r| r[j] as f64).sum::<f64>() / names.len() as f64;
            let sd = (table[1..]
                .iter()
                .map(|r| (r[j] as f64 - mean).powi(2))
                .sum::<f64>()
                / names.len() as f64)
                .sqrt();
            for r in &mut table[1..] {
                r[j] = ((r[j] as f64 - mean) / (sd + 1e-6)) as f32
            }
        }
        let mut rows = vec![];
        for line in BufReader::new(flate2::read::MultiGzDecoder::new(File::open(
            "context.jsonl.gz",
        )?))
        .lines()
        {
            let r: Value = serde_json::from_str(&line?)?;
            let base = r["board"].as_array().context("invalid board")?;
            if base.len() > SLOTS
                || base
                    .iter()
                    .any(|u| u[0].as_str().is_none_or(|n| !names.contains_key(n)))
            {
                continue;
            }
            let parent = rows.len();
            let mut add =
                |board: Vec<Value>, change: &Value, kind: u8, edits: &[Value]| -> Result<()> {
                    let half = [
                        change[0].as_f64().context("missing first outcome")?,
                        change[1].as_f64().context("missing second outcome")?,
                    ];
                    let mut row = Row {
                        stage: r["stage"].as_u64().context("missing stage")?.min(39) as u32,
                        parent,
                        kind,
                        seed: r["seed"].as_i64().context("missing seed")?,
                        halves: half.map(|v| v as f32),
                        label: ((half[0] + half[1]) / 2.) as f32,
                        name: [0; 12],
                        star: [0; 12],
                        place: [0; 12],
                        held: [0; 48],
                        traits: vec![0.; types.len()],
                        edits: vec![],
                    };
                    let mut counted = HashSet::new();
                    for (i, u) in board.iter().enumerate() {
                        let name = u[0].as_str().context("invalid piece")?;
                        row.name[i] = names[name] as u32;
                        row.star[i] = u[1].as_u64().context("invalid stars")?.min(4) as u32;
                        let pos = 1
                            + u[2].as_i64().context("invalid x")?
                            + 8 * (u[3].as_i64().context("invalid y")? - 1);
                        ensure!((0..=32).contains(&pos), "invalid board coordinate");
                        row.place[i] = pos as u32;
                        for (j, v) in u
                            .as_array()
                            .context("invalid piece")?
                            .iter()
                            .skip(4)
                            .take(ITEMS)
                            .enumerate()
                        {
                            let next = items.len() + 1;
                            row.held[i * ITEMS + j] = *items
                                .entry(v.as_str().context("invalid item")?.to_owned())
                                .or_insert(next)
                                as u32;
                        }
                        for &t in &units[name].traits {
                            if counted.insert((t, &units[name].family)) {
                                row.traits[t] += 1.
                            }
                        }
                    }
                    let mut entries = BTreeMap::<usize, f64>::new();
                    for edit in edits {
                        let key = edit[2].as_str().context("invalid edited entity")?;
                        if edit[0] == "i" {
                            let next = items.len() + 1;
                            let idx = *items.entry(key.into()).or_insert(next);
                            *entries.entry(names.len() + 1 + idx).or_default() += 1.;
                        } else {
                            let outgoing = base[edit[1].as_u64().unwrap() as usize][0]
                                .as_str()
                                .unwrap();
                            *entries.entry(names[key]).or_default() += 1.;
                            *entries.entry(names[outgoing]).or_default() -= 1.;
                        }
                    }
                    row.edits = entries.into_iter().collect();
                    rows.push(row);
                    Ok(())
                };
            add(base.clone(), &r["base"], 0, &[])?;
            for line in r["rows"].as_array().context("missing candidate edits")? {
                let edits = line[0].as_array().context("invalid edit group")?;
                if edits
                    .iter()
                    .any(|e| e[0] != "i" && e[2].as_str().is_none_or(|n| !names.contains_key(n)))
                {
                    continue;
                }
                if edits.len() == 1 {
                    add(
                        board_after(base, edits)?,
                        &line[1],
                        if edits[0][0] == "s" { 4 } else { 1 },
                        edits,
                    )?
                } else {
                    ensure!(edits.len() >= 2, "empty edit group");
                    for (part, delta, kind) in
                        [(&edits[..1], 1, 2), (&edits[1..], 2, 2), (&edits[..], 3, 3)]
                    {
                        add(board_after(base, part)?, &line[delta], kind, part)?
                    }
                }
            }
        }
        Ok(Self {
            rows,
            names,
            types,
            items,
            table,
        })
    }
}
pub fn export(args: &[String]) -> Result<()> {
    ensure!(args.len() == 2, "board-export requires INPUT OUTPUT");
    let src = std::path::Path::new(&args[0]);
    let m: Value = serde_json::from_reader(File::open(src)?)?;
    ensure!(
        m["arguments"]["no_attention"] == true,
        "simulator export requires the non-attention architecture"
    );
    let w = &m["weights"];
    let names: Vec<Vec<f64>> = serde_json::from_value(w["name.weight"].clone())?;
    let t: Vec<Vec<f64>> = serde_json::from_value(w["table"].clone())?;
    let sw: Vec<Vec<f64>> = serde_json::from_value(w["static.weight"].clone())?;
    let bias: Vec<f64> = serde_json::from_value(w["static.bias"].clone())?;
    ensure!(
        names.len() == t.len() && sw.len() == bias.len(),
        "bad static projection"
    );
    let mut units = names;
    for (i, r) in units.iter_mut().enumerate() {
        ensure!(r.len() == sw.len(), "bad name embedding");
        for (j, v) in r.iter_mut().enumerate() {
            ensure!(sw[j].len() == t[i].len(), "bad projection width");
            *v = if i == 0 {
                0.
            } else {
                *v + sw[j].iter().zip(&t[i]).map(|(a, b)| a * b).sum::<f64>() + bias[j]
            };
        }
    }
    let layer = |k: &str| json!([w[format!("{k}.weight")], w[format!("{k}.bias")]]);
    let layers = m["arguments"]["layers"]
        .as_u64()
        .context("missing layer count")?;
    let mut out = json!({"source":src.parent().and_then(|p|p.file_name()).map(|p|p.to_string_lossy()).unwrap_or_default(),"width":m["arguments"]["width"],"scale":m["scale"],"names":m["names"],"items":m["items"],"types":m["types"],"unit":units,"star":w["star.weight"],"place":w["place.weight"],"item":w["item.weight"],"stage":w["stage.weight"],"traits":layer("traits"),"body":(0..layers).map(|i|layer(&format!("body.{}",i*2))).collect::<Vec<_>>(),"head":[layer("head.0"),layer("head.2")]});
    fn round(v: &mut Value) {
        if let Some(a) = v.as_array_mut() {
            for x in a {
                round(x)
            }
        } else if let Some(x) = v.as_f64() {
            *v = json!(crate::common::round4(x))
        }
    }
    for k in [
        "unit", "star", "place", "item", "stage", "traits", "body", "head",
    ] {
        round(&mut out[k]);
    }
    crate::common::save(std::path::Path::new(&args[1]), &out)
}
