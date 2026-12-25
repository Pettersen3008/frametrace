#!/bin/sh
# SPDX-License-Identifier: MIT
#
# Removes what scripts/install.sh installed. Your settings stay unless you pass --purge.
#
#     ./scripts/uninstall.sh [--purge]
#     curl -fsSL https://raw.githubusercontent.com/Pettersen3008/frametrace/main/scripts/uninstall.sh | sh
set -eu

main() {
    data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/frametrace"

    # The layer, the installer's copy of the source, the registration and the command.
    rm -rf "$data_home/frametrace"
    rm -f "$data_home/vulkan/implicit_layer.d/frametrace.json" "$HOME/.local/bin/frametrace"
    echo "Removed FrameTrace."

    if [ "${1:-}" = --purge ]; then
        rm -rf "$config_dir"
        echo "Removed your settings in $config_dir."
    elif [ -d "$config_dir" ]; then
        echo "Your settings are still in $config_dir. Pass --purge to remove them too."
    fi
}

main "$@"
