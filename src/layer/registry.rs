// SPDX-License-Identifier: MIT

//! What the layer remembers about the instances and devices that pass through it.

use std::sync::{
    Mutex,
    MutexGuard,
    PoisonError, //
};

use crate::{
    metrics::FramePacer,
    vk, //
};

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
    /// `handle` must be a valid, non-null dispatchable handle.
    #[inline]
    pub(super) unsafe fn of<T: vk::Dispatchable>(handle: *mut T) -> Self {
        // SAFETY: `handle` points to a live object that, per `vk::Dispatchable`, starts with a
        // pointer-sized, pointer-aligned dispatch word.
        Self(unsafe { handle.cast::<usize>().read() })
    }
}

/// State kept for one `VkInstance`.
pub(super) struct InstanceEntry {
    /// The instance itself, needed to resolve commands in the next layer.
    pub(super) handle: vk::Instance,
    /// The next layer's `vkGetInstanceProcAddr`.
    pub(super) get_instance_proc_addr: vk::GetInstanceProcAddr,
}

// SAFETY: A `VkInstance` handle is an opaque token that Vulkan allows to be used from any thread.
// The registry stores it and hands it back to Vulkan, and never dereferences it.
unsafe impl Send for InstanceEntry {}

/// State kept for one `VkDevice`.
pub(super) struct DeviceEntry {
    /// The next layer's `vkGetDeviceProcAddr`.
    pub(super) get_device_proc_addr: vk::GetDeviceProcAddr,
    /// The next layer's `vkQueuePresentKHR`, absent if the device cannot present.
    pub(super) queue_present: Option<vk::QueuePresentKHR>,
    /// Frame intervals measured on this device.
    pub(super) pacer: FramePacer,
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
    pub(super) fn get(&self, key: DispatchKey) -> Option<&T> {
        self.entries
            .iter()
            .find_map(|(candidate, entry)| (*candidate == key).then_some(entry))
    }

    /// Returns the entry stored under `key`, for updating.
    #[inline]
    pub(super) fn get_mut(&mut self, key: DispatchKey) -> Option<&mut T> {
        self.entries
            .iter_mut()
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
    /// Live devices.
    pub(super) devices: Table<DeviceEntry>,
}

// ponytail: one process-wide lock. It is uncontended unless a game presents from several queues at
// once; move the pacer behind per-device atomics if a profile ever shows it.
static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    instances: Table::new(),
    devices: Table::new(),
});

/// Locks the registry.
///
/// Never call into the next layer while holding the guard: the next layer may re-enter a hook.
#[inline]
pub(super) fn lock() -> MutexGuard<'static, Registry> {
    // A poisoned lock means a hook panicked, which aborts the process before anyone gets here.
    // Recovering the guard keeps this path free of a second panic all the same.
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}
