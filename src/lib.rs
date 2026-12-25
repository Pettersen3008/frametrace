// SPDX-License-Identifier: MIT

//! FrameTrace: frame pacing instrumentation for Vulkan games.
//!
//! The crate builds a Vulkan layer. The Vulkan loader inserts it between a game and the graphics
//! driver, where it timestamps every `vkQueuePresentKHR` call and forwards it unchanged.
//!
//! # Structure
//!
//! - `vk`: the handful of Vulkan ABI definitions the layer needs.
//! - `layer`: the loader interface and the command hooks. All `unsafe` code lives here.
//! - `metrics`: allocation-free frame-time statistics. Forbids `unsafe`.
//! - `report`: the summary printed when a device is destroyed. Forbids `unsafe`.
//!
//! # Rules for the presentation path
//!
//! Code that runs inside `vkQueuePresentKHR` must not allocate, block, perform I/O or panic. A
//! panic that reaches a hook aborts the game.

mod layer;
mod metrics;
mod report;
mod vk;

/// The entry point the Vulkan loader looks up by name after it opens the library.
///
/// # Safety
///
/// `interface` must be null or point to a `VkNegotiateLayerInterface` that is valid for reads and
/// writes, as the loader guarantees.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    interface: *mut vk::NegotiateLayerInterface,
) -> i32 {
    // SAFETY: The caller upholds the requirements of `layer::negotiate`, which are the same.
    let result = unsafe { layer::negotiate(interface) };
    result.0
}
