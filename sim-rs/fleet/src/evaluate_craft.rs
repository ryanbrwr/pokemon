//! Craft benchmark publication, quick previews, and protected paired prefix screens.
use super::{
    benchmark,
    boat::Config,
    process::{Result, digest, write_atomic},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const FIRST: u64 = 94431001;
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Screen {
    Full,
    Quick,
    First,
    Prefix,
}
pub(super) struct Settings {
    pub screen: Screen,
    pub pool: Option<PathBuf>,
    pub boat_only: bool,
    pub dynamic: bool,
    pub retained: bool,
    pub per_vm: u64,
    pub shard_size: Option<u64>,
    pub budget: Option<u64>,
    pub audit: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            screen: Screen::Full,
            pool: None,
            boat_only: false,
            dynamic: false,
            retained: false,
            per_vm: 1,
            shard_size: None,
            budget: None,
            audit: false,
        }
    }
}
fn parse(args: &[String]) -> Result<(u64, Settings)> {
    let mut wave = None;
    let mut s = Settings::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (k, attached) = a
            .split_once('=')
            .map_or((a.as_str(), None), |(k, v)| (k, Some(v)));
        let mut val = || {
            attached
                .or_else(|| it.next().map(String::as_str))
                .ok_or_else(|| format!("missing {k} value"))
        };
        match k {
            "--boat-pool" => s.pool = Some(std::path::absolute(val()?).map_err(|e| e.to_string())?),
            "--boat-only" => s.boat_only = true,
            "--boat-dynamic-shards" => s.dynamic = true,
            "--boat-retained-validation" => s.retained = true,
            "--prep-reversal-audit" => s.audit = true,
            "--boat-games-per-shard" => {
                s.shard_size = Some(val()?.parse().map_err(|_| "invalid games per shard")?)
            }
            "--boat-shards-per-vm" => {
                s.per_vm = val()?.parse().map_err(|_| "invalid shards per VM")?
            }
            "--local-worker-budget" => {
                s.budget = Some(val()?.parse().map_err(|_| "invalid local worker budget")?)
            }
            "--quick" | "--craft-first" | "--prefix-screen" if s.screen == Screen::Full => {
                s.screen = match k {
                    "--quick" => Screen::Quick,
                    "--craft-first" => Screen::First,
                    _ => Screen::Prefix,
                }
            }
            x if !x.starts_with('-') && wave.is_none() => {
                wave = Some(x.parse().map_err(|_| "invalid wave")?)
            }
            _ => return Err(format!("unsupported Craft benchmark option {a}")),
        }
    }
    if s.shard_size
        .is_some_and(|n| !s.dynamic || !matches!(n, 8 | 16))
        || !(1..=2).contains(&s.per_vm)
        || s.per_vm == 2 && (!s.retained || !s.dynamic || s.shard_size == Some(16))
        || (s.retained || s.dynamic) && (!s.boat_only || s.pool.is_none())
    {
        return Err("invalid Craft benchmark shard options".into());
    }
    Ok((wave.ok_or("missing wave")?, s))
}
fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}
fn load(path: &Path) -> Result<Value> {
    serde_json::from_str(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::Object(o) => !o.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::String(s) => !s.is_empty(),
    }
}
fn publish(path: &Path, v: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_atomic(path, &bytes)
}
fn matches(v: &Value, ck: &str, craft: &str) -> bool {
    let games = v["games"].as_u64().unwrap_or(0);
    v["checkpointSha256"] == ck
        && v["opponentSha256"] == craft
        && v["label"] == "Craft"
        && games >= 128
        && v["seedPairs"].as_u64().and_then(|n| n.checked_mul(2)) == Some(games)
        && v["bestWithinKind"] == true
        && v["scriptedControl"] == true
        && v.get("scriptedParticipation")
            .is_none_or(|v| v.as_f64() == Some(1.))
        && [
            "challengerStartStage",
            "challengerLastStage",
            "challengerPrepReversalPenalty",
            "challengerPrepStateRevisitPenalty",
            "optionResidual",
            "nativeBundleSha256",
        ]
        .iter()
        .all(|k| !truth(&v[k]))
        && v["challengerPlacements"].as_array().is_some_and(|p| {
            p.len() == 8
                && p.iter().try_fold(0u64, |a, n| a.checked_add(n.as_u64()?))
                    == games.checked_mul(4)
        })
        && truth(&v["opponentRoundsByStage"])
}
fn scores(v: &Value, games: u64) -> Result<BTreeMap<u64, f64>> {
    let pairs = v["pairScores"]
        .as_object()
        .ok_or("Craft screen requires pair scores")?;
    if v["firstSeed"] != FIRST
        || v["games"] != games
        || v["seedPairs"] != games / 2
        || pairs.len() as u64 != games / 2
    {
        return Err("Craft screen requires exactly the planned mirrored pairs".into());
    }
    (0..games / 2)
        .map(|i| {
            let k = FIRST + 1_000_000 + 20_000 * (i / 8) + i % 8;
            let score = pairs
                .get(&k.to_string())
                .and_then(Value::as_f64)
                .filter(|v| (0.0..=1.).contains(v) && (v * 32.).fract() == 0.)
                .ok_or("invalid planned Craft pair score")?;
            Ok((k, score))
        })
        .collect()
}
fn paired(
    group: &BTreeMap<u64, f64>,
    protected: &BTreeMap<u64, f64>,
) -> Result<(f64, f64, f64, f64)> {
    let mut deltas = Vec::with_capacity(group.len());
    let mut total = 0.;
    for (key, score) in group {
        let base = protected.get(key).ok_or("protected report lacks seed")?;
        total += base;
        deltas.push(score - base);
    }
    if deltas.is_empty() {
        return Err("screen lacks matched seeds".into());
    }
    let boot = super::bootstrap::means(&deltas, 901731, 5000);
    let n = deltas.len() as f64;
    Ok((
        deltas.iter().sum::<f64>() / n,
        boot[125],
        boot[4874],
        total / n,
    ))
}
struct Protected {
    checkpoint: String,
    report: String,
    scores: BTreeMap<u64, f64>,
}
fn protected(config: &Config, dist: &Path, craft: &str) -> Result<Protected> {
    let reg = load(&dist.join("incumbent.json"))?;
    let wave = reg["wave"].as_u64().ok_or("invalid incumbent wave")?;
    let ck = reg["checkpointSha256"]
        .as_str()
        .ok_or("invalid incumbent hash")?;
    let src = dist.join(format!("wave-{wave}/craft.json"));
    let v = load(&src)?;
    if reg["bestWithinKind"] != true
        || digest(
            &config.root.join(
                reg["checkpoint"]
                    .as_str()
                    .ok_or("missing incumbent checkpoint")?,
            ),
        )? != ck
        || !matches(&v, ck, craft)
        || v["actionInterfaceSha256"] != digest(&config.root.join("full-match/room.ts"))?
        || truth(&v["controlBestWithinKind"])
        || ["challengerKindTemperature", "challengerTargetTemperature"]
            .iter()
            .any(|k| v.get(k).is_some_and(|n| n.as_f64() != Some(1.)))
        || truth(&v["challengerGreedyTargetMix"])
    {
        return Err(
            "Craft screen requires the protected incumbent's matching official report".into(),
        );
    }
    Ok(Protected {
        checkpoint: ck.into(),
        report: digest(&src)?,
        scores: scores(&v, 128)?,
    })
}
pub(super) struct Run<'a> {
    pub candidate: &'a Path,
    pub craft: &'a Path,
    pub output: &'a Path,
    pub receipts: Option<&'a Path>,
    pub games: u64,
    pub per: u64,
    pub workers: u64,
}
pub(super) fn evaluate(
    config: &Config,
    dir: &Path,
    wave: u64,
    s: &Settings,
    mut run: impl FnMut(Run<'_>) -> Result<String>,
) -> Result<()> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("craft-benchmark.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let dist = dir.parent().ok_or("wave directory lacks parent")?;
    let ck = dist.join(format!("checkpoint-{wave}.json"));
    let craft = config
        .root
        .join("full-match/benchmark/practice-policy.json");
    let ck_hash = digest(&ck)?;
    let craft_hash = digest(&craft)?;
    let official = dir.join("craft.json");
    if official.is_file() {
        let v = load(&official)?;
        if matches(&v, &ck_hash, &craft_hash) && (!s.audit || truth(&v["prepReversals"])) {
            return Ok(());
        }
    }
    let tag = format!("{}-{}", &ck_hash[..12], &craft_hash[..12]);
    let screen_dir = dir.join(format!("craft-screen-{tag}"));
    let receipts = screen_dir.join("receipts");
    let prefix = s.screen != Screen::Full;
    let fast = prefix && s.pool.is_none();
    let per = if s.dynamic {
        s.shard_size.unwrap_or(8)
    } else if fast {
        8
    } else {
        16
    };
    let workers = if s.pool.is_some() {
        16
    } else if fast {
        s.budget.unwrap_or(4).min(4)
    } else {
        2
    };
    let mut trial = |games, output: &Path| {
        run(Run {
            candidate: &ck,
            craft: &craft,
            output,
            receipts: prefix.then_some(receipts.as_path()),
            games,
            per,
            workers,
        })
    };
    let baseline = prefix
        .then(|| protected(config, dist, &craft_hash))
        .transpose()?;
    let mut preview = None;
    let mut screen = None;
    let mut reviewed = BTreeMap::new();
    if let Some(base) = &baseline {
        if matches!(s.screen, Screen::Quick | Screen::First) {
            let mut v: Value = serde_json::from_str(&trial(32, &screen_dir.join("prefix-32"))?)
                .map_err(|e| e.to_string())?;
            if v["checkpointSha256"] != ck_hash || v["opponentSha256"] != craft_hash {
                return Err("Craft preview inputs changed".into());
            }
            let (mean, lo, hi, base_score) = paired(&scores(&v, 32)?, &base.scores)?;
            v.as_object_mut().unwrap().extend(json!({"quickPreview":true,"protectedCheckpointSha256":base.checkpoint,"protectedReportSha256":base.report,"pairedMeanDelta":mean,"pairedLowerBound":lo,"pairedUpperBound":hi,"protectedScore":base_score}).as_object().unwrap().clone());
            publish(&dir.join("craft-quick.json"), &v)?;
            if s.screen == Screen::Quick || mean <= 0. {
                return Ok(());
            }
            preview = Some(v);
        }
        let mut state = json!({"status":"running","candidateSha256":ck_hash,"craftSha256":craft_hash,"protectedSha256":base.checkpoint,"protectedReportSha256":base.report,"looks":[],"plannedGames":128,"rejectionBound":0,"bootstrapDraws":5000,"bootstrapSeed":901731,"upperOrderStatisticIndex":4874,"unadjustedScreeningBounds":true});
        for games in [32, 64] {
            let v = if let Some(v) = preview.take() {
                v
            } else {
                serde_json::from_str(&trial(games, &screen_dir.join(format!("prefix-{games}")))?)
                    .map_err(|e| e.to_string())?
            };
            let binary = v["receiptNativeBundleSha256"]
                .as_str()
                .ok_or("Craft screen lacks receipt hash")?;
            if state["receiptNativeBundleSha256"].is_null() {
                state["receiptNativeBundleSha256"] = json!(binary);
            }
            if v["checkpointSha256"] != ck_hash
                || v["opponentSha256"] != craft_hash
                || state["receiptNativeBundleSha256"] != binary
            {
                return Err("Craft screen inputs changed between looks".into());
            }
            reviewed = scores(&v, games)?;
            let (mean, _, hi, _) = paired(&reviewed, &base.scores)?;
            state["looks"].as_array_mut().unwrap().push(json!({"games":games,"newGames":v["newGames"],"pairedMeanDelta":mean,"pairedUpperBound":hi}));
            if hi < 0. {
                state["status"] = json!("rejected");
                state["stoppedAfterGames"] = json!(games);
                publish(&screen_dir.join("screen.json"), &state)?;
                println!("{state}");
                return Ok(());
            }
            publish(&screen_dir.join("screen.json"), &state)?;
        }
        screen = Some(state);
    }
    let raw = trial(128, &dir.join(format!("craft-{tag}")))?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    if !matches(&v, &digest(&ck)?, &digest(&craft)?) {
        return Err("Craft benchmark checkpoint or settings changed before publication".into());
    }
    if let (Some(state), Some(base)) = (&mut screen, &baseline) {
        if v["receiptNativeBundleSha256"] != state["receiptNativeBundleSha256"]
            || v["checkpointSha256"] != ck_hash
            || v["opponentSha256"] != craft_hash
        {
            return Err("Craft screen inputs changed before full benchmark".into());
        }
        let mut remaining = scores(&v, 128)?;
        remaining.retain(|k, _| !reviewed.contains_key(k));
        let (mean, lo, hi, _) = paired(&remaining, &base.scores)?;
        state["status"] = json!("completed");
        state["fullBenchmarkNewGames"] = v["newGames"].clone();
        state["afterScreens"] = json!({"games":2*remaining.len(),"pairedMeanDelta":mean,"pairedLowerBound":lo,"pairedUpperBound":hi});
    }
    write_atomic(&official, raw.as_bytes())?;
    if let Some(state) = screen {
        publish(&screen_dir.join("screen.json"), &state)?;
    }
    Ok(())
}
pub fn cli(config: &Config, args: &[String]) -> Result<()> {
    let (wave, s) = parse(args)?;
    let dir = config
        .root
        .join(format!(".full-build/distributed-rl/wave-{wave}"));
    evaluate(config, &dir, wave, &s, |r| {
        let mut args = vec![
            r.candidate.display().to_string(),
            r.craft.display().to_string(),
            r.output.display().to_string(),
            "--label=Craft".into(),
            format!("--first-seed={FIRST}"),
            format!("--games={}", r.games),
            format!("--shards={}", r.games / r.per),
            format!("--workers-per-shard={}", r.workers),
            "--scripted-control".into(),
            "--best-within-kind".into(),
            "--pair-details".into(),
        ];
        if let Some(p) = &s.pool {
            args.push(format!("--boat-pool={}", p.display()));
        }
        if let Some(b) = s.budget {
            args.push(format!("--local-worker-budget={b}"));
        }
        if s.per_vm > 1 {
            args.push(format!("--boat-shards-per-vm={}", s.per_vm));
        }
        if let Some(path) = r.receipts {
            args.push(format!("--shard-receipts={}", path.display()));
        }
        for (on, k) in [
            (s.boat_only, "--boat-only"),
            (s.retained, "--boat-retained-validation"),
            (s.retained, "--boat-validation-timing"),
            (s.dynamic, "--boat-dynamic-shards"),
            (s.audit, "--prep-reversal-audit"),
        ] {
            if on {
                args.push(k.into());
            }
        }
        benchmark::cli(config, &args, false)?;
        read(&r.output.join("report.json"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_checks_mirror_membership_before_bootstrapping() {
        let points: BTreeMap<String, f64> = (0..16)
            .map(|i| {
                (
                    (FIRST + 1_000_000 + 20_000 * (i / 8) + i % 8).to_string(),
                    (i + 1) as f64 / 32.,
                )
            })
            .collect();
        let mut report = json!({"firstSeed":FIRST,"games":32,"seedPairs":16,"pairScores":points});
        let sample = scores(&report, 32).unwrap();
        let baseline = sample.keys().map(|k| (*k, 0.25)).collect();
        let (mean, lower, upper, base) = paired(&sample, &baseline).unwrap();
        assert_eq!(
            (mean, lower, upper, base),
            (0.015625, -0.0546875, 0.08203125, 0.25)
        );
        report["pairScores"]
            .as_object_mut()
            .unwrap()
            .shift_remove(&(FIRST + 1_000_000).to_string());
        report["pairScores"]["0"] = json!(0.5);
        assert!(scores(&report, 32).is_err());
    }
}
