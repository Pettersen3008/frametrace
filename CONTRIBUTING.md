# Contributing

FrameTrace runs inside other people's games. A bug here is a crashed match, so the bar for a
change is correctness first, overhead second, features third.

## Before you open a pull request

```sh
cargo fmt --all && cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-features
```

The tests need no GPU. They drive the hooks the way the Vulkan loader does, against a fake next
layer.

A change that touches `unsafe` code also has to pass Miri, which checks the tests for undefined
behaviour:

```sh
MIRIFLAGS=-Zmiri-isolation-error=warn-nobacktrace cargo +nightly miri test --target x86_64-unknown-linux-gnu
```

The flag lets the layer's attempts to read the settings file fail quietly, since Miri keeps
programs away from the file system.

A change to the settings format touches two readers, the layer's in `src/config.rs` and the
page's in `settings/index.html`. Each has its test, and the page's runs with:

```sh
node settings/test.js
```

A change to the presentation path needs a before and after number from the overhead benchmark:

```sh
cargo test --release -- --ignored --nocapture present_hook_overhead
```

## Seeing the HUD without a game

`examples/headless.rs` presents frames to a headless surface and saves the last one, so the HUD
can be checked on any machine with a Vulkan driver, over SSH included:

```sh
cargo build --release
FRAMETRACE=1 cargo run --release --example headless -- frame.bmp
```

Run it with the Vulkan validation layers when a change touches the renderer. FrameTrace sits
above them in the layer chain, so they check every Vulkan call the HUD makes:

```sh
FRAMETRACE=1 VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation \
    cargo run --release --example headless -- frame.bmp
```

The validation layers have to be installed (`vulkan-validation-layers` on Arch). Without them the
loader skips them without a word and the run proves nothing, so look for a line that mentions
`VK_LAYER_KHRONOS_validation` in the output of `VK_LOADER_DEBUG=layer`.

The tool reads the image back after presenting it, which the validation layers report once as
`non-acquired-swapchain-image-used`. Any other message is a bug in the change.

To run a build without installing it, point the loader at a copy of `manifest/frametrace.json`
whose `library_path` names the built library, with `VK_ADD_IMPLICIT_LAYER_PATH`.

`FRAMETRACE_CONFIG` names a settings file to use in place of the one in `~/.config`, which is
how to try a preset or a position.

The hardware rows read files under `/sys` and `/proc`. `FRAMETRACE_SYSFS_ROOT` points the layer
at another root, so a directory with copies of those files stands in for hardware you do not
have. The tests in `src/telemetry.rs` build such a directory and show which files matter.

## Generated files

- `assets/glyphs.r8` and `src/overlay/font_data.rs` come from `tools/bake_atlas.py`, which needs
  the [Geist fonts](https://github.com/vercel/geist-font/releases), Pillow and fontTools. Run it
  when the HUD needs a new text style or character.
- `shaders/*.spv` come from `tools/compile_shaders.sh`, which needs `glslangValidator`. Run it
  after editing the GLSL.

Both outputs are committed, so building the layer needs neither tool.

## Rules for the presentation path

Code that runs inside `vkQueuePresentKHR` must not allocate, block, perform I/O or panic once the
first frame has set things up. A panic that reaches a hook aborts the game. The one exception is
the frame limiter, whose job is to wait.

Anything that reads a file belongs on the background thread (`src/background.rs`), which hands
the presentation path a copy of what it last found.

The HUD must never break a game. If a Vulkan call fails, or a swapchain is of a kind the HUD does
not handle, the HUD is left out and the present goes through untouched.

## Code style

The code follows the [Rust coding guidelines of the Linux kernel][kernel], and `Cargo.toml`
enables the lints the kernel builds with.

- Every `unsafe` block has a `// SAFETY:` comment that says why the operation is sound. Every
  `unsafe fn` has a `# Safety` section that says what the caller must guarantee.
- A type with invariants states them under `# Invariants`. Code that establishes or relies on one
  says so in an `// INVARIANT:` comment.
- `unsafe` code lives in `src/layer` and in the Vulkan half of `src/overlay` (`gpu`, `shared`,
  `target`). Everything else forbids it, the `frametrace` command included.
- Imports are laid out one per line, with a trailing `//` after the last one so that `rustfmt`
  keeps the layout.
- A number with a meaning gets a named constant and a comment that says where it comes from.
- Comments explain why. The code already says what.

## Dependencies

The layer has one, `ash`, which provides the Vulkan definitions and has no dependencies of its
own. Each new one needs a reason a reviewer can check. A dependency is loaded into every game the
layer is enabled for.

## Tests

One test per behaviour, named `given_<state>_when_<action>_then_<outcome>`, so a failing test
says what broke without opening it.

[kernel]: https://docs.kernel.org/rust/coding-guidelines.html
