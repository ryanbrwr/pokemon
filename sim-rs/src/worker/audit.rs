//! Optional native policy trace used to compare worker match decisions to the recorded oracle.
use crate::game::{Game, driver::checkpoint_hash, io::snapshot::snapshot};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs::{self, File},
    io::{BufWriter, Write},
    path::PathBuf,
};
thread_local! {static TRACE:RefCell<Option<BufWriter<File>>>=const{RefCell::new(None)};}
pub(super) fn begin(seed: i64, labels: &[(&str, &crate::policy::Policy)]) -> Result<(), String> {
    TRACE.with(|trace| {
        *trace.borrow_mut() = None;
        if let Some(dir) = std::env::var_os("PAC_WORKER_TRACE") {
            let dir = PathBuf::from(dir);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let tag = labels
                .iter()
                .map(|(id, _)| id.chars().next().unwrap_or('_'))
                .collect::<String>();
            let path = dir.join(format!("{seed}-{tag}.jsonl"));
            *trace.borrow_mut() = Some(BufWriter::new(
                File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?,
            ));
        }
        Ok(())
    })
}
pub(super) fn record(g: &Game, event: impl FnOnce() -> Value) {
    TRACE.with(|trace| {
        if let Some(out) = &mut *trace.borrow_mut() {
            let data = json!([
                event(),
                g.state.stage_level,
                g.state.phase as u32,
                g.world.rng.calls,
                g.world.uuid_counter
            ]);
            writeln!(out, "{data}").expect("write worker audit");
        }
    });
}
pub(super) fn checkpoint(g: &Game, label: &str) {
    record(g, || json!([label, checkpoint_hash(&snapshot(g, ""))]));
}
pub(super) fn finish() {
    TRACE.with(|trace| *trace.borrow_mut() = None);
}
