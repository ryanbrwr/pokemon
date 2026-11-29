#!/bin/sh
# Prepares a git worktree of this lab for building and running on the fleet.
#   sh sim-rs/fleet/setup-worktree.sh /path/to/main/pokemon-auto-chess-lab
# Run from the worktree's pokemon-auto-chess-lab folder. Links the untracked engine data, the shared
# experiment folder (fleet registry, Boat CLI, real boards) and dependencies from the main checkout, and
# clones the build caches so the first Linux build is incremental.
set -eu
main=$(cd "$1" && pwd)
here=$(pwd)
[ "$main" != "$here" ] || { echo "run this inside the worktree, not the main checkout" >&2; exit 1; }
link() { [ -e "$here/$1" ] || { mkdir -p "$(dirname "$here/$1")"; ln -s "$main/$1" "$here/$1"; }; }
for path in .full-build .upstream .full-upstream .venv-rl node_modules sim-rs/parity/data sim-rs/game-parity/data sim-rs/fleet/fixtures \
            sim-rs/node/fixtures sim-rs/node/pac_sim.node sim-rs/cabi/libpac_sim_cabi.dylib; do
  [ -e "$main/$path" ] && link "$path"
done
for cache in sim-rs/target sim-rs/target-linux; do
  [ -e "$here/$cache" ] || [ ! -d "$main/$cache" ] || cp -cR "$main/$cache" "$here/$cache"
done
echo "worktree ready: $here"
