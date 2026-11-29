//! Fixed-candidate mirrored self-play and worker-local simulation state.
use crate::{
    enums::Pkm,
    game::driver::GameConfig,
    policy::Policy,
    training::write_checkpoint,
    worker::{
        lobby,
        schedule::{validation_report, validation_seats},
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn entrant(path: &Path, id: &str) -> Result<(Policy, Value), String> {
    let input: Value =
        serde_json::from_slice(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
            .map_err(|e| e.to_string())?;
    let policy = Policy::from_value(&input)?;
    let mut settings = Policy::optional_settings();
    settings.extend(input.as_object().unwrap().clone());
    Ok((policy, json!({"id":id,"policy":settings})))
}
pub fn config() -> Result<GameConfig, String> {
    let mut config = GameConfig::default();
    let path = std::env::var_os("PAC_FULL_RATING_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| ".training-rating.json".into());
    match fs::read(&path) {
        Ok(bytes) => {
            let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if v["games"].as_f64().is_some_and(|n| n.fract() == 0.)
                && v["settled"].is_array()
                && let Some(rating) = v["rating"].as_f64()
            {
                config.seats[0].elo = rating;
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    let mut calendar = std::mem::MaybeUninit::<libc::tm>::uninit();
    // localtime_r writes into this caller's buffer, so parallel workers never share a tm.
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    if unsafe { libc::localtime_r(&now, calendar.as_mut_ptr()) }.is_null() {
        return Err("cannot read local season".into());
    }
    let calendar = unsafe { calendar.assume_init() };
    let date = (calendar.tm_mon + 1) * 100 + calendar.tm_mday;
    config.seasonal_deerling = match date {
        320..=621 => Pkm::DEERLING_SPRING,
        622..=922 => Pkm::DEERLING_SUMMER,
        923..=1220 => Pkm::DEERLING_AUTUMN,
        _ => Pkm::DEERLING_WINTER,
    };
    Ok(config)
}

pub struct Settings {
    interventions:super::interventions::Config,
    candidate: PathBuf,
    opponent: Option<PathBuf>,
    seed: i64,
    games: usize,
    workers: usize,
    output: PathBuf,
    book: Option<PathBuf>,
    limit: usize,
    capture: bool,
    explore: f64,
    captures: super::metrics::Options,
}
impl Settings {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut interventions=super::interventions::Config::default();
        let mut captures = super::metrics::Options::default();
        let mut book = None;
        let mut limit = 0;
        let mut capture = false;
        let mut explore = 0.;
        let mut candidate = None;
        let mut opponent = None;
        let mut seed = 8200;
        let mut games = 20usize;
        let mut workers = 8usize;
        let mut output = PathBuf::from(".full-build/self-play");
        for arg in args {
            if captures.argument(arg) {
                continue;
            }
            if arg == "--capture-value-states" {
                capture = true;
                continue;
            }
            let (key, value) = arg
                .split_once('=')
                .ok_or_else(|| format!("unknown validation argument {arg}"))?;
            if interventions.argument(key,value)?{continue;}
            match key {
                "--candidate" => candidate = Some(PathBuf::from(value)),
                "--spending-book" => book = Some(PathBuf::from(value)),
                "--spending-limit" => {
                    limit = value.parse().map_err(|_| "invalid spending limit")?
                }
                "--explore-spending" => {
                    explore = value.parse().map_err(|_| "invalid exploration")?
                }
                "--opponent" => opponent = Some(PathBuf::from(value)),
                "--seed" => seed = value.parse().map_err(|_| "invalid seed")?,
                "--validation-games" => {
                    games = value.parse().map_err(|_| "invalid validation-games")?
                }
                "--workers" => workers = value.parse().map_err(|_| "invalid workers")?,
                "--output" => output = PathBuf::from(value),
                _ => return Err(format!("unsupported validation argument {arg}")),
            }
        }
        captures.validate_craft(false,opponent.is_some(),1.,0)?;
        if games == 0 || games > 200 || games % 2 != 0 || workers == 0 || workers > 24 {
            return Err("invalid validation schedule size".into());
        }
        if !(0.0..=1.).contains(&explore)
            || explore != 0. && !capture
            || limit > 0 && book.is_none()
        {
            return Err("invalid spending capture or evaluator".into());
        }
        Ok(Self {
            interventions,
            candidate: candidate.ok_or("candidate is required")?,
            opponent,
            seed,
            games,
            workers,
            output,
            book,
            limit,
            capture,
            explore,
            captures,
        })
    }
}
pub fn run(args: &[String]) -> Result<Value, String> {
    use super::{
        actors::Actors,
        spending::{Book, Spending},
    };
    let Settings {
        interventions,
        candidate,
        opponent,
        seed,
        games,
        workers,
        output,
        book,
        limit,
        capture,
        explore,
        captures,
    } = Settings::parse(args)?;
    let (candidate, mut cv) = entrant(&candidate, "challenger")?;
    let (opponent, ov) = if let Some(path) = opponent {
        entrant(&path, "incumbent")?
    } else {
        let p = Policy::default();
        let v = json!({"id":"baseline","policy":p.to_value()});
        (p, v)
    };
    let book = book.as_ref().map(|path| Book::read(path)).transpose()?;
    if let Some((_, v)) = &book {
        cv["spendingBook"] = v.clone();
        if limit > 0 {
            cv["spendingLimit"] = json!(limit);
        }
    }
    interventions.annotate(&mut cv);
    let config = config()?;
    let mut results = super::schedule::parallel(games, workers, &config, |i, cfg| {
        let match_seed = seed + 1_000_000 + (if capture { i } else { i / 2 }) as i64;
        let (_, group) = validation_seats(match_seed - 1_000_000 - (i / 2) as i64, i);
        let seats = group.map(|b| {
            if b {
                ("challenger", &candidate)
            } else {
                (ov["id"].as_str().unwrap(), &opponent)
            }
        });
        let mut hooks = Spending::new(match_seed);
        hooks.capture = capture.then_some(explore);
        hooks.book = book.as_ref().map(|(book, _)| book);
        hooks.remaining = group
            .map(|b| (b && book.is_some()).then_some(if limit == 0 { usize::MAX } else { limit }));
        lobby::run_with_hooks(
            cfg,
            match_seed,
            seats,
            &mut Actors {
                interventions:super::interventions::State::new(interventions,group),
                captures,
                ..Actors::default()
            },
            &mut hooks,
        )
    })?;
    fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    if capture {
        use std::io::{BufWriter, Write};
        let pending = output.join("value-states.pending");
        let mut compressed = flate2::write::GzEncoder::new(
            BufWriter::new(fs::File::create(&pending).map_err(|e| e.to_string())?),
            flate2::Compression::new(6),
        );
        let mut line = |v: &Value| -> Result<(), String> {
            compressed
                .write_all(&crate::training::js_json(v, false)?)
                .and_then(|_| compressed.write_all(b"\n"))
                .map_err(|e| e.to_string())
        };
        line(&json!({"format":1,"vocabulary":super::value::value_vocabulary(),"explore":explore}))?;
        for result in &mut results {
            line(
                &json!({"seed":result.seed,"order":result.order,"states":result.before_order.shift_remove("valueStates").unwrap()}),
            )?;
        }
        compressed
            .finish()
            .and_then(|mut f| f.flush())
            .map_err(|e| e.to_string())?;
        fs::rename(pending, output.join("value-states.jsonl.gz")).map_err(|e| e.to_string())?;
    }
    let mut report = validation_report(&cv, &ov, &results)?;
    if book.is_some() {
        let points = report["validation"][0]["pairPoints"].as_array().unwrap();
        let pairs: Vec<_> = points
            .chunks_exact(2)
            .map(|p| (p[0].as_f64().unwrap() + p[1].as_f64().unwrap()) / 32.)
            .collect();
        let mut rng = crate::js::Rng::new(seed as i32 ^ 0x13aa);
        let mut distribution: Vec<_> = (0..4000)
            .map(|_| {
                pairs
                    .iter()
                    .map(|_| pairs[(rng.next() * pairs.len() as f64) as usize])
                    .sum::<f64>()
                    / pairs.len() as f64
            })
            .collect();
        distribution.sort_by(f64::total_cmp);
        report["spendingInterval"] = json!([distribution[100], distribution[3900]]);
        if distribution[100] <= 0.5 {
            report["promoted"] = json!(false);
            report["champion"] = ov;
        }
    }
    write_checkpoint(&output.join("validation.json"), &report)?;
    if book.is_none() {
        write_checkpoint(&output.join("champion.json"), &report["champion"]["policy"])?;
        write_checkpoint(&output.join("challenger.json"), &cv["policy"])?;
    }
    Ok(
        json!({"games":games,"pairScore":report["validation"][0]["pairScore"],"promoted":report["promoted"]}),
    )
}
