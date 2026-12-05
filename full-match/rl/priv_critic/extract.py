"""Compact one privileged-critic rollout shard: one sampled step per stage per episode with normal and hindsight features."""
import sys
import numpy as np

d, out, chunk = sys.argv[1] + "/", sys.argv[2], int(sys.argv[3])
st = np.load(d + "stage.npy").astype(np.int16)
ep = np.load(d + "episode_id.npy")
pl = np.load(d + "placement.npy").astype(np.int16)
bq = np.load(d + "ep_bq.npy")
pv = np.load(d + "priv.npy")
g = np.load(d + "global_obs.npy")
h = np.load(d + "hidden.npy")
v = np.load(d + "value.npy")
ent = np.load(d + "entities_flat.npy", mmap_mode="r")
grp = np.load(d + "entity_group_flat.npy")
off = np.load(d + "entity_offsets.npy")

rng = np.random.default_rng(chunk)
rows = []
for e in np.unique(ep):
    idx = np.nonzero(ep == e)[0]
    for s in range(3, 21):
        cand = idx[st[idx] == s]
        if cand.size:
            rows.append(rng.choice(cand))
rows = np.array(rows)


def pooled(t):
    seg = slice(off[t], off[t + 1])
    e, gr = np.asarray(ent[seg], dtype=np.float32), grp[seg]
    parts = []
    for k in (0, 1, 2):
        m = e[gr == k, :61]
        parts.append(m.mean(0) if len(m) else np.zeros(61, np.float32))
        parts.append(m.max(0) if len(m) else np.zeros(61, np.float32))
    return np.concatenate(parts)


cur = np.stack([pooled(t) for t in rows])


def keys_of(t, groups_):
    seg = slice(off[t], off[t + 1])
    e, gr = np.asarray(ent[seg, :61], dtype=np.float32), grp[seg]
    m = np.isin(gr, groups_)
    return [tuple(np.round(np.concatenate([r[10:19], r[23:54]]), 2)) for r in e[m]]


# Unit-identity hindsight: copies of the seat's held families appearing in its next 4 stages' shops.
match = np.zeros((len(rows), 4 * 4 + 2), np.float32)
for i, t in enumerate(rows):
    e_ = ep[t]
    idx = np.nonzero(ep == e_)[0]
    held = keys_of(t, [0, 1])
    held_set = set(held)
    pairs = {k for k in held_set if held.count(k) >= 2}
    later = [s for s in np.unique(st[idx]) if s > st[t]][:4]
    tot_all = tot_pair = 0
    for j, s in enumerate(later):
        steps = idx[st[idx] == s]
        opener = keys_of(steps[0], [2])
        every = [k for u in steps for k in keys_of(u, [2])]
        match[i, 4 * j + 0] = sum(k in held_set for k in opener)
        match[i, 4 * j + 1] = sum(k in pairs for k in opener)
        match[i, 4 * j + 2] = sum(k in held_set for k in every)
        match[i, 4 * j + 3] = sum(k in pairs for k in every)
        tot_all += match[i, 4 * j + 2]
        tot_pair += match[i, 4 * j + 3]
    match[i, 16], match[i, 17] = tot_all, tot_pair
# Lobby id: each lobby's 8 seats are contiguous episodes within a thread's shard.
lobby = chunk * 100000 + ep[rows] // 8
np.savez_compressed(
    out, stage=st[rows], place=pl[rows], bq=bq[rows], value=v[rows], glob=g[rows].astype(np.float16),
    hidden=h[rows], cur=cur.astype(np.float16), priv=pv[rows], match=match, lobby=lobby, ep=ep[rows] + chunk * 100000,
)
perm_ok = all(sorted(pl[ep == e][0] for e in range(b, b + 8)) == list(range(1, 9))
              for b in range(0, int(ep.max()) + 1, 8) if b + 8 <= ep.max() + 1)
print(f"EXTRACT chunk={chunk} episodes={len(np.unique(ep))} rows={len(rows)} lobby_blocks_ok={perm_ok}")
