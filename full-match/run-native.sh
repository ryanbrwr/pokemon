#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
if [ -n "${PAC_NATIVE_BUNDLE:-}" ]; then
  test -s "$PAC_NATIVE_BUNDLE"
  NODE_PATH="$PWD/.upstream/node_modules${NODE_PATH:+:$NODE_PATH}" exec node "$PAC_NATIVE_BUNDLE" "$@"
fi
bundle=$(mktemp -d "${TMPDIR:-/tmp}/pac-native-runner.XXXXXX")
trap 'rm -rf "$bundle"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

.upstream/node_modules/.bin/esbuild full-match/self-play.ts \
  --bundle --platform=node --format=cjs --packages=external \
  --tsconfig=tsconfig.full.json --outfile="$bundle/self-play.cjs" --log-level=warning

NODE_PATH="$PWD/.upstream/node_modules${NODE_PATH:+:$NODE_PATH}" node "$bundle/self-play.cjs" "$@"
