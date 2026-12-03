#!/usr/bin/env bash
# usage: shard.sh OUT_PREFIX GAMES SHARDS [extra env as KEY=VAL ...]
# Runs the holdout eval as SHARDS single-thread processes (needed for PAC_DSEARCH forks), then merges per-game rows.
set -euo pipefail
out=$(realpath -m $1); games=$2; shards=$3; shift 3
cd /workspace/pokemon
per=$(( (games + shards - 1) / shards ))
pids=()
for ((k=0; k<shards; k++)); do
  off=$((k*per)); n=$(( games - off < per ? games - off : per ))
  (( n > 0 )) || continue
  env PAC_MACRO_ONLY=2 PAC_META_DEPLOY=1 PAC_HOLDOUT_OFFSET=$off "$@" ./sim-rs/target/release/rollout_net --mode holdout \
    --model $HOME/.capy/work/p7/s2_v2_snap120_384_52d.pacnet --opponent full-match/benchmark/craft-v11.json \
    --games $n --threads 1 --seed 910001 --holdout-bouts 16 --holdout-games ${out}.s$k.jsonl > ${out}.s$k.log 2>&1 &
  pids+=($!)
done
for p in "${pids[@]}"; do wait $p; done
cat ${out}.s*.jsonl | python3 -c "import sys,json; rows=sorted((json.loads(l) for l in sys.stdin if l.strip()), key=lambda g:g['seed']); print('\n'.join(json.dumps(r) for r in rows))" > ${out}.jsonl
python3 - ${out}.jsonl <<'EOF'
import json,sys
g=[json.loads(l) for l in open(sys.argv[1]) if l.strip()]
t=[x for x in g if x['place']<=2]
wr=lambda s: sum(x['wins'] for x in s)/max(1,sum(x['bouts'] for x in s))
mp=sum(x['place'] for x in g)/len(g)
print(f"games={len(g)} top2_games={len(t)} top2_wr={wr(t)*100:.1f}% holdout_wr={wr(g)*100:.1f}% mean_place={mp:.2f} pairwise_vs_craft={(8-mp)/7*100:.1f}%")
EOF
