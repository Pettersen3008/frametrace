#!/bin/sh
# SPDX-License-Identifier: MIT
#
# Compiles the HUD shaders to SPIR-V. The results are committed, so building the layer needs no
# shader compiler. Needs glslangValidator (Arch package `glslang`).
set -eu

cd "$(dirname "$0")/../shaders"

for stage in vert frag; do
    glslangValidator --quiet -V "hud.$stage" -o "hud.$stage.spv"
done
