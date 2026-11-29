//! Replay one decision log or a sorted directory of games on a single Rust worker.
use flate2::{Compression, read::MultiGzDecoder, write::GzEncoder};
use pac_sim::game::driver::{GameConfig, replay, replay_with_trace};
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn write_trace(
    reader: BufReader<Box<dyn Read>>,
    output: &Path,
    name: &str,
    config: &GameConfig,
) -> Result<(bool, f64, f64), Box<dyn Error>> {
    let temp = output.join(format!("{name}.trace.jsonl.{}.tmp", std::process::id()));
    let result = (|| {
        let mut encoder =
            GzEncoder::new(BufWriter::new(File::create(&temp)?), Compression::default());
        let result = replay(reader, &mut encoder, name, config)?;
        encoder.finish()?.flush()?;
        fs::rename(&temp, output.join(format!("{name}.trace.jsonl.gz")))?;
        Ok(result)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn run() -> Result<bool, Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: game-replay LOG_OR_DIR --out=DIR | --summary";
    let input = PathBuf::from(args.next().ok_or(usage)?);
    let option = args.next().ok_or(usage)?;
    let output = if option == "--summary" {
        None
    } else {
        let dir = PathBuf::from(
            option
                .strip_prefix("--out=")
                .filter(|s| !s.is_empty())
                .ok_or(usage)?,
        );
        fs::create_dir_all(&dir)?;
        Some(dir)
    };
    if args.next().is_some() {
        return Err(usage.into());
    }
    let mut paths = if input.is_dir() {
        fs::read_dir(input)?
            .map(|e| e.map(|f| f.path()))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec![input]
    };
    paths.retain(|p| {
        p.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.ends_with(".log.jsonl.gz") || s.ends_with(".log.jsonl"))
    });
    paths.sort();
    if paths.is_empty() {
        return Err("no decision logs found".into());
    }
    let mut config = GameConfig::default();
    let mut all_ok = true;
    let mut stdout = io::stdout().lock();
    for path in paths {
        let file = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("non-UTF8 filename")?;
        let name = file.trim_end_matches(".gz").trim_end_matches(".log.jsonl");
        let source = File::open(&path)?;
        let stream: Box<dyn Read> = if file.ends_with(".gz") {
            Box::new(MultiGzDecoder::new(BufReader::new(source)))
        } else {
            Box::new(source)
        };
        let reader = BufReader::new(stream);
        let (ok, id, seed) = if let Some(dir) = &output {
            write_trace(reader, dir, name, &config)?
        } else {
            replay_with_trace(reader, &mut stdout, name, &config, false)?
        };
        config.matter_next_id = id;
        config.matter_seed = seed;
        all_ok &= ok;
        eprintln!("{name}: {}", if ok { "ok" } else { "diverged" });
    }
    Ok(all_ok)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
