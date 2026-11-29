#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
worker=${PAC_WORKER:-"$PWD/sim-rs/target/release/pac-worker"}
if [ "${PAC_FLEET_REFERENCE:-0}" != 1 ]; then
  if [ ! -x "$worker" ] && [ -z "${PAC_WORKER:-}" ] && [ -f sim-rs/Cargo.toml ]; then
    cargo=$(command -v cargo || echo "$HOME/.cargo/bin/cargo")
    "$cargo" build --quiet --release --manifest-path sim-rs/Cargo.toml --bin pac-worker
  fi
  if [ -z "${PAC_NATIVE_BUNDLE:-}" ] || [ "${PAC_FLEET_NATIVE_ONLY:-0}" = 1 ]; then
    exec "$worker" "$@"
  fi
  if [ -x "$worker" ] && "$worker" --supports "$@" >/dev/null 2>&1; then
    exec "$worker" "$@"
  fi
fi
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
