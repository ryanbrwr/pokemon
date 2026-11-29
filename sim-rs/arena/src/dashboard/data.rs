//! Reduce read-only campaign artifacts to the dashboard's public response.
use chrono::{DateTime, SecondsFormat};
use pac_fleet::{bootstrap, process::Result};
use regex::Regex;
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::UNIX_EPOCH,
};

fn name(p: &Path) -> &str {
    p.file_name().and_then(|s| s.to_str()).unwrap_or("")
}
fn dirs(p: &Path) -> Vec<PathBuf> {
    fs::read_dir(p)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect()
}
fn matching(p: &Path, prefix: &str, suffix: &str) -> Vec<PathBuf> {
    let mut v: Vec<_> = dirs(p)
        .into_iter()
        .filter(|p| name(p).starts_with(prefix) && name(p).ends_with(suffix))
        .collect();
    v.sort();
    v
}
fn numbered(p: &Path, prefix: &str) -> Vec<(u64, PathBuf)> {
    let mut v: Vec<_> = dirs(p)
        .into_iter()
        .filter_map(|p| Some((name(&p).strip_prefix(prefix)?.parse().ok()?, p)))
        .filter(|(_, p)| p.is_dir())
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    v
}
fn obj(v: &V) -> bool {
    v.as_object().is_some_and(|o| !o.is_empty())
}
fn truth(v: &V) -> bool {
    match v {
        V::Null => false,
        V::Bool(b) => *b,
        V::String(s) => !s.is_empty(),
        V::Array(a) => !a.is_empty(),
        V::Object(o) => !o.is_empty(),
        V::Number(n) => n.as_f64() != Some(0.),
    }
}
fn n(v: &V) -> i64 {
    v.as_i64().unwrap_or(0)
}
fn arr(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn fallback<'a>(v: &'a V, k: &str, alt: &'a V) -> &'a V {
    v.get(k).unwrap_or(alt)
}
fn nonempty(v: V) -> V {
    if truth(&v) { v } else { V::Null }
}
fn prob(v: &V) -> Option<f64> {
    v.as_f64().filter(|x| (0. ..=1.).contains(x))
}
fn utc(t: Option<f64>) -> Option<String> {
    let t = t?;
    let micros = t.floor() as i64 * 1_000_000 + ((t - t.floor()) * 1e6).round_ties_even() as i64;
    Some(DateTime::from_timestamp_micros(micros)?.to_rfc3339_opts(
        if micros % 1_000_000 == 0 {
            SecondsFormat::Secs
        } else {
            SecondsFormat::Micros
        },
        true,
    ))
}
#[derive(Default)]
struct Art {
    latest: Option<f64>,
}
impl Art {
    fn read(&mut self, p: &Path) -> (String, Option<f64>) {
        let Some((file, stamp)) = fs::metadata(p)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|d| {
                Some((
                    fs::read(p).ok()?,
                    d.as_secs() as f64 + d.subsec_nanos() as f64 * 1e-9,
                ))
            })
        else {
            return (String::new(), None);
        };
        self.latest = Some(self.latest.unwrap_or(0.).max(stamp));
        (String::from_utf8_lossy(&file).into_owned(), Some(stamp))
    }
    fn json(&mut self, p: &Path) -> (V, Option<f64>) {
        let (s, t) = self.read(p);
        (
            serde_json::from_str::<V>(&s)
                .ok()
                .filter(V::is_object)
                .unwrap_or_else(|| json!({})),
            t,
        )
    }
}
fn latest(v: &[Option<f64>]) -> Option<f64> {
    v.iter().flatten().copied().max_by(f64::total_cmp)
}
fn marker(s: &str, prefix: &str) -> V {
    s.lines()
        .rev()
        .filter_map(|s| {
            serde_json::from_str::<V>(s.strip_prefix(prefix)?)
                .ok()
                .filter(V::is_object)
        })
        .next()
        .unwrap_or_else(|| json!({}))
}
static VALID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Mirrored validation (\d+)/(\d+)").unwrap());
static TRAIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^RL self-play (?:update|gradient) \d+ (\d+)/(\d+)").unwrap());
static EXIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^exit (\d+)\s").unwrap());
fn progress(s: &str, pat: &Regex) -> (i64, Option<i64>) {
    s.lines()
        .rev()
        .filter_map(|l| {
            let m = pat.captures(l)?;
            let d = m[1].parse().ok()?;
            let t = m[2].parse().ok()?;
            (d <= t).then_some((d, Some(t)))
        })
        .next()
        .unwrap_or((0, None))
}
fn failed(s: &str) -> bool {
    s.lines()
        .rev()
        .find_map(|l| EXIT.captures(l).map(|m| &m[1] != "0"))
        .unwrap_or(false)
}
fn points(v: &V, p: &Path) -> Option<Vec<(String, i64)>> {
    let a = v["pairPoints"].as_array()?;
    if a.is_empty()
        || a.len() % 2 != 0
        || a.iter()
            .any(|p| p.as_i64().is_none_or(|n| !(0..=16).contains(&n)))
        || v.get("games")
            .is_some_and(|g| g.as_u64() != Some(a.len() as u64))
    {
        return None;
    }
    let seeds = if let Some(s) = v["seeds"].as_array() {
        if s.len() != a.len() / 2 {
            return None;
        }
        s.iter()
            .map(|x| x.as_i64().map(|n| n.to_string()))
            .collect::<Option<Vec<_>>>()?
    } else {
        (0..a.len() / 2)
            .map(|i| format!("{}:{i}", name(p)))
            .collect()
    };
    if seeds.iter().collect::<HashSet<_>>().len() != seeds.len() {
        return None;
    }
    Some(
        seeds
            .into_iter()
            .zip(a.chunks_exact(2).map(|p| n(&p[0]) + n(&p[1])))
            .collect(),
    )
}
fn benchmark(
    a: &mut Art,
    paths: &[PathBuf],
    id: &str,
    label: &str,
    opponent: &str,
    expected: Option<i64>,
) -> V {
    let (mut seen, mut pairs) = (HashSet::new(), vec![]);
    let (mut finished, mut failures, mut played, mut planned) = (0, 0, 0, Some(0));
    let mut stamps = vec![];
    for path in paths {
        let (s, t) = a.read(path);
        stamps.push(t);
        let (mut done, mut total) = progress(&s, &VALID);
        if let Some(shard) = points(&marker(&s, "PAC_RESULT="), path) {
            finished += 1;
            done = 2 * shard.len() as i64;
            total = Some(done);
            for (k, v) in shard {
                if seen.insert(k) {
                    pairs.push(v as f64 / 32.)
                }
            }
        } else if failed(&s) {
            failures += 1
        };
        played += done;
        planned = planned.zip(total.or(expected)).map(|(a, b)| a + b);
    }
    let (score, lo, hi) = if pairs.is_empty() {
        (None, None, None)
    } else {
        let (s, l, h) = bootstrap::interval(&pairs, 88831, 12000, 300, 11700);
        (Some(s), l, h)
    };
    json!({"id":id,"label":label,"opponent":opponent,"score":score,"games":pairs.len()*2,"seedPairs":pairs.len(),"low":lo,"high":hi,"finishedShards":finished,"plannedShards":paths.len(),"failedShards":failures,"pendingShards":paths.len()-finished-failures,"finishedGames":played,"plannedGames":planned,"pendingGames":planned.map(|v|(v-played).max(0)),"timestamp":utc(latest(&stamps))})
}
fn wave(dir: &Path, a: &mut Art) -> Result<V> {
    let id = name(dir);
    let (lines, _) = a.read(&dir.join("label.txt"));
    let label = lines
        .lines()
        .next()
        .map(|l| l.trim().to_string())
        .unwrap_or_else(|| format!("Distributed RL wave {}", &id[5..]));
    let mut logs: Vec<_> = dirs(dir)
        .into_iter()
        .filter(|p| {
            p.extension().is_some_and(|v| v == "log")
                && p.file_stem()
                    .is_some_and(|s| s.to_string_lossy().parse::<u64>().is_ok())
        })
        .collect();
    let (local, _) = a.json(&dir.join("local-plan.json"));
    let method = local["method"].as_str().unwrap_or("");
    if matches!(
        method,
        "supervised-simulator-warm-start" | "reused-native-gradient"
    ) {
        let warm = method == "supervised-simulator-warm-start";
        return Ok(
            json!({"id":id,"label":label,"trainingKind":if warm{"warm-start"}else{"reused-gradient"},"games":0,"plannedGames":0,"checkpoint":dir.parent().unwrap().join(format!("checkpoint-{}.json",&id[5..])).is_file().then_some(if warm{"Neural warm start"}else{"Reused native gradients"})}),
        );
    }
    let mut stamps = vec![];
    if obj(&local) {
        let target = local["updates"].as_i64().ok_or("missing update count")?;
        let per = local["gamesPerUpdate"]
            .as_i64()
            .ok_or("missing games per update")?;
        let batch = truth(&local["parallelShards"])
            || matches!(
                method,
                "paired-terminal-return-policy-search" | "paired-item-policy-search"
            );
        let (mut reports, mut partial) = (vec![], 0);
        if batch {
            for p in matching(dir, "update-", "") {
                let (v, t) = a.json(&p.join("report.json"));
                if obj(&v) {
                    reports.push(v);
                    stamps.push(t);
                    continue;
                }
                for log in matching(&p, "", ".log") {
                    let (s, t) = a.read(&log);
                    stamps.push(t);
                    partial += marker(&s, "PAC_RL_UPDATE=")["lobbies"]
                        .as_i64()
                        .unwrap_or(progress(&s, &TRAIN).0)
                }
            }
        } else {
            for p in logs {
                let (s, t) = a.read(&p);
                stamps.push(t);
                reports.extend(s.lines().filter_map(|l| {
                    serde_json::from_str::<V>(l.strip_prefix("PAC_RL_UPDATE=")?)
                        .ok()
                        .filter(V::is_object)
                }));
                if s.lines().last().is_some_and(|l| TRAIN.is_match(l)) {
                    partial = progress(&s, &TRAIN).0
                }
            }
        }
        let completed = reports.len() as i64;
        let checkpoint = reports
            .last()
            .filter(|_| {
                if batch {
                    completed == target
                } else {
                    completed >= target
                }
            })
            .map(|v| {
                v.get("update")
                    .map(|u| format!("Update {u}"))
                    .unwrap_or_else(|| "Checkpoint ready".into())
            });
        return Ok(
            json!({"id":id,"label":label,"progressUnit":"updates","finishedShards":completed,"plannedShards":target,"failedShards":0,"games":reports.iter().map(|v|n(&v[if batch{"games"}else{"lobbies"}])).sum::<i64>()+partial,"decisions":reports.iter().map(|v|n(&v["decisions"])).sum::<i64>(),"plannedGames":target*per,"checkpoint":checkpoint,"timestamp":utc(latest(&stamps))}),
        );
    }
    logs.extend(matching(dir, "", ".json"));
    let shards: BTreeSet<_> = logs
        .iter()
        .filter_map(|p| p.file_stem()?.to_str())
        .filter(|id| id.parse::<u64>().is_ok())
        .collect();
    let (mut finished, mut failures, mut games, mut decisions, mut planned) = (0, 0, 0, 0, Some(0));
    for id in &shards {
        let (s, t) = a.read(&dir.join(format!("{id}.log")));
        let (g, t2) = a.json(&dir.join(format!("{id}.json")));
        stamps.extend([t, t2]);
        let u = marker(&s, "PAC_RL_UPDATE=");
        let (mut d, mut t) = progress(&s, &TRAIN);
        if n(&g["games"]) > 0 && g["gradient"].is_object() {
            finished += 1;
            d = n(&g["games"]);
            t = Some(d)
        } else if failed(&s) {
            failures += 1
        }
        if let Some(l) = u["lobbies"].as_i64() {
            d = l;
            t = Some(l)
        }
        games += d;
        decisions += n(&u["decisions"]);
        planned = planned.zip(t).map(|(v, w)| v + w)
    }
    let (s, t) = a.read(&dir.parent().unwrap().join(format!("{id}-merge.log")));
    stamps.push(t);
    let m = marker(&s, "");
    let up = m["update"].as_i64();
    Ok(
        json!({"id":id,"label":label,"finishedShards":finished,"plannedShards":shards.len(),"failedShards":failures,"pendingShards":shards.len()-finished-failures,"games":games,"decisions":decisions,"plannedGames":if shards.is_empty(){None}else{planned},"checkpoint":up.map(|v|format!("Update {v}")),"checkpointUpdate":up,"checkpointHash":m["checkpointHash"],"mergedGames":m["games"],"mergedShards":m["shards"],"timestamp":utc(latest(&stamps))}),
    )
}
fn reported(v: &V, t: Option<f64>, id: &str, label: &str, key: &str) -> Option<V> {
    let score = prob(&v[key])?;
    let games = v["games"].as_i64().filter(|g| *g > 0)?;
    let bounds = arr(&v["interval95"]);
    let valid = bounds.len() == 2 && bounds.iter().all(|v| prob(v).is_some());
    let get = |i: usize| if valid { bounds[i].clone() } else { V::Null };
    Some(
        json!({"id":id,"label":label,"opponent":"Craft","score":score,"games":games,"seedPairs":games/2,"low":get(0),"high":get(1),"finishedShards":v["shards"],"plannedShards":v["shards"],"failedShards":0,"pendingShards":0,"finishedGames":games,"plannedGames":games,"pendingGames":0,"timestamp":utc(t)}),
    )
}
fn formations(build: &Path, a: &mut Art) -> Vec<V> {
    let dir = build.join("draft-growth");
    let (h, t) = a.json(&dir.join("formation-speed-report.json"));
    let mut out = vec![];
    for (id, label, pre) in [
        (
            "pvp-lineup-search",
            "PvP lineup search",
            "pvp-lineup-search-",
        ),
        ("pvp-formation", "PvP formations only", "pvp-formation"),
        (
            "skip-formation",
            "No formation trials",
            "skip-formation.log",
        ),
    ] {
        let paths = if pre.ends_with(".log") {
            let file = dir.join(pre);
            file.exists().then_some(file).into_iter().collect()
        } else {
            matching(&dir, pre, ".log")
        };
        if paths.is_empty() {
            out.extend(reported(&h[id], t, id, label, "pairScore"))
        } else {
            out.push(benchmark(a, &paths, id, label, "Craft", None))
        }
    }
    let (v, t) = a.json(&build.join("formation1500/report.json"));
    for (key, label) in [
        ("mode3", "Lineup search from stage 13"),
        ("mode2", "Lineup search from stage 17"),
    ] {
        out.extend(reported(
            &v[key]["sameRevision"],
            t,
            &format!("formation-{key}"),
            label,
            "score",
        ))
    }
    out
}
fn combat(build: &Path, a: &mut Art) -> Option<V> {
    let (v, t) = a.json(&build.join("formation1500/elite-boards.json"));
    let anchor = arr(&v["anchors"]).first()?.as_object()?;
    let band = anchor.get("band");
    let profiles = arr(&v["metrics"]);
    let policy = |id: &str| {
        profiles
            .iter()
            .rev()
            .find(|v| v["policy"] == id && v.get("band") == band)
    };
    let c = policy("challenger")?;
    let i = policy("incumbent")?;
    let stages = |v: &V| {
        arr(&v["stages"])
            .iter()
            .filter_map(|s| Some((s["stage"].as_i64()?, s["score"].clone())))
            .collect::<BTreeMap<_, _>>()
    };
    let (cst, ist) = (stages(c), stages(i));
    let keys = cst.keys().chain(ist.keys()).collect::<BTreeSet<_>>();
    let mut opp = "Recorded human final boards".to_string();
    if let Some(elo) = anchor
        .get("recordedElo")
        .and_then(V::as_array)
        .filter(|p| p.len() == 2 && p.iter().all(V::is_i64))
    {
        opp += &format!(" ({}–{} Elo)", elo[0], elo[1])
    }
    Some(
        json!({"opponent":opp,"boards":anchor.get("boards"),"bouts":v["bouts"],"challengerScore":c["score"],"craftScore":i["score"],"stages":keys.into_iter().map(|k|json!({"stage":k,"challengerScore":cst.get(k),"craftScore":ist.get(k)})).collect::<Vec<_>>(),"methodology":v["methodology"],"timestamp":utc(t)}),
    )
}
fn policy<'a>(v: &'a V, id: &str) -> Option<&'a V> {
    (v["version"] == 1).then_some(())?;
    arr(&v["policies"]).iter().find(|v| v["id"] == id)
}
fn sidecar(d: &Path, cohort: Option<&Path>, a: &mut Art) -> Option<V> {
    let r = cohort.unwrap_or(d);
    let (lines, _) = a.read(&d.join("label.txt"));
    let (p, t) = a.json(&r.join("plan.json"));
    let cp = if cohort.is_some() {
        a.json(&d.join("plan.json")).0
    } else {
        p.clone()
    };
    let id = name(d);
    let ident = id.trim_start_matches("finals-");
    let label = lines
        .lines()
        .next()
        .map(str::trim)
        .or(p["label"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if ident == "local-prior" {
                "Prior RL checkpoint, local".into()
            } else {
                ident.replace('-', " ")
            }
        });
    let mut src = vec![];
    let mut stamps = vec![t];
    for file in ["summary.json", "report.json", "finals.json", "result.json"] {
        let (v, t) = a.json(&r.join(file));
        if let Some(t) = t.filter(|_| policy(&v, "challenger").is_some()) {
            stamps.push(Some(t));
            src.push((t, v))
        }
    }
    let (mut finished, mut failures, mut played, mut lobbies) = (0, 0, 0, 0);
    let paths = matching(r, "", ".log");
    for file in &paths {
        let (s, t) = a.read(file);
        let Some(t) = t else { continue };
        stamps.push(Some(t));
        let v = marker(&s, "PAC_HIGH_ELO_FINALS=");
        if policy(&v, "challenger").is_some() {
            src.push((t, v))
        }
        if name(file).starts_with("capture-") {
            let (mut done, mut total) = progress(&s, &VALID);
            if obj(&marker(&s, "PAC_FINAL_CAPTURE=")) && total.is_none() {
                if let Some(n) = p["gamesPerShard"].as_i64() {
                    done = n;
                    total = Some(n)
                }
            }
            if let Some(total) = total {
                finished += i64::from(done == total);
                played += done;
                lobbies += total
            }
        }
        failures += usize::from(failed(&s))
    }
    let (_, score_t) = a.json(&r.join("score-submitted.json"));
    stamps.push(score_t);
    let (latest_report, report) = src
        .into_iter()
        .rev()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(t, v)| (Some(t), v))
        .unwrap_or((None, json!({})));
    if lines.lines().next().is_none() && !obj(&p) && !obj(&report) {
        return None;
    }
    let c = policy(&report, "challenger").unwrap_or(&V::Null);
    let inc = policy(&report, "incumbent").unwrap_or(&V::Null);
    let iv = arr(&c["interval95"]);
    let bound = |i: usize| if iv.len() == 2 { prob(&iv[i]) } else { None };
    let planned = p["plannedShards"].as_i64();
    let full = fallback(&p, "fullLobbies", &p["nativeGames"]);
    let plan = if full.is_null() {
        planned
            .zip(p["gamesPerShard"].as_i64())
            .map(|(a, b)| json!(a * b))
            .unwrap_or_else(|| {
                if lobbies != 0 {
                    json!(lobbies)
                } else {
                    report["fullLobbies"].clone()
                }
            })
    } else {
        full.clone()
    };
    let score = prob(&c["score"]);
    let status = if obj(&report) {
        if score.is_some() {
            "complete"
        } else {
            "insufficient"
        }
    } else if !paths.is_empty() && failures == paths.len() {
        "failed"
    } else {
        "pending"
    };
    Some(
        json!({"id":id,"label":label,"opponent":"Recorded high-Elo final boards","anchorSet":fallback(&report,"anchorSet",&p["anchorSet"]),"anchorCount":fallback(&report,"anchorCount",&p["anchorCount"]),"anchorElo":report["anchorElo"],"methodology":report["methodology"],"trainingWave":cp["trainingWave"],"directActions":cp.get("fullActions").cloned().unwrap_or(json!(false)),"captureTiming":cp["captureTiming"],"fullLobbies":report["fullLobbies"],"playedLobbies":if obj(&report){report["fullLobbies"].clone()}else{json!(played)},"plannedLobbies":plan,"stage":report["stage"],"boards":c["boards"],"bouts":c["bouts"],"score":score,"low":bound(0),"high":bound(1),"brackets":arr(&c["brackets"]).iter().filter(|r|r.is_object()).map(|r|json!({"label":r["label"],"score":r["score"],"boards":r["boards"],"bouts":r["bouts"]})).collect::<Vec<_>>(),"control":p["control"].as_str().unwrap_or("Matched control"),"controlScore":prob(&inc["score"]),"challengerGain":report["challengerGain"].as_object(),"finishedShards":planned.map(|_|finished),"plannedShards":planned,"status":status,"scoring":score_t.is_some(),"resultTimestamp":utc(latest_report),"timestamp":utc(latest(&stamps))}),
    )
}
fn craft(v: &V) -> Option<V> {
    if !truth(&v["scriptedControl"])
        || v["label"] != "Craft"
        || [
            "challengerStartStage",
            "challengerPrepReversalPenalty",
            "challengerPrepStateRevisitPenalty",
            "optionResidual",
            "nativeBundleSha256",
        ]
        .iter()
        .any(|k| truth(&v[*k]))
        || v.get("scriptedParticipation")
            .is_some_and(|v| v.as_f64() != Some(1.))
    {
        return None;
    }
    let outcomes = v["opponentRoundsByStage"].as_object()?;
    let wins = outcomes.values().map(|s| n(&s["WIN"])).sum::<i64>();
    let rounds = outcomes
        .values()
        .flat_map(|s| s.as_object().into_iter().flat_map(|o| o.values()))
        .map(n)
        .sum::<i64>();
    let games = n(&v["games"]);
    let slots = arr(&v["challengerPlacements"]);
    if rounds == 0
        || games == 0
        || slots.len() != 8
        || slots.iter().map(n).sum::<i64>() != games * 4
    {
        return None;
    }
    let iv = arr(&v["interval95"]);
    let bound = |i: usize| if iv.len() == 2 { prob(&iv[i]) } else { None };
    let mut r = json!({"wins":wins,"rounds":rounds,"roundWinRate":wins as f64/rounds as f64,"score":prob(&v["score"]),"low":bound(0),"high":bound(1),"games":games,"firstPlaces":slots[0]});
    if v["quickPreview"] == true {
        r["quickPreview"] = true.into();
        r["protectedScore"] = json!(prob(&v["protectedScore"]))
    }
    Some(r)
}
fn craft_report(dir: &Path, a: &mut Art, ck: Option<&str>, ch: Option<&str>) -> Option<V> {
    for (file, quick) in [("craft.json", false), ("craft-quick.json", true)] {
        let (v, _) = a.json(&dir.join(file));
        if (v["quickPreview"] == true) == quick
            && (!quick || v["games"] == 32)
            && ck.is_none_or(|k| v["checkpointSha256"] == k)
            && ch.is_none_or(|k| v["opponentSha256"] == k)
        {
            if let Some(r) = craft(&v) {
                return Some(r);
            }
        }
    }
    None
}
fn matches_incumbent(v: &V, c: &str, i: &str) -> bool {
    v["checkpointSha256"] == c
        && v["opponentSha256"] == i
        && n(&v["games"]) >= 128
        && n(&v["seedPairs"]) * 2 == n(&v["games"])
        && v["bestWithinKind"] == true
        && v["controlBestWithinKind"] == true
        && [
            "scriptedControl",
            "scriptedChallenger",
            "foundationSha256",
            "spendingBookSha256",
            "challengerStartStage",
            "challengerLastStage",
            "challengerPrepReversalPenalty",
            "challengerPrepStateRevisitPenalty",
            "optionResidual",
            "nativeBundleSha256",
        ]
        .iter()
        .all(|k| !truth(&v[*k]))
}
fn by_id<'a>(rows: &'a [V], id: &str) -> &'a V {
    rows.iter()
        .rev()
        .find(|r| r["id"] == id)
        .unwrap_or(&V::Null)
}
fn recent(
    d: &Path,
    train: &[V],
    bench: &[V],
    original: &[V],
    cohort: &V,
    a: &mut Art,
    limit: usize,
    inc: Option<i64>,
) -> Result<Vec<V>> {
    let mut numbers = vec![];
    let mut waves = HashMap::new();
    for r in train {
        let w = r["id"].as_str().unwrap()[5..]
            .parse::<i64>()
            .map_err(|e| e.to_string())?;
        waves.insert(w, r);
        if numbers.len() < limit {
            numbers.push(w)
        }
    }
    if let Some(i) = inc.filter(|i| waves.contains_key(i) && !numbers.contains(i)) {
        numbers.push(i)
    }
    let mut histories: HashMap<i64, Vec<String>> = [
        (1, vec!["1"]),
        (2, vec!["2"]),
        (3, vec!["6"]),
        (4, vec!["8"]),
        (5, vec!["11", "12"]),
        (6, vec!["13"]),
    ]
    .into_iter()
    .map(|(i, v)| (i, v.into_iter().map(str::to_string).collect()))
    .collect();
    for row in original {
        if let Some(w) = row["trainingWave"].as_i64() {
            let c = row["id"]
                .as_str()
                .unwrap()
                .trim_start_matches("finals-")
                .to_string();
            let h = histories.entry(w).or_default();
            if c != "16" && !h.contains(&c) {
                h.push(c)
            }
        }
    }
    let mut rows = vec![];
    for w in numbers {
        let t = waves[&w];
        let dir = d.join(format!("wave-{w}"));
        let craft = craft_report(&dir, a, None, None);
        let mut candidates = histories.remove(&w).unwrap_or_default();
        let winners = arr(&cohort["winners-256"]);
        if let Some((_, best)) = candidates
            .iter()
            .filter_map(|c| {
                let r = by_id(winners, &format!("finals-{c}"));
                (r["captureTiming"] == "pre-combat" && r["status"] == "complete")
                    .then(|| (c.parse::<i64>().unwrap_or(0), c.clone()))
            })
            .max_by_key(|r| r.0)
        {
            candidates = vec![best]
        }
        if candidates.is_empty() {
            candidates.push(String::new())
        }
        for (i, c) in candidates.iter().enumerate() {
            let id = format!("finals-{c}");
            let fd = d.join(&id);
            let null = || json!({});
            let blank = if c.is_empty() {
                null()
            } else {
                a.json(&fd.join("vs-blank/report.json")).0
            };
            let o = by_id(original, &id);
            let mut win = by_id(winners, &id).clone();
            if win["status"] == "pending" && obj(o) {
                win["playedLobbies"] = o["playedLobbies"].clone()
            }
            let prior = if c.is_empty() {
                null()
            } else {
                a.json(&fd.join("vs-prior.json")).0
            };
            let comparison = a.json(&dir.join("previous.json")).0;
            let desc = t["label"].as_str().unwrap_or("");
            let label = if i == 0 {
                format!(
                    "Wave {w}{}",
                    if desc.contains("from scratch") {
                        " · from scratch"
                    } else {
                        ""
                    }
                )
            } else if c == "12" {
                "Wave 5 · visible-shop variant".into()
            } else {
                o["label"].as_str().ok_or("missing final label")?.into()
            };
            let direct = truth(&o["directActions"])
                || desc.contains("shared native gameplay action space")
                || desc.contains("direct native gameplay actions")
                || matches!(
                    t["trainingKind"].as_str(),
                    Some("warm-start" | "reused-gradient")
                );
            rows.push(json!({"wave":w,"primary":i==0,"id":if c.is_empty(){format!("wave-{w}")}else{id.clone()},"label":label,"actionMode":if direct{"Direct native actions"}else{"Craft-assisted"},"training":(i==0).then_some(t),"original":o,"expanded":by_id(arr(&cohort["public-37"]),&id),"winners":win,"craft":if i==0{craft.as_ref()}else{None},"placement":by_id(bench,&format!("eval-{c}-craft")),"untrainedControl":nonempty(blank),"priorControl":nonempty(if obj(&comparison){comparison}else{prior})}))
        }
    }
    Ok(rows)
}
pub fn snapshot(root: &Path) -> Result<V> {
    let mut a = Art::default();
    let build = root.join(".full-build");
    let d = build.join("distributed-rl");
    let train = numbered(&d, "wave-")
        .into_iter()
        .filter(|(_, p)| !p.join("retired.txt").is_file())
        .map(|(_, p)| wave(&p, &mut a))
        .collect::<Result<Vec<_>>>()?;
    let mut bench = vec![];
    for (w, dir) in numbered(&d, "eval-") {
        let (lines, _) = a.read(&dir.join("label.txt"));
        let fd = d.join(format!("finals-{w}"));
        let (plan, _) = a.json(&fd.join("plan.json"));
        let coupled = truth(&plan["writeCraftPlacement"]);
        let per = if coupled {
            plan["gamesPerShard"]
                .as_i64()
                .ok_or("missing capture games")?
        } else {
            32
        };
        let label = lines
            .lines()
            .next()
            .map(str::trim)
            .or_else(|| coupled.then(|| plan["label"].as_str()).flatten())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Distributed RL wave {w}"));
        for (k, opp) in [("craft", "Craft"), ("prior", "Prior checkpoint")] {
            let paths = if coupled && k == "craft" {
                matching(&fd, "capture-", ".log")
            } else {
                matching(&dir, &format!("{k}-"), ".log")
            };
            if !paths.is_empty() {
                bench.push(benchmark(
                    &mut a,
                    &paths,
                    &format!("{}-{k}", name(&dir)),
                    &label,
                    opp,
                    Some(per),
                ))
            }
        }
    }
    bench.extend(formations(&build, &mut a));
    let bp = root.join("full-match/benchmark/practice-policy.json");
    let (base, t) = a.json(&bp);
    let fight = combat(&build, &mut a);
    let finals = matching(&d, "finals-", "");
    let mut original = vec![];
    let mut cohorts = json!({});
    for dir in finals {
        if dir.is_dir() {
            original.extend(sidecar(&dir, None, &mut a));
            for c in matching(&dir, "cohort-", "")
                .into_iter()
                .filter(|c| c.is_dir())
            {
                if let Some(r) = sidecar(&dir, Some(&c), &mut a) {
                    let k = &name(&c)[7..];
                    if cohorts.get(k).is_none() {
                        cohorts[k] = json!([])
                    }
                    cohorts[k].as_array_mut().unwrap().push(r)
                }
            }
        }
    }
    let (cal, _) = a.json(&build.join("board-calibration/report.json"));
    let (inc, _) = a.json(&d.join("incumbent.json"));
    let iw = inc["wave"].as_i64();
    let mut compare = recent(&d, &train, &bench, &original, &cohorts, &mut a, 16, iw)?;
    compare.retain(|r| r["primary"] == true && r["actionMode"] == "Direct native actions");
    let digest = |p: &Path| fs::read(p).map(|b| format!("{:x}", Sha256::digest(b)));
    let bh = digest(&bp).ok();
    for row in &mut compare {
        let w = n(&row["wave"]);
        let dir = d.join(format!("wave-{w}"));
        row["incumbentControl"] = V::Null;
        let hash = match digest(&d.join(format!("checkpoint-{w}.json"))) {
            Ok(h) => h,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                row["craft"] = V::Null;
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        row["craft"] = craft_report(&dir, &mut a, Some(&hash), bh.as_deref()).unwrap_or(V::Null);
        let Some(i) = iw.filter(|i| *i != 0) else {
            continue;
        };
        let ih = inc["checkpointSha256"].as_str();
        if ih == Some(&hash) {
            continue;
        }
        for f in ["versus-incumbent.json", "previous.json"] {
            let (mut r, _) = a.json(&dir.join(f));
            if ih.is_some_and(|h| matches_incumbent(&r, &hash, h)) {
                r["label"] = format!("Wave {i}").into();
                row["incumbentControl"] = r;
                break;
            }
        }
        let r = &inc["promotion"];
        if row["incumbentControl"].is_null() && ih.is_some_and(|h| matches_incumbent(r, h, &hash)) {
            let get = |v: &V| v.as_f64().ok_or("invalid incumbent interval");
            row["incumbentControl"] = json!({"label":format!("Wave {i}"),"games":r["games"],"checkpointSha256":hash,"opponentSha256":ih,"score":1.-get(&r["score"])?,"interval95":[1.-get(&r["interval95"][1])?,1.-get(&r["interval95"][0])?],"bestWithinKind":true,"controlBestWithinKind":true})
        }
    }
    let rec = recent(&d, &train, &bench, &original, &cohorts, &mut a, 4, None)?;
    Ok(
        json!({"baseline":{"id":"craft","label":"Craft","source":"full-match/benchmark/practice-policy.json","available":obj(&base),"timestamp":utc(t)},"benchmarks":bench,"training":train,"combat":fight,"combatBenchmarks":original,"combatCohorts":cohorts,"recentRuns":rec,"comparisonRuns":compare,"calibration":nonempty(cal),"incumbentWave":iw,"ladder":{"elo":null,"target":1500,"verified":false},"updatedAt":utc(a.latest)}),
    )
}
