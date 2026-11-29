#!/bin/sh
# Builds the Node addon: sim-rs/node/pac_sim.node
set -e
cd "$(dirname "$0")/.."
~/.cargo/bin/cargo build --release -p pac_sim_node
ext=dylib; [ "$(uname)" = "Linux" ] && ext=so
# Workers may still have the previous addon mapped. Publish a fresh inode.
addon_tmp=$(mktemp node/.pac_sim.node.XXXXXX)
trap 'rm -f "$addon_tmp"' EXIT
cp -p target/release/libpac_sim_node.$ext "$addon_tmp"
mv -f "$addon_tmp" node/pac_sim.node
echo "built $(pwd)/node/pac_sim.node"
