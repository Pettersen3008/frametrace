# FrameTrace

A Vulkan layer that measures frame pacing in games on Linux, including Windows games that run
through Proton and DXVK. It is written in Rust and has no dependencies.

## Status

The layer hooks `vkQueuePresentKHR`, records the time between presents and prints a summary to
standard error when the game destroys its Vulkan device:

```
frametrace: 12000 frames in 24.6 s, avg 487 fps, frame time p50 2.05 ms, p99 2.93 ms, p99.9 3.50 ms, max 23.40 ms, 1% low 341 fps, 0.1% low 286 fps
```

The "1% low" is the frame rate at the 99th percentile frame time, and the "0.1% low" the one at
the 99.9th.

This is an early release. The tests exercise the layer against a fake Vulkan loader and pass under
Miri, and testing in real games has only started. Not built yet: the on-screen overlay, hardware
telemetry and stutter diagnostics. A game that is killed instead of shutting down its device
prints no summary.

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

## Layout

```
src/lib.rs              The exported entry point and the crate overview.
src/vk.rs               The Vulkan ABI definitions the layer needs.
src/layer.rs            The loader interface and the command hooks.
src/layer/link.rs       Finding the next layer in the loader's chain.
src/layer/registry.rs   Per-instance and per-device state.
src/layer/tests.rs      Tests that play the loader against a fake next layer.
src/metrics/            Allocation-free frame-time statistics.
src/report.rs           The end-of-session summary.
manifest/               The layer manifest the Vulkan loader reads.
scripts/install.sh      Build and install for the current user.
```

## Overhead

```sh
cargo test --release -- --ignored --nocapture present_hook_overhead
```

This times `vkQueuePresentKHR` with and without the layer in front of a no-op driver. On an
Apple M-series laptop the layer adds about 35 ns per call. The budget is 1 µs. Measure on the
machine you play on before quoting a number.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks a change has to pass and the code style.
Report security problems as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
