#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "${PAC_FLEET_REFERENCE:-0}" != 1 ]; then
  controller="${PAC_FLEET_BIN:-sim-rs/target/release/pac-fleet}"
  if [ -x "$controller" ]; then exec "$controller" boat-validation "$@"; fi
  exec cargo run --quiet --release --manifest-path sim-rs/fleet/Cargo.toml -- boat-validation "$@"
fi
mode=validation
case "${1:-}" in
  --league) mode=league; shift ;;
  --rl-train) mode=rl-train; shift ;;
  --finish) mode=finish; shift ;;
  --final-rank) mode=final-rank; shift ;;
  --live-finish) mode=live-finish; shift ;;
esac
expected=3
if [ "$mode" = league ] || [ "$mode" = rl-train ]; then expected=5; fi
if [ "$#" -ne "$expected" ]; then
  echo "Usage: $0 POLICY.json SEED EVEN_GAME_COUNT" >&2
  echo "       $0 --league PARENT.json SEED GENERATIONS GAMES_PER_GENERATION EVEN_VALIDATION_COUNT" >&2
  echo "       $0 --finish POLICY.json SEED CAPTURE_LOBBIES_PER_POLICY" >&2
  echo "       $0 --final-rank POLICY.json SEED EVEN_GAME_COUNT" >&2
  echo "       $0 --rl-train EVALUATION_CONTROL.json SEED UPDATES GAMES_PER_UPDATE EVEN_VALIDATION_COUNT" >&2
  echo "       $0 --live-finish POLICY.json SEED EVEN_GAME_COUNT" >&2
  exit 2
fi
policy="$1"
seed="$2"
shift 2
boat_cli="${PAC_BOAT_CLI:-.full-build/boat/boat}"
boat_size="${PAC_BOAT_SIZE:-large}"
anchor_pressure="${PAC_BOAT_ANCHOR_PRESSURE:-0}"
fresh_finals="${PAC_BOAT_FRESH_FINALS:-}"
frontier="${PAC_BOAT_FRONTIER:-0}"
rl_rate="${PAC_BOAT_RL_RATE:-0.18}"
rl_epochs="${PAC_BOAT_RL_EPOCHS:-1}"
rl_budget="${PAC_BOAT_RL_BUDGET_MS:-0}"
rl_train_only="${PAC_BOAT_RL_TRAIN_ONLY:-0}"
rl_trace="${PAC_BOAT_RL_TRACE:-1}"
opponent="${PAC_BOAT_OPPONENT:-full-match/benchmark/trained-policy.json}"
bundle=$(mktemp -d "${TMPDIR:-/tmp}/pac-boat-run.XXXXXX")
trap 'rm -rf "$bundle"' EXIT HUP INT TERM

mkdir -p "$bundle/full-match/benchmark"
cp engine.ts preparation.ts replays.ts types.ts tsconfig.full.json setup.sh "$bundle/"
cp full-match/benchmark/policy-schema.json "$bundle/full-match/benchmark/"
cp full-match/*.ts full-match/coach.mjs full-match/run-native.sh full-match/validation-finish-manifest.mjs "$bundle/full-match/"
if [ "$mode" != rl-train ]; then
  cp full-match/benchmark/trained-policy.json full-match/benchmark/elite-coach-lineups.json full-match/benchmark/ranked-finish-lineups.json "$bundle/full-match/benchmark/"
fi
cp "$policy" "$bundle/challenger.json"
if [ "$mode" = rl-train ]; then
  cp "$policy" "$bundle/opponent.json"
  if [ "${PAC_BOAT_RL_FOUNDATION:-0}" = 1 ]; then cp "$policy" "$bundle/foundation.json"; fi
  if [ "${PAC_BOAT_RL_BALANCE_PHASES:-0}" = 1 ]; then touch "$bundle/balance-phases"; fi
  if [ -n "${PAC_BOAT_RL_CHECKPOINT:-}" ]; then cp "$PAC_BOAT_RL_CHECKPOINT" "$bundle/rl-input.json"; fi
else
  cp "$opponent" "$bundle/opponent.json"
fi
if { [ "$mode" = finish ] || [ "$mode" = final-rank ] || [ "$mode" = live-finish ]; } && [ -n "$fresh_finals" ]; then cp "$fresh_finals" "$bundle/fresh-finals.json"; fi

if [ "$mode" = live-finish ] && [ -z "$fresh_finals" ]; then
  cp full-match/benchmark/fresh-ranked-elite-finishes.json "$bundle/fresh-finals.json"
fi
cat > "$bundle/validate.sh" <<'SCRIPT'
#!/bin/sh
set -eu
mode="$1"
seed="$2"
anchor_pressure="$3"
frontier="$4"
rl_rate="$5"
rl_epochs="$6"
rl_budget="$7"
rl_train_only="$8"
rl_trace="$9"
shift 9
workers=$(nproc)
[ "$workers" -le 16 ] || workers=16
printf 'PAC_VM node=%s cpus=%s os=%s\n' "$(node --version)" "$workers" "$(uname -s)"
sh setup.sh
[ -e .full-upstream ] || ln -s .upstream .full-upstream
lab=.upstream/node_modules/.bin/tsx
if [ "$mode" = finish ]; then
  captures="$1"
  case "$captures" in [2-8]) ;; *) echo "Use 2–8 capture lobbies per policy" >&2; exit 2 ;; esac
  mkdir -p captures
  pids=""
  index=0
  while [ "$index" -lt "$captures" ]; do
    match_seed=$((seed + index))
    for profile in checkpoint challenger; do
      if [ "$profile" = checkpoint ]; then file=opponent.json; else file=challenger.json; fi
      PAC_FULL_POLICY="$file" "$lab" --tsconfig tsconfig.full.json full-match/calibrate.ts --seed="$match_seed" \
        --finish-history=full-match/benchmark/elite-coach-lineups.json --finish-stages=24,28 \
        --collect-file="captures/$profile-$match_seed.json" > "captures/$profile-$match_seed.log" 2>&1 &
      pids="$pids $!"
    done
    index=$((index + 1))
  done
  failed=0
  for pid in $pids; do wait "$pid" || failed=1; done
  if [ "$failed" -ne 0 ]; then tail -12 captures/*.log; exit 1; fi
  node - "$seed" "$captures" <<'JS'
const seeds = Array.from({ length: Number(process.argv[3]) }, (_, i) => Number(process.argv[2]) + i)
const policies = ['checkpoint', 'challenger'].map(name => ({ name, captures: seeds.map(seed => `captures/${name}-${seed}.json`) }))
const bands = [
  { name: '1150', file: 'full-match/benchmark/ranked-finish-lineups.json', min: 1100, max: 1195 },
  { name: '1450–1495', file: 'full-match/benchmark/elite-coach-lineups.json', min: 1450, max: 1495 }
]
const fs = require('node:fs')
if (fs.existsSync('fresh-finals.json')) bands.push({ name: '1450–1500 fresh', file: 'fresh-finals.json', min: 1450, max: 1500 })
fs.writeFileSync('manifest.json', JSON.stringify({ policies, bands, stages: [24, 28], seedReplicates: 3 }))
JS
  "$lab" --tsconfig tsconfig.full.json full-match/finish-sweep.ts manifest.json anchor-results.json "$workers"
  node -e 'console.log("PAC_ANCHOR_RESULT="+JSON.stringify(require("./anchor-results.json")))'
  exit
fi
if [ "$mode" = rl-train ]; then
  updates="$1" games="$2" validation_games="$3"
  set --
  [ ! -f rl-input.json ] || set -- --rl-checkpoint=rl-input.json
  [ ! -f foundation.json ] || set -- "$@" --rl-foundation=foundation.json
  [ ! -f balance-phases ] || set -- "$@" --rl-balance-phases
  [ "$rl_train_only" != 1 ] || set -- "$@" --rl-only
  sh full-match/run-native.sh --rl "$@" --rl-rate="$rl_rate" --rl-epochs="$rl_epochs" --rl-trace="$rl_trace" --rl-budget-ms="$rl_budget" --opponent=opponent.json \
    --seed="$seed" --generations="$updates" --games="$games" --validation-games="$validation_games" \
    --workers="$workers" --output=.results
  node -e 'console.log("PAC_RL_CHECKPOINT="+JSON.stringify(require("./.results/rl-checkpoint.json")))'
  if [ "$rl_train_only" = 1 ]; then exit; fi
elif [ "$mode" = league ]; then
  generations="$1" games="$2" validation_games="$3"
  set --
  [ "$frontier" = 0 ] || set -- --frontier
  [ "$frontier" != refine ] || set -- "$@" --refine
  sh full-match/run-native.sh --late "$@" --parent=challenger.json \
    --opponent=opponent.json --seed="$seed" \
    --generations="$generations" --games="$games" --validation-games="$validation_games" --workers="$workers" \
    --anchor-pressure="$anchor_pressure" --output=.results
else
  games="$1"
  set --
  [ "$mode" != final-rank ] || set -- --capture-finals
  [ "$mode" != live-finish ] || set -- --capture-stages
  sh full-match/run-native.sh --diagnostics --candidate=challenger.json \
    --opponent=opponent.json --seed="$seed" \
    --validation-games="$games" --workers="$workers" --output=.results "$@"
fi
node - "$mode" "$anchor_pressure" <<'JS'
const result = require('./.results/validation.json')
function stageMetrics(games) {
  if (!games.some(game => game.stages)) return undefined
  return Object.fromEntries([16, 20, 24, 28].map(stage => {
    const boards = games.flatMap(game => game.stages?.[stage] ?? [])
    const byPolicy = Object.groupBy(boards, board => board.policy)
    return [stage, Object.fromEntries(Object.keys(byPolicy).map(policy => {
      const group = byPolicy[policy]
      const metrics = ['life', 'level', 'stars', 'completedItems', 'fieldComponents', 'traitItems', 'deepTraits']
      const averages = Object.fromEntries(metrics.map(key => [
        key, group.reduce((total, board) => total + board[key], 0) / group.length
      ]))
      return [policy, { survivingBoards: group.length, ...averages }]
    }))]
  }))
}
function pveMetrics(games) {
  const stages = {}
  for (const game of games) for (const [stage, records] of Object.entries(game.pveResults ?? {})) {
    const stageTotals = stages[stage] ??= {}
    for (const { policy, outcome } of records) {
      const totals = stageTotals[policy] ??= { attempts: 0, wins: 0 }
      totals.attempts++
      totals.wins += Number(outcome === 'WIN')
    }
  }
  return stages
}
const summarize = validation => ({
  score: validation.pairScore,
  games: validation.results.length,
  pairPoints: validation.pairPoints,
  seeds: [...new Set(validation.results.map(({ seed }) => seed))],
  summary: validation.summary,
  candidate: { id: validation.contender.id, policy: validation.contender.policy },
  stages: stageMetrics(validation.results),
  pve: pveMetrics(validation.results)
})
if (process.argv[2] === 'league') {
  const league = require('./.results/league.json')
  console.log('PAC_LEAGUE=' + JSON.stringify({
    trainingGames: league.reduce((sum, generation) => sum + generation.results.length, 0),
    anchorPressure: Number(process.argv[3]),
    finalTrainingStandings: league.at(-1).summary.map(({ id, meanPlace, fitness, anchorFitness }) =>
      ({ id, meanPlace, fitness, anchorFitness })),
    promoted: result.promoted,
    validation: result.validation.map(summarize)
  }))
} else {
  console.log('PAC_RESULT=' + JSON.stringify(summarize(result.validation[0])))
}
JS
if [ "$mode" = live-finish ]; then
  node full-match/validation-finish-manifest.mjs .results/validation.json captures fresh-finals.json
  "$lab" --tsconfig tsconfig.full.json full-match/finish-sweep.ts captures/manifest.json anchor-results.json "$workers"
  node -e 'console.log("PAC_ANCHOR_RESULT="+JSON.stringify(require("./anchor-results.json")))'
fi
if [ "$mode" = final-rank ]; then
  set -- '1100–1195' full-match/benchmark/ranked-finish-lineups.json 1100 1195 \
    '1450–1495' full-match/benchmark/elite-coach-lineups.json 1450 1495
  if [ -f fresh-finals.json ]; then set -- "$@" '1450–1500 fresh' fresh-finals.json 1450 1500; fi
  "$lab" --tsconfig tsconfig.full.json full-match/final-rank-holdout.ts .results/validation.json "$@"
fi
SCRIPT

"$boat_cli" run --personal --no-env --type "$boat_size" --timeout 900 --no-update --push "$bundle" -- sh validate.sh "$mode" "$seed" "$anchor_pressure" "$frontier" "$rl_rate" "$rl_epochs" "$rl_budget" "$rl_train_only" "$rl_trace" "$@"
