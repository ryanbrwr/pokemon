#!/bin/sh
# Branch-coverage pipeline (run from anywhere). Steps:
#   cov      baseline V8 coverage of the two corpora           -> $COV/{cases,coverage}
#   gen      gen-branch.ts                                     -> parity/data/branch-cases.jsonl
#   oracle   unchanged oracle on branch-cases (+ V8 coverage)  -> parity/data/branch.traces.jsonl, $COV/branch
#   measure  branch-cov.ts before/after                        -> parity/data/branch-coverage.json, $COV/uncovered.txt
#   rust     Rust runner from the sandbox + explained.py       -> parity/data/branch.rust.jsonl
# usage: run.sh <step>... ; env COV (default /tmp/branch-cov), SB (Rust sandbox)
set -e
LAB=$(cd "$(dirname "$0")/../../.." && pwd)
TSX="$LAB/.full-upstream/node_modules/.bin/tsx --tsconfig $LAB/tsconfig.full.json"
D=$LAB/sim-rs/parity/data
COV=${COV:-/tmp/branch-cov}
SB=${SB:-$LAB/.sim-sandboxes/branch-coverage}
cd "$LAB"
for step in "$@"; do
  case $step in
    cov)
      rm -rf "$COV/cases" "$COV/coverage"; mkdir -p "$COV/cases" "$COV/coverage"
      NODE_V8_COVERAGE=$COV/cases $TSX sim-rs/parity/oracle.ts $D/cases.jsonl /dev/null
      NODE_V8_COVERAGE=$COV/coverage $TSX sim-rs/parity/oracle.ts $D/coverage-cases.jsonl /dev/null ;;
    gen)
      if [ -d "$COV/cases" ]; then B="--baseline-dirs=$COV/cases,$COV/coverage"; else B=""; fi
      $TSX sim-rs/parity/branch/gen-branch.ts $B ${GEN_ARGS:-} ;;
    oracle)
      rm -rf "$COV/branch"; mkdir -p "$COV/branch"
      NODE_V8_COVERAGE=$COV/branch $TSX sim-rs/parity/oracle.ts $D/branch-cases.jsonl $D/branch.traces.jsonl ;;
    measure)
      $TSX sim-rs/parity/branch/branch-cov.ts --before=$COV/cases,$COV/coverage --cov=$COV/cases,$COV/coverage,$COV/branch \
        --out=$D/branch-coverage.json --txt=$COV/uncovered.txt ;;
    rust)
      (cd "$SB" && ~/.cargo/bin/cargo build --release -q && ./target/release/trace $D/branch-cases.jsonl $D/branch.rust.jsonl --threads=4)
      python3 sim-rs/parity/explained.py $D/branch.traces.jsonl $D/branch.rust.jsonl --show=200 ;;
    *) echo "unknown step $step"; exit 1 ;;
  esac
done
