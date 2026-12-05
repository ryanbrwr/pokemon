#!/bin/sh
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.local/node/bin:$PATH"
export PAC_FULL_OPEN="${PAC_FULL_OPEN:-1}"
export PAC_FULL_POLICY="${PAC_FULL_POLICY:-full-match/benchmark/practice-policy.json}"
url="http://127.0.0.1:${PAC_FULL_PORT:-47834}"
if curl -fsS --max-time 1 "$url/" 2>/dev/null | grep -q 'Auto Chess · Full Match Practice'; then
  if [ "$PAC_FULL_OPEN" = 1 ]; then open "$url"; fi
  exit 0
fi
./setup.sh
revision=f3dd93df719d0bc615c6f3e83759cd243fb18858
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
node full-match/build.mjs
exec .full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json full-match/server.ts
