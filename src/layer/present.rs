// SPDX-License-Identifier: MIT

//! The hooks that run while a device presents: queues, swapchains and the present itself.

use std::time::Instant;

use ash::vk;

use super::registry;
use crate::{
    limiter,
    overlay::Overlay, //
};

/// Hook for `vkGetDeviceQueue`. Notes which family the queue belongs to.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkGetDeviceQueue`.
pub(super) unsafe extern "system" fn get_device_queue(
    device: vk::Device,
    queue_family_index: u32,
    queue_index: u32,
    queue: *mut vk::Queue,
) {
    // SAFETY: Vulkan requires `device` to be a valid handle.
    let Some(state) = (unsafe { registry::device_of(device) }) else {
        return;
    };
    let Some(next) = state.next.get_device_queue else {
        return;
    };

    // SAFETY: `next` is the next layer's `vkGetDeviceQueue`, called with the arguments this hook
    // received. Vulkan requires `queue` to be valid for writes, and the call fills it in.
    let fetched = unsafe {
        next(device, queue_family_index, queue_index, queue);
        *queue
    };
    if let Some(overlay) = state.presenter().overlay.as_mut() {
        overlay.queue_fetched(fetched, queue_family_index);
    }
}

/// Hook for `vkGetDeviceQueue2`. Notes which family the queue belongs to.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkGetDeviceQueue2`.
pub(super) unsafe extern "system" fn get_device_queue2(
    device: vk::Device,
    queue_info: *const vk::DeviceQueueInfo2<'_>,
    queue: *mut vk::Queue,
) {
    // SAFETY: Vulkan requires `device` to be a valid handle.
    let Some(state) = (unsafe { registry::device_of(device) }) else {
        return;
    };
    let Some(next) = state.next.get_device_queue2 else {
        return;
    };

    // SAFETY: `next` is the next layer's `vkGetDeviceQueue2`, called with the arguments this
    // hook received. Vulkan requires `queue_info` to be valid and `queue` to be valid for
    // writes, and the call fills `queue` in.
    let (fetched, family) = unsafe {
        next(device, queue_info, queue);
        (*queue, (*queue_info).queue_family_index)
    };
    if let Some(overlay) = state.presenter().overlay.as_mut() {
        overlay.queue_fetched(fetched, family);
    }
}

/// Hook for `vkCreateSwapchainKHR`. Notes the format and size the HUD will be drawn at.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkCreateSwapchainKHR`.
pub(super) unsafe extern "system" fn create_swapchain(
    device: vk::Device,
    create_info: *const vk::SwapchainCreateInfoKHR<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    swapchain: *mut vk::SwapchainKHR,
) -> vk::Result {
    // SAFETY: Vulkan requires `device` to be a valid handle.
    let state = unsafe { registry::device_of(device) };
    let Some((state, next)) = state.and_then(|state| {
        let next = state.next.create_swapchain?;
        Some((state, next))
    }) else {
        // Unreachable through a correct loader: the hook is only handed out for devices that
        // the registry knows and that have the command.
        return vk::Result::ERROR_UNKNOWN;
    };

    // SAFETY: `next` is the next layer's `vkCreateSwapchainKHR`, called with the arguments this
    // hook received.
    let result = unsafe { next(device, create_info, allocator, swapchain) };
    if result != vk::Result::SUCCESS {
        return result;
    }

    if let Some(overlay) = state.presenter().overlay.as_mut() {
        // SAFETY: Vulkan requires `create_info` to be valid, and on success the next layer
        // wrote the new handle to `swapchain`.
        let (created, info) = unsafe { (*swapchain, &*create_info) };
        overlay.swapchain_created(created, info);
    }
    result
}

/// Hook for `vkDestroySwapchainKHR`. Releases the HUD's resources for the swapchain first.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkDestroySwapchainKHR`.
pub(super) unsafe extern "system" fn destroy_swapchain(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    // SAFETY: Vulkan requires `device` to be a valid handle.
    let Some(state) = (unsafe { registry::device_of(device) }) else {
        return;
    };

    if let Some(overlay) = state.presenter().overlay.as_mut() {
        // SAFETY: The device is live, and the swapchain is not destroyed until the call below.
        unsafe { overlay.swapchain_destroyed(swapchain) };
    }

    if let Some(next) = state.next.destroy_swapchain {
        // SAFETY: `next` is the next layer's `vkDestroySwapchainKHR`, called with the arguments
        // this hook received.
        unsafe { next(device, swapchain, allocator) };
    }
}

/// Hook for `vkQueuePresentKHR`: the presentation path.
///
/// This runs once per frame on the game's presentation thread. Measuring reads the clock, takes
/// two uncontended locks and updates a few counters. Drawing the HUD adds one small command
/// buffer and one queue submission. With a frame limit set, the hook then waits for the next
/// frame's start.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkQueuePresentKHR`.
pub(super) unsafe extern "system" fn queue_present(
    queue: vk::Queue,
    present_info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let now = Instant::now();

    // SAFETY: Vulkan requires `queue` to be a valid handle.
    let state = unsafe { registry::device_of(queue) };
    let Some((state, next)) = state.and_then(|state| {
        let next = state.next.queue_present?;
        Some((state, next))
    }) else {
        // Unreachable through a correct loader: the hook is only handed out for devices that
        // the registry knows and that can present.
        return vk::Result::ERROR_UNKNOWN;
    };

    let drawn = {
        let mut presenter = state.presenter();
        let presenter = &mut *presenter;
        presenter.stats.record_present(now);

        // SAFETY: Vulkan requires `present_info` to be valid, and this is `vkQueuePresentKHR`
        // on the overlay's device. The presenter lock keeps other threads off the overlay.
        let drawn = presenter.overlay.as_mut().and_then(|overlay| unsafe {
            overlay.draw(
                queue,
                &*present_info,
                &mut presenter.stats,
                &state.background,
                now,
            )
        });
        // Time the HUD spent creating its resources is the layer's, not the game's. It is also
        // a one-off, so it stays out of the layer's own per-frame figures.
        let did_setup = presenter
            .overlay
            .as_mut()
            .is_some_and(Overlay::take_did_setup);
        if did_setup {
            presenter.stats.discard_running_interval();
        }
        // Everything the layer does per frame, except waiting for the limiter, lies between the
        // clock read at the top and this one.
        if let Some(own_time) = presenter.own_time.as_mut()
            && !did_setup
        {
            own_time.record(now.elapsed());
        }
        drawn
    };

    let result = match drawn {
        Some(drawn) => {
            // The HUD's submission has taken over the application's semaphores, and the present
            // waits for the HUD in their place.
            // SAFETY: Vulkan requires `present_info` to be valid for reads.
            let mut with_hud = unsafe { *present_info };
            with_hud.wait_semaphore_count = 1;
            with_hud.p_wait_semaphores = &raw const drawn;

            // SAFETY: `next` is the next layer's `vkQueuePresentKHR`. `with_hud` is the valid
            // info this hook received with a live semaphore in place of its own.
            unsafe { next(queue, &raw const with_hud) }
        }
        // SAFETY: `next` is the next layer's `vkQueuePresentKHR`, called with the arguments this
        // hook received.
        None => unsafe { next(queue, present_info) },
    };

    // The limiter waits here, after the frame is on its way, so that the game starts its next
    // frame, and reads its input for it, as late as the frame rate allows.
    if let Some(start) = state.next_frame_start() {
        limiter::wait_until(start);
    }

    result
}
