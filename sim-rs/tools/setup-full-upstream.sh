#!/bin/sh
# .upstream (setup.sh) plus the full .full-upstream checkout at the same pinned revision,
# sharing .upstream/node_modules. Same steps as "Start Full Match.command".
set -eu
cd "$(dirname "$0")/../.."
sh setup.sh
revision=$(sed -n 's/^revision=//p' setup.sh)
if [ ! -d .full-upstream/.git ]; then
  git init -q .full-upstream
  git -C .full-upstream remote add origin https://github.com/keldaanCommunity/pokemonAutoChess.git
fi
if [ "$(git -C .full-upstream rev-parse --verify HEAD 2>/dev/null || true)" != "$revision" ]; then
  git -C .full-upstream fetch --depth 1 origin "$revision"
  git -C .full-upstream checkout -q --detach FETCH_HEAD
fi
if [ ! -e .full-upstream/node_modules ]; then
  ln -s ../.upstream/node_modules .full-upstream/node_modules
fi
