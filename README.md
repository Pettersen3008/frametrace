# FrameTrace

A Vulkan layer for Linux that measures frame pacing in games, draws it on screen and can cap the
frame rate, with a settings page that changes the HUD while the game runs. It works in native Vulkan games and in Windows games that run through Proton and
DXVK. It is written in Rust, with one dependency.

![The Standard preset: frame rate, frame-time graph, lows, hardware load and the latest spike](docs/standard.png)

## Presets

| Preset | What it shows |
| --- | --- |
| **Standard** | Everything, in the panel above. |
| **Compact** | One line for a screen edge.<br>![The Compact preset](docs/compact.png) |
| **Minimal** | The frame rate alone.<br>![The Minimal preset](docs/minimal.png) |

These images are frames the layer drew, captured by the test tool in this repository on a
headless surface, shown at twice their size. The frame rates are the test tool's, and the
hardware figures come from sample data, because the capture machine is a Mac.

## Status

Early, and it works on the one Linux machine it has run on: a Radeon RX 9070 XT with Mesa RADV
and a Ryzen 7 9800X3D, on Arch Linux.

- It draws the HUD in `vkcube` under Wayland and on a headless surface, with real GPU, CPU and
  video memory figures.
- The frame limiter holds 240 FPS at a median frame time of 4.17 ms, with a 99th percentile of
  4.43 ms.
- The tests exercise the layer against a fake Vulkan loader and pass under Miri.
- The Vulkan validation layers report nothing from the layer on MoltenVK. On RADV they found a
  semaphore that was reused too early, which is fixed.
- The settings page has been rendered in Chrome, and its server checked against requests without
  its token, with a wrong token and from another host name.
- It loads inside the Steam Linux Runtime container that Proton games run in.
- **It has not run in a game yet**, and not on an Intel or NVIDIA GPU.

## What the HUD shows

- **Frame rate and frame time**, averaged over the last half second.
- **A graph of the last two seconds.** The curve is scaled to the typical frame time. The dotted
  line is twice that, and a frame that crosses it is a spike and gets an orange marker.
- **1% low and 0.1% low**: the frame rate at the 99th and the 99.9th percentile frame time of the
  last 10 to 20 seconds. **P99** is that 99th percentile frame time itself.
- **GPU load, GPU temperature and video memory**, on AMD GPUs with the `amdgpu` driver.
- **CPU load and temperature.**
- **The latest spike**: how long the frame took and how long ago it was.
- **The present mode**, and the engine the game reports, such as `DXVK 2.7`.

A row whose figures the system does not provide is left out.

When the game destroys its Vulkan device, the layer also prints a summary of the whole session to
standard error:

```
frametrace: 12000 frames in 24.6 s, avg 487 fps, frame time p50 2.05 ms, p99 2.93 ms, p99.9 3.50 ms, max 23.40 ms, 1% low 341 fps, 0.1% low 286 fps
```

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/Pettersen3008/frametrace/main/scripts/install.sh | sh
```

This downloads the source, builds it and installs it for your user. It needs `git` and a Rust
toolchain (`sudo pacman -S git rust` on Arch), and it does not need root. You can
[read the script](scripts/install.sh) first.

Run the same command again to update.

### Other ways

From a checkout, which is what to use when you change the code:

```sh
git clone https://github.com/Pettersen3008/frametrace
cd frametrace
./scripts/install.sh
```

As an Arch package, installed system-wide and removed with `pacman`:

```sh
git clone https://github.com/Pettersen3008/frametrace
cd frametrace/packaging
makepkg -si
```

### Where things go

| What | Where |
| --- | --- |
| Your settings | `~/.config/frametrace/frametrace.toml` |
| The layer | `~/.local/share/frametrace/libframetrace.so` |
| The layer's registration | `~/.local/share/vulkan/implicit_layer.d/frametrace.json` |
| The `frametrace` command | `~/.local/bin/frametrace` |
| The installer's copy of the source | `~/.local/share/frametrace/source/` |

The settings file is created the first time you save. `frametrace path` prints where it is
expected. The layer keeps no cache and no log, and it stays off until asked for.

### Uninstall

```sh
curl -fsSL https://raw.githubusercontent.com/Pettersen3008/frametrace/main/scripts/uninstall.sh | sh
```

Your settings stay. Add `-s -- --purge` after `sh` to remove them too.

## Use

```sh
FRAMETRACE=1 vkcube
```

In Steam, set the launch options of a game to `FRAMETRACE=1 %command%`.

`FRAMETRACE_OVERLAY=0` turns the HUD off and keeps the measuring, the limiter and the summary.

### On for every game

Start Steam itself with the variable set, and every game it launches inherits it:

```sh
FRAMETRACE=1 steam
```

To make that permanent, copy `/usr/share/applications/steam.desktop` to
`~/.local/share/applications/` and put `env FRAMETRACE=1` in front of the command on its `Exec=`
lines.

### Shortcuts

`frametrace toggle` hides the HUD in every running game, and shows it again. A game reacts within
a quarter of a second. `frametrace settings` opens the settings page, and reuses a server that is
already running. Bind both to keys in your desktop, and they work whatever game has the keyboard.
In Hyprland:

```ini
bind = SUPER, F12, exec, frametrace toggle
bind = SUPER SHIFT, F12, exec, frametrace settings
```

Hiding is separate from the settings file, so it never rewrites your settings.

## Settings

```sh
frametrace settings
```

This serves a settings page on your machine and opens it in a browser. Saving writes the
settings file, and a running game picks the change up within a second, so you can adjust the HUD
while you look at it.

![The settings page](docs/settings.png)

Over SSH, `frametrace settings --no-browser` prints the address instead of opening it.

### The settings file

The page edits `~/.config/frametrace/frametrace.toml`, which you can also write by hand. Every key
is optional:

```toml
[overlay]
enabled  = true          # false measures without drawing
preset   = "standard"    # "standard", "compact" or "minimal"
position = "top-left"    # top-, middle- or bottom- with left, center or right, or "center"
opacity  = 0.86          # of the HUD's background, 0.0 to 1.0
metrics  = ["fps", "frametime", "graph", "lows", "p99", "gpu", "cpu", "vram", "present", "spikes"]

[limiter]
fps = 480                # hold the game to this frame rate, 0 for no limit
```

`metrics` lists what the HUD shows. Leave a name out and its row is gone.

### Settings for one game

The same sections under `game.<name>` apply to one game and win over the general ones. The name
is the game's Steam app ID, or the name of its program without `.exe`:

```toml
[game.252950.limiter]    # Rocket League
fps = 240

[game.RocketLeague.limiter]   # the same game from another store, by its program name
fps = 240

[game.vkcube.overlay]
preset = "minimal"
```

Not sure what a game is called? Start it once with `FRAMETRACE_PROFILE=1`, and the layer prints
the names it answers to:

```
frametrace: this game answers to the profile names: 252950, RocketLeague, wine64-preloader
```

### The frame limiter

The limiter waits after each frame has been handed to the driver, so the game reads its input for
the next frame as late as the frame rate allows. On a 240 Hz display, a limit of twice the
refresh rate keeps latency low without running the GPU flat out.

Turn off the game's own frame cap and vertical sync when you use it.

## Limits

- No HUD on HDR swapchains. The layer still measures and limits.
- The HUD has one size. It is drawn for 1440p and is not scaled for other resolutions.
- On swapchains with an sRGB format, the HUD's background blends in linear light and looks a
  little more transparent than in the images above.
- GPU figures need an AMD GPU. There is no reason for a spike next to its duration yet.
- A game that is killed, instead of shutting down its device, prints no summary.
- Some games with anti-cheat refuse Vulkan layers. See [SECURITY.md](SECURITY.md).

## Overhead

Measured on a Ryzen 7 9800X3D with a Radeon RX 9070 XT on Mesa RADV. The layer timed its own work
in every present (`FRAMETRACE_PROFILE=1`), in a program paced like a 480 FPS game:

| | Median | 99th percentile |
| --- | --- | --- |
| Measuring only | 0.06 µs | 0.2 µs |
| With the HUD | 6 µs | 17 µs |

A frame at 480 FPS lasts 2,083 µs, so the HUD takes about 0.3 % of it. About one present in a
thousand took 0.25 ms with the HUD on. The cause of that is not established.

In `vkcube` with no frame cap, 400,000 frames per run, three runs each:

| | Frames per second | Added per frame |
| --- | --- | --- |
| No layer | 42,600 to 43,000 | |
| FrameTrace, measuring only | 43,000 to 43,400 | none measurable |
| FrameTrace with the HUD | 30,300 to 30,400 | 9.7 µs |
| MangoHud, default settings | 14,400 to 19,600 | 28 µs or more |

This is one machine and one program that does almost nothing per frame, and the two HUDs do not
show the same things. Take it as a rough size, not as a ranking.

To measure on your own machine, run a game or `vkcube` with `FRAMETRACE_PROFILE=1`. The layer
prints a second line on exit:

```
frametrace: own time per present p50 6.01 µs, p99 16.93 µs, p99.9 256.77 µs, max 262.16 µs, over 2999 presents
```

Per frame, the HUD records one small command buffer and makes one queue submission. Hardware
figures and the settings are read on a background thread.

## Development

```
src/lib.rs            The exported entry point and the crate overview.
src/layer/            The loader interface and the command hooks.
src/metrics/          Allocation-free frame-time statistics.
src/overlay/          The HUD: layout, glyphs and the Vulkan renderer.
src/background.rs     The thread that reads files while a game runs.
src/telemetry.rs      GPU and CPU figures.
src/limiter.rs        The frame limiter.
src/config.rs         The settings file, as the layer reads it.
src/bin/frametrace.rs The `frametrace` command and its settings server.
settings/             The settings page, and a test of how it reads and writes the file.
src/report.rs         The end-of-session summary.
shaders/              The HUD's shaders, as GLSL and as compiled SPIR-V.
assets/               The glyph atlas, baked from the Geist fonts.
examples/headless.rs  A test tool that presents frames without a window and saves one.
tools/                Scripts that rebuild the atlas and the shaders.
manifest/             The layer manifest the Vulkan loader reads.
scripts/              Install and uninstall for the current user.
packaging/            The Arch Linux package.
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks a change has to pass, how to see the HUD
without a game, and the code style. Report security problems as described in
[SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). The glyph atlas in `assets/` is rendered from the Geist and Geist Mono fonts,
which are licensed under the [SIL Open Font License](assets/GEIST-OFL.txt).
