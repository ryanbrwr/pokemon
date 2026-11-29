//! Four synchronized training branches and an independent frozen-winner evaluation.
use pac_fleet::{
    boat::Config,
    process::{Result, digest, write_atomic},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
fn read(p: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
fn save(p: &Path, v: &Value) -> Result<()> {
    let mut b = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    b.push(b'\n');
    write_atomic(p, &b)
}
fn wait(p: &Path, cancel: &AtomicBool) -> Result<()> {
    while fs::metadata(p).map_or(true, |m| m.len() == 0) {
        if cancel.load(Ordering::Acquire) {
            return Err(format!("producer failed before {} was ready", p.display()));
        }
        thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}
struct Run<'a> {
    cfg: &'a Config,
    dir: PathBuf,
    out: PathBuf,
    registry: PathBuf,
    base: String,
    base_wave: u64,
    first: u64,
    prior: u64,
    seed: i64,
    fleet: PathBuf,
    worker: PathBuf,
    trainer: PathBuf,
}
fn arg(p: &Path) -> String {
    p.display().to_string()
}
impl Run<'_> {
    fn execute(&self, bin: &Path, args: &[String], log: &Path) -> Result<()> {
        let output = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .map_err(|e| e.to_string())?;
        let status = Command::new(bin)
            .current_dir(&self.cfg.root)
            .args(args)
            .stdout(Stdio::from(output.try_clone().map_err(|e| e.to_string())?))
            .stderr(Stdio::from(output))
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!(
                "{} failed for {} (see {})",
                bin.display(),
                args[0],
                log.display()
            ));
        }
        Ok(())
    }
    fn checkpoint(&self, w: u64) -> PathBuf {
        self.dir.join(format!("checkpoint-{w}.json"))
    }
    fn pool(&self, w: u64) -> PathBuf {
        self.dir.join(format!("wave-{w}/active-boat.json"))
    }
    fn compare(&self, w: u64, out: &Path, seed: u64, log: &Path) -> Result<()> {
        self.execute(
            &self.fleet,
            &[
                "compare-checkpoints".into(),
                arg(&self.checkpoint(w)),
                self.base.clone(),
                arg(out),
                "--label".into(),
                format!("Wave {}", self.base_wave),
                "--first-seed".into(),
                seed.to_string(),
                "--games".into(),
                "128".into(),
                "--shards".into(),
                "32".into(),
                "--boat-pool".into(),
                arg(&self.pool(w)),
                "--best-within-kind".into(),
                "--control-best-within-kind".into(),
            ],
            log,
        )
    }
    fn branch(&self, i: u64, pool: Option<&str>) -> Result<()> {
        let w = self.first + i;
        let folder = self.dir.join(format!("wave-{w}"));
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let log = self.out.join(format!("{w}.log"));
        let previous = folder.join("previous.json");
        save(
            &previous,
            &json!({"label":format!("Wave {}",self.base_wave)}),
        )?;
        let mut cmd = vec![
            "train-wave".into(),
            w.to_string(),
            self.base.clone(),
            arg(&self.checkpoint(16)),
            self.seed.to_string(),
            "--boat".into(),
            "--boat-only".into(),
            "--parallel-shards".into(),
            "32".into(),
            "--require-incumbent".into(),
            arg(&self.registry),
            "--reuse-boat-wave".into(),
            (if i == 0 { self.prior } else { self.first }).to_string(),
        ];
        if let Some(p) = pool {
            cmd.extend(["--share-boat-pool".into(), "--boat-pool".into(), p.into()]);
        }
        if i != 3 {
            cmd.push("--sparring-best-within-kind".into());
        }
        if i == 1 {
            cmd.extend(["--actor-scale".into(), "3".into()]);
        }
        if i == 2 {
            cmd.extend(["--placement-trace".into(), ".94".into()]);
        }
        self.execute(&self.fleet, &cmd, &log)?;
        let target = self.out.join(format!("wave-{w}"));
        self.compare(w, &target, 68919811, &log)?;
        write_atomic(
            &previous,
            &fs::read(target.join("report.json")).map_err(|e| e.to_string())?,
        )
    }
    fn winners(&self, w: u64) -> Result<()> {
        let capture = w + 11;
        let folder = self.dir.join(format!("finals-{capture}"));
        let cohort = folder.join("cohort-winners-256");
        fs::create_dir_all(&cohort).map_err(|e| e.to_string())?;
        let eval = self.dir.join(format!("eval-{capture}"));
        fs::create_dir_all(&eval).map_err(|e| e.to_string())?;
        let model = self.checkpoint(w);
        let best = std::env::var("PAC_BEST_WITHIN_KIND").as_deref() == Ok("1");
        save(
            &folder.join("plan.json"),
            &json!({"label":format!("Wave {w} · 1,024-game checkpoint"),"control":"Craft","nativeGames":32,"checkpointSha256":digest(&model)?,"actionInterfaceSha256":digest(&self.cfg.root.join("full-match/room.ts"))?,"bestWithinKind":best,"trainingWave":w,"fullActions":true,"writeCraftPlacement":true,"plannedShards":2,"gamesPerShard":16,"anchorCount":8}),
        )?;
        let files = thread::scope(|scope| {
            let tasks=[68318301,68338301].map(|seed|{let folder=&folder;let model=&model;scope.spawn(move||{
                let out=folder.join(format!("lobby-{seed}"));let mut args=vec!["--rl-full-actions".into(),format!("--rl-eval={}",model.display()),"--opponent=full-match/benchmark/practice-policy.json".into(),format!("--seed={seed}"),"--validation-games=16".into(),"--workers=5".into(),"--capture-finals".into(),format!("--output={}",out.display())];
                if best{args.push("--rl-eval-best-within-kind".into());}
                let log=folder.join(format!("capture-{seed}.log"));self.execute(&self.worker,&args,&log)?;let p=out.join("validation.json");let v=read(&p)?;let rows=v["validation"][0]["results"].as_array().ok_or("missing finals results")?;
                if rows.len()!=16 || rows.iter().any(|g|g["finalBoards"].as_array().map(Vec::len)!=Some(8)){return Err("incomplete finals capture".into())}
                let file=folder.join(format!("validation-{seed}.json"));write_atomic(&file,&fs::read(p).map_err(|e|e.to_string())?)?;
                let mut seeds=vec![];for g in rows{if !seeds.contains(&g["seed"]){seeds.push(g["seed"].clone())}}
                use std::io::Write;writeln!(fs::OpenOptions::new().append(true).open(&log).map_err(|e|e.to_string())?,"PAC_RESULT={}",json!({"games":16,"pairPoints":v["validation"][0]["pairPoints"],"seeds":seeds})).map_err(|e|e.to_string())?;Ok(file)
            })});
            tasks
                .into_iter()
                .map(|t| t.join().map_err(|_| "finals capture panicked")?)
                .collect::<Result<Vec<_>>>()
        })?;
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(eval.join("label.txt"))
            .map_err(|e| e.to_string())?;
        let fixture = self
            .cfg
            .root
            .join("full-match/benchmark/recorded-ranked-winners-256.json");
        let records = read(&fixture)?;
        if !records
            .as_array()
            .is_some_and(|a| a.len() == 256 && a.iter().all(|r| r["place"] == 1))
            || digest(&fixture)?
                != read(&fixture.with_extension("provenance.json"))?["fixtureSha256"]
        {
            return Err("frozen winner fixture failed integrity check".into());
        }
        save(
            &cohort.join("plan.json"),
            &json!({"label":"Recorded winners","anchorCount":256,"control":"Craft","nativeGames":32}),
        )?;
        save(
            &cohort.join("score-submitted.json"),
            &json!({"state":"running"}),
        )?;
        let mut args = vec![
            "--final-board-sidecar".into(),
            arg(&fixture),
            "--winners-only".into(),
            "--min-elo=0".into(),
            "--winners-per-board=16".into(),
            "--workers=8".into(),
            format!("--output={}", cohort.join("score.json").display()),
        ];
        args.extend(files.iter().map(|p| arg(p)));
        self.execute(&self.trainer, &args, &cohort.join("score.log"))
    }
}
pub fn run(cfg: &Config, args: &[String]) -> Result<()> {
    if !(3..=4).contains(&args.len()) {
        return Err("provide FIRST_WAVE PRIOR_WAVE SEED [RETAINED_POOL]".into());
    }
    let first = args[0].parse::<u64>().map_err(|_| "invalid first wave")?;
    let prior = args[1]
        .parse::<u64>()
        .map_err(|_| "invalid previous wave")?;
    let seed = args[2].parse::<i64>().map_err(|_| "invalid seed")?;
    let dir = cfg.root.join(".full-build/distributed-rl");
    let registry = dir.join("incumbent.json");
    let cancel = AtomicBool::new(false);
    wait(&dir.join(format!("checkpoint-{prior}.json")), &cancel)?;
    let state = read(&registry)?;
    let out = dir.join(format!("tournament-{first}"));
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let binary = |key: &str, name: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .unwrap_or_else(|| cfg.root.join("sim-rs/target/release").join(name))
    };
    let run = Run {
        cfg,
        dir,
        out,
        registry,
        base: state["checkpoint"]
            .as_str()
            .ok_or("invalid incumbent")?
            .into(),
        base_wave: state["wave"].as_u64().ok_or("invalid incumbent wave")?,
        first,
        prior,
        seed,
        fleet: std::env::var_os("PAC_FLEET_BIN")
            .map(PathBuf::from)
            .unwrap_or(std::env::current_exe().map_err(|e| e.to_string())?),
        worker: binary("PAC_WORKER", "pac-worker"),
        trainer: binary("PAC_TRAIN_BIN", "pac-train"),
    };
    let branch = |i, pool: Option<String>| {
        let result = run.branch(i, pool.as_deref());
        if result.is_err() {
            cancel.store(true, Ordering::Release);
        }
        result
    };
    let shared = args.get(3).filter(|s| !s.is_empty()).cloned();
    thread::scope(|scope| {
        let one = scope.spawn(|| branch(0, shared.clone()));
        let pool = match &shared {
            Some(p) => p.clone(),
            None => {
                let p = run.pool(first);
                wait(&p, &cancel)?;
                arg(&p)
            }
        };
        let others = (1..4)
            .map(|i| {
                let p = pool.clone();
                let branch = &branch;
                scope.spawn(move || branch(i, Some(p)))
            })
            .collect::<Vec<_>>();
        let winners = scope.spawn(|| {
            for w in first..first + 4 {
                wait(&run.checkpoint(w), &cancel)?;
                run.winners(w)?;
            }
            Ok::<_, String>(())
        });
        for task in std::iter::once(one).chain(others) {
            task.join().map_err(|_| "tournament branch panicked")??;
        }
        let mut eligible = vec![];
        for w in first..first + 4 {
            let report = read(&run.out.join(format!("wave-{w}/report.json")))?;
            if report["interval95"][0].as_f64().is_some_and(|v| v > 0.5) {
                eligible.push((
                    report["score"].as_f64().ok_or("invalid contender score")?,
                    w,
                ));
            }
        }
        eligible.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let result = if let Some((_, w)) = eligible.last() {
            let dest = run.out.join("confirmation");
            run.compare(*w, &dest, 69019811, &run.out.join("confirmation.log"))?;
            crate::promotion::incumbent(&[
                arg(&run.registry),
                arg(&run.checkpoint(*w)),
                "--wave".into(),
                w.to_string(),
                "--report".into(),
                arg(&dest.join("report.json")),
            ])?
        } else {
            json!({"promoted":false,"incumbentWave":run.base_wave})
        };
        save(&run.out.join("promotion.json"), &result)?;
        winners.join().map_err(|_| "winner evaluation panicked")?
    })
}
