# Auto Chess Practice Lab

Practice one preparation phase and fight at a time. Load one of your Pokémon Auto Chess replays, change your choices, then compare that board with the original across identical combat seeds.

## Start on macOS

Open [Start Practice Lab.command](Start%20Practice%20Lab.command), or run:

```sh
./'Start Practice Lab.command'
```

The lab opens at [http://127.0.0.1:47832](http://127.0.0.1:47832). Keep the Terminal window open while playing. First launch needs Git, Node.js 24, npm, and internet access to install the pinned upstream engine and fetch the community opponents. It reads up to five recent `replay-*.colreplay` files from Downloads at startup. You can instead give the launcher explicit replay paths or import a replay from the page.

## A first drill

Open **Stage 22 vs. barabara** from the November 22 8:40 PM match. You start at **47 HP, 59 gold, level 8**.

1. Run the comparison as-is to see the baseline. Move Iron Bundle one row back and rerun.
2. With the same seed, try spending down to around 40 gold. Buy shop offers and swap in upgrades you can actually field. Keep track of gold left and average HP swing.
3. Try a different shop seed. Switch the opponent to your original board, another replay board, or a rated community bot. Look for decisions that keep helping across setups.

## Agent interface

`GET /api/catalog` lists round IDs and bot IDs. `POST /api/reset` accepts `{ "id": "<round-id>", "opponent": "self", "seed": 2026 }`. Opponents can also be `recorded`, a community bot ID, or `mirror:<round-id>`. The response contains an `episode` ID and an observation with shop, budget, both boards, and `legalActions`.

`POST /api/step` accepts `{ "episode": "<episode-id>", "action": { "type": "fight" } }` or any action from the observation. A terminal step includes the result, matched baseline, and reward in HP-swing points compared with that baseline. Preparation actions return zero reward. The terminal observation includes gold left so an agent can model its own spending penalty. Reset for each episode. `POST /api/compare` accepts the round/opponent/seed plus an `actions` array and up to 12 `trials` for one-shot evaluation.

## Fidelity

- Fights use the upstream combat engine and weather logic at the pinned v6.11.2 revision. A replay exposes board state but omits some hidden server state and original randomness. A simulated baseline can differ from what happened live.
- Rerolls use the upstream shop with a reconstructed pool. Opponents’ hidden shop reservations, other lobby players’ unseen copies, and some regional buys aren’t recovered. The visible starting shop is taken from the replay.
- The official bot Elo applies to the community script. In the lab, the bot fields its scripted stage board. It does not observe your moves or adapt during preparation.
- Episodes cover one round and use a fixed original board for comparison. The lab provides reset, step, and reward for experimentation. It does not train a model or simulate how spending changes a full eight-player game.
- Replays stay on this computer. The lab fetches the public bot catalog and definitions, with a local fallback cache. The UI uses original, text-only board cards.

Built on [Pokémon Auto Chess](https://github.com/keldaanCommunity/pokemonAutoChess/tree/5fb68163dcc19f1d43dbcc711ad5b88f694c1560), distributed under the upstream [GPL-3.0 license](https://github.com/keldaanCommunity/pokemonAutoChess/blob/5fb68163dcc19f1d43dbcc711ad5b88f694c1560/LICENSE).

## Full Match Practice

[Start Full Match.command](Start%20Full%20Match.command) opens [http://127.0.0.1:47834](http://127.0.0.1:47834). First launch fetches a full checkout for the original client art and builds the game locally. You need a signed-in Codex CLI to use the optional Codex policies or in-match coach. There is no Pokémon Auto Chess sign-in in local training.

Start a fresh match to play one human seat against seven dynamic opponents. All eight seats share the upstream shop pool, use the same income and XP rules, and receive the same stage-specific choice mechanisms. The original client renders boards, fights, items, portals, carousels and Pokémon choices, including the Stage 20 legendary draft. **Ready / skip** finishes prep, skips an unattended carousel, or speeds up a fight. **Manual prep** lets you spend as long as you need making decisions. The user can still walk to collect carousel choices in the original client.

The local opponents buy, reroll, buy XP, position, equip and choose using their own live state. The launcher uses the [practice profile](full-match/benchmark/practice-policy.json), which enables the evaluated crafting policy. Its 62.3% placement comparison is against the previous local default across 32 mirrored lobbies. Hardware training results and public finish-board scores are in the [progression report](full-match/benchmark/progression-training-report.json). The profile retains the provisional local rating scale. The launcher runs the opponent and advice policies on the local engine. The **Engine advice** button returns one move, with the decisive evidence and a close alternative when available. It compares available upgrades, a funded level with a unit to field, bounded rerolls for known pairs, current draft choices, and eligible item assignments. Immediate board changes can be checked against visible opponent boards using paired combat simulations. The coach uses 61 anonymized public ranked finishes (1,401–1,495 Elo) as lineup and item references. These include final compositions and placements. They cannot establish decision accuracy or coaching Elo. The local engine scores these moves from game rules and matched combat samples. Opponent strength is measured in the separate benchmark below. Advice estimates value under uncertainty. Packaged effects and music that are not checked into the upstream repo are served through the local host from the official asset paths.

The [late-game training report](full-match/benchmark/late-1500-report.json) records full self-play lobbies, held-out player lineups, and the shop-spending diagnosis. It separates model evaluation, local placement, and synthetic combat against public ranked finishes.

### Coach replay benchmark

The [replay decision report](full-match/benchmark/ranked-video-coach-report.json) compares the production Codex selector with actions observed in [Mezameru’s 6.11 replay](https://www.youtube.com/watch?v=WpZBZjhb7Mk) and [big weff’s historical 1,500 Elo games](https://www.youtube.com/watch?v=0KfGIUefJaE). Each case links to the source clip. The runner sends the visible pre-action context and the transcribed alternatives, then scores the selected action against the human decision. Repeat queries use alternate option order. The cases lack the raw replay state needed to run live combat probes. Some menus or eligible holders are only partially visible and are marked separately. The unchanged selector was then scored on a separate [Thomas Wang tournament holdout](full-match/benchmark/ranked-video-thomas-report.json) with a diagnostic timeout.

The first pass missed three decisions that informed follow-up changes: a short roll for an itemized Clauncher, saving for the Amorphous 5 level-up at 8 HP, and drafting Cresselia over Zapdos. The report measures the revised selector on those same clips, so those results are regression checks.

```sh
./.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/coach-benchmark.ts \
  full-match/benchmark/ranked-video-big-weff.json full-match/benchmark/ranked-video-meza.json --repeats=2
```

### Full-game agent API

These endpoints belong to port 47834. The round-only Practice Lab API remains on port 47832.

| Endpoint | Request body |
| --- | --- |
| `POST /training/reset` | `{"agents":false}` creates a fresh headless game and returns `roomId`, `key`, and `observation`. Set `agents:true` for Codex opponent policies. |
| `POST /training/observe/:roomId` | `{"key":"..."}` reads the current stage, phase, shop, choices, boards and action list. |
| `POST /training/step/:roomId` | `{"key":"...","action":{"type":"advance"}}` advances the current phase. Use an action from the latest observation to buy, reroll, level, place, sell, equip, combine, select a choice or move in a carousel. |
| `POST /training/close/:roomId` | `{"key":"..."}` releases the episode. |

The step result contains a new observation, HP change, terminal flag, and placement reward. For a carousel `steer` action, supply signed `x` and `y` offsets in game coordinates. Positive `x` moves right and positive `y` moves down. Intermediate reward is 0. Terminal reward is `(5 - placement) / 4`. Use reset to sample new games. UI matches and headless episodes run separately. The integration exposes the environment, while policy optimization and training runs are driven by the caller.

For Python, import `FullMatch` from [full-match/environment.py](full-match/environment.py). It uses the standard library. `reset()` returns the observation, and `step(action)` returns the next observation, reward, terminal flag, and HP change.

### Ten-game training block

Mistake alerts are on by default. The overlay stays quiet when the evidence is weak. It calls out rerolls that discard an affordable upgrade, XP purchases that consume the gold for an upgrade without buying a usable slot, and item placements with a clearly better alternative in matched combat samples. These checks prioritize precision, so they intentionally cover only some mistakes. The **Mistake alerts** control turns them off.

Local Training Elo starts at 1,150 and stays provisional for the first ten completed UI matches. The rating uses pairwise placement Elo with K=32 and a local opponent anchor of 1,150. Abandoned and headless matches do not count. The launcher saves the placement, Elo change, and corrections for each completed match of the block. Training Elo is a local score.

The [calibration report](full-match/calibration.json) uses the original agents with Codex enabled. The replay benchmark compares boards at matched stages, with both board orientations, against human ladder boards. The fitted Elo is a combat estimate. Each human board appears in multiple fights, and the replay set does not cover human opponents near 1,150.

```sh
./.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/calibrate.ts --codex --runs=2 --seed=500 --reference=holdout
```

The holdout is the newest replay by filename in Downloads. Use `--reference=all` with repeated `--replay=/absolute/path/file.colreplay` flags to benchmark a different set of human replays. `--output=/absolute/path/report.json` saves a separate result. These benchmark lobbies run headlessly and leave the training record alone.

The separate endgame benchmark uses the anonymized [ranked finish sample](full-match/benchmark/ranked-finish-lineups.json). It contains 20 lineups from public ranked histories in the 1,100–1,195 Elo band. The records contain final Pokémon and held items. The benchmark reconstructs a consistent melee-front, ranged-back layout and tests each side at Stage 24 in both orientations. The underlying history endpoint does not report the actual formation or elimination stage, so this measures synthetic endgame combat against human-built lineups. [Official game history implementation](https://github.com/keldaanCommunity/pokemonAutoChess/blob/5fb68163dcc19f1d43dbcc711ad5b88f694c1560/app/app.config.ts#L575)

```sh
./.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/calibrate.ts --codex --runs=2 --seed=700 --finish-history=full-match/benchmark/ranked-finish-lineups.json
```

### Full-match self-play

The trainer evolves the local policy that executes Codex’s plans. The [self-play report](full-match/benchmark/self-play-report.json) records the full-game validation and the separate human-board benchmarks. Each training game runs all eight seats through the full match engine. Placement selects which policies carry forward and mutate. The search settings let the agent compare flank formations, carry moves, and one legal bench swap in matched combat simulations. The experimental economy search compares a usable next slot with sampled rerolls that could complete an upgrade. Reroll samples reconstruct an approximate shop pool from visible units. By default the trainer learns from its own lobbies. Anchor-pressure training still plays full lobbies and adds a board-quality term from the separate training anchors at stages 20, 24, and 28. Seats eliminated before a checkpoint score zero.

```sh
./.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/self-play.ts \
  --generations=3 --games=12 --validation-games=16 --workers=10
```

Use `--parent=/path/to/profile.json` to start a new league from a trained profile. Add `--endgame` to seed the league with policies that try to reach level 9 or complete late upgrades. Use `--candidate=/path/to/profile.json` with a fresh `--seed` to test a fixed profile without evolving it. `--opponent=/path/to/profile.json` selects the fixed validation opponent.

A practice difficulty can be calibrated against a different set of rank anchors by passing `--target=RATING` with `--finish-history`. That evaluates human finish lineups within 50 Elo of the target. The optional anchor-pressure mode uses separate 1,400–1,449 Elo lineups for training. The 1,450–1,495 and 1,100–1,195 bands remain external tests.

The trainer writes each generation’s placements to `.full-build/self-play/league.json` and the fresh-seed matches to `.full-build/self-play/validation.json`. Each validation pair uses the same seed with the groups' seats reversed. A challenger must win at least 55% of its placement comparisons to pass the self-play gate. A separate run with Codex enabled checks the selected policy against the ranked finish sample.

```sh
PAC_FULL_POLICY=.full-build/self-play/challenger.json \
  ./.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/calibrate.ts \
  --codex --runs=2 --parallel=2 --seed=700 --finish-history=full-match/benchmark/ranked-finish-lineups.json
```

To continue the saved checkpoint with late-game policies and capture board metrics at stages 16, 20, 24 and 28, run:

```sh
./.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/self-play.ts \
  --late --diagnostics --generations=4 --games=20 --validation-games=24 --workers=14 --seed=73511 \
  --parent=full-match/benchmark/trained-policy.json --opponent=full-match/benchmark/trained-policy.json \
  --output=.full-build/late-league
```

Use `--finish-stages=24,28` to benchmark both checkpoints from the same Codex-enabled lobbies. Each stage reports how many boards survived to be tested and how many reached level 9.

### Human finish sweeps

The [finish sweep manifest](full-match/benchmark/finish-sweep-manifest.json) records the tested profiles, seeds, and opponent sources. The [finish sweep report](full-match/benchmark/finish-sweep-report.json) contains the overall combat score, both stages, and the individual source lobbies. Each distinct bot snapshot faces recorded human finals at Stage 24 or 28, in both orientations and across multiple engine seeds. The public histories preserve the final lineups and items. Original positions, elimination stages, and full game trajectories are unavailable. Scores from the same board or source lobby are correlated.

Use `full-match/boat-validation.sh --live-finish POLICY.json SEED EVEN_GAME_COUNT` to score both policies in the same eight-player lobbies, then benchmark their surviving Stage 24 and Stage 28 boards. The result includes both placement comparisons and fixed-board combat. Set `PAC_BOAT_OPPONENT` to choose the control policy.

The [training report](full-match/benchmark/elite-training-report.json) measures head-to-head full lobbies separately and records the promotion gate. A higher fixed-final score can come from improved surviving boards even while a policy causes more seats to get eliminated before the measured stage. Use full-lobby placement to decide whether to promote a profile.

The [256 recorded ranked winners](full-match/benchmark/recorded-ranked-winners-256.json) form a separate evaluation holdout. Score archived native final boards with `full-match/final-board-sidecar.ts RECORDED_WINNERS.json --winners-only --min-elo=0 VALIDATION.json ...`. Every captured bot final faces 16 winners in both orientations. Mirrored lobbies give each policy equal exposure to all 256 winners. This score counts outright wins and also reports the results for top-two bot finishes. Checkpoint selection and training use their own data.

### Native reinforcement learning

A fresh checkpoint starts with an untrained actor and critic. All eight seats play fresh standard solo games using the game room’s native commands. With `--rl-full-actions`, four seats use frozen copies of earlier learner checkpoints after the first update. Final placement supplies the reward. Human finish boards remain external tests.

The actor uses the standard solo client’s match-affecting controls. These include shop and draft choices, board moves and swaps, equipping and crafting items, recycling and exchanging items, garden and wanderer interactions, and portal and item carousel movement. The carousel includes a learned continuous movement vector. Shop, draft, and inventory crafting controls remain available during the carousel. Combat permits bench moves, sales, and item drops.

Self-play runs the native room clock on simulated time so scheduled shops, portal symbols, and item or wanderer effects resolve in order. The runner limits decisions to 32 actions in the initial preparation window, 16 in each subsequent preparation or fight decision window, and one action every 500 milliseconds during the carousel. Standard solo excludes Double Up trades and gifts between partners. To check native action masks and outcomes, run:

```sh
./.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/rl-actions-check.ts
```

```sh
./.full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/self-play.ts \
  --rl --rl-full-actions --rl-only --rl-balance-phases --rl-epochs=3 --seed=812067 \
  --generations=12 --games=12 --validation-games=16 --workers=12 --rl-rate=0.3 \
  --output=.full-build/native-rl-full
```

Use `python3 full-match/train-wave.py WAVE CHECKPOINT SPARRING FIRST_SEED --boat --parallel-shards 32` for 1,024-game direct-RL waves. Each wave merges eight synchronized 128-game updates. Each Boat worker installs dependencies once, then receives verified checkpoint weights. Use `--reuse-boat-wave` to adopt idle workers from an earlier wave. Included starts are used when available. A requested prepaid cap permits extra starts from the wallet. Local workers handle remaining shards.

Run `full-match/compare-checkpoints.py` for mirrored placement against another checkpoint. The default 128-game test uses 64 independent seeds with swapped seats. Pass `--shards 32 --boat-pool PATH` to reuse a wave's warm workers. The benchmark dashboard charts the fixed ladder-winner test and lists the separate mirrored results.

Use `--rl-epochs=3` for clipped PPO with the recorded likelihood of the selected action and, when selected, its continuous carousel vector. `--rl-only --rl-budget-ms=275000` runs training without validation and uses observed update time to decide when to stop starting new batches. Each completed batch writes a checkpoint.

Use `--rl-foundation=full-match/benchmark/practice-policy.json` to test the hierarchical policy. It chooses among native Craft strategy variants each preparation, then may make a legal intervention or pass. In this mode, two seats use the fixed Craft control during training. All rewards still come from placement in fresh games. To measure the learning separately from the Craft routines, evaluate with `--rl-control=blank --rl-control-foundation` and the same foundation file.

Resume with `--rl-checkpoint=PATH`. Reproduce a direct checkpoint comparison with `--rl-full-actions --rl-eval=PATH` and either `--opponent=POLICY.json` to measure performance against Craft or `--rl-control=blank` to measure progress against untrained weights. Human finish-board tests run separately on evaluation snapshots. The checkpoint and training metrics are saved after every update.

### Native spending search

`full-match/self-play.ts --spending-search=POLICY.json` generates fresh Craft games, captures the chosen seat's preparation state, and replays the same prefix for each eligible spending plan. The plans preserve Craft's ordinary preparation, skip paid rerolls and XP, buy a fieldable level, or roll for a bounded upgrade. Each branch gets the same initial future seed across plans. The runner checks the replayed root before comparing final placements. Pass `--search-fieldable-level` to collect positions where buying XP can fill a slot. Pass a list of seed, seat, stage and alternative records with `--search-roots-input=ROOTS.json` and use `--future-offset` to test saved decisions on new futures.

Fit the position evaluator with `python3 full-match/fit-spending-search.py DATA.json --output BOOK.json`. Benchmark it on fresh mirrored games with `full-match/self-play.ts --candidate=POLICY.json --opponent=POLICY.json --spending-book=BOOK.json`. Use the same base policy used for collection. The optional `--spending-limit=1` bounds the number of interventions per seat for a matched single-intervention test.

### Boat validation

The CLI must use the sign-in method attached to the wallet with the active plan. Use the Google device flow for a Google-linked Boat account. Confirm that billing reports `canStart: true` before starting workers. The [Boat validation runner](full-match/boat-validation.sh) copies only the simulation source and selected game profiles to a temporary Linux VM with no stored account environment. It runs mirrored games against the saved checkpoint and prints the result before the VM is removed. The `--league` mode trains several policies and validates the two finalists on fresh seeds. The `--finish` mode puts both profiles through the same public finish-board sweep. The `--final-rank` mode measures each bot’s last prepared board against human finals from the same placement bracket. Completed cloud jobs are summarized in the [Boat report](full-match/benchmark/boat-validation-report.json).

```sh
.full-build/boat/boat login --google
./full-match/boat-validation.sh /absolute/path/to/policy.json 105311 24
PAC_BOAT_SIZE=xlarge ./full-match/boat-validation.sh --league /absolute/path/to/parent.json 186101 2 24 16
PAC_BOAT_SIZE=xlarge PAC_BOAT_ANCHOR_PRESSURE=4 ./full-match/boat-validation.sh --league /absolute/path/to/parent.json 221107 2 24 20
PAC_BOAT_SIZE=xlarge ./full-match/boat-validation.sh --finish /absolute/path/to/policy.json 197543 4
PAC_BOAT_SIZE=xlarge ./full-match/boat-validation.sh --final-rank /absolute/path/to/policy.json 267109 16
```

After game ten, play one normal ranked match and download the .colreplay from its postgame screen. On the training launcher, select **Review ladder replay**. The review compares the recorded turning points and conservative roll, XP, and item change signals with your recent practice corrections. The engine parses the replay locally and compares replay action signals with your practice corrections. The live replay does not affect Training Elo.
