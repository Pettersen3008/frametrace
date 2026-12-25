#!/bin/sh
# SPDX-License-Identifier: MIT
#
# Builds FrameTrace and installs it for the current user. Run it again to update.
#
# From a checkout it builds that checkout:
#
#     ./scripts/install.sh
#
# Piped from the web it keeps its own copy of the source and builds that:
#
#     curl -fsSL https://raw.githubusercontent.com/Pettersen3008/frametrace/main/scripts/install.sh | sh
#
# Nothing is installed outside the home directory, and nothing needs root.
set -eu

REPOSITORY="https://github.com/Pettersen3008/frametrace"

fail() {
    echo "frametrace: $*" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "'$1' is missing. $2"
}

# The whole script is one function, called on its last line, so that a download that stops half
# way runs nothing at all.
main() {
    [ "$(uname -s)" = Linux ] || fail "FrameTrace is a Linux Vulkan layer and does not install on $(uname -s)."
    need cargo "Install Rust first, on Arch with: sudo pacman -S rust"

    data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    install_dir="$data_home/frametrace"
    layer_dir="$data_home/vulkan/implicit_layer.d"
    bin_dir="$HOME/.local/bin"

    # A script that is piped in has no file of its own, and so no checkout around it.
    source_dir="$(cd "$(dirname "$0")/.." 2>/dev/null && pwd || true)"
    if [ ! -f "$source_dir/Cargo.toml" ] || [ ! -f "$source_dir/manifest/frametrace.json" ]; then
        need git "Install it first, on Arch with: sudo pacman -S git"
        source_dir="$install_dir/source"
        if [ -d "$source_dir/.git" ]; then
            echo "Updating the source in $source_dir"
            git -C "$source_dir" pull --quiet --ff-only
        else
            echo "Downloading the source to $source_dir"
            mkdir -p "$install_dir"
            git clone --quiet --depth 1 "$REPOSITORY" "$source_dir"
        fi
    fi

    echo "Building, which takes about a minute the first time"
    (cd "$source_dir" && cargo build --release --quiet)

    # The manifest finds the library through a path relative to itself, so these two
    # destinations must keep their relative position.
    mkdir -p "$install_dir" "$layer_dir" "$bin_dir"
    install -m755 "$source_dir/target/release/libframetrace.so" "$install_dir/libframetrace.so"
    install -m644 "$source_dir/manifest/frametrace.json" "$layer_dir/frametrace.json"
    install -m755 "$source_dir/target/release/frametrace" "$bin_dir/frametrace"

    echo
    echo "Installed FrameTrace."
    echo "  Start a game with:   FRAMETRACE=1 %command%   (Steam launch options)"
    echo "  Change the HUD with: frametrace settings"
    case ":$PATH:" in
        *":$bin_dir:"*) ;;
        *) echo "  Note: $bin_dir is not on your PATH, so run $bin_dir/frametrace instead." ;;
    esac
}

main "$@"
