#!/bin/sh
# Builds the ctypes library: sim-rs/cabi/libpac_sim_cabi.{dylib,so}
set -e
cd "$(dirname "$0")/.."
~/.cargo/bin/cargo build --release -p pac_sim_cabi
ext=dylib; [ "$(uname)" = "Linux" ] && ext=so
library_tmp=$(mktemp cabi/.pac_sim_cabi.XXXXXX)
trap 'rm -f "$library_tmp"' EXIT
cp -p "target/release/libpac_sim_cabi.$ext" "$library_tmp"
mv -f "$library_tmp" "cabi/libpac_sim_cabi.$ext"
echo "built $(pwd)/cabi/libpac_sim_cabi.$ext"
