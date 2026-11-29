//! Zero-copy `/dev/shm` batched GPU inference client for pure-Rust rollout workers.
//!
//! Multiple CPU worker threads submit chunks of `SlotOutput` observations into a shared
//! queue; a dedicated batcher thread packs them densely into `/dev/shm`, pings the
//! companion `gpu_infer_server.py` over a Unix domain socket, and wakes each worker with
//! its sampled `(action, log_prob, value, steer)` tuples.

use crate::worker::batch_env::{
    ACTION_FEAT_DIM, ENTITY_DIM, GLOBAL_DIM, MAX_ACTIONS, MAX_ENTITIES, SlotOutput,
};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

const SHM_BYTES: usize = 128 * 1024 * 1024;

#[inline]
fn align64(n: usize) -> usize {
    (n + 63) & !63
}

#[derive(Clone, Copy, Default)]
pub struct GpuInferOut {
    pub action: usize,
    pub log_prob: f32,
    pub value: f32,
    pub steer: [f32; 2],
}

struct PendingChunk {
    /// Raw pointers into the calling worker thread's stack/heap slots. Safe because the
    /// worker blocks on `reply` until the batcher finishes copying out of `slots`.
    slots: Vec<*const SlotOutput>,
    mask_moves: Vec<bool>,
    greedy: bool,
    temperature: f32,
    reply: Arc<(Mutex<Option<Result<Vec<GpuInferOut>, String>>>, Condvar)>,
}

unsafe impl Send for PendingChunk {}

struct QueueState {
    chunks: Vec<PendingChunk>,
    queued_items: usize,
    shutdown: bool,
}

struct ShmRegion {
    ptr: *mut u8,
    len: usize,
}

unsafe impl Send for ShmRegion {}

impl ShmRegion {
    fn open(path: &Path) -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("open shm {}: {e}", path.display()))?;
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                SHM_BYTES,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(format!("mmap {} failed", path.display()));
        }
        Ok(Self {
            ptr: ptr as *mut u8,
            len: SHM_BYTES,
        })
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for ShmRegion {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr as *mut libc::c_void, self.len);
        }
    }
}

pub struct GpuBatchClient {
    queue: Arc<(Mutex<QueueState>, Condvar)>,
    active_workers: Arc<AtomicUsize>,
    closed: AtomicBool,
    batcher: Mutex<Option<thread::JoinHandle<()>>>,
}

impl GpuBatchClient {
    pub fn connect(
        sock_path: &Path,
        shm_path: &Path,
        max_batch: usize,
        n_workers: usize,
    ) -> Result<Arc<Self>, String> {
        let mut stream = UnixStream::connect(sock_path)
            .map_err(|e| format!("connect {}: {e}", sock_path.display()))?;
        let mut shm = ShmRegion::open(shm_path)?;
        let queue = Arc::new((
            Mutex::new(QueueState {
                chunks: Vec::new(),
                queued_items: 0,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let active_workers = Arc::new(AtomicUsize::new(n_workers));
        let max_batch = max_batch.clamp(1, 1024);

        let q_bg = Arc::clone(&queue);
        let aw_bg = Arc::clone(&active_workers);
        let handle = thread::Builder::new()
            .name("pac-gpu-batcher".into())
            .spawn(move || {
                batcher_loop(&mut stream, &mut shm, &q_bg, &aw_bg, max_batch);
            })
            .map_err(|e| format!("spawn gpu batcher: {e}"))?;

        Ok(Arc::new(Self {
            queue,
            active_workers,
            closed: AtomicBool::new(false),
            batcher: Mutex::new(Some(handle)),
        }))
    }

    /// Submit a slice of observations from one worker thread and block until the GPU
    /// returns the sampled actions, log-probs, values, and continuous steering.
    pub fn infer_chunk(
        &self,
        slots: &[&SlotOutput],
        mask_moves: &[bool],
        greedy: bool,
        temperature: f32,
    ) -> Result<Vec<GpuInferOut>, String> {
        if slots.is_empty() {
            return Ok(Vec::new());
        }
        let reply = Arc::new((Mutex::new(None), Condvar::new()));
        let chunk = PendingChunk {
            slots: slots.iter().map(|s| *s as *const SlotOutput).collect(),
            mask_moves: mask_moves.to_vec(),
            greedy,
            temperature,
            reply: Arc::clone(&reply),
        };
        {
            let (lock, cv) = &*self.queue;
            let mut st = lock.lock().unwrap();
            st.queued_items += chunk.slots.len();
            st.chunks.push(chunk);
            cv.notify_one();
        }
        let (rlock, rcv) = &*reply;
        let mut guard = rlock.lock().unwrap();
        while guard.is_none() {
            guard = rcv.wait(guard).unwrap();
        }
        guard.take().unwrap()
    }

    pub fn worker_done(&self) {
        self.active_workers.fetch_sub(1, Ordering::AcqRel);
        let (lock, cv) = &*self.queue;
        let _g = lock.lock().unwrap();
        cv.notify_one();
    }

    pub fn shutdown(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        {
            let (lock, cv) = &*self.queue;
            let mut st = lock.lock().unwrap();
            st.shutdown = true;
            cv.notify_all();
        }
        if let Some(h) = self.batcher.lock().unwrap().take() {
            let _ = h.join();
        }
    }
}

impl Drop for GpuBatchClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn batcher_loop(
    stream: &mut UnixStream,
    shm: &mut ShmRegion,
    queue: &(Mutex<QueueState>, Condvar),
    active_workers: &AtomicUsize,
    max_batch: usize,
) {
    let mut res_buf = Vec::<u8>::with_capacity(max_batch * 20);
    let wait_budget = Duration::from_micros(400);

    loop {
        let batch: Vec<PendingChunk> = {
            let (lock, cv) = queue;
            let mut st = lock.lock().unwrap();
            while st.chunks.is_empty() && !st.shutdown {
                st = cv.wait(st).unwrap();
            }
            if st.chunks.is_empty() && st.shutdown {
                break;
            }
            // Wait briefly for peer workers to arrive so the GPU gets a full batch,
            // but fire immediately once every active worker is waiting or we hit max_batch.
            let deadline = Instant::now() + wait_budget;
            loop {
                let aw = active_workers.load(Ordering::Acquire);
                if st.queued_items >= max_batch || st.chunks.len() >= aw || st.shutdown {
                    break;
                }
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (next_st, timeout) = cv.wait_timeout(st, deadline - now).unwrap();
                st = next_st;
                if timeout.timed_out() {
                    break;
                }
            }
            // Take chunks up to max_batch (always at least 1 chunk).
            let mut taken = Vec::new();
            let mut count = 0usize;
            while !st.chunks.is_empty() {
                let next_len = st.chunks[0].slots.len();
                if !taken.is_empty() && count + next_len > max_batch {
                    break;
                }
                let c = st.chunks.remove(0);
                count += c.slots.len();
                st.queued_items -= c.slots.len();
                taken.push(c);
            }
            taken
        };

        let result = dispatch_batch(stream, shm, &batch, &mut res_buf);
        match result {
            Ok(all_out) => {
                let mut offset = 0usize;
                for c in batch {
                    let n = c.slots.len();
                    let slice = all_out[offset..offset + n].to_vec();
                    offset += n;
                    let (rlock, rcv) = &*c.reply;
                    *rlock.lock().unwrap() = Some(Ok(slice));
                    rcv.notify_one();
                }
            }
            Err(err) => {
                for c in batch {
                    let (rlock, rcv) = &*c.reply;
                    *rlock.lock().unwrap() = Some(Err(err.clone()));
                    rcv.notify_one();
                }
            }
        }
    }
}

fn dispatch_batch(
    stream: &mut UnixStream,
    shm: &mut ShmRegion,
    batch: &[PendingChunk],
    res_buf: &mut Vec<u8>,
) -> Result<Vec<GpuInferOut>, String> {
    let b: usize = batch.iter().map(|c| c.slots.len()).sum();
    let mut max_e = 1usize;
    let mut max_a = 1usize;
    let greedy = batch[0].greedy;
    let temperature = batch[0].temperature;

    for c in batch {
        for &ptr in &c.slots {
            let slot = unsafe { &*ptr };
            let ne = (slot.entity_count.max(0) as usize).min(MAX_ENTITIES);
            let na = (slot.action_count.max(0) as usize).min(MAX_ACTIONS);
            if ne > max_e {
                max_e = ne;
            }
            if na > max_a {
                max_a = na;
            }
        }
    }

    let o0 = 0usize;
    let o1 = align64(o0 + b * GLOBAL_DIM * 4);
    let o2 = align64(o1 + b * max_e * ENTITY_DIM * 4);
    let o3 = align64(o2 + b * max_e);
    let o4 = align64(o3 + b * max_e);
    let o5 = align64(o4 + b * max_a * ACTION_FEAT_DIM * 4);
    let o6 = align64(o5 + b * max_a);
    let o7 = align64(o6 + b * max_a * 2);
    let o8 = align64(o7 + b * max_a);
    let total = align64(o8 + b * max_a);
    if total > shm.len {
        return Err(format!("batch shm overflow: {total} > {}", shm.len));
    }

    let raw = shm.as_mut_slice();
    // Zero small mask/index regions; floats for unused rows are masked out by entity_mask/action_mask.
    raw[o2..o3].fill(0xFF); // entity_group = -1
    raw[o3..o4].fill(0);    // entity_mask = 0
    raw[o5..o6].fill(0xFF); // action_kind = -1
    raw[o6..o7].fill(0xFF); // action_entity_idx = -1
    raw[o7..o8].fill(0xFF); // action_target_hex = -1
    raw[o8..o8 + b * max_a].fill(0); // action_mask = 0

    let mut row = 0usize;
    for c in batch {
        for (&ptr, &mask_move) in c.slots.iter().zip(c.mask_moves.iter()) {
            let slot = unsafe { &*ptr };
            let ne = (slot.entity_count.max(0) as usize).min(MAX_ENTITIES);
            let na = (slot.action_count.max(0) as usize).min(MAX_ACTIONS);

            // 1. global_obs
            let g_dst = &mut raw[o0 + row * GLOBAL_DIM * 4..o0 + (row + 1) * GLOBAL_DIM * 4];
            let g_src = unsafe {
                std::slice::from_raw_parts(slot.global.as_ptr() as *const u8, GLOBAL_DIM * 4)
            };
            g_dst.copy_from_slice(g_src);

            // 2. entities + group + mask
            if ne > 0 {
                let e_bytes = ne * ENTITY_DIM * 4;
                let e_base = o1 + row * max_e * ENTITY_DIM * 4;
                let e_src = unsafe {
                    std::slice::from_raw_parts(slot.entities.as_ptr() as *const u8, e_bytes)
                };
                raw[e_base..e_base + e_bytes].copy_from_slice(e_src);
                // Zero-pad unused entity feature rows only if needed? Masked by entity_mask,
                // but zeroing prevents NaN if garbage was in shm from a previous run.
                let row_e_bytes = max_e * ENTITY_DIM * 4;
                if e_bytes < row_e_bytes {
                    raw[e_base + e_bytes..e_base + row_e_bytes].fill(0);
                }

                let eg_base = o2 + row * max_e;
                let em_base = o3 + row * max_e;
                for i in 0..ne {
                    raw[eg_base + i] = (slot.entity_group[i] as i8) as u8;
                    raw[em_base + i] = 1;
                }
            } else {
                let e_base = o1 + row * max_e * ENTITY_DIM * 4;
                raw[e_base..e_base + max_e * ENTITY_DIM * 4].fill(0);
            }

            // 3. actions + move-cap masking
            let has_other_than_move = mask_move && (0..na).any(|a| slot.action_kind[a] != 5);
            let suppress_move = mask_move && has_other_than_move;

            if na > 0 {
                let a_bytes = na * ACTION_FEAT_DIM * 4;
                let a_base = o4 + row * max_a * ACTION_FEAT_DIM * 4;
                let a_src = unsafe {
                    std::slice::from_raw_parts(slot.action_feats.as_ptr() as *const u8, a_bytes)
                };
                raw[a_base..a_base + a_bytes].copy_from_slice(a_src);
                let row_a_bytes = max_a * ACTION_FEAT_DIM * 4;
                if a_bytes < row_a_bytes {
                    raw[a_base + a_bytes..a_base + row_a_bytes].fill(0);
                }

                let ak_base = o5 + row * max_a;
                let ae_base = o6 + row * max_a * 2;
                let ah_base = o7 + row * max_a;
                let am_base = o8 + row * max_a;
                for i in 0..na {
                    let k = slot.action_kind[i];
                    raw[ak_base + i] = (k as i8) as u8;
                    let ei = (slot.action_entity_idx[i] as i16).to_le_bytes();
                    raw[ae_base + i * 2] = ei[0];
                    raw[ae_base + i * 2 + 1] = ei[1];
                    raw[ah_base + i] = (slot.action_target_hex[i] as i8) as u8;
                    raw[am_base + i] = if suppress_move && k == 5 { 0 } else { 1 };
                }
            } else {
                let a_base = o4 + row * max_a * ACTION_FEAT_DIM * 4;
                raw[a_base..a_base + max_a * ACTION_FEAT_DIM * 4].fill(0);
            }

            row += 1;
        }
    }

    // Send 24-byte request header: <IIIIIf
    let mut hdr = [0u8; 24];
    hdr[0..4].copy_from_slice(&1u32.to_le_bytes());
    hdr[4..8].copy_from_slice(&(b as u32).to_le_bytes());
    hdr[8..12].copy_from_slice(&(max_e as u32).to_le_bytes());
    hdr[12..16].copy_from_slice(&(max_a as u32).to_le_bytes());
    hdr[16..20].copy_from_slice(&(u32::from(greedy)).to_le_bytes());
    hdr[20..24].copy_from_slice(&temperature.to_le_bytes());
    stream
        .write_all(&hdr)
        .map_err(|e| format!("gpu socket write: {e}"))?;

    res_buf.resize(b * 20, 0);
    stream
        .read_exact(res_buf)
        .map_err(|e| format!("gpu socket read: {e}"))?;

    let mut out = Vec::with_capacity(b);
    for i in 0..b {
        let p = &res_buf[i * 20..(i + 1) * 20];
        let act = i32::from_le_bytes([p[0], p[1], p[2], p[3]]).max(0) as usize;
        let log_prob = f32::from_le_bytes([p[4], p[5], p[6], p[7]]);
        let value = f32::from_le_bytes([p[8], p[9], p[10], p[11]]);
        let sx = f32::from_le_bytes([p[12], p[13], p[14], p[15]]);
        let sy = f32::from_le_bytes([p[16], p[17], p[18], p[19]]);
        out.push(GpuInferOut {
            action: act,
            log_prob,
            value,
            steer: [sx, sy],
        });
    }
    Ok(out)
}
