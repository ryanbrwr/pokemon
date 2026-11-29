//! Per-job heartbeat. Shard threads only update counters in memory.
use crate::process::write_atomic;
use serde_json::json;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
thread_local! { static CURRENT: RefCell<Option<Arc<Job>>> = const { RefCell::new(None) }; }

#[derive(Default)]
struct Counts {
    leases: HashMap<String, usize>,
    done: u64,
    reused: u64,
    recent: VecDeque<(Instant, u64)>,
}
pub struct Job {
    name: String,
    kind: &'static str,
    target: AtomicU64,
    started: Instant,
    counts: Mutex<Counts>,
    path: PathBuf,
}
pub struct Monitor {
    pub job: Arc<Job>,
    stop: mpsc::Sender<()>,
    writer: Option<thread::JoinHandle<()>>,
    complete: bool,
}
impl Monitor {
    pub fn start(root: &Path, kind: &'static str, name: String, target: u64) -> Self {
        let id = format!(
            "{}-{}-{}.json",
            timestamp(),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let job = Arc::new(Job {
            name,
            kind,
            target: AtomicU64::new(target),
            started: Instant::now(),
            counts: Mutex::default(),
            path: root.join(".full-build/fleet-live").join(id),
        });
        let (stop, rx) = mpsc::channel();
        let background = job.clone();
        let writer = thread::spawn(move || {
            loop {
                background.publish("Running");
                if rx.recv_timeout(Duration::from_secs(2)) != Err(mpsc::RecvTimeoutError::Timeout) {
                    break;
                }
            }
        });
        Self {
            job,
            stop,
            writer: Some(writer),
            complete: false,
        }
    }
    pub fn finish(mut self) {
        self.complete = true;
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        self.job.publish(if self.complete {
            "Complete"
        } else {
            "Interrupted"
        });
    }
}
pub fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Job {
    pub fn set_target(&self, n: u64) {
        self.target.store(n, Ordering::Relaxed);
    }
    pub fn record(&self, n: u64, reused: bool) {
        let mut c = self.counts.lock().unwrap();
        c.done += n;
        if reused {
            c.reused += n;
        } else {
            c.recent.push_back((Instant::now(), n));
        }
    }
    pub fn observe<T>(self: &Arc<Self>, f: impl FnOnce() -> T) -> T {
        CURRENT.with(|slot| {
            let previous = slot.replace(Some(self.clone()));
            let result = f();
            slot.replace(previous);
            result
        })
    }
    fn publish(&self, state: &str) {
        let mut c = self.counts.lock().unwrap();
        while c
            .recent
            .front()
            .is_some_and(|(t, _)| t.elapsed() >= Duration::from_secs(60))
        {
            c.recent.pop_front();
        }
        let seconds = self.started.elapsed().as_secs_f64();
        let rate = c.recent.iter().map(|(_, n)| n).sum::<u64>() as f64 / seconds.clamp(1., 60.);
        let target = self.target.load(Ordering::Relaxed);
        let remaining = target.saturating_sub(c.done);
        let eta = if state == "Complete" {
            Some(0.)
        } else if state == "Running" && rate > 0. && remaining > 0 {
            Some((remaining as f64 / rate).ceil())
        } else {
            None
        };
        let row = json!({"name":self.name,"kind":self.kind,"state":state,"updated":timestamp(),"seconds":seconds,"workers":c.leases.len(),"games":c.done,"cached":c.reused,"target":target,"rate":rate,"eta":eta});
        drop(c);
        if let Err(e) = write_atomic(&self.path, &serde_json::to_vec(&row).unwrap()) {
            eprintln!("fleet heartbeat: {e}");
        }
    }
}
pub struct Lease(Arc<Job>, String);
pub fn lease(id: &str) -> Option<Lease> {
    CURRENT.with(|slot| {
        slot.borrow().as_ref().map(|job| {
            *job.counts
                .lock()
                .unwrap()
                .leases
                .entry(id.into())
                .or_default() += 1;
            Lease(job.clone(), id.into())
        })
    })
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut counts = self.0.counts.lock().unwrap();
        if let Some(n) = counts.leases.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                counts.leases.remove(&self.1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simultaneous_shards_on_one_vm_count_once_and_cache_hits_do_not_raise_rate() {
        let dir = std::env::temp_dir().join(format!("pac-monitor-test-{}", std::process::id()));
        let monitor = Monitor::start(&dir, "Evaluation", "test".into(), 16);
        let path = monitor.job.path.clone();
        monitor.job.observe(|| {
            let _a = lease("first");
            let b = lease("first");
            let _c = lease("second");
            drop(b);
            monitor.job.record(8, true);
            let counts = monitor.job.counts.lock().unwrap();
            assert_eq!(counts.leases.len(), 2);
            assert_eq!(counts.done, 8);
            assert!(counts.recent.is_empty());
        });
        monitor.job.record(8, false);
        monitor.finish();
        let row: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(row["workers"], 0);
        assert_eq!(row["games"], 16);
        assert_eq!(row["state"], "Complete");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
