#!/bin/sh
# SPDX-License-Identifier: MIT
#
# Builds the layer and the `frametrace` command and installs them for the current user. The
# manifest finds the library through a path relative to itself, so the first two destinations
# below must keep their relative position.
set -eu

cd "$(dirname "$0")/.."
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"

cargo build --release
install -Dm755 target/release/libframetrace.so "$data_home/frametrace/libframetrace.so"
install -Dm644 manifest/frametrace.json "$data_home/vulkan/implicit_layer.d/frametrace.json"
install -Dm755 target/release/frametrace "$HOME/.local/bin/frametrace"

echo "Installed. Run a game with FRAMETRACE=1 to enable the layer."
echo "Run 'frametrace settings' to change what the HUD shows."
