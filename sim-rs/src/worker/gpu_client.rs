//! Zero-copy `/dev/shm` batched GPU inference client for pure-Rust rollout workers.
//!
//! Each CPU worker thread converts its own chunk's `entities` and `action_feats` to
//! compact `f16` in parallel before entering the batcher queue; the batcher thread
//! packs those `f16` slices into CUDA-pinned `/dev/shm`, pings `gpu_infer_server.py`
//! over a Unix domain socket, and wakes each worker with `(action, log_prob, value, steer)`.

use crate::worker::batch_env::{
    ACTION_FEAT_DIM, ENTITY_DIM, GLOBAL_DIM, MAX_ACTIONS, MAX_ENTITIES, SlotOutput, f32_to_f16_bits,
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

struct PackedRow {
    global: [f32; GLOBAL_DIM],
    ne: usize,
    na: usize,
    entities_f16: Vec<u16>,
    entity_group: Vec<u8>,
    action_feats_f16: Vec<u16>,
    action_kind: Vec<u8>,
    action_entity_idx: Vec<i16>,
    action_target_hex: Vec<u8>,
    action_mask: Vec<u8>,
}

struct PendingChunk {
    rows: Vec<PackedRow>,
    max_e: usize,
    max_a: usize,
    greedy: bool,
    temperature: f32,
    reply: Arc<(Mutex<Option<Result<Vec<GpuInferOut>, String>>>, Condvar)>,
}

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

    /// Pack observations to compact `f16` on the calling worker thread (parallel across all
    /// CPUs), submit to the shared batcher, and block until the GPU returns results.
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
        let mut rows = Vec::with_capacity(slots.len());
        let mut max_e = 1usize;
        let mut max_a = 1usize;

        for (&slot, &mask_move) in slots.iter().zip(mask_moves.iter()) {
            let ne = (slot.entity_count.max(0) as usize).min(MAX_ENTITIES);
            let na = (slot.action_count.max(0) as usize).min(MAX_ACTIONS);
            if ne > max_e {
                max_e = ne;
            }
            if na > max_a {
                max_a = na;
            }

            let mut entities_f16 = Vec::with_capacity(ne * ENTITY_DIM);
            for &v in &slot.entities[..ne * ENTITY_DIM] {
                entities_f16.push(f32_to_f16_bits(v));
            }
            let mut entity_group = Vec::with_capacity(ne);
            for i in 0..ne {
                entity_group.push((slot.entity_group[i] as i8) as u8);
            }

            let has_other_than_move = mask_move && (0..na).any(|a| slot.action_kind[a] != 5);
            let suppress_move = mask_move && has_other_than_move;

            let mut action_feats_f16 = Vec::with_capacity(na * ACTION_FEAT_DIM);
            for &v in &slot.action_feats[..na * ACTION_FEAT_DIM] {
                action_feats_f16.push(f32_to_f16_bits(v));
            }
            let mut action_kind = Vec::with_capacity(na);
            let mut action_entity_idx = Vec::with_capacity(na);
            let mut action_target_hex = Vec::with_capacity(na);
            let mut action_mask = Vec::with_capacity(na);
            for i in 0..na {
                let k = slot.action_kind[i];
                action_kind.push((k as i8) as u8);
                action_entity_idx.push(slot.action_entity_idx[i] as i16);
                action_target_hex.push((slot.action_target_hex[i] as i8) as u8);
                action_mask.push(if suppress_move && k == 5 { 0 } else { 1 });
            }

            rows.push(PackedRow {
                global: slot.global,
                ne,
                na,
                entities_f16,
                entity_group,
                action_feats_f16,
                action_kind,
                action_entity_idx,
                action_target_hex,
                action_mask,
            });
        }

        let reply = Arc::new((Mutex::new(None), Condvar::new()));
        let chunk = PendingChunk {
            rows,
            max_e,
            max_a,
            greedy,
            temperature,
            reply: Arc::clone(&reply),
        };
        {
            let (lock, cv) = &*self.queue;
            let mut st = lock.lock().unwrap();
            st.queued_items += chunk.rows.len();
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
    let wait_budget = Duration::from_millis(2);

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
            let mut taken = Vec::new();
            let mut count = 0usize;
            while !st.chunks.is_empty() {
                let next_len = st.chunks[0].rows.len();
                if !taken.is_empty() && count + next_len > max_batch {
                    break;
                }
                let c = st.chunks.remove(0);
                count += c.rows.len();
                st.queued_items -= c.rows.len();
                taken.push(c);
            }
            taken
        };

        let result = dispatch_batch(stream, shm, &batch, &mut res_buf);
        match result {
            Ok(all_out) => {
                let mut offset = 0usize;
                for c in batch {
                    let n = c.rows.len();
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
    let b: usize = batch.iter().map(|c| c.rows.len()).sum();
    let max_e = batch.iter().map(|c| c.max_e).max().unwrap_or(1).max(1);
    let max_a = batch.iter().map(|c| c.max_a).max().unwrap_or(1).max(1);
    let greedy = batch[0].greedy;
    let temperature = batch[0].temperature;

    // Compact f16 layout for entities and action_feats (2 bytes/elem, half the RAM & PCIe).
    let o0 = 0usize;
    let o1 = align64(o0 + b * GLOBAL_DIM * 4);
    let o2 = align64(o1 + b * max_e * ENTITY_DIM * 2);
    let o3 = align64(o2 + b * max_e);
    let o4 = align64(o3 + b * max_e);
    let o5 = align64(o4 + b * max_a * ACTION_FEAT_DIM * 2);
    let o6 = align64(o5 + b * max_a);
    let o7 = align64(o6 + b * max_a * 2);
    let o8 = align64(o7 + b * max_a);
    let total = align64(o8 + b * max_a);
    if total > shm.len {
        return Err(format!("batch shm overflow: {total} > {}", shm.len));
    }

    let raw = shm.as_mut_slice();
    // Only fill tiny index/mask arrays; unused f16 rows are masked to 0 on GPU via entity_mask/action_mask.
    raw[o2..o3].fill(0xFF);
    raw[o3..o4].fill(0);
    raw[o5..o6].fill(0xFF);
    raw[o6..o7].fill(0xFF);
    raw[o7..o8].fill(0xFF);
    raw[o8..o8 + b * max_a].fill(0);

    let mut row = 0usize;
    for c in batch {
        for r in &c.rows {
            let g_dst = &mut raw[o0 + row * GLOBAL_DIM * 4..o0 + (row + 1) * GLOBAL_DIM * 4];
            let g_src = unsafe {
                std::slice::from_raw_parts(r.global.as_ptr() as *const u8, GLOBAL_DIM * 4)
            };
            g_dst.copy_from_slice(g_src);

            if r.ne > 0 {
                let e_bytes = r.ne * ENTITY_DIM * 2;
                let e_base = o1 + row * max_e * ENTITY_DIM * 2;
                let e_src = unsafe {
                    std::slice::from_raw_parts(r.entities_f16.as_ptr() as *const u8, e_bytes)
                };
                raw[e_base..e_base + e_bytes].copy_from_slice(e_src);
                raw[o2 + row * max_e..o2 + row * max_e + r.ne].copy_from_slice(&r.entity_group);
                raw[o3 + row * max_e..o3 + row * max_e + r.ne].fill(1);
            }

            if r.na > 0 {
                let a_bytes = r.na * ACTION_FEAT_DIM * 2;
                let a_base = o4 + row * max_a * ACTION_FEAT_DIM * 2;
                let a_src = unsafe {
                    std::slice::from_raw_parts(r.action_feats_f16.as_ptr() as *const u8, a_bytes)
                };
                raw[a_base..a_base + a_bytes].copy_from_slice(a_src);
                raw[o5 + row * max_a..o5 + row * max_a + r.na].copy_from_slice(&r.action_kind);
                let ae_src = unsafe {
                    std::slice::from_raw_parts(r.action_entity_idx.as_ptr() as *const u8, r.na * 2)
                };
                raw[o6 + row * max_a * 2..o6 + row * max_a * 2 + r.na * 2].copy_from_slice(ae_src);
                raw[o7 + row * max_a..o7 + row * max_a + r.na].copy_from_slice(&r.action_target_hex);
                raw[o8 + row * max_a..o8 + row * max_a + r.na].copy_from_slice(&r.action_mask);
            }

            row += 1;
        }
    }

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
