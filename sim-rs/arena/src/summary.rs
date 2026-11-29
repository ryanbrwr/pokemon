//! Per-arm research summaries from the registered Parquet results.
use crate::{experiment::interval, history, tracker::Run};
use pac_fleet::{
    boat::Config,
    process::{Result, write_atomic},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};
const PALETTE: [&str; 8] = [
    "#2a78d6", "#eb6834", "#1baf7a", "#eda100", "#e87ba4", "#008300", "#6250d6", "#e34948",
];
const METRICS: [(&str, &str); 6] = [
    ("gold", "Gold held"),
    ("level", "Level"),
    ("life", "Health"),
    ("stars", "Stars on the field"),
    ("completedItems", "Completed items"),
    ("win", "Round win rate against Craft"),
];
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn load(root: &Path, table: &str) -> Result<BTreeMap<String, Vec<Value>>> {
    let folder = root.join(table);
    let mut map = BTreeMap::new();
    if !folder.is_dir() {
        return Ok(map);
    }
    let mut files = fs::read_dir(folder)
        .map_err(|e| e.to_string())?
        .map(|f| f.map(|p| p.path()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>>>()?;
    files.sort();
    for f in files
        .into_iter()
        .filter(|f| f.extension().is_some_and(|e| e == "parquet"))
    {
        for row in history::parquet_rows(&f)? {
            let key = row["experiment"]
                .as_str()
                .ok_or("missing experiment")?
                .into();
            map.entry(key).or_insert_with(Vec::new).push(row);
        }
    }
    Ok(map)
}
fn table(games: &[Value]) -> Result<(Vec<Value>, Option<String>)> {
    let mut groups = BTreeMap::<String, BTreeMap<u64, (f64, f64, u64)>>::new();
    for g in games {
        let arm = g["arm"].as_str().ok_or("missing arm")?;
        let seed = g["seed"].as_u64().ok_or("missing seed")?;
        let a = groups
            .entry(arm.into())
            .or_default()
            .entry(seed)
            .or_default();
        a.0 += g["score"].as_f64().ok_or("missing score")?;
        a.1 += g["mean_place"].as_f64().ok_or("missing place")?;
        a.2 += 1;
    }
    let reference = ["craft", "anchor-unmasked", "A"]
        .iter()
        .find(|a| groups.contains_key(**a))
        .map(|a| (*a).to_owned());
    let base = reference.as_ref().map(|b| &groups[b]);
    let mut rows = vec![];
    for (arm, seeds) in &groups {
        let values = seeds.values().map(|a| a.0 / a.2 as f64).collect::<Vec<_>>();
        let ci = interval(&values, 5000, 0.95);
        let mut row = json!({"arm":arm,"games":seeds.values().map(|s|s.2).sum::<u64>(),"score":ci["mean"],"low":ci["low"],"high":ci["high"],"mean_place":seeds.values().map(|a|a.1/a.2 as f64).sum::<f64>()/seeds.len()as f64});
        if let Some(base) = base
            && reference.as_ref() != Some(arm)
            && base.keys().eq(seeds.keys())
        {
            let changes = seeds
                .values()
                .zip(base.values())
                .map(|(s, b)| s.0 / s.2 as f64 - b.0 / b.2 as f64)
                .collect::<Vec<_>>();
            let c = interval(&changes, 5000, 0.95);
            row["vs_reference"] = c["mean"].clone();
            row["vs_low"] = c["low"].clone();
            row["vs_high"] = c["high"].clone();
        }
        rows.push(row);
    }
    rows.sort_by(|l, r| {
        r["score"]
            .as_f64()
            .unwrap()
            .total_cmp(&l["score"].as_f64().unwrap())
    });
    Ok((rows, reference))
}
struct Chart {
    plot: Value,
    svg: String,
}
fn text(svg: &mut String, x: f64, y: f64, s: &str, size: u32, anchor: &str) {
    let _ = write!(
        svg,
        "<text x='{x:.1}' y='{y:.1}' font-size='{size}' text-anchor='{anchor}'>{}</text>",
        escape(s)
    );
}
fn line(svg: &mut String, x: f64, y: f64, a: f64, b: f64, color: &str, dash: bool) {
    let _ = write!(
        svg,
        "<line x1='{x:.1}' y1='{y:.1}' x2='{a:.1}' y2='{b:.1}' stroke='{color}' stroke-width='1.5' stroke-dasharray='{}'/>",
        if dash { "5,4" } else { "none" }
    );
}
fn dot(svg: &mut String, x: f64, y: f64, color: &str) {
    let _ = write!(
        svg,
        "<circle cx='{x:.1}' cy='{y:.1}' r='4.5' fill='{color}'/>"
    );
}
fn layout(title: &str, height: u32) -> (Value, String) {
    let layout = json!({"height":height,"title":{"text":title,"x":0,"xanchor":"left"},"paper_bgcolor":"#fcfcfb","plot_bgcolor":"#fcfcfb","font":{"family":"Inter, Helvetica, Arial, sans-serif","size":12,"color":"#52514e"},"margin":{"t":64,"l":8,"r":24,"b":8},"legend":{"orientation":"h","y":-0.14,"x":0}});
    let mut svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='1100' height='{height}'><rect width='100%' height='100%' fill='#fcfcfb'/><g fill='#232323' font-family='DejaVu Sans,Arial,Helvetica,sans-serif'>"
    );
    text(&mut svg, 36., 35., title, 18, "start");
    (layout, svg)
}
fn finish(data: Vec<Value>, layout: Value, mut svg: String) -> Chart {
    svg.push_str("</g></svg>");
    Chart {
        plot: json!({"data":data,"layout":layout}),
        svg,
    }
}
fn n(row: &Value, k: &str) -> f64 {
    row[k].as_f64().unwrap_or(0.)
}
fn labels(rows: &[Value], k: &str) -> Vec<Value> {
    rows.iter().rev().map(|r| r[k].clone()).collect()
}
fn leader(rows: &[Value], title: &str, k: &str) -> Chart {
    let height = (120 + 34 * rows.len() as u32).max(260);
    let (mut l, mut svg) = layout(title, height);
    let min = rows.iter().map(|r| n(r, "low")).fold(0.48, f64::min) - 0.03;
    let max = rows.iter().map(|r| n(r, "high")).fold(0.46, f64::max) + 0.09;
    let (min, max) = (min.max(0.), max.min(1.02));
    let x = |v| 230. + (v - min) / (max - min) * 770.;
    l["xaxis"] = json!({"range":[min,max],"tickformat":".0%","title":"Share of placement matchups won against Craft seats","gridcolor":"#e6e5e0","automargin":true});
    l["yaxis"] = json!({"automargin":true,"showgrid":false});
    l["shapes"] = json!([{"type":"line","xref":"x","yref":"paper","x0":0.5,"x1":0.5,"y0":0,"y1":1,"line":{"dash":"dash","color":"#8a8983"}}]);
    let data = json!({"type":"scatter","mode":"markers","x":labels(rows,"score"),"y":labels(rows,k),"showlegend":false,"marker":{"size":11,"color":PALETTE[0]},"error_x":{"type":"data","symmetric":false,"array":rows.iter().rev().map(|r|n(r,"high")-n(r,"score")).collect::<Vec<_>>(),"arrayminus":rows.iter().rev().map(|r|n(r,"score")-n(r,"low")).collect::<Vec<_>>()},"customdata":rows.iter().rev().map(|r|json!([r["low"],r["high"],r["games"]])).collect::<Vec<_>>(),"hovertemplate":"%{y}<br>%{x:.1%} (95% interval %{customdata[0]:.1%} to %{customdata[1]:.1%})<br>%{customdata[2]} games<extra></extra>"});
    line(
        &mut svg,
        x(0.5),
        61.,
        x(0.5),
        height as f64 - 53.,
        "#8a8983",
        true,
    );
    text(&mut svg, x(0.5), 53., "parity with Craft", 11, "middle");
    for i in 0..=5 {
        let t = min + (max - min) * i as f64 / 5.;
        let px = x(t);
        line(&mut svg, px, 65., px, height as f64 - 56., "#e6e5e0", false);
        text(
            &mut svg,
            px,
            height as f64 - 39.,
            &format!("{:.0}%", t * 100.),
            12,
            "middle",
        );
    }
    for (i, row) in rows.iter().enumerate() {
        let y = 75. + (i as f64 + 0.5) * (height as f64 - 142.) / rows.len() as f64;
        let (lo, hi, score) = (x(n(row, "low")), x(n(row, "high")), x(n(row, "score")));
        text(
            &mut svg,
            220.,
            y + 4.,
            row[k].as_str().unwrap_or(""),
            12,
            "end",
        );
        line(&mut svg, lo, y, hi, y, PALETTE[0], false);
        for p in [lo, hi] {
            line(&mut svg, p, y - 4., p, y + 4., PALETTE[0], false);
        }
        dot(&mut svg, score, y, PALETTE[0]);
        text(
            &mut svg,
            hi + 10.,
            y + 4.,
            &format!("{:.1}%", n(row, "score") * 100.),
            12,
            "start",
        );
    }
    text(
        &mut svg,
        610.,
        height as f64 - 12.,
        "Share of placement matchups won against Craft seats",
        13,
        "middle",
    );
    finish(
        vec![
            data,
            json!({"type":"scatter","mode":"text","x":labels(rows,"high"),"y":labels(rows,k),"text":rows.iter().rev().map(|r|format!("  {:.1}%",n(r,"score")*100.)).collect::<Vec<_>>(),"textposition":"middle right","showlegend":false,"hoverinfo":"skip"}),
        ],
        l,
        svg,
    )
}
fn dose(name: &str, rows: &[Value], reference: Option<&str>) -> Option<Chart> {
    let mut all = BTreeMap::<&str, Vec<(u64, &Value)>>::new();
    for r in rows {
        let arm = r["arm"].as_str()?;
        let split = arm.find(|c: char| c.is_ascii_digit());
        if let Some(split) = split
            && split > 0
            && arm[..split].chars().all(|c| c.is_ascii_lowercase())
            && let Ok(n) = arm[split..].parse()
        {
            all.entry(&arm[..split]).or_default().push((n, r));
        }
    }
    let (grant, mut points) = all.into_iter().max_by_key(|v| v.1.len())?;
    if points.len() < 3 {
        return None;
    }
    if let Some(r) = rows.iter().find(|r| r["arm"].as_str() == reference) {
        points.push((0, r));
    }
    points.sort_by_key(|p| p.0);
    let title = format!("{name}: what an extra {grant} per round is worth");
    let (mut l, mut svg) = layout(&title, 380);
    let xs = points.iter().map(|p| p.0).collect::<Vec<_>>();
    let ys = points.iter().map(|p| n(p.1, "score")).collect::<Vec<_>>();
    l["xaxis"] =
        json!({"title":format!("Extra {grant} granted to Craft each round"),"tickvals":xs});
    l["yaxis"] = json!({"title":"Placement score against Craft","tickformat":".0%"});
    l["shapes"] = json!([{"type":"line","xref":"paper","yref":"y","x0":0,"x1":1,"y0":0.5,"y1":0.5,"line":{"dash":"dash","color":"#8a8983"}}]);
    let ymin = (points.iter().map(|p| n(p.1, "low")).fold(0.5, f64::min) - 0.06).max(0.);
    let ymax = (points.iter().map(|p| n(p.1, "high")).fold(0.5, f64::max) + 0.06).min(1.);
    let y = |v| 315. - (v - ymin) / (ymax - ymin) * 238.;
    let x = |v: u64| 95. + v as f64 / (*xs.last().unwrap()).max(1) as f64 * 939.;
    line(&mut svg, 95., y(0.5), 1034., y(0.5), "#8a8983", true);
    text(
        &mut svg,
        1034.,
        y(0.5) + 17.,
        "parity with Craft",
        12,
        "end",
    );
    for (i, (level, row)) in points.iter().enumerate() {
        let a = x(*level);
        let b = y(n(row, "score"));
        if i > 0 {
            line(
                &mut svg,
                x(xs[i - 1]),
                y(ys[i - 1]),
                a,
                b,
                PALETTE[0],
                false,
            );
        }
        line(
            &mut svg,
            a,
            y(n(row, "low")),
            a,
            y(n(row, "high")),
            PALETTE[0],
            false,
        );
        dot(&mut svg, a, b, PALETTE[0]);
        text(
            &mut svg,
            a,
            b - 12.,
            &format!("{:.1}%", n(row, "score") * 100.),
            12,
            "middle",
        );
        text(&mut svg, a, 340., &level.to_string(), 12, "middle");
    }
    text(
        &mut svg,
        540.,
        368.,
        &format!("Extra {grant} granted each round"),
        13,
        "middle",
    );
    Some(finish(
        vec![
            json!({"type":"scatter","mode":"lines+markers+text","x":xs,"y":ys,"text":ys.iter().map(|v|format!("{:.1}%",v*100.)).collect::<Vec<_>>(),"textposition":"top left","line":{"color":PALETTE[0]},"error_y":{"type":"data","symmetric":false,"array":points.iter().map(|p|n(p.1,"high")-n(p.1,"score")).collect::<Vec<_>>(),"arrayminus":points.iter().map(|p|n(p.1,"score")-n(p.1,"low")).collect::<Vec<_>>()}}),
        ],
        l,
        svg,
    ))
}
fn stages(name: &str, table: &[Value], stages: &[Value]) -> Option<Chart> {
    if !stages.iter().any(|r| r.get("policy_gold").is_some()) {
        return None;
    }
    let mut arms = table
        .iter()
        .take(if table.len() > 8 { 7 } else { 8 })
        .filter_map(|r| r["arm"].as_str())
        .collect::<Vec<_>>();
    arms.sort();
    let (mut l, mut svg) = layout(
        &format!("{name}: how each arm's game unfolds, stage by stage"),
        640,
    );
    let mut traces = vec![];
    let mut captions = vec![];
    for (idx, (key, title)) in METRICS.iter().enumerate() {
        let row = idx / 3;
        let col = idx % 3;
        let suffix = if idx == 0 {
            String::new()
        } else {
            (idx + 1).to_string()
        };
        let coord = format!("x{suffix}");
        let ordinate = format!("y{suffix}");
        let x0 = 65. + col as f64 * 350.;
        let y0 = 80. + row as f64 * 250.;
        text(&mut svg, x0 + 138., y0, title, 14, "middle");
        l[format!("xaxis{suffix}")] = json!({"domain":[col as f64/3.+0.015,(col+1)as f64/3.-0.03],"anchor":ordinate,"title":if row==1{"Stage"}else{""}});
        l[format!("yaxis{suffix}")] =
            json!({"domain":[if row==0{0.58}else{0.0},if row==0{1.0}else{0.42}],"anchor":coord});
        captions.push(json!({"text":title,"xref":"paper","yref":"paper","x":(col as f64+0.5)/3.,"y":if row==0{1.08}else{0.48},"showarrow":false}));
        let mut series = vec![];
        for (i, arm) in arms.iter().enumerate() {
            let mut rows = stages
                .iter()
                .filter(|r| r["arm"] == **arm)
                .collect::<Vec<_>>();
            rows.sort_by_key(|r| r["stage"].as_u64());
            let highest = rows.iter().map(|r| n(r, "rounds")).fold(0., f64::max);
            let field = if *key == "win" {
                "round_win_rate".into()
            } else {
                format!("policy_{key}")
            };
            let vals = rows
                .iter()
                .filter(|r| *key != "win" || n(r, "rounds") >= highest * 0.1)
                .filter_map(|r| Some((r["stage"].as_f64()?, r[&field].as_f64()?)))
                .collect::<Vec<_>>();
            series.push(((*arm).to_owned(), PALETTE[i], vals, false));
        }
        if *key != "win" {
            let mut sums = BTreeMap::<u64, (f64, u64)>::new();
            for r in stages
                .iter()
                .filter(|r| arms.contains(&r["arm"].as_str().unwrap_or("")))
            {
                if let Some(v) = r[format!("craft_{key}")].as_f64() {
                    let e = sums.entry(r["stage"].as_u64()?).or_default();
                    e.0 += v;
                    e.1 += 1;
                }
            }
            if !sums.is_empty() {
                series.push((
                    "Craft seats in the same lobbies".into(),
                    "#8a8983",
                    sums.into_iter()
                        .map(|(s, (n, k))| (s as f64, n / k as f64))
                        .collect(),
                    true,
                ));
            }
        }
        let flat = series.iter().flat_map(|s| s.2.iter());
        let xmin = flat
            .clone()
            .map(|p| p.0)
            .min_by(f64::total_cmp)
            .unwrap_or(0.);
        let xmax = flat
            .clone()
            .map(|p| p.0)
            .max_by(f64::total_cmp)
            .unwrap_or(1.);
        let ymin = flat
            .clone()
            .map(|p| p.1)
            .min_by(f64::total_cmp)
            .unwrap_or(0.);
        let ymax = flat.map(|p| p.1).max_by(f64::total_cmp).unwrap_or(1.);
        let px = |n| x0 + (n - xmin) / (xmax - xmin).max(1.) * 285.;
        let py = |n| y0 + 191. - (n - ymin) / (ymax - ymin).max(0.00001) * 171.;
        for j in 0..=2 {
            let v = ymin + (ymax - ymin) * j as f64 / 2.;
            line(&mut svg, x0, py(v), x0 + 285., py(v), "#e6e5e0", false);
            let label = if *key == "win" {
                format!("{:.0}%", v * 100.)
            } else {
                format!("{v:.1}")
            };
            text(&mut svg, x0 - 4., py(v) + 4., &label, 11, "end");
            let st = xmin + (xmax - xmin) * j as f64 / 2.;
            text(
                &mut svg,
                px(st),
                y0 + 207.,
                &format!("{st:.0}"),
                11,
                "middle",
            );
        }
        if row == 1 {
            text(&mut svg, x0 + 142., y0 + 225., "Stage", 11, "middle");
        }
        if *key == "win" {
            l[format!("yaxis{suffix}")]["tickformat"] = ".0%".into();
            l["shapes"] = json!([{"type":"line","xref":coord,"yref":ordinate,"x0":xmin,"x1":xmax,"y0":0.5,"y1":0.5,"line":{"dash":"dash","color":"#8a8983"}}]);
            line(&mut svg, x0, py(0.5), x0 + 285., py(0.5), "#8a8983", true);
        }
        for (label, color, vals, baseline) in series {
            traces.push(json!({"type":"scatter","mode":"lines","x":vals.iter().map(|p|p.0).collect::<Vec<_>>(),"y":vals.iter().map(|p|p.1).collect::<Vec<_>>(),"line":{"color":color,"dash":if baseline{"dash"}else{"solid"}},"name":label,"legendgroup":label,"showlegend":idx==0,"xaxis":coord,"yaxis":ordinate}));
            for pts in vals.windows(2) {
                line(
                    &mut svg,
                    px(pts[0].0),
                    py(pts[0].1),
                    px(pts[1].0),
                    py(pts[1].1),
                    color,
                    baseline,
                );
            }
        }
    }
    l["annotations"] = captions.into();
    let mut x = 40.;
    for (i, arm) in arms
        .into_iter()
        .chain(["Craft seats in the same lobbies"])
        .enumerate()
    {
        line(
            &mut svg,
            x,
            603.,
            x + 15.,
            603.,
            if arm == "Craft seats in the same lobbies" {
                "#8a8983"
            } else {
                PALETTE[i]
            },
            arm == "Craft seats in the same lobbies",
        );
        text(&mut svg, x + 20., 607., arm, 11, "start");
        x += 45. + arm.len() as f64 * 6.5;
    }
    Some(finish(traces, l, svg))
}
fn preview(chart: &Chart, path: &Path) -> Result<()> {
    let mut opt = resvg::usvg::Options::default();
    opt.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_str(&chart.svg, &opt).map_err(|e| e.to_string())?;
    let size = tree.size().to_int_size();
    let mut pix =
        resvg::tiny_skia::Pixmap::new(size.width(), size.height()).ok_or("invalid preview size")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pix.as_mut(),
    );
    write_atomic(path, &pix.encode_png().map_err(|e| e.to_string())?)
}
fn rounded(v: &Value) -> Value {
    if let Some(x) = v.as_f64()
        && !v.is_u64()
        && !v.is_i64()
    {
        json!((x * 10000.).round_ties_even() / 10000.)
    } else {
        v.clone()
    }
}
pub fn run(cfg: &Config, args: &[String]) -> Result<()> {
    let (experiment, opts) = if args.first().is_some_and(|s| !s.starts_with("--")) {
        (Some(args[0].as_str()), &args[1..])
    } else {
        (None, args)
    };
    let opt = crate::experiment::options(opts, &["--all", "--report"], &["--preview"])?;
    if experiment.is_none() && !opt.contains_key("--all") {
        return Err("specify an experiment or --all".into());
    }
    let output = std::env::var_os("PAC_RESULTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.root.join(".full-build/results"));
    let data = load(&output, "games")?;
    let by_stage = load(&output, "stages")?;
    let all = opt.contains_key("--all");
    let names = if all {
        data.keys().map(String::as_str).collect()
    } else {
        vec![experiment.unwrap()]
    };
    let notes: Value = serde_json::from_str(include_str!("summary-notes.json")).unwrap();
    let mut project = vec![];
    for name in &names {
        let Some(games) = data.get(*name) else {
            println!("No stored games for {name}.");
            continue;
        };
        let (rows, reference) = table(games)?;
        let mut charts = vec![(
            "leaderboard",
            "1_leaderboard",
            leader(
                &rows,
                &format!("{name}: placement score against Craft, best first"),
                "arm",
            ),
        )];
        if let Some(c) = dose(name, &rows, reference.as_deref()) {
            charts.push(("dose", "2_dose_response", c));
        }
        if let Some(c) = stages(name, &rows, by_stage.get(*name).map_or(&[], Vec::as_slice)) {
            charts.push(("stages", "3_by_stage", c));
        }
        if let Some(p) = opt.get("--preview") {
            for (k, _, c) in charts {
                preview(&c, &Path::new(p[0]).join(format!("{name}-{k}.png")))?;
            }
            continue;
        }
        let q = notes[*name][0].as_str().unwrap_or("");
        let verdict = notes[*name][1].as_str().unwrap_or("");
        let mut run = Run::start(
            &cfg.root,
            &format!("{name}/_summary"),
            "summary",
            name,
            json!({"experiment":name,"question":q,"verdict":verdict,"reference":reference}),
            &["summary"],
        )?;
        let mut keys = vec![];
        for (_, key, c) in charts {
            keys.push(key);
            run.media(
                key,
                "plotly",
                "plotly.json",
                &serde_json::to_vec(&c.plot).map_err(|e| e.to_string())?,
            )?;
        }
        let mut columns = vec!["arm", "games", "score", "low", "high", "mean_place"];
        if rows.iter().any(|r| r.get("vs_reference").is_some()) {
            columns.extend(["vs_reference", "vs_low", "vs_high"]);
        }
        run.table(
            "4_table",
            &columns,
            rows.iter()
                .map(|r| json!(columns.iter().map(|k| rounded(&r[*k])).collect::<Vec<_>>()))
                .collect(),
        )?;
        if !q.is_empty() {
            let html = format!(
                "<div><p><b>Question.</b> {}</p><p><b>Verdict.</b> {}</p></div>",
                escape(q),
                escape(verdict)
            );
            run.media("0_verdict", "html", "html", html.as_bytes())?;
        }
        if opt.contains_key("--report") && !all && !q.is_empty() {
            println!(
                "Report: {}",
                run.page(
                    name,
                    q,
                    verdict,
                    &keys,
                    rows.iter().map(|r| r["games"].as_u64().unwrap()).sum()
                )?
            );
        }
        run.finish(
            json!({"best_arm":rows[0]["arm"],"best_score":rows[0]["score"],"arms":rows.len()}),
        )?;
        for mut r in rows {
            r["policy"] = format!("{name} · {}", r["arm"].as_str().unwrap()).into();
            project.push(r);
        }
    }
    if all && !project.is_empty() && !opt.contains_key("--preview") {
        project.sort_by(|l, r| n(r, "score").total_cmp(&n(l, "score")));
        let c = leader(
            &project,
            "Every policy evaluated against Craft, best first",
            "policy",
        );
        let mut run = Run::start(
            &cfg.root,
            "project/_leaderboard",
            "summary",
            "project",
            json!({"experiments":names}),
            &["summary"],
        )?;
        run.media(
            "1_all_policies",
            "plotly",
            "plotly.json",
            &serde_json::to_vec(&c.plot).map_err(|e| e.to_string())?,
        )?;
        let cols = ["policy", "games", "score", "low", "high", "mean_place"];
        run.table(
            "2_table",
            &cols,
            project
                .iter()
                .map(|r| json!(cols.iter().map(|k| rounded(&r[*k])).collect::<Vec<_>>()))
                .collect(),
        )?;
        run.finish(json!({}))?;
    }
    Ok(())
}
