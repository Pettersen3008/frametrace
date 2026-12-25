// SPDX-License-Identifier: MIT

//! The Vulkan layer: the loader interface and the hooked commands.
//!
//! The loader calls [`negotiate`] once, then resolves every Vulkan command through
//! [`get_instance_proc_addr`] and [`get_device_proc_addr`]. Those return a hook for the few
//! commands listed in [`INSTANCE_HOOKS`] and [`DEVICE_HOOKS`], and the next layer's function for
//! everything else, so un-hooked commands never pass through this library at all.
//!
//! This file holds the hooks for the lifetime of instances and devices. The hooks that run while
//! a device presents are in `present`.

pub(crate) mod abi;
mod link;
mod present;
mod registry;
#[cfg(test)]
mod tests;

use core::{
    ffi::{
        CStr,
        c_char,
        c_void, //
    },
    mem,
    ptr, //
};
use std::sync::Arc;

use ash::vk;

use crate::{
    background::Background,
    config::Source,
    overlay::{
        Gpu,
        Overlay, //
    },
    report,
    telemetry::GpuId,
};
use abi::{
    Function,
    LayerDeviceLink,
    LayerInstanceLink,
    NegotiateLayerInterface,
    NegotiateLayerStructType,
    SetDeviceLoaderData,
    command, //
};
use registry::{
    DeviceState,
    DispatchKey,
    InstanceEntry,
    NextDevice, //
};

/// The loader-layer interface version this layer implements.
///
/// Version 2 is the first with `vkNegotiateLoaderLayerInterfaceVersion`, and the layer needs
/// nothing newer.
const INTERFACE_VERSION: u32 = 2;

/// Setting this environment variable to anything but [`PROFILE_OFF`] makes the layer time its
/// own work in every present and print the result with the summary.
const PROFILE_VARIABLE: &str = "FRAMETRACE_PROFILE";
/// The value of [`PROFILE_VARIABLE`] that leaves profiling off.
const PROFILE_OFF: &str = "0";

/// The most characters of an engine name the HUD shows.
const ENGINE_NAME_LIMIT: usize = 16;

/// A command the layer intercepts.
struct Hook {
    name: &'static CStr,
    function: Function,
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
                function: mem::transmute::<vk::PFN_vkGetInstanceProcAddr, Function>(
                    get_instance_proc_addr,
                ),
            },
            Hook {
                name: command::CREATE_INSTANCE,
                function: mem::transmute::<vk::PFN_vkCreateInstance, Function>(create_instance),
            },
            Hook {
                name: command::DESTROY_INSTANCE,
                function: mem::transmute::<vk::PFN_vkDestroyInstance, Function>(destroy_instance),
            },
            Hook {
                name: command::CREATE_DEVICE,
                function: mem::transmute::<vk::PFN_vkCreateDevice, Function>(create_device),
            },
        ]
    }
};

/// Hooks for commands that are dispatched on a device or a queue.
static DEVICE_HOOKS: [Hook; 7] = {
    // SAFETY: As for `INSTANCE_HOOKS`.
    unsafe {
        [
            Hook {
                name: command::GET_DEVICE_PROC_ADDR,
                function: mem::transmute::<vk::PFN_vkGetDeviceProcAddr, Function>(
                    get_device_proc_addr,
                ),
            },
            Hook {
                name: command::DESTROY_DEVICE,
                function: mem::transmute::<vk::PFN_vkDestroyDevice, Function>(destroy_device),
            },
            Hook {
                name: command::GET_DEVICE_QUEUE,
                function: mem::transmute::<vk::PFN_vkGetDeviceQueue, Function>(
                    present::get_device_queue,
                ),
            },
            Hook {
                name: command::GET_DEVICE_QUEUE2,
                function: mem::transmute::<vk::PFN_vkGetDeviceQueue2, Function>(
                    present::get_device_queue2,
                ),
            },
            Hook {
                name: command::CREATE_SWAPCHAIN_KHR,
                function: mem::transmute::<vk::PFN_vkCreateSwapchainKHR, Function>(
                    present::create_swapchain,
                ),
            },
            Hook {
                name: command::DESTROY_SWAPCHAIN_KHR,
                function: mem::transmute::<vk::PFN_vkDestroySwapchainKHR, Function>(
                    present::destroy_swapchain,
                ),
            },
            Hook {
                name: command::QUEUE_PRESENT_KHR,
                function: mem::transmute::<vk::PFN_vkQueuePresentKHR, Function>(
                    present::queue_present,
                ),
            },
        ]
    }
};

/// Returns the hook for the command called `name`, if `hooks` has one.
fn find_hook(hooks: &[Hook], name: &CStr) -> vk::PFN_vkVoidFunction {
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
pub(crate) unsafe fn negotiate(interface: *mut NegotiateLayerInterface) -> vk::Result {
    // SAFETY: The caller guarantees that a non-null `interface` is valid for reads and writes,
    // and the loader does not touch it during the call.
    let Some(interface) = (unsafe { interface.as_mut() }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };

    if interface.s_type != NegotiateLayerStructType::INTERFACE_STRUCT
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
) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    // SAFETY: Vulkan requires a non-null `pName` to be a null-terminated string.
    let command = unsafe { CStr::from_ptr(name) };

    // Device-level hooks are returned here too: the loader builds its device dispatch table
    // from this function.
    let hook = find_hook(&INSTANCE_HOOKS, command).or_else(|| find_hook(&DEVICE_HOOKS, command));
    if hook.is_some() || instance == vk::Instance::null() {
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
) -> vk::PFN_vkVoidFunction {
    if device == vk::Device::null() || name.is_null() {
        return None;
    }
    // SAFETY: Vulkan requires a non-null `pName` to be a null-terminated string.
    let command = unsafe { CStr::from_ptr(name) };

    // SAFETY: `device` is non-null and Vulkan requires it to be a valid handle.
    let next = unsafe { registry::device_of(device) }?
        .next
        .get_device_proc_addr;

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
    create_info: *const vk::InstanceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    instance: *mut vk::Instance,
) -> vk::Result {
    // SAFETY: The loader passes a valid create info whose chain holds its link structures.
    let link = unsafe { link::take::<LayerInstanceLink>(create_info.cast()) };
    let Some(next_get_instance_proc_addr) = link.and_then(|link| link.get_instance_proc_addr)
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };

    // SAFETY: `vkCreateInstance` is a global command, which is resolved with a null instance.
    let next_create = unsafe {
        next_get_instance_proc_addr(vk::Instance::null(), command::CREATE_INSTANCE.as_ptr())
    };
    let Some(next_create) = next_create else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: The pointer was resolved under the name `vkCreateInstance`, so it has that
    // command's signature.
    let next_create = unsafe { mem::transmute::<Function, vk::PFN_vkCreateInstance>(next_create) };

    // SAFETY: The arguments are the ones this hook received, with the chain moved on to the next
    // layer's link.
    let result = unsafe { next_create(create_info, allocator, instance) };
    if result != vk::Result::SUCCESS {
        return result;
    }

    // SAFETY: On success the next layer wrote a valid handle to `instance`, which Vulkan
    // requires to be a valid pointer. The create info is still the valid one from above.
    let (handle, key, engine) = unsafe {
        (
            *instance,
            DispatchKey::of(*instance),
            engine_name(create_info),
        )
    };
    registry::lock().instances.insert(
        key,
        InstanceEntry {
            handle,
            get_instance_proc_addr: next_get_instance_proc_addr,
            engine,
        },
    );

    result
}

/// Returns the engine the application reports, such as "DXVK 2.7", or an empty string.
///
/// # Safety
///
/// `create_info` must point to a valid `VkInstanceCreateInfo`.
unsafe fn engine_name(create_info: *const vk::InstanceCreateInfo<'_>) -> String {
    // SAFETY: The caller guarantees a valid create info. Its application info is null or valid,
    // and so is the engine name in it, which Vulkan requires to be a null-terminated string.
    let (name, version) = unsafe {
        let Some(application) = (*create_info).p_application_info.as_ref() else {
            return String::new();
        };
        if application.p_engine_name.is_null() {
            return String::new();
        }
        (
            CStr::from_ptr(application.p_engine_name),
            application.engine_version,
        )
    };

    let name: String = name
        .to_string_lossy()
        .chars()
        .take(ENGINE_NAME_LIMIT)
        .collect();
    let (major, minor) = (
        vk::api_version_major(version),
        vk::api_version_minor(version),
    );
    if name.is_empty() || (major == 0 && minor == 0) {
        name
    } else {
        format!("{name} {major}.{minor}")
    }
}

/// Hook for `vkDestroyInstance`.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkDestroyInstance`.
unsafe extern "system" fn destroy_instance(
    instance: vk::Instance,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    if instance == vk::Instance::null() {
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
            unsafe { mem::transmute::<Function, vk::PFN_vkDestroyInstance>(next_destroy) };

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
    create_info: *const vk::DeviceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    device: *mut vk::Device,
) -> vk::Result {
    // SAFETY: The loader passes a valid create info whose chain holds its structures.
    let (link, set_loader_data) = unsafe {
        (
            link::take::<LayerDeviceLink>(create_info.cast()),
            link::device_loader_data_callback(create_info.cast()),
        )
    };
    let Some((next_get_instance_proc_addr, next_get_device_proc_addr)) =
        link.and_then(|link| link.get_instance_proc_addr.zip(link.get_device_proc_addr))
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };

    // SAFETY: Vulkan requires `physical_device` to be a valid handle.
    let instance_key = unsafe { DispatchKey::of(physical_device) };
    // An instance created before this layer was loaded is unknown here. Other layers resolve
    // `vkCreateDevice` with a null instance in that case, and so does this one.
    let (instance, engine) = registry::lock()
        .instances
        .get(instance_key)
        .map(|entry| (entry.handle, entry.engine.clone()))
        .unwrap_or_default();

    // SAFETY: `next_get_instance_proc_addr` is the next layer's `vkGetInstanceProcAddr`.
    let next_create =
        unsafe { next_get_instance_proc_addr(instance, command::CREATE_DEVICE.as_ptr()) };
    let Some(next_create) = next_create else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: The pointer was resolved under the name `vkCreateDevice`, so it has that command's
    // signature.
    let next_create = unsafe { mem::transmute::<Function, vk::PFN_vkCreateDevice>(next_create) };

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
    let resolve = |name: &CStr| unsafe { next_get_device_proc_addr(handle, name.as_ptr()) };
    // SAFETY: Each pointer is resolved under the name of the command whose signature it is
    // given, and an absent command stays `None`.
    let next = unsafe {
        NextDevice {
            get_device_proc_addr: next_get_device_proc_addr,
            get_device_queue: mem::transmute::<
                vk::PFN_vkVoidFunction,
                Option<vk::PFN_vkGetDeviceQueue>,
            >(resolve(command::GET_DEVICE_QUEUE)),
            get_device_queue2: mem::transmute::<
                vk::PFN_vkVoidFunction,
                Option<vk::PFN_vkGetDeviceQueue2>,
            >(resolve(command::GET_DEVICE_QUEUE2)),
            create_swapchain: mem::transmute::<
                vk::PFN_vkVoidFunction,
                Option<vk::PFN_vkCreateSwapchainKHR>,
            >(resolve(command::CREATE_SWAPCHAIN_KHR)),
            destroy_swapchain: mem::transmute::<
                vk::PFN_vkVoidFunction,
                Option<vk::PFN_vkDestroySwapchainKHR>,
            >(resolve(command::DESTROY_SWAPCHAIN_KHR)),
            queue_present: mem::transmute::<
                vk::PFN_vkVoidFunction,
                Option<vk::PFN_vkQueuePresentKHR>,
            >(resolve(command::QUEUE_PRESENT_KHR)),
        }
    };

    // SAFETY: `instance` is null or the live instance that owns `physical_device`, the two
    // function pointers are the next layer's, and `handle` is the device just created.
    let gpu = unsafe {
        open_gpu(
            instance,
            next_get_instance_proc_addr,
            physical_device,
            handle,
            next_get_device_proc_addr,
            set_loader_data,
        )
    };
    let source = Source::current();
    let profile = profile_wanted();
    if profile {
        report::print_game_names(source.game_names());
    }
    let background = Background::start(source, gpu.as_ref().map(|(gpu, _)| gpu.id));
    // The overlay exists even while the settings turn the HUD off, so that turning it on in the
    // settings file takes effect in a running game.
    let overlay = gpu.map(|(gpu, graphics_families)| {
        Overlay::new(gpu, graphics_families, engine, background.latest())
    });

    registry::lock().devices.insert(
        key,
        Arc::new(DeviceState::new(next, overlay, background, profile)),
    );

    result
}

/// Returns whether the user asked the layer to time its own work.
fn profile_wanted() -> bool {
    std::env::var_os(PROFILE_VARIABLE).is_some_and(|value| value != PROFILE_OFF)
}

/// Gathers what the overlay needs from the instance and the new device: access to the device,
/// and a bit set of its queue families that support graphics.
///
/// Returns `None` if something is missing, in which case the layer measures without a HUD.
///
/// # Safety
///
/// `instance` must be null or the live instance that owns `physical_device`.
/// `get_instance_proc_addr` and `get_device_proc_addr` must be the next layer's, and `device` a
/// live device created on `physical_device`.
unsafe fn open_gpu(
    instance: vk::Instance,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    physical_device: vk::PhysicalDevice,
    device: vk::Device,
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    set_loader_data: Option<SetDeviceLoaderData>,
) -> Option<(Gpu, u64)> {
    let set_loader_data = set_loader_data?;
    if instance == vk::Instance::null() {
        return None;
    }

    // SAFETY: The caller guarantees the two functions and the handles they are called with.
    // Each pointer is resolved under the name of the command whose signature it is given.
    let (get_properties, get_memory_properties, get_queue_families, get_swapchain_images) = unsafe {
        let instance_command = |name: &CStr| get_instance_proc_addr(instance, name.as_ptr());
        (
            mem::transmute::<vk::PFN_vkVoidFunction, Option<vk::PFN_vkGetPhysicalDeviceProperties>>(
                instance_command(command::GET_PHYSICAL_DEVICE_PROPERTIES),
            )?,
            mem::transmute::<
                vk::PFN_vkVoidFunction,
                Option<vk::PFN_vkGetPhysicalDeviceMemoryProperties>,
            >(instance_command(
                command::GET_PHYSICAL_DEVICE_MEMORY_PROPERTIES,
            ))?,
            mem::transmute::<
                vk::PFN_vkVoidFunction,
                Option<vk::PFN_vkGetPhysicalDeviceQueueFamilyProperties>,
            >(instance_command(
                command::GET_PHYSICAL_DEVICE_QUEUE_FAMILY_PROPERTIES,
            ))?,
            mem::transmute::<vk::PFN_vkVoidFunction, Option<vk::PFN_vkGetSwapchainImagesKHR>>(
                get_device_proc_addr(device, command::GET_SWAPCHAIN_IMAGES_KHR.as_ptr()),
            )?,
        )
    };

    let mut properties = vk::PhysicalDeviceProperties::default();
    let mut memory = vk::PhysicalDeviceMemoryProperties::default();
    let mut family_count = 0;
    // SAFETY: `physical_device` is valid, and the out pointers are valid for writes. A null
    // array asks for the number of queue families only.
    unsafe {
        get_properties(physical_device, &raw mut properties);
        get_memory_properties(physical_device, &raw mut memory);
        get_queue_families(physical_device, &raw mut family_count, ptr::null_mut());
    }
    let mut families = vec![vk::QueueFamilyProperties::default(); family_count as usize];
    // SAFETY: `families` has room for `family_count` entries.
    unsafe {
        get_queue_families(
            physical_device,
            &raw mut family_count,
            families.as_mut_ptr(),
        );
    }
    let graphics_families = families
        .iter()
        .take(u64::BITS as usize)
        .enumerate()
        .filter(|(_, family)| family.queue_flags.contains(vk::QueueFlags::GRAPHICS))
        .fold(0, |bits, (index, _)| bits | (1 << index));

    // SAFETY: `get_device_proc_addr` is the next layer's and `device` is live. A command the
    // device lacks resolves to null, which `ash` replaces with a function that panics if called.
    // The overlay only calls core Vulkan 1.0 commands, which every device has.
    let device = unsafe {
        ash::Device::load_with(
            |name| {
                mem::transmute::<vk::PFN_vkVoidFunction, *const c_void>(get_device_proc_addr(
                    device,
                    name.as_ptr(),
                ))
            },
            device,
        )
    };

    Some((
        Gpu {
            device,
            get_swapchain_images,
            set_loader_data,
            memory,
            id: GpuId {
                vendor: properties.vendor_id,
                device: properties.device_id,
            },
        },
        graphics_families,
    ))
}

/// Hook for `vkDestroyDevice`.
///
/// # Safety
///
/// Must be called as Vulkan specifies for `vkDestroyDevice`.
unsafe extern "system" fn destroy_device(
    device: vk::Device,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    if device == vk::Device::null() {
        return;
    }

    // SAFETY: `device` is non-null and Vulkan requires it to be a valid handle.
    let key = unsafe { DispatchKey::of(device) };
    let Some(state) = registry::lock().devices.remove(key) else {
        return;
    };

    {
        let mut presenter = state.presenter();
        if let Some(overlay) = presenter.overlay.as_mut() {
            // SAFETY: The device is still live, and Vulkan requires that no other thread uses
            // a device while it is destroyed.
            unsafe { overlay.destroy() };
        }
        report::print(presenter.stats.session());
        if let Some(own_time) = presenter.own_time.as_deref() {
            report::print_own_time(own_time);
        }
    }
    // The thread has to be gone before the loader can unload this library.
    state.background.stop();

    // SAFETY: `state` holds the next layer's `vkGetDeviceProcAddr` for this device.
    let next_destroy =
        unsafe { (state.next.get_device_proc_addr)(device, command::DESTROY_DEVICE.as_ptr()) };
    if let Some(next_destroy) = next_destroy {
        // SAFETY: The pointer was resolved under the name `vkDestroyDevice`, so it has that
        // command's signature.
        let next_destroy =
            unsafe { mem::transmute::<Function, vk::PFN_vkDestroyDevice>(next_destroy) };

        // SAFETY: The arguments are the ones this hook received.
        unsafe { next_destroy(device, allocator) };
    }
}
