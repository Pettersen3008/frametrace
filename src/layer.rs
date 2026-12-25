// SPDX-License-Identifier: MIT

//! The Vulkan layer: the loader interface and the hooked commands.
//!
//! The loader calls [`negotiate`] once, then resolves every Vulkan command through
//! [`get_instance_proc_addr`] and [`get_device_proc_addr`]. Those return a hook for the few
//! commands listed in [`INSTANCE_HOOKS`] and [`DEVICE_HOOKS`], and the next layer's function for
//! everything else, so un-hooked commands never pass through this library at all.

mod link;
mod registry;
#[cfg(test)]
mod tests;

use core::{
    ffi::{
        CStr,
        c_char, //
    },
    mem,
    ptr, //
};
use std::time::Instant;

use crate::{
    metrics::FramePacer,
    report,
    vk::{
        self,
        command, //
    },
};
use registry::{
    DeviceEntry,
    DispatchKey,
    InstanceEntry, //
};

/// The loader-layer interface version this layer implements.
///
/// Version 2 is the first with `vkNegotiateLoaderLayerInterfaceVersion`, and the layer needs
/// nothing newer.
const INTERFACE_VERSION: u32 = 2;

/// A command the layer intercepts.
struct Hook {
    name: &'static CStr,
    function: vk::Function,
}

/// Hooks for commands that are dispatched on an instance or a physical device.
static INSTANCE_HOOKS: [Hook; 4] = {
    // SAFETY: Function pointers of every `extern "system"` signature share one representation.
    // The loader casts each pointer back to the signature of the command it asked for by name,
    // which is the signature the hook is declared with.
    unsafe {
        [
            Hook {
                name: command::GET_INSTANCE_PROC_ADDR,
                function: mem::transmute::<vk::GetInstanceProcAddr, vk::Function>(
                    get_instance_proc_addr,
                ),
            },
            Hook {
                name: command::CREATE_INSTANCE,
                function: mem::transmute::<vk::CreateInstance, vk::Function>(create_instance),
            },
            Hook {
                name: command::DESTROY_INSTANCE,
                function: mem::transmute::<vk::DestroyInstance, vk::Function>(destroy_instance),
            },
            Hook {
                name: command::CREATE_DEVICE,
                function: mem::transmute::<vk::CreateDevice, vk::Function>(create_device),
            },
        ]
    }
};

/// Hooks for commands that are dispatched on a device or a queue.
static DEVICE_HOOKS: [Hook; 3] = {
    // SAFETY: As for `INSTANCE_HOOKS`.
    unsafe {
        [
            Hook {
                name: command::GET_DEVICE_PROC_ADDR,
                function: mem::transmute::<vk::GetDeviceProcAddr, vk::Function>(
                    get_device_proc_addr,
                ),
            },
            Hook {
                name: command::DESTROY_DEVICE,
                function: mem::transmute::<vk::DestroyDevice, vk::Function>(destroy_device),
            },
            Hook {
                name: command::QUEUE_PRESENT_KHR,
                function: mem::transmute::<vk::QueuePresentKHR, vk::Function>(queue_present),
            },
        ]
    }
};

/// Returns the hook for the command called `name`, if `hooks` has one.
fn find_hook(hooks: &[Hook], name: &CStr) -> vk::VoidFunction {
    hooks
        .iter()
        .find_map(|hook| (hook.name == name).then_some(hook.function))
}

/// Agrees on an interface version with the loader and hands it the layer's entry points.
///
/// # Safety
///
/// `interface` must be null or point to a `VkNegotiateLayerInterface` that is valid for reads and
/// writes.
pub(crate) unsafe fn negotiate(interface: *mut vk::NegotiateLayerInterface) -> vk::Result {
    // SAFETY: The caller guarantees that a non-null `interface` is valid for reads and writes,
    // and the loader does not touch it during the call.
    let Some(interface) = (unsafe { interface.as_mut() }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };

    if interface.s_type != vk::NegotiateLayerStructType::INTERFACE_STRUCT
        || interface.loader_layer_interface_version < INTERFACE_VERSION
    {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }

    interface.loader_layer_interface_version = INTERFACE_VERSION;
    interface.get_instance_proc_addr = Some(get_instance_proc_addr);
    interface.get_device_proc_addr = Some(get_device_proc_addr);
    interface.get_physical_device_proc_addr = None;

    vk::Result::SUCCESS
}

/// Hook for `vkGetInstanceProcAddr`.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkGetInstanceProcAddr`.
unsafe extern "system" fn get_instance_proc_addr(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::VoidFunction {
    if name.is_null() {
        return None;
    }
    // SAFETY: Vulkan requires a non-null `pName` to be a null-terminated string.
    let command = unsafe { CStr::from_ptr(name) };

    // Device-level hooks are returned here too: the loader builds its device dispatch table
    // from this function.
    let hook = find_hook(&INSTANCE_HOOKS, command).or_else(|| find_hook(&DEVICE_HOOKS, command));
    if hook.is_some() || instance.is_null() {
        return hook;
    }

    // SAFETY: `instance` is non-null and Vulkan requires it to be a valid handle.
    let key = unsafe { DispatchKey::of(instance) };
    let next = registry::lock().instances.get(key)?.get_instance_proc_addr;

    // SAFETY: `next` is the next layer's `vkGetInstanceProcAddr`, called with the arguments this
    // hook received for the same command.
    unsafe { next(instance, name) }
}

/// Hook for `vkGetDeviceProcAddr`.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkGetDeviceProcAddr`.
unsafe extern "system" fn get_device_proc_addr(
    device: vk::Device,
    name: *const c_char,
) -> vk::VoidFunction {
    if device.is_null() || name.is_null() {
        return None;
    }
    // SAFETY: Vulkan requires a non-null `pName` to be a null-terminated string.
    let command = unsafe { CStr::from_ptr(name) };

    // SAFETY: `device` is non-null and Vulkan requires it to be a valid handle.
    let key = unsafe { DispatchKey::of(device) };
    let next = registry::lock().devices.get(key)?.get_device_proc_addr;

    // SAFETY: `next` is the next layer's `vkGetDeviceProcAddr`, called with the arguments this
    // hook received for the same command.
    let next_function = unsafe { next(device, name) }?;

    // A command the next layer does not have, such as `vkQueuePresentKHR` on a device without a
    // swapchain extension, must stay absent. Hooking it would promise a call that cannot be
    // forwarded.
    find_hook(&DEVICE_HOOKS, command).or(Some(next_function))
}

/// Hook for `vkCreateInstance`.
///
/// # Safety
///
/// Must be called by the Vulkan loader as it calls a layer's `vkCreateInstance`.
unsafe extern "system" fn create_instance(
    create_info: *const vk::InstanceCreateInfo,
    allocator: *const vk::AllocationCallbacks,
    instance: *mut vk::Instance,
) -> vk::Result {
    // SAFETY: The loader passes a valid create info whose chain holds its link structures.
    let link = unsafe { link::take::<vk::LayerInstanceLink>(create_info.cast()) };
    let Some(next_get_instance_proc_addr) = link.and_then(|link| link.get_instance_proc_addr)
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };

    // SAFETY: `vkCreateInstance` is a global command, which is resolved with a null instance.
    let next_create =
        unsafe { next_get_instance_proc_addr(ptr::null_mut(), command::CREATE_INSTANCE.as_ptr()) };
    let Some(next_create) = next_create else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: The pointer was resolved under the name `vkCreateInstance`, so it has that
    // command's signature.
    let next_create = unsafe { mem::transmute::<vk::Function, vk::CreateInstance>(next_create) };

    // SAFETY: The arguments are the ones this hook received, with the chain moved on to the next
    // layer's link.
    let result = unsafe { next_create(create_info, allocator, instance) };
    if result != vk::Result::SUCCESS {
        return result;
    }

    // SAFETY: On success the next layer wrote a valid handle to `instance`, which Vulkan
    // requires to be a valid pointer.
    let (handle, key) = unsafe { (*instance, DispatchKey::of(*instance)) };
    registry::lock().instances.insert(
        key,
        InstanceEntry {
            handle,
            get_instance_proc_addr: next_get_instance_proc_addr,
        },
    );

    result
}

/// Hook for `vkDestroyInstance`.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkDestroyInstance`.
unsafe extern "system" fn destroy_instance(
    instance: vk::Instance,
    allocator: *const vk::AllocationCallbacks,
) {
    if instance.is_null() {
        return;
    }

    // SAFETY: `instance` is non-null and Vulkan requires it to be a valid handle.
    let key = unsafe { DispatchKey::of(instance) };
    let Some(entry) = registry::lock().instances.remove(key) else {
        return;
    };

    // SAFETY: `entry` holds the next layer's `vkGetInstanceProcAddr` for this instance.
    let next_destroy =
        unsafe { (entry.get_instance_proc_addr)(instance, command::DESTROY_INSTANCE.as_ptr()) };
    if let Some(next_destroy) = next_destroy {
        // SAFETY: The pointer was resolved under the name `vkDestroyInstance`, so it has that
        // command's signature.
        let next_destroy =
            unsafe { mem::transmute::<vk::Function, vk::DestroyInstance>(next_destroy) };

        // SAFETY: The arguments are the ones this hook received.
        unsafe { next_destroy(instance, allocator) };
    }
}

/// Hook for `vkCreateDevice`.
///
/// # Safety
///
/// Must be called by the Vulkan loader as it calls a layer's `vkCreateDevice`.
unsafe extern "system" fn create_device(
    physical_device: vk::PhysicalDevice,
    create_info: *const vk::DeviceCreateInfo,
    allocator: *const vk::AllocationCallbacks,
    device: *mut vk::Device,
) -> vk::Result {
    // SAFETY: The loader passes a valid create info whose chain holds its link structures.
    let link = unsafe { link::take::<vk::LayerDeviceLink>(create_info.cast()) };
    let Some((next_get_instance_proc_addr, next_get_device_proc_addr)) =
        link.and_then(|link| link.get_instance_proc_addr.zip(link.get_device_proc_addr))
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };

    // SAFETY: Vulkan requires `physical_device` to be a valid handle.
    let instance_key = unsafe { DispatchKey::of(physical_device) };
    // An instance created before this layer was loaded is unknown here. Other layers resolve
    // `vkCreateDevice` with a null instance in that case, and so does this one.
    let instance = registry::lock()
        .instances
        .get(instance_key)
        .map_or(ptr::null_mut(), |entry| entry.handle);

    // SAFETY: `next_get_instance_proc_addr` is the next layer's `vkGetInstanceProcAddr`.
    let next_create =
        unsafe { next_get_instance_proc_addr(instance, command::CREATE_DEVICE.as_ptr()) };
    let Some(next_create) = next_create else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: The pointer was resolved under the name `vkCreateDevice`, so it has that command's
    // signature.
    let next_create = unsafe { mem::transmute::<vk::Function, vk::CreateDevice>(next_create) };

    // SAFETY: The arguments are the ones this hook received, with the chain moved on to the next
    // layer's link.
    let result = unsafe { next_create(physical_device, create_info, allocator, device) };
    if result != vk::Result::SUCCESS {
        return result;
    }

    // SAFETY: On success the next layer wrote a valid handle to `device`, which Vulkan requires
    // to be a valid pointer.
    let (handle, key) = unsafe { (*device, DispatchKey::of(*device)) };

    // SAFETY: `next_get_device_proc_addr` is the next layer's `vkGetDeviceProcAddr`, and `handle`
    // is the device it belongs to.
    let queue_present =
        unsafe { next_get_device_proc_addr(handle, command::QUEUE_PRESENT_KHR.as_ptr()) };
    // SAFETY: The pointer was resolved under the name `vkQueuePresentKHR`, so it has that
    // command's signature.
    let queue_present = queue_present
        .map(|function| unsafe { mem::transmute::<vk::Function, vk::QueuePresentKHR>(function) });

    registry::lock().devices.insert(
        key,
        DeviceEntry {
            get_device_proc_addr: next_get_device_proc_addr,
            queue_present,
            pacer: FramePacer::new(),
        },
    );

    result
}

/// Hook for `vkDestroyDevice`.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkDestroyDevice`.
unsafe extern "system" fn destroy_device(
    device: vk::Device,
    allocator: *const vk::AllocationCallbacks,
) {
    if device.is_null() {
        return;
    }

    // SAFETY: `device` is non-null and Vulkan requires it to be a valid handle.
    let key = unsafe { DispatchKey::of(device) };
    let Some(entry) = registry::lock().devices.remove(key) else {
        return;
    };

    report::print(&entry.pacer);

    // SAFETY: `entry` holds the next layer's `vkGetDeviceProcAddr` for this device.
    let next_destroy =
        unsafe { (entry.get_device_proc_addr)(device, command::DESTROY_DEVICE.as_ptr()) };
    if let Some(next_destroy) = next_destroy {
        // SAFETY: The pointer was resolved under the name `vkDestroyDevice`, so it has that
        // command's signature.
        let next_destroy =
            unsafe { mem::transmute::<vk::Function, vk::DestroyDevice>(next_destroy) };

        // SAFETY: The arguments are the ones this hook received.
        unsafe { next_destroy(device, allocator) };
    }
}

/// Hook for `vkQueuePresentKHR`: the presentation path.
///
/// This runs once per frame on the game's presentation thread. It reads the clock, takes an
/// uncontended lock, updates one histogram bucket and forwards the call.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkQueuePresentKHR`.
unsafe extern "system" fn queue_present(
    queue: vk::Queue,
    present_info: *const vk::PresentInfoKHR,
) -> vk::Result {
    let now = Instant::now();

    // SAFETY: Vulkan requires `queue` to be a valid handle.
    let key = unsafe { DispatchKey::of(queue) };
    let next_present = registry::lock().devices.get_mut(key).and_then(|entry| {
        entry.pacer.record_present(now);
        entry.queue_present
    });

    match next_present {
        // SAFETY: `next_present` is the next layer's `vkQueuePresentKHR` for the device that
        // owns `queue`, called with the arguments this hook received.
        Some(next_present) => unsafe { next_present(queue, present_info) },
        // Unreachable through a correct loader: the hook is only handed out for devices that
        // the registry knows and that can present.
        None => vk::Result::ERROR_UNKNOWN,
    }
}
