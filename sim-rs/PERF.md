# Simulator and fleet performance

## Profiling changes to the Rust engine

For a Rust-to-Rust comparison, preserve both release binaries before editing the engine and benchmark them against a release built from the change. Use the same machine, CPU budget, seeds, checkpoints and output checks. The four-game replay isolates the room and combat. Live Craft includes policy planning. A 32-game RL wave measures whether a change pays off in the scheduler's actual workload.

```sh
baseline=$(mktemp -d)
cp sim-rs/target/release/game-replay sim-rs/target/release/pac-worker "$baseline/"
mkdir "$baseline/logs"
ls sim-rs/game-parity/data/logs/*.gz | LC_ALL=C sort | head -4 |
  while IFS= read -r log; do
    gzip -dc "$log" > "$baseline/logs/$(basename "$log" .gz)"
  done
# After rebuilding the modified engine, time each executable on the same input.
for exe in "$baseline/game-replay" sim-rs/target/release/game-replay; do
  /usr/bin/time -p "$exe" "$baseline/logs" --summary > "$baseline/$(basename "$(dirname "$exe")").jsonl"
done
cmp "$baseline/$(basename "$baseline").jsonl" "$baseline/release.jsonl"
```

For a sampled macOS profile, start the workload in the background and run `sample "$!" 3 1 -file profile.txt` while it runs. Examine active worker threads. A coordinator waiting for a worker can dominate aggregate sample counts. For live Craft, use the four-game validation command below with each saved worker, a separate output directory per trial, and compare `validation.json`, `champion.json` and `challenger.json` byte for byte. For a local wave, use the 32-game recipe below with `PAC_FLEET_REFERENCE=0` in both trials and set `PAC_WORKER` to the absolute path of each worker. Alternate which executable goes first in each pair. Report median wall and combined child CPU separately.

### Measured Rust-to-Rust improvements

On an Apple M5 Max, the optimization pass cached immutable shop species metadata, added a 175-effect membership index alongside combat's insertion-ordered slots, and avoided allocating a command vector when a unit had only one pending command. Multiple pending commands still execute from a snapshot. Shop filtering, combat tick order and RNG consumption retain their upstream semantics.

| Workload | Previous Rust wall | Optimized Rust wall | Throughput gain | Median CPU seconds, previous → optimized |
| --- | ---: | ---: | ---: | ---: |
| Four whole-game replays | 0.706 s | 0.558 s | 1.26× | 0.70 → 0.56 |
| Four live Craft v6/v5 games | 4.442 s | 3.667 s | 1.21× | 8.56 → 7.05 |
| 32-game local training wave | 2.519 s | 2.444 s | 1.03× | 18.19 → 17.55 |

Wall and aggregate CPU times are medians of nine paired runs for replay and five paired runs each for Craft and the fleet. Each pair alternated the execution order from the preceding pair. The validation jobs finished before these timings. The wave used the same local Rust controller for both binaries, seed 185000101, four shards and two workers per shard. Every trial matched its replay summaries, live Craft reports or fleet gradients and checkpoints. The wave gradient audits also matched. These results measure the incremental improvement over the Rust build preceding this pass. As an isolated experiment, the shop change alone reduced the four-game replay median from 685 ms to 604 ms and moved the Craft median from 4.44 s to 4.42 s.

The optimized engine matched 36 original and 48 expanded game traces and all 4,382,121 ticks across 5,066 combat fixtures with zero unsupported markers. The Linux release passed its pinned Node, binding, calibration and replay checks.

### Movement pathfinding

The movement decision now reads the board occupancy once and shares the resulting mask across candidate goals. Each A* query still permits entering its own goal and keeps direction order, floating-point costs and heap tie order. A goal cannot improve the first winning path when its Chebyshev distance is already at least the best path length. The search also stops once it finds a one-step path. Both shortcuts preserve the upstream first-winner rule.

On the local Apple M5 Max, four replay logs took a median of 596 ms before and 568 ms after (nine alternating pairs). Four live Craft v6/v5 games took 3.760 s and 3.478 s (five alternating pairs, 1.08× throughput). Median Craft CPU fell from 7.213 s to 6.659 s. Other release verification work shared the host during this comparison. Every paired output agreed. The ordered multi-goal differential, all 84 full-game traces and all 5,066 combat fixtures passed. The three combat suites covered 4,382,121 ticks with zero unsupported markers.

### Full training waves on Boat hardware

Four sequential trials each played 1,024 games in eight synchronized updates on the same pool of eight existing xlarge Linux x86-64 VMs. Each VM exposed 16 logical CPUs and 31.3 GiB of RAM. The pool contained two AMD EPYC 9455, four EPYC 4585PX and two Ryzen 9 9950X hosts. Each wave ran all 64 shards remotely with zero new VM starts. Each made 2,598,971 learner decisions. All 64 gradients, eight update checkpoints and the final gradient audit matched the baseline for every trial.

| Worker and fleet settings | Whole wave | Games/s | First update | Median of updates 2–8 | Median native time per 16-game shard |
| --- | ---: | ---: | ---: | ---: | ---: |
| Previous pathfinder, 2 workers/shard, cached weights | 280.33 s | 3.65 | 173.45 s | 14.04 s | 7.19 s |
| New pathfinder, 2 workers/shard, cached weights | 188.08 s | 5.44 | 51.81 s | 11.64 s | 6.34 s |
| New pathfinder, 8 workers/shard, inline weights | 67.82 s | 15.10 | 16.23 s | 6.62 s | 2.57 s |
| New pathfinder, 8 workers/shard, cached weights | 76.27 s | 13.43 | 14.92 s | 5.03 s | 2.19 s |

At fixed concurrency, median native shard time fell 11.8%. The first two trials used the same host controller and remote controller. The second benefited from checkpoints stored during the first, and seven pool members delivered its shards. Cache state, available slots and host load varied over these single trials. The full-wave ratio includes those effects. The local alternating benchmark above provides the controlled pathfinding comparison.

**Fleet configuration.** On this hardware, eight workers per 16-game shard produced the highest throughput. The eight-worker trials used a controller that verifies an already-installed worker executable by SHA-256 and reuses it. A successful remote weight-cache verification also avoids a second verification call. Inline transfer had the fastest observed whole wave. Cached weights had the fastest sustained updates, with a median of 0.19 s of input setup per shard versus 1.16 s inline. The cache already contained this experiment's weights. For a fresh checkpoint sequence, measure cache misses separately. The cached eight-worker trial spent 24.94 s outside update timers compared with 2.91 s inline. This interval includes controller startup, audit and shutdown. Instrument those separately before attributing it to transfer or changing the pool size.

The eight-worker inline and cached trials used approximately 940 and 873 daemon CPU-seconds, respectively, versus 801 for the two-worker movement trial. That corresponds to approximately 3,921, 4,225 and 4,602 games per sampled CPU-hour. These counts come from polling each trial's daemon process at 250 ms intervals and exclude VM background processes and the controller. All eight pool members delivered work in the inline trial and seven in the cached eight-worker trial. This favors eight workers when time to checkpoint matters and two workers when compute efficiency matters.

**Next engine target.** A 60-second, 99 Hz `perf` sample of the optimized two-worker training daemon on an EPYC 9455 placed `Learner::menu` at 10.20% of user CPU samples. Allocator symbols `malloc`, `realloc` and `cfree` accounted for 13.27% combined across the process. Legal-action generation accounted for 2.86%. A focused next experiment is to pre-size or reuse the per-decision target and feature buffers in `src/training/policy.rs`, then compare allocation counts, menu probabilities, the same 64 gradients and eight checkpoints. Checkpoint merges took about 0.05 s per update. The worker sample gives a stronger reason to prioritize policy scoring over merge code.

The [machine-readable results](fleet/profiles/movement-wave.json) include per-update and per-shard timings, input and binary digests, gradient comparisons and worker CPU samples. The [fleet runbook](fleet/README.md#profile-a-full-wave-on-retained-hardware) gives the reproduction commands and defines the timing fields.

### Rollout policy buffer experiment

On the Apple M5 Max, a 16-game, four-worker full-action RL shard at seed 185000101 took a median of 2.310 s with the previous Rust policy scorer and 2.021 s after the buffer change (1.14× throughput). Median child CPU fell from 8.243 to 7.143 seconds. Seven alternating paired trials used checkpoint 13 and sparring checkpoint 12. All seven pairs produced byte-identical training reports, gradients and checkpoints. Other release checks shared the host during timing.

Policy scoring now sizes the state and action feature vectors before filling them, and builds joint feature vectors for rollout steering and gradient computation only where they are read. The learner still evaluates the same features and floating-point operations in the same order for each action. The live TypeScript differentials passed for training, Craft, mixed and foundation policies.

### Dedicated 16-VM training benchmark

On November 25, 2026, each trial ran the same 1,024 training games on a dedicated pool of 16 Boat xlarge VMs. Each update waited for 16 eight-game shards before merging gradients. The table reports controller launch to exit, including checkpoint writes and teardown. Warm throughput divides the final 896 games by elapsed time inside updates 2–8. Evaluation was deferred throughout. The first four rows used cached weights.

| Configuration | Whole wave (s) | Whole-wave games/s | Warm games/s | Median native shard (ms) | VMs delivering work |
| --- | ---: | ---: | ---: | ---: | ---: |
| Prior engine and controller, 4 workers | 147.77 | 6.93 | 13.10 | 1899 | 15 |
| Prior engine and controller, 8 workers | 68.11 | 15.03 | 19.77 | 1314 | 16 |
| Updated controller, prior engine, 8 workers | 32.03 | 31.97 | 46.77 | 1324 | 16 |
| Updated engine, first deployment | 86.91 | 11.78 | 44.31 | 1084 | 15 |
| Updated engine, inline weights | 29.43 | 34.80 | 36.09 | 1029 | 16 |
| Updated engine, cached weights on warmed fleet | 23.03 | 44.46 | 46.34 | 1052 | 16 |
| Selected configuration, repeat | 26.36 | 38.84 | 39.52 | 1088 | 16 |
| Prior 4-worker configuration, repeat | 48.04 | 21.32 | 29.13 | 2036 | 16 |

The selection criterion was whole-wave throughput on the warmed fleet. The selected eight-worker configuration used `--boat-cache-weights`. Its repeat delivered **38.84 games/s** against **21.32** on the reverse-order four-worker reference (1.82×). The first deployment of the optimized worker included binary distribution. Identical checkpoints across trials favor cache reuse. A live campaign introduces fresh learner weights on each update, and these sequential measurements also include provider latency and stragglers. The local paired scorer benchmark above isolates the engine change. All matched 16-shard trials reproduced the reference's 128 gradient files and eight checkpoint files byte for byte, with equal final audits.

Two independent learners on disjoint eight-VM pools completed 2,048 games in **60.58 s (33.81 aggregate games/s)**. Each learner ran eight updates of 128 games, with eight 16-game shards per update and a distinct seed range. The first lane reproduced 64 of 64 gradients and 8 of eight checkpoints from the earlier eight-shard reference. The second lane used fresh seeds. This trial measures concurrent experiments. The time to advance a single learner is reported in the table.

The [raw measurements](fleet/profiles/dedicated-16-vm.json) include update and shard times, binary and checkpoint hashes, paired local measurements, and shutdown verification. See the [16-VM run command](fleet/README.md#run-a-16-vm-training-wave).

### Persistent training connections on 16 VMs

On November 25, 2026, the host Rust controller ran full 1,024-game waves on the same 16 borrowed xlarge VMs. Eight synchronized updates each collected 16 eight-game shards. The input policies were checkpoint 13 and sparring checkpoint 12. Both controllers used the same host merge worker, Linux worker and Linux controller binaries. Evaluation was deferred. No VMs were started or stopped. Whole-wave time includes initialization, all eight merges, the final audit, and teardown. Warm throughput divides the last 896 games by the sum of their seven update times.

| Transport and cache state | First seed | Whole wave (s) | Games/s | Warm games/s | Participating VMs |
| --- | ---: | ---: | ---: | ---: | ---: |
| Boat exec, first pass | 185000101 | 85.62 | 11.96 | 14.20 | 16 |
| Boat exec, replay on warmed VMs | 185000101 | 22.80 | 44.91 | 47.19 | 16 |
| Persistent stream, release | 185000101 | 19.08 | 53.67 | 61.50 | 16 |
| Persistent stream, release repeat | 185000101 | 18.13 | 56.49 | 63.77 | 16 |
| Persistent stream, fresh learner checkpoints | 185124125 | 21.77 | 47.04 | 52.10 | 16 |
| Boat exec, replay of the fresh checkpoint sequence | 185124125 | 18.80 | 54.48 | 58.25 | 16 |

The warmed API reference took 22.80 seconds. The two release runs took 19.08 and 18.13 seconds (1.20× and 1.26× the reference throughput). The sub-20-second acceptance target covers launch to exit. A fresh training sequence took 21.77 seconds. Its API replay benefited from the checkpoints already transferred by the stream run. The account's other workloads and network latency varied across these sequential trials. One intermediate run took 43.45 seconds, including a remote call of about 11 seconds with less than one second of native execution. The raw profile includes every intermediate trial.

The release reuses the same authenticated SSH connection for preparation, checkpoint delivery, shard execution and gradient return. The controller combines cache verification and launch in one request. After a VM misses a checkpoint, the controller can include small checkpoint payloads with subsequent launches so the VM can verify, install and play without another request. Per-shard setup timing ends before this combined call, so it must be read alongside transport timing. The controller rejects incomplete replies. Seed scheduling, simulation, reduction order, and checkpoint validation are unchanged.

Each matched trial reproduced all 128 gradient files, all eight intermediate checkpoints, the final checkpoint file and the gradient audit. The main reference also matched the earlier dedicated-fleet reference. The [raw measurements](fleet/profiles/persistent-stream-16-vm.json) include update and shard timings and executable digests. The [runbook](fleet/README.md#run-a-16-vm-training-wave) includes the exact command. To reproduce a fresh sequence, use a previously unused seed, run the release first, then rerun that seed through the API with a separate output directory to verify every artifact.

### Evaluation receipt serialization

The Rust arena controller now serializes each newly completed shard once and writes the same bytes to the run directory and shared cache. The previous path constructed two intermediate JSON trees and encoded both. On the archived 321,500-byte, 64-game `late-gap-sweep/v6/1650000001-64.json` receipt, seven alternating pairs of 20 iterations measured median encoding time of 3.166 ms before and 0.518 ms after (6.11× for this step). The encoded bytes matched. Both paths still perform the same two atomic writes. The timing excludes writes, simulation and remote transport. End-to-end fleet throughput for this change has not been remeasured.

### Evaluation board summaries and fleet handoffs

The 30-arm `late-gap-sweep` produced 240 shards of 64 games. Board summary construction now accumulates the eight numeric fields directly and builds the JSON object once per policy and stage. The emitted receipts matched all 240 archived receipts byte for byte (15,360 games). Five alternating timing pairs on every 30th shard gave 40 timings per version. On the host, median compaction time per sampled shard fell from 6.32 to 3.24 ms. This isolates summary construction on already-parsed input.

For the same 240 shards, the raw validation files occupied 1,706,199,116 bytes and the compact receipts occupied 77,211,692 bytes. With fast gzip on eight sampled shards, the totals were 3,212,034 and 420,895 bytes respectively (7.63× smaller). A worker that publishes a compact receipt directly could reduce the transfer required for an arena sweep. Preserve access to the raw validation artifacts for detailed audits. Measure collection time on the same fleet and check receipt bytes before adopting that transport.

In the 16-VM training repeat, the final seven updates spent a median 2.649 seconds collecting shards and 0.051 seconds merging. Median native shard time was 1.089 seconds, and the median of each update's slowest native shard was 1.545 seconds. The corresponding streamed remote calls took 1.509 and 2.425 seconds. Setup adds time before the streamed call. These timers overlap across workers. The current retained mode keeps the simulation processes alive but opens a Boat exec call for each shard. The [persistent-connection study](#persistent-training-connections-on-16-vms) measures the change with the same seeds, shard size and reduction order.

### Capacity plan for 10× training throughput

The original eight-VM reference is the best completed full wave in that study, 1,024 games in 67.823 seconds (15.10 games/s). Ten times that rate is 151 games/s measured end to end. The fastest cached run completed its final seven updates in 36.410 seconds, or 896 / 36.410 = 24.61 games/s while warm. On November 25, 2026, Boat reported 61 registered 16-vCPU VMs idle. Recheck the registry and reserve disjoint workers before each trial. The provider's idle status alone does not establish exclusive access.

For independent learners, seven groups of eight VMs use 56 machines. At the observed warm rate, their ideal aggregate is 172 games/s. To hit 151, each group must average 21.6 games/s including startup, weight transfer, checkpointing and shutdown. That leaves about 12% below the observed warm rate for overhead and contention. This is a capacity estimate. No seven-group result has been measured. Repeating seven copies at the best measured whole-wave rate would yield only 106 games/s.

Implement worker reuse across consecutive waves: keep the remote controller, rollout processes and verified sparring weights alive and publish only the new learner checkpoint after each update. The present retained mode reuses processes inside a wave and closes them when it exits. Give each learner an exclusive pool, distinct output directory and non-overlapping seed range. First measure one group over multiple waves, then run two groups and check whether the shared coordinator or Boat transfer service saturates. Scale to seven only if the sustained rate remains above 21.6 games/s per group. Record cold-to-finish wall time, sampled CPU-hours, gradient integrity and held-out mirrored placement. A useful full-scale acceptance run is 10,240 games in at most 67.8 seconds, with independent seed receipts and completed checkpoints.

For one learner, the existing schedule caps an update at 128 games and later updates depend on the previous checkpoint. A 151 games/s target at the same update size requires one synchronized update every 0.85 s. The fastest observed warm median was 5.03 s. First profile smaller rollout shards on more workers while preserving the 128 game seeds, the source checkpoint and the original gradient-reduction order. Then measure 512- or 1,024-game updates as a separate learning experiment if larger batches are desirable. A larger batch changes the number of optimizer steps per game. For either design, report time and CPU-hours to beat a frozen opponent on held-out mirrored seeds in addition to aggregate throughput.

## Standalone Rust worker

The native `pac-worker` runs the room, combat, self-play policy and learner in one binary. On the local Apple host, each workload ran four games with two workers and seed 1967000000. Both backends ran three times in interleaved order. Times include startup. Other verification jobs used this host during benchmarking.

| Workload | Legacy TypeScript median wall | Standalone Rust median wall | Wall speedup | Median CPU seconds, legacy → Rust |
| --- | ---: | ---: | ---: | ---: |
| Full-action RL gradient update, 18,633 decisions | 7.58 s | 1.28 s | 5.90× | 17.25 → 2.47 |
| Craft v6 versus v5 mirrored validation | 35.15 s | 5.23 s | 6.72× | 78.47 → 9.60 |

Every RL run produced byte-identical gradient, checkpoint and training JSON across backends. Both Craft implementations repeated their own output exactly. Challenger and champion files agreed across backends. Match reports differed where the historical planner combat harness and the pinned game oracle differed. The historical measurements below cover the earlier mixed-language worker.

On the local Linux x86-64 fleet mirror under emulation, one run per backend used the same four games and two workers. The full-action gradient update fell from 15.87 s to 1.53 s (10.35× wall, 31.84 to 2.85 CPU seconds). Its gradient, checkpoint and report matched byte for byte. Craft validation fell from 166.09 s to 7.18 s (23.14× wall, 331.28 to 13.82 CPU seconds). All four Craft lobby placements differed between the historical TypeScript planners and the pinned Rust planners. The runs selected the same champion. Repeating the same four Linux games with the TypeScript room and policy and the pinned Rust planner combat backend produced a byte-identical validation report to the standalone Rust worker. These timings measure a local mirror, and production network or provisioning time is outside the measurement.

The four-game measurements used these arguments from the lab directory. Set `PAC_FLEET_REFERENCE=1 PAC_RUST_GAME=0 PAC_RUST_COMBAT=0` to measure the original self-play runtime. For each reference trial, run `sh full-match/run-native.sh` with those environment variables and the same arguments in place of the Rust executable. Supply a prebuilt reference bundle through `PAC_NATIVE_BUNDLE` to exclude the TypeScript bundler from timing. The native executable is `sim-rs/target/release/pac-worker`. Use a separate output directory for each run.

```sh
sim-rs/target/release/pac-worker --seed=1967000000 --rl --rl-full-actions \
  --rl-gradient-only --rl-worker-gradients --rl-balance-phases --generations=1 \
  --rl-epochs=1 --games=4 --workers=2 \
  --rl-checkpoint=.full-build/native-action-verified/rl-checkpoint.json --output=/tmp/pac-rl-profile

sim-rs/target/release/pac-worker --candidate=full-match/benchmark/craft-v6.json \
  --opponent=full-match/benchmark/craft-v5.json --seed=1967000000 \
  --validation-games=4 --workers=2 --output=/tmp/pac-craft-profile
```

The supplementary board and placement-value networks train through the Rust `pac-fit` executable on CPU using Candle. Their refits use different random initialization and tensor kernels from the historical PyTorch trainers. The byte-identical checkpoint results above cover the online reinforcement learner. The supplementary models were checked by loading their exports and running held-out predictions.

## End-to-end fleet scheduling

A sequential local run on the Apple host compared the previous Python fleet controller and TypeScript workers with the Rust controller and workers. Both ran wave 9 with 32 games across four shards, two workers per shard, and one synchronized training update. Wall time fell from 22.27 s to 2.70 s (8.25×). Aggregate CPU time fell from 163.23 s to 18.37 s (8.89×). Both runs made 66,766 learner decisions. All four gradient shards and both checkpoints were byte-identical, and the gradient audit JSON agreed. This was one sequential pair on a local host. Cloud provisioning latency and paid fleet capacity were outside the measurement.

Reproduce the fleet pair from the lab root with the archived input checkpoints. The following shell block creates independent output directories and uses local workers. Substitute a matched pair of checkpoints to profile a new workload. Keep those inputs identical across both runs and record their hashes. Changing the checkpoints changes the expected decision count and timings. On a checkout without the archive, create a local full-action checkpoint with the command below. Use its `rl-checkpoint.json` as both base and sparring input in the fleet recipe for a self-contained comparison.

```sh
bootstrap=$(mktemp -d)
sim-rs/target/release/pac-worker --rl --rl-full-actions --rl-gradient-only \
  --rl-worker-gradients --rl-balance-phases --generations=1 --games=1 \
  --workers=1 --seed=1966000020 --output="$bootstrap"
```

```sh
(
  set -eu
  results=$(mktemp -d)
  for mode in rust reference; do
    mkdir "$results/$mode"
    reference=0
    if [ "$mode" = reference ]; then reference=1; fi
    PAC_FLEET_DIST="$results/$mode" PAC_FLEET_REFERENCE=$reference \
      PAC_RUST_GAME=0 PAC_RUST_COMBAT=0 /usr/bin/time -p \
      python3 full-match/train-wave.py 9 .full-build/distributed-rl/checkpoint-13.json \
      .full-build/distributed-rl/checkpoint-12.json 185000101 --updates=1 \
      --games-per-update=32 --parallel-shards=4 --workers-per-shard=2 --defer-benchmarks
  done
  for f in checkpoint-9.json wave-9/update-01/checkpoint.json; do
    cmp "$results/reference/$f" "$results/rust/$f"
  done
  for f in "$results/reference"/wave-9/update-01/seed-*/rl-gradient.json; do
    cmp "$f" "$results/rust/${f#"$results/reference/"}"
  done
  python3 - "$results" <<'PYTHON'
import json, sys
from pathlib import Path
root = Path(sys.argv[1])
def audit(mode):
    return json.loads((root / mode / "wave-9/gradient-audit.json").read_text())
assert audit("rust") == audit("reference")
print(root)
PYTHON
)
```

The documented command was also run end to end. It reproduced all 66,766 decisions, both checkpoint files, the four gradient shards and the audit. This second pair took 20.84 s on the historical runtime and 2.82 s on Rust (7.39× wall). The archived input SHA-256 digests were `6a4c6204f680fdf867a0bf3ed3a5ea986cb461343156971ef5cc62efc01d921a` for checkpoint 13 and `6cdc620d0d7cd0805d144cdee6752d1580d0a10f12442d8c547c5cc1b40c8840` for checkpoint 12.

Read elapsed time from `real` and aggregate CPU from `user + sys`. The wave publishes the update checkpoint both inside the update directory and at the wave root. For claims about fleet hardware, repeat on that hardware and report worker count, CPU quota, cache state and provisioning time separately.

## Historical mixed-language fleet workload

The release worker ran four matched-seed craft-v6 versus craft-v5 games with two processes on the local Apple host. Across two runs per backend, the median fell from **51.84 seconds** with the legacy TypeScript game and planners to **11.34 seconds** with Rust room simulation and Rust planner combat, formation and lineup scoring. That is **4.57× wall-clock throughput**. Combined worker CPU time fell from 109.37 to 19.90 seconds, or **5.50×**. Both modes used the same policies and JavaScript bundle. The two Rust runs and the TS-room/Rust-planner run produced identical validation results. Legacy planner results can differ for the harness reasons reported below.

On the quiet local Linux x86-64 worker mirror (Node 24.22.1 under emulation), the same four games, seed 1967000000 and two processes took **163.34 seconds** on the legacy stack and **11.97 seconds** with both Rust backends enabled, or **13.64×** higher wall-clock throughput. Combined worker CPU fell from **323.06 to 22.88 seconds**, a **92.9% reduction**. All 8,026 planner fights ran natively in 762 batches with zero fallbacks. This was one timed run per backend on the local mirror. Actual paid fleet throughput has not been measured. The challenger scores were 0.3906 and 0.5313 respectively. Planner choices can change where the legacy fight harness differs from the pinned game oracle.

## Measurements on the complete game engine

All timings below used the same local Apple machine. The fleet was also doing verification work during these runs. End-to-end timings include process startup.

| Workload | Previous | Rust | Speedup |
| --- | ---: | ---: | ---: |
| Four craft-v6 vs craft-v5 validation games, two workers, planner backend off/on | 41.65 s | 14.08 s | 2.96× |
| Same validation workload, tuned Rust backend, median of two runs each in off/on/on/off order | 51.72 s | 16.24 s | 3.19× |
| Replay four decompressed original logs, 508,384 events, median of three runs per engine | 27.57 s | 3.97 s | 6.95× |
| 12,444 combat summaries, interleaved eight-fight batches, previous vs tuned Rust CPU time | 10.02 s | 7.95 s | 1.26× |

On the local Linux x86-64 worker mirror under emulation, the same four validation games with two workers took 185.56 seconds on the TypeScript backend and 27.88 seconds with Rust planner combat and native base formations (6.65× wall). Worker CPU time was 367.82 versus 55.66 seconds (6.61×). All 8,026 native fight calls completed without fallback. These are local measurements on the worker runtime.

The live validation workload used seed 1967000000. TypeScript ran the live room and policy, and Rust ran planner fights. The tuned build also scored depth-zero formations inside Rust. Replay used the first four sorted original logs, with intermediate tracing and hashing disabled on both engines. Both engines reproduced recorder counters, placements and final hashes. Replay does not run the policy that produced the decisions.

The planner comparison made 15,649 paired calls with zero unsupported fights or fallbacks. Fight outcomes agreed 15,545 times. Formation decisions agreed 506/515 times and lineup decisions agreed 242/247 times. The pinned TypeScript oracle reproduced Rust winners and fight durations on all 346 HP-swing disagreements. Restoring the legacy harness inventory behavior reproduced 311 of these results, and restoring its clock behavior reproduced the other 35.

The native depth-zero formation search reproduced all 320 reference decisions. The combat tuning comparison reproduced exactly the same serialized summaries and used 20.7% less process CPU time. For a standalone replay, run `target/release/game-replay LOG_OR_DIRECTORY --summary` from the crate. It emits one JSON result per game. Use `--out=DIR` for per-command fidelity checks and compressed traces.

## Whole-game shop profile

A sampling profile of full-game replay put the shop pool filter, species parsing and species-name conversion at the top of the CPU stacks. Rust now caches the parsed regional variants, reuses the current region's eligible variants across copies, and tests the player's eligibility once per distinct species within a pick. Every eligible regional copy still makes its own draw before filtering, and selection retains pool order.

Across three interleaved runs per version on the four original benchmark logs, median process CPU time fell from 2.90 to 1.04 seconds, a 2.78× improvement. With this optimization included, replay of the same four logs took a median of 1.85 seconds versus 38.60 seconds for the TypeScript oracle in a separate three-run comparison on the shared host. All four emitted identical game summaries. Earlier wall-clock numbers in the first table predate this change.

On the 18-core host, an independent native replay scaling test before the shop change completed the 36 original games in 19.31 seconds on one worker, 5.24 on four, 3.29 on eight, 2.25 on twelve, 2.26 on sixteen and 1.88 on eighteen. Each worker processed its own sorted shard. All results retained the original placements and final counters. This measures replay throughput on the local machine.

## Training fidelity

With the native-action checkpoint, a four-lobby direct-RL gradient update using two workers made 19,026 decisions. Keeping planner combat in Rust on both runs, switching the live room from TypeScript to Rust reduced worker-reported update time from 12.23 to 7.19 seconds. The training report, gradient and checkpoint JSON files were byte-identical. A separate single-lobby audit verified 3,613 applied commands, choices and vectors, 4,468 policy decisions, and the recorder's final snapshot and counters.

## Historical combat experiments

The figures below were measured on an earlier sandbox. The current port includes the heap A*, reduced movement result, dense tables and serial Node batch improvements. The earlier experiments lived in the sandbox
`.sim-sandboxes/perf` (snapshot of MAIN taken 2026-11-25 01:52). MAIN has moved on since
(core + porter merges), so re-apply the edits below onto a fresh sync. Don't copy the files over.

### Guardrail used
Baseline = sandbox snapshot before any edit. For every step: `target/release/trace` on
`parity/data/cases.jsonl` (4,148) and `coverage-cases.jsonl` (856) must give **byte-identical** output
(cmp against the baseline files), and `bench` summary digests must match. Baseline explained.py:
cases: identical 44 / explained 4104 / REAL-MISMATCH 0, ticks matched 593392/3611449;
coverage: identical 9 / explained 847 / REAL-MISMATCH 0, ticks matched 59906/719725.
Since every step's output is byte-identical to the baseline, the explained.py numbers carry over.
Scripts are in the session scratchpad: tools/verify.sh (build, run, cmp, bench) and
tools/{sp,addr,callers}.py (samply + atos line-level profile).

### Measured (Apple M5 Max, 18 cores, shared machine with load 5-15: about ±10% noise; best of 3)

| step | summary fights/s, 1 thread | summary, 18 threads | traced, 1 thread |
|---|---|---|---|
| baseline, traced runner (`trace`) | – | – | 589–720 |
| baseline summary path (`run_case_opts(fc,false)`, new `bench`) | 1,081–1,597 | 12,340 (load 15) | 566 |
| + pooled command snapshots, heap A* (`find_path_len_first`), dense data tables | ~2,350 | – | – |
| + discriminant membership filter on OrderedMap/OrderedSet, EffectSet kind cache, alloc-free get_effects | **~2,600–2,800** | **27,560** (load 6) | 947 |

Net: about 1.8x on the summary path at the same load (1,550 to 2,700). The traced runner sped up by
the same core gains. Task 4 (LTO/codegen-units/target-cpu/allocator/PGO) was **not started**.

### Changes in the sandbox (each one verified byte-identical)
1. `src/fast.rs` (new): `FastContext` (per-thread, warms data), `run_many`, `summary_digest`;
   `src/bin/bench.rs` (new): `bench <cases> --threads=N --reps=R [--trace]`. The summary-only digest
   equals the traced-run digest. `lib.rs`: `pub mod fast;`.
2. `core/simulation_command.rs`: thread-local pool of snapshot buffers (`take/return_snapshot_buffer`).
   `pokemon_state::update_commands` and `Simulation::update` return early on an empty list and
   otherwise snapshot into a pooled Vec (`drain(..)`, same drop order) instead of `commands.clone()`.
3. `utils/pathfind.rs`: same A*, but the open list is a BinaryHeap keyed by (f bits, insertion index).
   Proof sketch in the code: a stable sort followed by shift() picks the min of (f, insertion index),
   and `find(same cell)` reduces to the f of the cell's latest push. There is a thread-local arena and
   a new `find_path_len_first` (MovingState.move reads only len and path[0]). An exhaustive test
   compares it with the literal upstream algorithm (`find_path_reference`).
4. `data.rs`: private `Dense` enum-indexed copies; `synergy_tiers/synergy_thresholds/item_stats`
   no longer SipHash (has_synergy_effect alone was 11% of CPU). The HashMap fields are unchanged.
5. `js.rs` OrderedMap: 256-bit filter on `mem::discriminant(key)` (exact for fieldless enums, inert
   for Eid/Pid). A clear bit means absent, so most `effects.has`/`items.has` calls skip the scan. Bits
   are recomputed on delete. Includes a randomized model test.
6. `effects/mod.rs` EffectSet: parallel `kinds` Vec recorded at `add`; new `values_of_kind`,
   `slot_of_kind`. `get_effects` builds only matching effects (no alloc when none match), with no sort
   for len<2. The periodic loop in `pokemon_state::update` uses `slot_of_kind`, so there is no Rc
   clone or virtual `kind()` per effect per tick. This assumes an effect's `kind()` is constant.

### Current profile (summary path, after the steps above; self time)
status::update_all_status 24% (about 35 flag checks, each re-indexing `sim[pokemon]`),
pokemon_state::update 14%, pathfind search 13%, update_commands 10%, malloc/free 6.5%,
Simulation::update 5%, attacking_state::update 4%, `Index<Eid>` bounds checks about 5% spread out.

### Next wins without API changes (ranked, estimates)
1. Build profile: `lto="fat"`, `codegen-units=1`, then PGO trained on cases.jsonl: +10-25%.
   target-cpu: check the Boat xlarge CPU first (boat_fleet.py does not name it). Rust does not contract
   FMA, so keep it that way and never use fast-math. mimalloc: +3-6% (malloc is now about 6%).
2. update_all_status fast path: if every pre-`update_rage` condition is false at entry, nothing runs
   in between, so jump straight to update_rage (exact). Load the status flags once per check, not
   once per index: −10-15% of total.
3. pathfind: move_ runs one A* per free outer-range cell from the same start. A single reverse search
   could replace them, but tie-breaking must match exactly, so it needs a proof. As a cheaper option,
   cache per tick by (coords, start, goal): 5-10%.
4. `get_all_pokemon_coordinates` / `get_outer_range_cells` / team snapshots: SmallVec or reused
   buffers: 2-4%.
5. Per-fight setup (`make_player`, `construct`, uuid `format!`, `Pkm::parse` string matching on case
   load): about 5% of the summary path; matters for many short fights.
6. `Index<Eid>`: hoist `&mut sim.entities[e]` locally in the hot loops (no unsafe).

### Wins that need API changes (not done)
1. Enum dispatch / `kind` stored outside `Rc<dyn Effect>` (EffectSet of `(HookKind, Rc)` exposed),
   with per-hook-kind effect lists maintained on add/delete: removes the get_effects scans and Vec
   returns (have hooks take a callback or a SmallVec). Est. 5-10%.
2. Typed `EffectSet`/`OrderedSet<EffectEnum>` as true bitsets plus an order Vec, which needs a `Key`
   bound on OrderedMap: the remaining set cost, about 3-5%.
3. Arena/Simulation reuse across fights (`Simulation::reset` keeping capacities; `PokemonEntity`
   String id becomes u32): needs constructors/fields to change. Est. 5-10% for short fights.
4. `Eid` index access without bounds checks (`unsafe` or a generational arena API): 3-5%.

### Semantic opt-ins (user decision, NOT implemented)
- Coarser ticks (tick_ms 50 instead of 25): about 2x, but outcomes change.
- Early stopping once a fight is decided (e.g. one side has all units dead except spawns, or an HP
  ratio threshold): 10-30% fewer ticks. Changes hp_swing/remaining in edge cases.
- Summary-only planning sims could stop at the first unsupported feature.

### Fleet ceiling (TS self-play profile, local, craft-v5 vs craft-v5, seed 1900000001, 8 games, 8 workers)
Busy CPU 217 s (+42 s idle, mostly the parent). Every sample is assigned to exactly one bucket by
what is on its stack:

| bucket | % busy CPU |
|---|---|
| COMBAT, lab planning sims (engine.ts fight/fightSummary from combat-lineup.ts 35% + formation.ts 34%, inside Simulation) | 55.1 |
| lab engine.ts setup outside Simulation (Player/Pokemon/schema construction for those sims) | 14.0 |
| COMBAT, real game fights (Simulation inside the game room) | 5.6 |
| lab policy non-combat (agent/reinforcement/craft/spending/value...) | 8.6 |
| GC (unattributed) | 4.0 |
| module load/startup | 3.4 |
| shop/pool | 2.8 |
| mini-game/town | 1.9 |
| room commands (phase/economy/evolution) | 1.8 |
| colyseus server/schema (outside the above) | 1.5 |
| lab harness (self-play/room) | 0.3 |
| matchmaking | 0.2 |

Inside combat, colyseus schema setters/getters alone take 16.5% of busy CPU, and 9% more is in
engine.ts setup. pokemon-state 13%, pathfind 9%, status 6%, pokemon-entity 5%.
Amdahl: replacing only combat (including engine.ts setup) leaves 25.3% of the CPU, so the ceiling is
**about 4.0x**. Replacing only the planning sims (69.1%) caps at about 3.2x. Porting the whole game
loop as well, with lab policy still in TS (about 9-12% left), would cap at about 8-10x.

## Foundation training and fleet turnaround, November 25, 2026

The eight v7 foundation learner logs in `.full-build/experiments/foundation-v7` contain three validation receipts. The launcher killed three jobs at its 900-second deadline after 15, 11, and 13 completed updates. Two others stopped after 11 updates each when Grass synergy unlocked a fourth tier and the Rust action generator indexed past the three berry trees. In total, 61 updates and 69 minutes 11 seconds of VM time were spent on jobs that produced no validation receipt.

The Rust launcher now checks learner arguments with the available host worker, ships compressed worker and controller executables and gives a dedicated learner up to one hour by default. The Grass action generator visits existing trees in order and offers only ripe ones, matching the reference when a tree slot is absent. A regression test covers tier four with three trees. The learner reuses identical encoder inputs within an optimizer epoch and skips unused gradient features, zero-weight actor work, and board indexing for carousel-only menus. Rollout seeds, update boundaries, gradient summation order, and validation pairs are preserved.

The fleet compresses a missing Linux worker once per controller run and verifies the decompressed SHA-256 on each VM before publishing it. Reused machines start the next installation as each slot frees up. Healthy retained machines are extended during preparation. A 128-machine controller test recorded 128 extension calls in total, eliminating the 128 sequential extension calls previously made on return. A fully cached 16-game arena evaluation requesting 128 machines completed in 0.09 seconds on the host with the Boat executable deliberately set to fail on any call.

The Linux release now records content hashes and stable modification times for individual snapshot paths. Cargo can reuse unchanged inputs across staging directories. The game, math, and calibration checks use independent fixtures and run concurrently. Publication waits for all checks. A source-changing release took **150 seconds** from snapshot creation to publication. The previous reserve release log spans **247 seconds**, measured from log creation. These builds contained different edits. The new release passed all 122 combat traces, the full calibration capture, whole-game replay, and the host workspace's 52 tests. The compressed dedicated learner payload measured **7,424,645 bytes** including its policy inputs, versus Boat's reported 28.4 MB for the previous learner launches.

An immediate repeat of the verified release took **70 seconds** end to end. Cargo reported 0.43 seconds for the workspace release and 0.29 seconds for the research binary. The parity suites ran again.

### Same-VM Linux benchmark

The benchmark used one already-running Boat xlarge with 16 vCPUs. Both versions ran in a separate directory on that machine. The starting learner was blank, the foundation and opponent were both Craft v7, and spending macros and draft policy were disabled to match the eight learner jobs. Each trial reset its output directory. For the production-sized test, run each worker with the following arguments in a directory containing the v7 policy.

```sh
./pac-worker --rl --rl-foundation=craft-v7.json --opponent=craft-v7.json \
  --rl-rate=0.06 --rl-epochs=3 --games=128 --workers=16 --generations=1 \
  --validation-games=200 --seed=7200000001 --output=trial
sha256sum trial/rl-checkpoint.json trial/rl-training.json trial/validation.json
```

The smaller test used two consecutive updates, 32 games per update, and 32 validation games. Training time comes from `PAC_RL_TIMING`. End-to-end time starts immediately before launching the worker on the VM and includes its final validation and output writes. Transfer and VM provisioning are measured separately from game execution.

| Workload and elapsed time | Old worker samples (s) | New worker samples (s) | Median speedup |
|---|---:|---:|---:|
| 128 games × 1 update and 200 validation games, training | 48.33, 59.70 | 43.60, 40.10 | 1.29× |
| 128 games × 1 update and 200 validation games, end to end | 80.61, 92.17 | 76.86, 69.62 | 1.18× |
| 32 games × 2 updates and 32 validation games, training | 21.17, 23.01, 22.00 | 21.48, 18.91, 19.10 | 1.15× |
| 32 games × 2 updates and 32 validation games, end to end | 26.97, 29.13, 27.90 | 28.48, 25.04, 25.24 | 1.11× |

Every trial produced identical SHA-256 digests for the complete checkpoint, training statistics, and validation games within its workload. For the production-sized workload, the checkpoint digest was `a27e8f33d0d37e9f2e7ab6eb94315d2727c1f99334f06d18e8480d7e36b8ce0d`. The starting Linux worker digest was `084afce914f3abd743b0b70a3288ef3a9f6f7db40da9a8cd0ed8331aa4bbea0f`. The verified replacement was `4686920128100ee4e1fb63c9558efbf373585a633c65fada1f0eb5c065022bed`. These measurements cover a single 16-vCPU worker. A complete 20-update learner and a 128-VM cold rollout were outside this timing sample.
