// SPDX-License-Identifier: MIT

//! The on-screen HUD.
//!
//! The overlay draws into the game's swapchain image right before it is presented. Per frame it
//! records a handful of commands and makes one queue submission. The shapes it draws are rebuilt
//! a few times a second, not every frame.
//!
//! # Structure
//!
//! - `hud`, `font`, `geometry`: what to draw. Plain computation, no Vulkan, no `unsafe`.
//! - `gpu`, `shared`, `target`: drawing it. All of the overlay's `unsafe` code lives there.
//!
//! # Failure
//!
//! Nothing here may break the game. If a Vulkan call fails, or the swapchain is of a kind the
//! overlay does not handle, the HUD is left out and the present goes through untouched.

mod font;
mod font_data;
mod geometry;
mod gpu;
mod hud;
mod shared;
mod target;

use core::{
    slice,
    time::Duration, //
};
use std::time::Instant;

use ash::vk;

pub(crate) use gpu::Gpu;

use crate::{
    background::{
        Background,
        Latest, //
    },
    config::Anchor,
    metrics::{
        FrameStats,
        Snapshot, //
    },
};
use geometry::Geometry;
use shared::Shared;
use target::{
    Frame,
    MAX_WAIT_SEMAPHORES,
    Surface,
    Target, //
};

/// How often the pacing figures are recomputed. Faster makes the digits hard to read.
const SNAPSHOT_PERIOD: Duration = Duration::from_millis(500);
/// How often the shapes are rebuilt, which is how often the graph moves.
const REBUILD_PERIOD: Duration = Duration::from_millis(50);
/// Distance between the HUD and the edges of the screen.
const SCREEN_MARGIN: f32 = 32.0;

/// The swapchain usage the overlay needs to draw into an image.
const REQUIRED_USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::COLOR_ATTACHMENT;

/// What became of the overlay's resources for one swapchain.
enum TargetState {
    /// Not created yet: the swapchain has not been presented to.
    Pending,
    Ready(Target),
    /// Creation or a draw failed. The swapchain is presented without a HUD.
    Failed,
}

/// A swapchain the application created on this device.
struct Swapchain {
    surface: Surface,
    present_mode: vk::PresentModeKHR,
    /// Whether the overlay can draw into this swapchain at all.
    drawable: bool,
    target: TargetState,
}

/// The HUD's content and when it was last brought up to date.
struct Hud {
    geometry: Geometry,
    /// Counts rebuilds of `geometry`.
    generation: u64,
    rebuilt: Option<Instant>,
    snapshot: Option<Snapshot>,
    snapshot_taken: Option<Instant>,
    /// Width and height of the panel as last built.
    size: [f32; 2],
    /// The settings and the hardware figures the HUD was last built from.
    latest: Latest,
    /// When `latest` was last fetched from the background thread.
    synced: Option<Instant>,
}

/// The overlay of one device.
pub(crate) struct Overlay {
    gpu: Gpu,
    /// Bit `n` is set if queue family `n` supports graphics.
    graphics_families: u64,
    /// Name and version of the engine that created the instance, for the HUD's footer.
    engine: String,
    /// The queues the application has fetched, with their families.
    queues: Vec<(vk::Queue, u32)>,
    swapchains: Vec<Swapchain>,
    shared: Option<Shared>,
    /// Set when the shared resources could not be created. The overlay then stays off.
    broken: bool,
    /// Set when a draw created GPU resources, which takes time that is not the game's.
    did_setup: bool,
    hud: Hud,
}

impl Overlay {
    /// Creates the overlay of a device, with `latest` as its first settings. No GPU resources
    /// are created until the first present.
    pub(crate) fn new(gpu: Gpu, graphics_families: u64, engine: String, latest: Latest) -> Self {
        Self {
            gpu,
            graphics_families,
            engine,
            queues: Vec::new(),
            swapchains: Vec::new(),
            shared: None,
            broken: false,
            did_setup: false,
            hud: Hud {
                geometry: Geometry::new(),
                generation: 0,
                rebuilt: None,
                snapshot: None,
                snapshot_taken: None,
                size: [0.0; 2],
                latest,
                synced: None,
            },
        }
    }

    /// Notes that the application fetched `queue`, which belongs to `family`.
    pub(crate) fn queue_fetched(&mut self, queue: vk::Queue, family: u32) {
        if !self.queues.iter().any(|&(known, _)| known == queue) {
            self.queues.push((queue, family));
        }
    }

    /// Notes that the application created `swapchain` from `info`.
    pub(crate) fn swapchain_created(
        &mut self,
        swapchain: vk::SwapchainKHR,
        info: &vk::SwapchainCreateInfoKHR<'_>,
    ) {
        // Colour spaces other than sRGB need their own encoding of the HUD's colours.
        // ponytail: no HUD on HDR swapchains. Add the PQ and scRGB encodings to the shaders
        // when HDR on Linux matters.
        let drawable = info.image_usage.contains(REQUIRED_USAGE)
            && info.image_color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR;

        self.swapchains.push(Swapchain {
            surface: Surface {
                swapchain,
                format: info.image_format,
                extent: info.image_extent,
            },
            present_mode: info.present_mode,
            drawable,
            target: TargetState::Pending,
        });
    }

    /// Releases what the overlay holds for `swapchain`, which is about to be destroyed.
    ///
    /// # Safety
    ///
    /// The device must be live, and `swapchain` must not have been destroyed yet.
    pub(crate) unsafe fn swapchain_destroyed(&mut self, swapchain: vk::SwapchainKHR) {
        let Some(position) = self
            .swapchains
            .iter()
            .position(|known| known.surface.swapchain == swapchain)
        else {
            return;
        };

        if let TargetState::Ready(mut target) = self.swapchains.swap_remove(position).target {
            // SAFETY: The caller guarantees the device, and that the swapchain and so its
            // images still exist.
            unsafe { target.destroy(&self.gpu.device) };
        }
    }

    /// Draws the HUD into the image that `present` is about to present through `queue`.
    ///
    /// Returns the semaphore the present has to wait on in place of its own, or `None` if the
    /// HUD was not drawn, in which case the present must go ahead unchanged.
    ///
    /// # Safety
    ///
    /// Must be called from `vkQueuePresentKHR` with that call's valid arguments, on the device
    /// this overlay was created for, while no other thread uses the overlay.
    pub(crate) unsafe fn draw(
        &mut self,
        queue: vk::Queue,
        present: &vk::PresentInfoKHR<'_>,
        stats: &mut FrameStats,
        background: &Background,
        now: Instant,
    ) -> Option<vk::Semaphore> {
        // The settings can change while the game runs, so they are fetched again now and then,
        // also while the HUD is off: that is how it gets turned back on.
        if is_due(self.hud.synced, now, REBUILD_PERIOD) {
            self.hud.latest = background.latest();
            self.hud.synced = Some(now);
        }
        let config = self.hud.latest.config;

        // A present to several swapchains at once is rare enough to leave alone.
        if !config.overlay
            || self.broken
            || present.swapchain_count != 1
            || present.wait_semaphore_count as usize > MAX_WAIT_SEMAPHORES
        {
            return None;
        }
        // SAFETY: Vulkan requires both arrays to hold `swapchainCount` elements, which is one.
        let (handle, image_index) = unsafe { (*present.p_swapchains, *present.p_image_indices) };
        let wait = if present.wait_semaphore_count == 0 {
            &[][..]
        } else {
            // SAFETY: Vulkan requires `pWaitSemaphores` to point to `waitSemaphoreCount`
            // semaphores when the count is not zero. They outlive this call.
            unsafe {
                slice::from_raw_parts(
                    present.p_wait_semaphores,
                    present.wait_semaphore_count as usize,
                )
            }
        };

        let &(_, family) = self.queues.iter().find(|&&(known, _)| known == queue)?;
        if family >= u64::BITS || self.graphics_families & (1 << family) == 0 {
            return None;
        }
        let swapchain = self
            .swapchains
            .iter_mut()
            .find(|known| known.surface.swapchain == handle)?;
        if !swapchain.drawable {
            return None;
        }

        if self.shared.is_none() {
            self.did_setup = true;
            // SAFETY: The caller guarantees the device and the queue, and `family` is the
            // queue's graphics-capable family.
            match unsafe { Shared::create(&self.gpu, queue, family) } {
                Ok(shared) => self.shared = Some(shared),
                Err(_) => {
                    self.broken = true;
                    return None;
                }
            }
        }
        let shared = self.shared.as_ref()?;

        if matches!(swapchain.target, TargetState::Pending) {
            self.did_setup = true;
            // SAFETY: The swapchain is live, since it is being presented to, and was checked
            // above to allow colour attachment use. `shared` was created on this device.
            let created = unsafe { Target::create(&self.gpu, shared, swapchain.surface, family) };
            swapchain.target = created.map_or(TargetState::Failed, TargetState::Ready);
        }
        let TargetState::Ready(target) = &mut swapchain.target else {
            return None;
        };
        if target.queue_family != family {
            return None;
        }

        self.hud.refresh(
            stats,
            now,
            &Scene {
                extent: swapchain.surface.extent,
                present_mode: swapchain.present_mode,
                engine: &self.engine,
            },
        );
        let extent = swapchain.surface.extent;
        let origin = [
            place(config.horizontal, extent.width, self.hud.size[0])?,
            place(config.vertical, extent.height, self.hud.size[1])?,
        ];
        let frame = Frame {
            quads: self.hud.geometry.quads(),
            generation: self.hud.generation,
            origin,
        };

        // SAFETY: The caller guarantees the device, the queue and the semaphores, and the
        // checks above established the queue's family and its graphics support. An image handed
        // to `vkQueuePresentKHR` is in the present layout once its semaphores are signalled.
        match unsafe { target.draw(&self.gpu, shared, &frame, queue, image_index, wait) } {
            Ok(semaphore) => semaphore,
            Err(_) => {
                // The slot's fence may never be signalled again, so the target cannot be
                // reused. It is destroyed with the swapchain.
                if let TargetState::Ready(mut target) =
                    core::mem::replace(&mut swapchain.target, TargetState::Failed)
                {
                    // SAFETY: The swapchain is live, and `destroy` waits for the GPU.
                    unsafe { target.destroy(&self.gpu.device) };
                }
                None
            }
        }
    }

    /// Returns whether a draw since the last call created GPU resources.
    ///
    /// Creating them blocks for a while, inside a present. The caller uses this to keep that
    /// time out of the frame statistics.
    pub(crate) fn take_did_setup(&mut self) -> bool {
        core::mem::take(&mut self.did_setup)
    }

    /// Releases every GPU resource. Call it before the device is destroyed.
    ///
    /// # Safety
    ///
    /// The device must still be live, and no other thread may be using it.
    pub(crate) unsafe fn destroy(&mut self) {
        for swapchain in self.swapchains.drain(..) {
            if let TargetState::Ready(mut target) = swapchain.target {
                // SAFETY: The caller guarantees the device. An application has to destroy its
                // swapchains before the device, so this only runs for one that leaked, whose
                // images then still exist.
                unsafe { target.destroy(&self.gpu.device) };
            }
        }
        if let Some(mut shared) = self.shared.take() {
            // SAFETY: Every target was destroyed above, after waiting for its draws, so
            // nothing uses the shared resources any more.
            unsafe { shared.destroy(&self.gpu.device) };
        }
    }
}

/// The swapchain and the game the HUD is drawn for.
struct Scene<'a> {
    extent: vk::Extent2D,
    present_mode: vk::PresentModeKHR,
    engine: &'a str,
}

impl Hud {
    /// Brings the figures and the shapes up to date if they are due.
    fn refresh(&mut self, stats: &mut FrameStats, now: Instant, scene: &Scene<'_>) {
        if is_due(self.snapshot_taken, now, SNAPSHOT_PERIOD) {
            // No snapshot means no frame since the last one. The old figures stay up.
            if let Some(snapshot) = stats.snapshot(now) {
                self.snapshot = Some(snapshot);
            }
            self.snapshot_taken = Some(now);
        }

        if is_due(self.rebuilt, now, REBUILD_PERIOD) {
            let spike = stats
                .latest_spike()
                .map(|spike| (spike.duration, now.saturating_duration_since(spike.at)));
            let config = self.latest.config;

            self.size = hud::build(
                &mut self.geometry,
                &hud::Content {
                    preset: config.preset,
                    metrics: config.metrics,
                    opacity: config.opacity,
                    hardware: self.latest.hardware,
                    snapshot: self.snapshot,
                    timeline: stats.timeline(),
                    spike,
                    resolution: [scene.extent.width, scene.extent.height],
                    present_mode: present_mode_name(scene.present_mode),
                    engine: scene.engine,
                },
            );
            self.generation += 1;
            self.rebuilt = Some(now);
        }
    }
}

/// Returns where a HUD of `size` pixels starts along a screen axis of `extent` pixels, on a whole
/// pixel, or `None` if the screen is too small to hold it with a margin on both sides.
fn place(anchor: Anchor, extent: u32, size: f32) -> Option<f32> {
    let free = extent as f32 - size - 2.0 * SCREEN_MARGIN;
    if free < 0.0 {
        return None;
    }

    Some(match anchor {
        Anchor::Start => SCREEN_MARGIN,
        Anchor::Center => (SCREEN_MARGIN + free / 2.0).round(),
        Anchor::End => SCREEN_MARGIN + free,
    })
}

/// Returns whether `period` has passed since `last`, or nothing has happened yet.
fn is_due(last: Option<Instant>, now: Instant, period: Duration) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= period)
}

/// Returns the name the HUD shows for `mode`.
fn present_mode_name(mode: vk::PresentModeKHR) -> &'static str {
    match mode {
        vk::PresentModeKHR::IMMEDIATE => "Immediate",
        vk::PresentModeKHR::MAILBOX => "Mailbox",
        vk::PresentModeKHR::FIFO => "FIFO",
        vk::PresentModeKHR::FIFO_RELAXED => "FIFO relaxed",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_a_screen_edge_anchor_when_placed_then_the_hud_keeps_its_margin() {
        let (screen, hud) = (2560, 296.0);

        assert_eq!(place(Anchor::Start, screen, hud), Some(SCREEN_MARGIN));
        assert_eq!(
            place(Anchor::End, screen, hud),
            Some(2560.0 - 296.0 - SCREEN_MARGIN)
        );
        assert_eq!(place(Anchor::Center, screen, hud), Some(1132.0));
        assert_eq!(
            place(Anchor::Start, 300, hud),
            None,
            "too small for a margin"
        );
    }
}
