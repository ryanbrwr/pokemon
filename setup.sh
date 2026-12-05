#!/bin/sh
set -eu
cd "$(dirname "$0")"
upstream=https://github.com/keldaanCommunity/pokemonAutoChess.git
revision=f3dd93df719d0bc615c6f3e83759cd243fb18858
if [ ! -d .upstream/.git ]; then
  git init -q .upstream
  git -C .upstream remote add origin "$upstream"
  git -C .upstream config remote.origin.promisor true
  git -C .upstream config remote.origin.partialclonefilter blob:none
  git -C .upstream sparse-checkout set --no-cone '/*' '!/app/public/src/assets/' '!/app/public/sprites/' '!/app/public/assets/' '!/app/public/dist/' '!/deployment/'
fi
if [ "$(git -C .upstream rev-parse --verify HEAD 2>/dev/null || true)" != "$revision" ]; then
  git -C .upstream fetch --filter=blob:none --depth 1 origin "$revision"
  git -C .upstream checkout -q --detach FETCH_HEAD
fi
if [ ! -x .upstream/node_modules/.bin/tsx ]; then
  (cd .upstream && npm ci --ignore-scripts --no-audit --no-fund)
fi
