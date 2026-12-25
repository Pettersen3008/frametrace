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
cargo +nightly miri test --target x86_64-unknown-linux-gnu
```

A change to the presentation path needs a before and after number from the overhead benchmark:

```sh
cargo test --release -- --ignored --nocapture present_hook_overhead
```

## Rules for the presentation path

Code that runs inside `vkQueuePresentKHR` must not allocate, block, perform I/O or panic. A panic
that reaches a hook aborts the game.

## Code style

The code follows the [Rust coding guidelines of the Linux kernel][kernel], and `Cargo.toml`
enables the lints the kernel builds with.

- Every `unsafe` block has a `// SAFETY:` comment that says why the operation is sound. Every
  `unsafe fn` has a `# Safety` section that says what the caller must guarantee.
- A type with invariants states them under `# Invariants`. Code that establishes or relies on one
  says so in an `// INVARIANT:` comment.
- `unsafe` code lives in `src/layer` and `src/vk.rs`. The other modules forbid it.
- Imports are laid out one per line, with a trailing `//` after the last one so that `rustfmt`
  keeps the layout.
- A number with a meaning gets a named constant and a comment that says where it comes from.
- Comments explain why. The code already says what.

## Dependencies

The layer has none, and each new one needs a reason a reviewer can check. A dependency is loaded
into every game the layer is enabled for.

## Tests

One test per behaviour, named `given_<state>_when_<action>_then_<outcome>`, so a failing test
says what broke without opening it.

[kernel]: https://docs.kernel.org/rust/coding-guidelines.html
