# Pokémon Auto Chess engine

The goal is a native engine calibrated at 1500 ladder Elo. The main goal thread owns wave assignments, checkpoint lineage, promotion, and the strength claim. Capy is the cloud operator and Boat runs the simulation shards.

## Capy handoff

1. Check out this repository on Capy Cloud. Use Node 24+, npm, Python 3, git, and an authenticated Linux Boat CLI. Keep its credentials in the Capy workspace secret store.
2. Get the assigned wave number, seed range, incumbent checkpoint, and checkpoint digest from the main goal thread. Put weights under the ignored `inputs/` directory and verify the digest before launch.
3. Start the assigned wave with `bash capy-boat-wave.sh WAVE_NUMBER inputs/checkpoint.json FIRST_SEED`. Boat is required. Set `PAC_BOAT_POOL` to the registry file for a dedicated, pre-warmed 64-worker Boat pool and `PAC_BOAT_POOL_WAVE` to the wave that owns it. Use an idle pool reserved for this job.
4. Return the checkpoint and SHA-256, the 128-game mirrored report, the final-board holdout report, and failures to the main goal thread. The worker does not change the main incumbent. The job uses included Boat starts and carries no prepaid spending allowance.

Each training wave runs 1,024 native full-action games. The held-out score against 256 recorded first-place boards measures board combat. Keep those boards out of training and checkpoint selection. Report actual ladder calibration separately.

The runner uses the fixed Craft opponents and rolling frozen sparring by default. For a different curriculum, use the exact options assigned by the main thread. `setup.sh` pins the upstream game revision and installs its dependencies.
