// SPDX-License-Identifier: MIT

//! What the layer remembers about the instances and devices that pass through it.

use std::{
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        PoisonError, //
    },
    time::Instant,
};

use ash::vk::{
    self,
    Handle, //
};

use crate::{
    background::Background,
    limiter::Limiter,
    metrics::{
        FrameStats,
        Histogram, //
    },
    overlay::Overlay, //
};

/// A dispatchable Vulkan handle.
///
/// # Safety
///
/// A valid handle of an implementing type must be the address of an object that starts with a
/// pointer-sized dispatch word, as the loader requires of all dispatchable objects.
pub(super) unsafe trait Dispatchable: Handle {}

// SAFETY: The Vulkan loader places a dispatch pointer at the start of every instance.
unsafe impl Dispatchable for vk::Instance {}
// SAFETY: As above, for physical devices.
unsafe impl Dispatchable for vk::PhysicalDevice {}
// SAFETY: As above, for devices.
unsafe impl Dispatchable for vk::Device {}
// SAFETY: As above, for queues.
unsafe impl Dispatchable for vk::Queue {}

/// Identifies the dispatch chain a handle belongs to.
///
/// The loader stores a pointer to its dispatch table in the first word of every dispatchable
/// object. An instance shares that pointer with its physical devices, and a device shares it with
/// its queues, which lets a hook find its state from whichever handle it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DispatchKey(usize);

impl DispatchKey {
    /// Reads the key of `handle`.
    ///
    /// # Safety
    ///
    /// `handle` must be a valid, non-null handle.
    #[inline]
    pub(super) unsafe fn of<H: Dispatchable>(handle: H) -> Self {
        // CAST: A dispatchable handle is the address of its object.
        let object = handle.as_raw() as *const usize;

        // SAFETY: `handle` is valid, so per `Dispatchable` it is the address of a live object
        // that starts with a pointer-sized, pointer-aligned dispatch word.
        Self(unsafe { object.read() })
    }
}

/// State kept for one `VkInstance`.
pub(super) struct InstanceEntry {
    /// The instance itself, needed to resolve commands in the next layer.
    pub(super) handle: vk::Instance,
    /// The next layer's `vkGetInstanceProcAddr`.
    pub(super) get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    /// Name and version of the engine the application reported, for the HUD.
    pub(super) engine: String,
}

/// The next layer's versions of the device commands the layer hooks.
///
/// A command is absent if the device does not have it, for example the swapchain commands on a
/// device created without the swapchain extension.
pub(super) struct NextDevice {
    /// `vkGetDeviceProcAddr`.
    pub(super) get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    /// `vkGetDeviceQueue`.
    pub(super) get_device_queue: Option<vk::PFN_vkGetDeviceQueue>,
    /// `vkGetDeviceQueue2`.
    pub(super) get_device_queue2: Option<vk::PFN_vkGetDeviceQueue2>,
    /// `vkCreateSwapchainKHR`.
    pub(super) create_swapchain: Option<vk::PFN_vkCreateSwapchainKHR>,
    /// `vkDestroySwapchainKHR`.
    pub(super) destroy_swapchain: Option<vk::PFN_vkDestroySwapchainKHR>,
    /// `vkQueuePresentKHR`.
    pub(super) queue_present: Option<vk::PFN_vkQueuePresentKHR>,
}

/// What changes while a device presents frames.
pub(super) struct Presenter {
    /// Frame intervals measured on this device.
    pub(super) stats: FrameStats,
    /// The HUD, unless the device cannot support it.
    pub(super) overlay: Option<Overlay>,
    /// How long the layer's own work took in each present, if profiling was asked for.
    pub(super) own_time: Option<Box<Histogram>>,
}

/// State kept for one `VkDevice`.
pub(super) struct DeviceState {
    /// The commands of the layer below. Fixed once the device exists.
    pub(super) next: NextDevice,
    /// The thread that keeps the settings and the hardware figures up to date.
    pub(super) background: Background,
    presenter: Mutex<Presenter>,
    /// The frame limiter, while the settings ask for one. It has a lock of its own so that
    /// waiting for the next frame never holds up the presenter.
    limiter: Mutex<Option<Limiter>>,
}

impl DeviceState {
    /// Creates the state of a new device.
    ///
    /// With `profile` set, the layer also measures how long its own work takes in each present.
    pub(super) fn new(
        next: NextDevice,
        overlay: Option<Overlay>,
        background: Background,
        profile: bool,
    ) -> Self {
        Self {
            next,
            background,
            presenter: Mutex::new(Presenter {
                stats: FrameStats::new(),
                overlay,
                own_time: profile.then(|| Box::new(Histogram::new())),
            }),
            limiter: Mutex::new(None),
        }
    }

    /// Locks the part of the state that presenting changes.
    ///
    /// The lock is held across calls into the next layer while the HUD is drawn. Only another
    /// thread presenting on, or changing swapchains of, the same device ever waits for it.
    #[inline]
    pub(super) fn presenter(&self) -> MutexGuard<'_, Presenter> {
        // See `lock` for why a poisoned lock is recovered.
        self.presenter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns when the next frame may start, given that a frame has just been presented.
    ///
    /// Returns `None` if the frame rate is not limited, without locking or reading the clock.
    #[inline]
    pub(super) fn next_frame_start(&self) -> Option<Instant> {
        let frame_limit = self.background.frame_limit();
        if frame_limit == 0 {
            return None;
        }

        let mut limiter = self.limiter.lock().unwrap_or_else(PoisonError::into_inner);
        // The settings can change while the game runs, and the limiter follows them.
        if limiter
            .as_ref()
            .is_none_or(|limiter| limiter.frames_per_second() != frame_limit)
        {
            *limiter = Limiter::new(frame_limit);
        }
        Some(limiter.as_mut()?.next_start(Instant::now()))
    }
}

/// A map from dispatch keys to entries.
///
/// A process rarely has more than one instance and one device, so lookups are a linear scan that
/// usually ends at the first element.
pub(super) struct Table<T> {
    entries: Vec<(DispatchKey, T)>,
}

impl<T> Table<T> {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Adds `entry` under `key`, replacing an entry left behind by a handle that had the same
    /// address before.
    pub(super) fn insert(&mut self, key: DispatchKey, entry: T) {
        self.remove(key);
        self.entries.push((key, entry));
    }

    /// Returns the entry stored under `key`.
    #[inline]
    pub(super) fn get(&self, key: DispatchKey) -> Option<&T> {
        self.entries
            .iter()
            .find_map(|(candidate, entry)| (*candidate == key).then_some(entry))
    }

    /// Removes and returns the entry stored under `key`.
    pub(super) fn remove(&mut self, key: DispatchKey) -> Option<T> {
        let position = self
            .entries
            .iter()
            .position(|(candidate, _)| *candidate == key)?;

        Some(self.entries.swap_remove(position).1)
    }
}

/// Everything the layer tracks.
pub(super) struct Registry {
    /// Live instances.
    pub(super) instances: Table<InstanceEntry>,
    /// Live devices. Shared, so that a hook can let go of the registry before it does its work.
    pub(super) devices: Table<Arc<DeviceState>>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    instances: Table::new(),
    devices: Table::new(),
});

/// Locks the registry.
///
/// Hold the guard only for a lookup. Never call into the next layer while holding it.
#[inline]
pub(super) fn lock() -> MutexGuard<'static, Registry> {
    // A poisoned lock means a hook panicked, which aborts the process before anyone gets here.
    // Recovering the guard keeps this path free of a second panic all the same.
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns the state of the device that `handle`, a device or one of its queues, belongs to.
///
/// # Safety
///
/// `handle` must be a valid, non-null handle.
#[inline]
pub(super) unsafe fn device_of<H: Dispatchable>(handle: H) -> Option<Arc<DeviceState>> {
    // SAFETY: The caller guarantees a valid handle.
    let key = unsafe { DispatchKey::of(handle) };
    lock().devices.get(key).cloned()
}
