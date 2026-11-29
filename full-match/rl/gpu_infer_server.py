#!/usr/bin/env python3
"""Zero-copy CUDA-pinned /dev/shm batched GPU inference server for pure-Rust rollout_net.

Protocol over Unix domain socket:
  Request header (24 bytes, little-endian <IIIIIf):
    cmd: 1 = INFER, 2 = RELOAD_WEIGHTS, 3 = SHUTDOWN
    b, e, a: batch dimensions (or path byte length in `b` for cmd=2)
    flags: bit 0 = greedy
    temperature: sampling temperature (ignored when greedy)

  For cmd=1 (INFER):
    Input tensors are packed 64-byte-aligned in the companion /dev/shm file, with
    `entities` and `action_feats` stored as compact float16 (pinned via cudaHostRegister
    for async PCIe DMA). Response is B * 20 bytes (<iffff per row):
    action, log_prob, value, steer_x, steer_y.
"""
from __future__ import annotations

import argparse
import ctypes
import mmap
import os
import socket
import struct
import sys
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from entity_model import EntityPolicy, ModelConfig  # noqa: E402

SHM_BYTES = 128 * 1024 * 1024
GLOBAL_DIM = 372
ENTITY_DIM = 91
ACTION_FEAT_DIM = 40
REQ_HDR = struct.Struct("<IIIIIf")


def _align64(n: int) -> int:
    return (n + 63) & ~63


def _recv_exact(conn: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = conn.recv(n - len(buf))
        if not chunk:
            return b""
        buf.extend(chunk)
    return bytes(buf)


def _views_from_shm(mm: mmap.mmap, b: int, e: int, a: int):
    o0 = 0
    o1 = _align64(o0 + b * GLOBAL_DIM * 4)
    o2 = _align64(o1 + b * e * ENTITY_DIM * 2)
    o3 = _align64(o2 + b * e)
    o4 = _align64(o3 + b * e)
    o5 = _align64(o4 + b * a * ACTION_FEAT_DIM * 2)
    o6 = _align64(o5 + b * a)
    o7 = _align64(o6 + b * a * 2)
    o8 = _align64(o7 + b * a)
    return (
        np.frombuffer(mm, dtype=np.float32, count=b * GLOBAL_DIM, offset=o0).reshape(b, GLOBAL_DIM),
        np.frombuffer(mm, dtype=np.float16, count=b * e * ENTITY_DIM, offset=o1).reshape(b, e, ENTITY_DIM),
        np.frombuffer(mm, dtype=np.int8, count=b * e, offset=o2).reshape(b, e),
        np.frombuffer(mm, dtype=np.uint8, count=b * e, offset=o3).reshape(b, e),
        np.frombuffer(mm, dtype=np.float16, count=b * a * ACTION_FEAT_DIM, offset=o4).reshape(b, a, ACTION_FEAT_DIM),
        np.frombuffer(mm, dtype=np.int8, count=b * a, offset=o5).reshape(b, a),
        np.frombuffer(mm, dtype=np.int16, count=b * a, offset=o6).reshape(b, a),
        np.frombuffer(mm, dtype=np.int8, count=b * a, offset=o7).reshape(b, a),
        np.frombuffer(mm, dtype=np.uint8, count=b * a, offset=o8).reshape(b, a),
    )


def _pin_shm(mm: mmap.mmap, size: int):
    """Register the /dev/shm mmap as CUDA pinned host memory for 20x faster async PCIe DMA."""
    try:
        cudart = ctypes.CDLL("libcudart.so")
        anchor = np.frombuffer(mm, dtype=np.uint8, count=1)
        ptr = anchor.ctypes.data
        del anchor
        err = cudart.cudaHostRegister(ctypes.c_void_p(ptr), ctypes.c_size_t(size), ctypes.c_uint(0))
        if err == 0:
            return cudart, ptr
    except Exception:
        pass
    return None, 0


def _bucket(n: int, buckets: tuple[int, ...]) -> int:
    for bkt in buckets:
        if n <= bkt:
            return bkt
    return n


def main() -> None:
    parser = argparse.ArgumentParser(description="Pinned /dev/shm batched GPU inference server.")
    parser.add_argument("--checkpoint", type=str, required=True)
    parser.add_argument("--sock", type=str, required=True)
    parser.add_argument("--shm", type=str, required=True)
    parser.add_argument("--device", type=str, default="cuda:0")
    parser.add_argument("--compile", action="store_true")
    args = parser.parse_args()

    torch.set_num_threads(1)
    device = torch.device(args.device)
    use_amp = device.type == "cuda"
    amp_dtype = torch.bfloat16 if use_amp else torch.float32
    if use_amp:
        torch.cuda.set_device(device)

    ckpt = torch.load(args.checkpoint, map_location=device, weights_only=False)
    cfg = ModelConfig.from_dict(ckpt["config"])
    model = EntityPolicy(cfg).to(device).eval()
    model.load_state_dict(ckpt["model_state"])
    for p in model.parameters():
        p.requires_grad_(False)
    compiled_model = torch.compile(model) if args.compile and use_amp else None

    placement_rewards = torch.tensor([(4.5 - p) / 3.5 for p in range(1, 9)], device=device, dtype=torch.float32)

    shm_path = Path(args.shm)
    shm_path.parent.mkdir(parents=True, exist_ok=True)
    fd = os.open(shm_path, os.O_CREAT | os.O_RDWR, 0o600)
    os.ftruncate(fd, SHM_BYTES)
    mm = mmap.mmap(fd, SHM_BYTES, mmap.MAP_SHARED, mmap.PROT_READ | mmap.PROT_WRITE)
    cudart, pinned_ptr = _pin_shm(mm, SHM_BYTES) if use_amp else (None, 0)

    sock_path = Path(args.sock)
    sock_path.parent.mkdir(parents=True, exist_ok=True)
    if sock_path.exists():
        sock_path.unlink()
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(str(sock_path))
    srv.listen(16)
    print(
        f"GPU_INFER_READY device={device} pinned={cudart is not None} compile={compiled_model is not None} "
        f"sock={sock_path} shm={shm_path}",
        flush=True,
    )

    out_dtype = np.dtype(
        [("action", "<i4"), ("log_prob", "<f4"), ("value", "<f4"), ("sx", "<f4"), ("sy", "<f4")],
        align=False,
    )

    running = True
    try:
        while running:
            conn, _ = srv.accept()
            with conn:
                while True:
                    hdr = _recv_exact(conn, REQ_HDR.size)
                    if not hdr:
                        break
                    cmd, b, e, a, flags, temp = REQ_HDR.unpack(hdr)
                    if cmd == 1:
                        g_np, ent_np, eg_np, em_np, af_np, ak_np, ae_np, ah_np, am_np = _views_from_shm(mm, b, e, a)
                        nb = use_amp
                        with torch.inference_mode():
                            g = torch.from_numpy(g_np).to(device, non_blocking=nb)
                            ent = torch.from_numpy(ent_np).to(device=device, dtype=amp_dtype, non_blocking=nb)
                            eg = torch.from_numpy(eg_np).to(device=device, dtype=torch.long, non_blocking=nb)
                            em = torch.from_numpy(em_np).to(device=device, dtype=torch.bool, non_blocking=nb)
                            af = torch.from_numpy(af_np).to(device=device, dtype=amp_dtype, non_blocking=nb)
                            ak = torch.from_numpy(ak_np).to(device=device, dtype=torch.long, non_blocking=nb)
                            ae = torch.from_numpy(ae_np).to(device=device, dtype=torch.long, non_blocking=nb)
                            ah = torch.from_numpy(ah_np).to(device=device, dtype=torch.long, non_blocking=nb)
                            am = torch.from_numpy(am_np).to(device=device, dtype=torch.bool, non_blocking=nb)

                            # Zero out unmasked padding lanes on GPU (avoids CPU memset in shm).
                            ent = torch.where(em.unsqueeze(-1), ent, torch.zeros((), device=device, dtype=amp_dtype))
                            af = torch.where(am.unsqueeze(-1), af, torch.zeros((), device=device, dtype=amp_dtype))

                            # Use compiled graph only for medium/large batches with coarse buckets
                            # so small tail/eval batches never trigger slow recompiles.
                            use_compiled = compiled_model is not None and b >= 64
                            if use_compiled:
                                pb = _bucket(b, (128, 256, 512, 1024)) - b
                                pe = _bucket(e, (64, 128)) - e
                                pa = _bucket(a, (192, 384)) - a
                                if pb:
                                    g = F.pad(g, (0, 0, 0, pb))
                                if pb or pe:
                                    ent = F.pad(ent, (0, 0, 0, pe, 0, pb))
                                    eg = F.pad(eg, (0, pe, 0, pb), value=-1)
                                    em = F.pad(em, (0, pe, 0, pb), value=False)
                                if pb or pa:
                                    af = F.pad(af, (0, 0, 0, pa, 0, pb))
                                    ak = F.pad(ak, (0, pa, 0, pb), value=-1)
                                    ae = F.pad(ae, (0, pa, 0, pb), value=-1)
                                    ah = F.pad(ah, (0, pa, 0, pb), value=-1)
                                    am = F.pad(am, (0, pa, 0, pb), value=False)

                            fn = compiled_model if use_compiled else model
                            with torch.amp.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
                                out = fn(
                                    global_obs=g,
                                    entities=ent,
                                    entity_group=eg,
                                    entity_mask=em,
                                    action_feats=af,
                                    action_kind=ak,
                                    action_entity_idx=ae,
                                    action_target_hex=ah,
                                    action_mask=am,
                                    hidden=None,
                                )

                            jlp = out["joint_log_probs"][:b, :a].float()
                            am_orig = am[:b, :a]
                            if flags & 1:
                                act = jlp.argmax(dim=-1)
                            else:
                                inv_t = 1.0 / max(temp, 1e-4)
                                scaled = (jlp * inv_t).masked_fill(~am_orig, -1e9)
                                probs = F.softmax(scaled, dim=-1)
                                act = torch.multinomial(probs, num_samples=1).squeeze(-1)
                            lp = jlp.gather(1, act.unsqueeze(1)).squeeze(1)
                            p_probs = F.softmax(out["placement_logits"][:b].float(), dim=-1)
                            val = (p_probs * placement_rewards).sum(dim=-1)
                            steer = out["steer_mean"][:b].float()

                            packed_gpu = torch.stack(
                                [act.float(), lp, val, steer[:, 0], steer[:, 1]], dim=1
                            ).cpu().numpy()

                        res = np.empty(b, dtype=out_dtype)
                        res["action"] = packed_gpu[:, 0].astype(np.int32)
                        res["log_prob"] = packed_gpu[:, 1]
                        res["value"] = packed_gpu[:, 2]
                        res["sx"] = packed_gpu[:, 3]
                        res["sy"] = packed_gpu[:, 4]
                        conn.sendall(res.tobytes())
                    elif cmd == 2:
                        path_bytes = _recv_exact(conn, b)
                        if not path_bytes:
                            break
                        new_path = path_bytes.decode("utf-8")
                        new_ckpt = torch.load(new_path, map_location=device, weights_only=False)
                        state = new_ckpt["model_state"] if isinstance(new_ckpt, dict) and "model_state" in new_ckpt else new_ckpt
                        model.load_state_dict(state)
                        conn.sendall(struct.pack("<I", 0))
                    elif cmd == 3:
                        conn.sendall(struct.pack("<I", 0))
                        running = False
                        break
                    else:
                        break
    finally:
        srv.close()
        if sock_path.exists():
            sock_path.unlink()
        if cudart is not None and pinned_ptr:
            cudart.cudaHostUnregister(ctypes.c_void_p(pinned_ptr))
        mm.close()
        os.close(fd)


if __name__ == "__main__":
    main()
