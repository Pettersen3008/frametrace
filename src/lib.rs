// SPDX-License-Identifier: MIT

//! FrameTrace: frame pacing instrumentation for Vulkan games.
//!
//! The crate builds a Vulkan layer. The Vulkan loader inserts it between a game and the graphics
//! driver, where it timestamps every `vkQueuePresentKHR` call, draws a HUD into the image and
//! forwards the call.
//!
//! # Structure
//!
//! - `background`: the thread that reads files while a game runs. Forbids `unsafe`.
//! - `config`: the settings file. Forbids `unsafe`.
//! - `layer`: the loader interface and the command hooks.
//! - `limiter`: the frame limiter. Forbids `unsafe`.
//! - `metrics`: allocation-free frame-time statistics. Forbids `unsafe`.
//! - `overlay`: the HUD. Its layout code is free of `unsafe`, its Vulkan code is not.
//! - `report`: the summary printed when a device is destroyed. Forbids `unsafe`.
//! - `telemetry`: GPU and CPU figures. Forbids `unsafe`.
//!
//! # Rules for the presentation path
//!
//! Code that runs inside `vkQueuePresentKHR` must not allocate, block, perform I/O or panic once
//! the first frame has set things up. A panic that reaches a hook aborts the game.

mod background;
mod config;
mod layer;
mod limiter;
mod metrics;
mod overlay;
mod paths;
mod report;
mod telemetry;

/// The entry point the Vulkan loader looks up by name after it opens the library.
///
/// # Safety
///
/// `interface` must be null or point to a `VkNegotiateLayerInterface` that is valid for reads and
/// writes, as the loader guarantees.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    interface: *mut layer::abi::NegotiateLayerInterface,
) -> ash::vk::Result {
    // SAFETY: The caller upholds the requirements of `layer::negotiate`, which are the same.
    unsafe { layer::negotiate(interface) }
}
