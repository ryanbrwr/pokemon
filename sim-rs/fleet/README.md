# Linux fleet workers

From the lab directory, build the standalone Rust programs and their compatibility bindings. The build verifies the release against the pinned worker runtime.

```sh
sh sim-rs/fleet/build-linux-bounded.sh
```

`build-linux-bounded.sh` runs `build-linux.sh` with the Mac kept awake and stops it after 25 minutes (`PAC_BUILD_LIMIT_SECONDS`). The compile runs under x86-64 emulation on Apple Silicon, so expect 3–6 minutes. Policy settings, including the trait weights (`traitWeight<Trait>`), are read from the policy file at run time, so changing them needs no rebuild.

The build targets Linux x86-64 with glibc 2.31. It checks all 25,060 float samples and 200,000 power-function inputs against Node 24.22.1, regenerates the Matter fixtures, runs the Rust library tests, loads the addon, and compares a sample of combat traces against the pinned upstream oracle running in the same Linux container. Successful builds produce `sim-rs/fleet/dist/linux-x64/pac_sim.node` and its SHA-256 digest. The same directory contains the Linux C library, its header, the Python wrapper and the standalone `game-replay` executable. For a decision log or a directory of logs, use `game-replay LOG_OR_DIR --summary` for validated counters and placements, or `game-replay LOG_OR_DIR --out=DIR` for gzipped snapshots.

The verified ten-asset release manifest has SHA-256 `8e7998625e5852d73a1267eaf5fbfe0dab08cc5c652450bcfc5d29a1f1648781`. Its build-input fingerprint is `82092fb46fda7a97de4938635d8c9fd3848e0a9f8c323ac0b3214d58ac6ce61b`. These identify this release. Read the newly generated manifest when building a later revision. The final Linux check also matched a 130,883-event recorded game, both audited mirror games, 122 combat traces and all 50,204 bytes of the seed 92512 practice capture.

## Rust fleet and research executables

`pac-worker` accepts the existing self-play command line. `--supports` probes a particular invocation and `--capabilities` lists accepted modes. `pac-fleet train-wave` and `pac-fleet compare-checkpoints` schedule those workers, transfer weights, validate shard outputs, and merge or benchmark checkpoints. The existing wave, checkpoint comparison, gradient audit and fleet entry points select the Rust controller by default for supported commands. Native execution is the default. Use `PAC_FLEET_REFERENCE=1` to run the original controller for a comparison. Setting `PAC_FLEET_NATIVE_ONLY=0` explicitly permits historical controllers to handle options outside the native interface. The simulator’s Node and C bindings remain available for their existing callers. `pac-fleet install-workspace` installs the native trainer in an isolated namespace and publishes its retained worker pool. `full-match/boat-validation.sh` runs the Rust Boat controller for validation, league, RL training and finish studies.

`pac-arena arena`, `pac-arena loop`, `pac-arena fit-value` and `pac-arena board-fit` run research, capture outcomes, or fit the supplementary models. The native research runner also accepts `prep-ablation`, `control-swap`, `craft-corpus`, `research-campaign`, `golden`, `backfill` and `summary` through the corresponding historical launchers. `pac-fit value`, `pac-fit board` and `pac-fit board-export` are standalone CPU programs. For a local experiment, set `PAC_ARENA_LOCAL=1` and `WANDB_MODE=offline`. Native research writes game, stage and epoch tables in Parquet and W&B transaction journals in the original experiment layout. Percentile intervals resample mirrored seeds. The Rust analysis uses seed 88831 by default, configurable with `PAC_ARENA_ANALYSIS_SEED`.

For the complete subcommand inventories, see the Rust dispatchers for [fleet operations](src/main.rs), [research campaigns](../arena/src/main.rs) and [training utilities](../src/bin/pac-train.rs).

For an isolated, local wave, follow the [32-game fleet recipe](../PERF.md#end-to-end-fleet-scheduling). Use `--parallel-shards`, `--workers-per-shard` and `--local-worker-budget` to bound concurrency. Remote training supports `--boat-retained-workers` for process reuse and `--boat-dynamic-shards` to assign queued shards as slots become available. Preserve an independent output directory per run. Inspect the wave's per-update report and gradient audit before promoting a checkpoint.

Run a mirrored policy screen directly with the Rust arena executable. With 128 existing registered VMs, the following command plays 1,024 games per arm on common development seeds. `--share-boat-pool` uses existing VMs and leaves their lifetimes with the pool owner. A sealed confirmation uses a fresh experiment name, a previously unused seed range and the chosen depth against the frozen v6 opponent.

```sh
sim-rs/target/release/pac-arena arena --name trait-depth --boat 128 --share-boat-pool \
  --base full-match/benchmark/craft-v6.json --opponent full-match/benchmark/craft-v6.json \
  --games 1024 --no-early-stop --reference v6 --arm v6=--stage-matched \
  --arm depth-1=policy:traitDepth=1,--stage-matched --arm depth-2=policy:traitDepth=2,--stage-matched \
  --arm depth-3=policy:traitDepth=3,--stage-matched --arm depth-4=policy:traitDepth=4,--stage-matched
```

## Live fleet dashboard

From the lab root, run `sim-rs/target/release/pac-arena benchmark-dashboard --open`. The dashboard at `http://127.0.0.1:47835/benchmark` refreshes fleet activity every five seconds. Start training with the current host `pac-fleet train-wave` and evaluation with the current `pac-arena arena` or `pac-fleet` mirrored evaluator. Jobs can use a custom output directory. Their controllers publish heartbeats under the lab root at `.full-build/fleet-live`. Use the same `PAC_FLEET_ROOT` for the runners and dashboard.

Each row shows the job, active VM count, completed and target games, newly played games per second and estimated time to finish the remaining games. A VM with multiple leased lanes counts once in that job. Local simulations use zero remote VMs. The throughput window is at most 60 seconds, and cache hits count toward progress only. Shards report on completion, so ETA can fluctuate or be unavailable before results arrive. Hedged training counts accepted games once when the update's collection finishes. Synchronous checkpointing, final evaluation reports and VM teardown can take additional time. Each evaluation screen has its own target.

A heartbeat older than ten seconds shows **Heartbeat lost** and clears its live metrics. The dashboard shows concurrent jobs and the most recent terminal job of each kind from the last 24 hours. If no evaluation heartbeat exists, the most recent completed arena log from that window appears as an archived recorded average. Jobs started with older binaries, separate Candle board fits, and unrelated provider activity do not publish these game counters.

## Check a running arena evaluation

From the lab root, run `sim-rs/target/release/pac-arena status EXPERIMENT` to see the total games in published shard receipts, the rate recorded in the last minute, and the age of the newest receipt. This reads local results without polling or starting VMs. Cached results also count. Receipts arrive in batches, so a quiet interval can occur while workers are computing. Re-run the command for a fresh snapshot.

## Profile a full wave on retained hardware

See the [measured hardware results](../PERF.md#full-training-waves-on-boat-hardware) and [per-shard timing data](profiles/movement-wave.json). From the lab root, choose a shared pool registry whose `workers` object contains eight registered, available VM IDs. Use a fresh output directory per trial. This example replays the archived training workload used for the movement study. It schedules eight updates of 128 games. Each update runs eight shards of 16 games. `--boat-only` requires a remote receipt for every shard. `--share-boat-pool` keeps the borrowed VMs running and forbids new starts.

```sh
export PAC_FLEET_DIST="$(mktemp -d)"
: "${PAC_BOAT_POOL:?Set PAC_BOAT_POOL to the shared eight-worker pool JSON}"
sim-rs/target/release/pac-fleet train-wave 9 \
  .full-build/distributed-rl/checkpoint-13.json .full-build/distributed-rl/checkpoint-12.json \
  185000101 --updates=8 --games-per-update=128 --parallel-shards=8 --workers-per-shard=2 \
  --boat --boat-only --reuse-boat-wave=8 --share-boat-pool --boat-pool="$PAC_BOAT_POOL" \
  --boat-retained-workers --boat-cache-weights --defer-benchmarks
```

Set `PAC_FLEET_LINUX_WORKER` to an absolute Linux worker binary path to compare two builds. Keep the same seeds, pool, controller, inputs and concurrency. Run each arm sequentially. Change `--workers-per-shard` to study CPU concurrency, or replace `--boat-cache-weights` with `--boat-inline-weights` to measure the transfer mode. Cross-run cache hits and concurrent load on borrowed machines affect wall time. Record the first update separately and include the remaining seven updates.

Each `wave-9/update-*/report.json` contains collection, merge and total update seconds. The eight seed logs alongside it contain `PAC_FLEET_SHARD_TIMING`. Its `setupMs` covers remote input preparation after the controller acquires a lane. `transportMs` covers the streamed remote call, including the worker time in `nativeMs`. Subtract `nativeMs` before attributing the difference to dispatch and return. Concurrent shard times overlap. Use whole-wave elapsed time for throughput. The update reports identify remote shards and new starts. Compare all 64 gradient files, eight checkpoints and the final gradient audit between matched trials.

On a worker, identify the specific retained daemon by its wave socket directory in `/proc/PID/cmdline`. For a 60-second user-space profile, run `sudo -n perf record -q -e cpu-clock:u -F 99 -p PID -o /tmp/wave-perf.data -- sleep 60`, then `sudo -n perf report --stdio --no-children --sort dso,symbol -i /tmp/wave-perf.data`. Restrict sampling to the trial's worker process. Record the worker model and available CPUs with `lscpu` and `nproc`.

## Run a 16-VM training wave

From the lab root, point `PAC_BOAT_POOL` at a registry containing your 16 allocated VM IDs. Build the current host controller and Linux release as described above. The command below reproduces the selected single-learner trial. Choose a fresh output directory for every learner. For campaign training, supply the campaign's actual checkpoints and next unused seed range. Run deferred evaluation before promoting a checkpoint. Borrowed VMs remain allocated after the command exits. The owner must stop them by the reservation deadline.

```sh
export PAC_FLEET_DIST="$(mktemp -d)"
: "${PAC_BOAT_POOL:?Set PAC_BOAT_POOL to the shared 16-worker pool JSON}"
sim-rs/target/release/pac-fleet train-wave 9 \
  .full-build/distributed-rl/checkpoint-13.json .full-build/distributed-rl/checkpoint-12.json \
  185000101 --updates=8 --games-per-update=128 --parallel-shards=16 --workers-per-shard=8 \
  --boat --boat-only --reuse-boat-wave=8 --share-boat-pool --boat-pool="$PAC_BOAT_POOL" \
  --boat-retained-workers --boat-cache-weights --boat-persistent-stream --defer-benchmarks
```

The host Rust controller opens an authenticated Boat SSH session per busy VM lane, reuses it across all eight updates, and closes it when the wave exits. The standard single-lane configuration uses one session per VM. Binary checks, checkpoint verification, shard launch and gradient return use the same session on a warmed VM. After the first cache miss on a VM, the controller attaches small checkpoint payloads to subsequent launches. The VM verifies and installs missing objects before starting the shard. Large inputs can use staged SCP. A broken or incomplete reply is rejected before publication. The existing shard retry writes to a unique output path and the learner still validates seeds and checkpoint identity before merging. Use the current host controller. The existing Linux worker and its verified controller already support the wire commands. Omit `--boat-persistent-stream` to compare with the Boat exec API on the same pool.

Measure from controller launch to exit. Verify 16 remote shards per update, eight completed checkpoints and the final gradient audit. Compare matched runs using the same shard count and seed layout. The [persistent stream benchmark](../PERF.md#persistent-training-connections-on-16-vms) compares this command against Boat exec. The [dedicated 16-VM study](../PERF.md#dedicated-16-vm-training-benchmark) includes a two-learner comparison and separate cold and warm measurements.

### Historical TypeScript worker with Rust bindings

For a reference run using the TypeScript worker, set `PAC_RUST_GAME=1` on the process that starts an arena evaluation or training wave to run the live room in Rust. Set `PAC_RUST_COMBAT=1` to use the Rust formation and lineup planners. Either flag works independently, and both can be enabled for the same run. The fleet stages the verified addon with each run and forwards its path to fresh and retained workers. Each warm evaluation slot checks the JavaScript bundle, addon contents, backend selection, comparison mode, thread count and stats directory before reusing a process.

`PAC_RUST_COMBAT_COMPARE=1` runs both combat implementations for each planner decision. Set `PAC_RUST_COMBAT_STATS` to a worker-side directory to capture counters and disagreeing fights. `PAC_RUST_COMBAT_THREADS` defaults to one because self-play already parallelizes across worker processes.

For a live decision audit, set `PAC_RUST_GAME_VERIFY_DIR` to a worker-side directory containing reference decision logs for the selected seeds and seats. The release check replays a complete match recorded on Linux Node 24.22.1 through the standalone binary and compares its snapshots with the pinned upstream room. It also runs both recorded mirror lobbies through the live Rust room and verifies their policy commands, final state and random cursors. The check restores the recordings’ season and human Elo in its temporary test environment.

The retained evaluation daemon and training shard size their process pools from the worker's available CPUs and Linux CPU quota. Native planner threads share that budget. A standard worker keeps its existing ceiling of 16 processes. Small shards still launch at most one process per game.

## Historical mixed-language worker benchmark

Four mirrored craft-v6 versus craft-v5 lobbies at seed `1967000000` ran sequentially by configuration in the Linux x86-64 Node 24.22.1 container on an Apple Silicon host. Both runs used the same JavaScript bundle, two worker processes and the same six-CPU affinity. CPU time sums the worker processes.

| Backend | Wall time | CPU time |
| --- | ---: | ---: |
| TypeScript room and planners | 163.34 s | 323.06 s |
| Rust room and planners | 11.97 s | 22.88 s |

The native run completed 8,026 planner fights with zero fallbacks and ran 13.64× faster by elapsed time. The legacy planner's item and countdown handling can change decisions and placements. In a separate Linux comparison, all 346 captured fight disagreements matched the pinned upstream oracle on the Rust side.

### Standalone Linux worker measurements

Four games ran with two workers, seed 1967000000, on the Linux x86-64 Node 24.22.1 container under emulation. Each backend processed the same CLI workload once. The original controller had both Rust backend flags disabled.

| Workload | TypeScript wall / CPU | Standalone Rust wall / CPU | Wall speedup |
|---|---:|---:|---:|
| Direct-action training | 15.87 s / 31.84 s | 1.53 s / 2.85 s | 10.35× |
| Craft v6 versus v5 | 166.09 s / 331.28 s | 7.18 s / 13.82 s | 23.14× |

The training gradient, checkpoint and report matched byte-for-byte. Craft placements differed with the legacy planner. A second TypeScript run on the same four seeds with the corrected combat planner produced byte-identical validation output to the standalone Rust worker.

### Foundation learner turnaround

Run the normal Rust launcher from the lab directory with the release host worker and controller built. For example, this reproduces the short v7 timing workload.

```sh
PAC_BOAT_SIZE=xlarge PAC_BOAT_RL_FOUNDATION=1 PAC_BOAT_RL_RATE=0.06 PAC_BOAT_RL_EPOCHS=3 \
  full-match/boat-validation.sh --rl-train full-match/benchmark/craft-v7.json 7200000001 2 32 32
```

This command launches a dedicated Boat job. The arguments after the seed are updates, games per update, and validation games. When the host release worker is available, the launcher checks the actual arguments with `--supports` before making a Boat request. The learner upload contains compressed Linux worker and controller binaries, the manifest, and policy/checkpoint inputs. Evaluation uses the trained checkpoint in the same sandbox. Each foundation learner still runs on one VM.

For an arena sweep over existing workers, use `pac-arena arena --share-boat-pool` with the usual experiment arguments. The controller opens the pool on the first uncached shard and sizes VM preparation for the largest group of shards that can run together between statistical checks, allowing up to four machines for shard retries on small runs. Workers take the next installation as soon as one finishes. A fully cached evaluation can complete without contacting Boat. Explicit `pac-fleet up N` still waits for all requested machines to finish preparation.

Dedicated RL jobs allow up to 3,600 seconds by default. Other dedicated validation modes default to 900 seconds. Set `PAC_BOAT_TIMEOUT_SECONDS` to impose a different positive wall-clock limit. `PAC_BOAT_RL_BUDGET_MS` separately lets the worker finish an update and reserve time before starting the next one.
