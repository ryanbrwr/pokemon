#!/bin/sh
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.local/node/bin:$PATH"
if ! command -v node >/dev/null; then
  printf '%s\n' 'Install Node.js 24, then reopen this launcher.'
  exit 1
fi
export PAC_LAB_OPEN="${PAC_LAB_OPEN:-1}"
url="http://127.0.0.1:${PAC_LAB_PORT:-47832}"
if [ "$#" -eq 0 ] && curl -fsS --max-time 1 "$url/" 2>/dev/null | grep -q '<title>Auto Chess Practice Lab</title>'; then
  if [ "$PAC_LAB_OPEN" = 1 ]; then open "$url"; fi
  exit 0
fi
./setup.sh

exec .upstream/node_modules/.bin/tsx --tsconfig .upstream/tsconfig.json server.ts "$@"
