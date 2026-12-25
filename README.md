# FrameTrace

A Vulkan layer that measures frame pacing in games on Linux and draws it on screen, including in
Windows games that run through Proton and DXVK. It is written in Rust, with one dependency.

![The FrameTrace HUD](docs/hud.png)

This image is a frame the layer drew, captured by the test tool in this repository on a headless
surface. The numbers are the test tool's, not a game's.

## Status

Early. The layer measures, draws the HUD and reads a settings file. The tests exercise it against
a fake Vulkan loader and pass under Miri, and the HUD has been checked on one driver (MoltenVK)
with the Vulkan validation layers. It has not been run in a game on Linux yet.

Not built yet: the compact presets, HUD scaling, hardware telemetry (GPU, CPU, VRAM) and causes
for spikes.

## What the HUD shows

- **Frame rate and frame time**, averaged over the last half second.
- **A graph of the last two seconds.** The curve is scaled to the typical frame time. The dotted
  line is twice that, and a frame that crosses it is a spike and gets an orange marker.
- **1% low and 0.1% low**: the frame rate at the 99th and the 99.9th percentile frame time of the
  last 10 to 20 seconds. **P99** is that 99th percentile frame time itself.
- **The latest spike**: how long the frame took and how long ago it was.
- **The present mode**, and the engine the game reports, such as `DXVK 2.7`.

When the game destroys its Vulkan device, the layer also prints a summary of the whole session to
standard error:

```
frametrace: 12000 frames in 24.6 s, avg 487 fps, frame time p50 2.05 ms, p99 2.93 ms, p99.9 3.50 ms, max 23.40 ms, 1% low 341 fps, 0.1% low 286 fps
```

## Install

Needs a Rust toolchain (`sudo pacman -S rust` on Arch).

```sh
git clone https://github.com/Pettersen3008/frametrace
cd frametrace
./scripts/install.sh
```

This puts the library in `~/.local/share/frametrace/` and registers it as an implicit Vulkan
layer in `~/.local/share/vulkan/implicit_layer.d/`. The layer stays off until asked for.

## Use

```sh
FRAMETRACE=1 vkcube
```

In Steam, set the launch options of a game to `FRAMETRACE=1 %command%`.

`FRAMETRACE_OVERLAY=0` turns the HUD off and keeps the measuring and the summary.

## Settings

The layer reads `~/.config/frametrace/frametrace.toml` if it exists. Every key is optional:

```toml
[overlay]
enabled  = true          # false measures without drawing
position = "top-left"    # top-, middle- or bottom- with left, center or right, or "center"
opacity  = 0.86          # of the HUD's background, 0.0 to 1.0
```

## Limits

- No HUD on HDR swapchains. The layer still measures.
- On swapchains with an sRGB format, the HUD's background blends in linear light and looks a
  little more transparent than in the design.
- A game that is killed, instead of shutting down its device, prints no summary.
- Some games with anti-cheat refuse Vulkan layers. See [SECURITY.md](SECURITY.md).

## Overhead

Measuring adds about 45 ns to each `vkQueuePresentKHR` call on an Apple M-series laptop, against
a budget of 1 µs:

```sh
cargo test --release -- --ignored --nocapture present_hook_overhead
```

Drawing the HUD adds one small command buffer and one queue submission per frame. What that
costs in a game has not been measured yet, so measure on the machine you play on before quoting
a number.

## Development

```
src/lib.rs          The exported entry point and the crate overview.
src/layer/          The loader interface and the command hooks.
src/metrics/        Allocation-free frame-time statistics.
src/overlay/        The HUD: layout, glyphs and the Vulkan renderer.
src/config.rs       The settings file.
src/report.rs       The end-of-session summary.
shaders/            The HUD's shaders, as GLSL and as compiled SPIR-V.
assets/             The glyph atlas, baked from the Geist fonts.
examples/headless.rs  A test tool that presents frames without a window and saves one.
tools/              Scripts that rebuild the atlas and the shaders.
manifest/           The layer manifest the Vulkan loader reads.
scripts/install.sh  Build and install for the current user.
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks a change has to pass, how to see the HUD
without a game, and the code style. Report security problems as described in
[SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). The glyph atlas in `assets/` is rendered from the Geist and Geist Mono fonts,
which are licensed under the [SIL Open Font License](assets/GEIST-OFL.txt).
