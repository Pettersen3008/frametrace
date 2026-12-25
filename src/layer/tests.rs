// SPDX-License-Identifier: MIT

//! Drives the layer the way the Vulkan loader does, against a fake next layer.
//!
//! No Vulkan driver is involved, so these tests run on any machine. Each test runs on its own
//! thread and the fake counts calls in thread-local storage, which keeps tests independent even
//! though the registry is process-wide.

#![expect(clippy::unwrap_used, reason = "a failed test may panic")]

use core::{
    cell::Cell,
    ffi::c_void, //
};
use std::hint::black_box;

use super::*;

thread_local! {
    /// How many `vkQueuePresentKHR` calls reached the fake next layer.
    static FORWARDED_PRESENTS: Cell<u64> = const { Cell::new(0) };
    /// How many `vkDestroyDevice` calls reached the fake next layer.
    static FORWARDED_DEVICE_DESTROYS: Cell<u64> = const { Cell::new(0) };
    /// How many calls reached a command that only the fake next layer has.
    static UNHOOKED_CALLS: Cell<u64> = const { Cell::new(0) };
    /// Whether devices of the fake next layer have `vkQueuePresentKHR`.
    static CAN_PRESENT: Cell<bool> = const { Cell::new(true) };
}

/// A command only the fake next layer has, at instance level.
const ENUMERATE_PHYSICAL_DEVICES: &CStr = c"vkEnumeratePhysicalDevices";
/// A command only the fake next layer has, at device level.
const ACQUIRE_NEXT_IMAGE_KHR: &CStr = c"vkAcquireNextImageKHR";

/// `VK_STRUCTURE_TYPE_APPLICATION_INFO`, standing in for any structure that is not a link.
const UNRELATED_STRUCTURE: vk::StructureType = vk::StructureType(0);
/// `VK_LOADER_DATA_CALLBACK`: a loader structure with the link's type but another payload.
const LOADER_DATA_CALLBACK: vk::LayerFunction = vk::LayerFunction(1);

/// A dispatchable object as a driver lays it out: the dispatch word comes first.
#[repr(C)]
struct FakeObject {
    dispatch: usize,
}

impl FakeObject {
    /// Allocates an object with a dispatch word no other live object has: its own address.
    fn create<T>() -> *mut T {
        let object = Box::into_raw(Box::new(Self { dispatch: 0 }));
        // SAFETY: `object` was just allocated and is uniquely owned.
        unsafe { (*object).dispatch = object.addr() };
        object.cast()
    }

    /// Creates an object on the dispatch chain of `parent`, as a queue is on its device's.
    ///
    /// # Safety
    ///
    /// `parent` must come from [`FakeObject::create`] and be live.
    unsafe fn sharing_dispatch_of<T>(parent: *mut T) -> Self {
        // SAFETY: `parent` points to a live `FakeObject`.
        let dispatch = unsafe { (*parent.cast::<Self>()).dispatch };
        Self { dispatch }
    }

    /// Returns this object as a Vulkan handle.
    fn handle<T>(&mut self) -> *mut T {
        ptr::from_mut(self).cast()
    }

    /// Frees an object made by [`FakeObject::create`].
    ///
    /// # Safety
    ///
    /// `handle` must come from [`FakeObject::create`] and not be used afterwards.
    unsafe fn destroy<T>(handle: *mut T) {
        // SAFETY: `handle` owns a `Box<FakeObject>`.
        drop(unsafe { Box::from_raw(handle.cast::<Self>()) });
    }
}

unsafe extern "system" fn next_unhooked_command() {
    UNHOOKED_CALLS.set(UNHOOKED_CALLS.get() + 1);
}

unsafe extern "system" fn next_get_instance_proc_addr(
    _instance: vk::Instance,
    name: *const c_char,
) -> vk::VoidFunction {
    // SAFETY: The layer forwards the string it was given or one of its own constants.
    let name = unsafe { CStr::from_ptr(name) };

    // SAFETY: Each function is erased from the signature of the command it is returned for.
    unsafe {
        if name == command::CREATE_INSTANCE {
            Some(mem::transmute::<vk::CreateInstance, vk::Function>(
                next_create_instance,
            ))
        } else if name == command::DESTROY_INSTANCE {
            Some(mem::transmute::<vk::DestroyInstance, vk::Function>(
                next_destroy_instance,
            ))
        } else if name == command::CREATE_DEVICE {
            Some(mem::transmute::<vk::CreateDevice, vk::Function>(
                next_create_device,
            ))
        } else if name == ENUMERATE_PHYSICAL_DEVICES {
            Some(next_unhooked_command)
        } else {
            None
        }
    }
}

unsafe extern "system" fn next_get_device_proc_addr(
    _device: vk::Device,
    name: *const c_char,
) -> vk::VoidFunction {
    // SAFETY: The layer forwards the string it was given or one of its own constants.
    let name = unsafe { CStr::from_ptr(name) };

    // SAFETY: Each function is erased from the signature of the command it is returned for.
    unsafe {
        if name == command::GET_DEVICE_PROC_ADDR {
            Some(mem::transmute::<vk::GetDeviceProcAddr, vk::Function>(
                next_get_device_proc_addr,
            ))
        } else if name == command::DESTROY_DEVICE {
            Some(mem::transmute::<vk::DestroyDevice, vk::Function>(
                next_destroy_device,
            ))
        } else if name == command::QUEUE_PRESENT_KHR && CAN_PRESENT.get() {
            Some(mem::transmute::<vk::QueuePresentKHR, vk::Function>(
                next_queue_present,
            ))
        } else if name == ACQUIRE_NEXT_IMAGE_KHR {
            Some(next_unhooked_command)
        } else {
            None
        }
    }
}

unsafe extern "system" fn next_create_instance(
    _create_info: *const vk::InstanceCreateInfo,
    _allocator: *const vk::AllocationCallbacks,
    instance: *mut vk::Instance,
) -> vk::Result {
    // SAFETY: The test passes a valid pointer through the layer.
    unsafe { *instance = FakeObject::create() };
    vk::Result::SUCCESS
}

unsafe extern "system" fn next_destroy_instance(
    instance: vk::Instance,
    _allocator: *const vk::AllocationCallbacks,
) {
    // SAFETY: `instance` was made by `next_create_instance` and is destroyed once.
    unsafe { FakeObject::destroy(instance) };
}

unsafe extern "system" fn next_create_device(
    _physical_device: vk::PhysicalDevice,
    _create_info: *const vk::DeviceCreateInfo,
    _allocator: *const vk::AllocationCallbacks,
    device: *mut vk::Device,
) -> vk::Result {
    // SAFETY: The test passes a valid pointer through the layer.
    unsafe { *device = FakeObject::create() };
    vk::Result::SUCCESS
}

unsafe extern "system" fn next_destroy_device(
    device: vk::Device,
    _allocator: *const vk::AllocationCallbacks,
) {
    FORWARDED_DEVICE_DESTROYS.set(FORWARDED_DEVICE_DESTROYS.get() + 1);
    // SAFETY: `device` was made by `next_create_device` and is destroyed once.
    unsafe { FakeObject::destroy(device) };
}

unsafe extern "system" fn next_queue_present(
    _queue: vk::Queue,
    _present_info: *const vk::PresentInfoKHR,
) -> vk::Result {
    FORWARDED_PRESENTS.set(FORWARDED_PRESENTS.get() + 1);
    vk::Result::SUCCESS
}

/// Returns a `pNext` chain as the loader builds it: the link is neither the first structure nor
/// the first one of its type. `link_info` and `data_callback` must outlive the returned head.
fn chain_with_link<L>(
    link_info: &mut vk::LayerCreateInfo<L>,
    data_callback: &mut vk::LayerCreateInfo<L>,
) -> vk::BaseInStructure {
    data_callback.next = ptr::from_mut(link_info).cast_const().cast();

    vk::BaseInStructure {
        s_type: UNRELATED_STRUCTURE,
        next: ptr::from_mut(data_callback).cast_const().cast(),
    }
}

/// An instance and a device created through the layer, the way the loader creates them.
struct Session {
    instance: vk::Instance,
    device: vk::Device,
    get_instance_proc_addr: vk::GetInstanceProcAddr,
    get_device_proc_addr: vk::GetDeviceProcAddr,
}

impl Session {
    fn start() -> Self {
        let mut interface = vk::NegotiateLayerInterface {
            s_type: vk::NegotiateLayerStructType::INTERFACE_STRUCT,
            next: ptr::null_mut(),
            loader_layer_interface_version: INTERFACE_VERSION,
            get_instance_proc_addr: None,
            get_device_proc_addr: None,
            get_physical_device_proc_addr: None,
        };
        // SAFETY: `interface` is a valid, exclusively borrowed negotiation structure.
        let negotiated = unsafe { negotiate(&raw mut interface) };
        assert_eq!(negotiated, vk::Result::SUCCESS);

        let get_instance_proc_addr = interface.get_instance_proc_addr.unwrap();
        let get_device_proc_addr = interface.get_device_proc_addr.unwrap();

        let instance = Self::create_instance(get_instance_proc_addr);
        let device = Self::create_device(get_instance_proc_addr, instance);

        Self {
            instance,
            device,
            get_instance_proc_addr,
            get_device_proc_addr,
        }
    }

    fn create_instance(get_instance_proc_addr: vk::GetInstanceProcAddr) -> vk::Instance {
        let mut link = vk::LayerInstanceLink {
            next: ptr::null_mut(),
            get_instance_proc_addr: Some(next_get_instance_proc_addr),
            get_physical_device_proc_addr: None,
        };
        let mut link_info = vk::LayerCreateInfo::<vk::LayerInstanceLink> {
            s_type: vk::StructureType::LOADER_INSTANCE_CREATE_INFO,
            next: ptr::null(),
            function: vk::LayerFunction::LINK_INFO,
            layer_info: &raw mut link,
        };
        let mut data_callback = vk::LayerCreateInfo::<vk::LayerInstanceLink> {
            s_type: vk::StructureType::LOADER_INSTANCE_CREATE_INFO,
            next: ptr::null(),
            function: LOADER_DATA_CALLBACK,
            layer_info: ptr::null_mut(),
        };
        let mut create_info = chain_with_link(&mut link_info, &mut data_callback);
        let mut instance = ptr::null_mut();

        // SAFETY: A global command is resolved with a null instance.
        let create =
            unsafe { get_instance_proc_addr(ptr::null_mut(), command::CREATE_INSTANCE.as_ptr()) };
        // SAFETY: The pointer was resolved under the name `vkCreateInstance`.
        let create = unsafe { mem::transmute::<vk::Function, vk::CreateInstance>(create.unwrap()) };
        // SAFETY: The chain is valid and holds a link, and `instance` is a valid out pointer.
        let result = unsafe {
            create(
                (&raw mut create_info).cast_const().cast(),
                ptr::null(),
                &raw mut instance,
            )
        };

        assert_eq!(result, vk::Result::SUCCESS);
        assert!(link_info.layer_info.is_null(), "the link must be consumed");
        instance
    }

    fn create_device(
        get_instance_proc_addr: vk::GetInstanceProcAddr,
        instance: vk::Instance,
    ) -> vk::Device {
        let mut link = vk::LayerDeviceLink {
            next: ptr::null_mut(),
            get_instance_proc_addr: Some(next_get_instance_proc_addr),
            get_device_proc_addr: Some(next_get_device_proc_addr),
        };
        let mut link_info = vk::LayerCreateInfo::<vk::LayerDeviceLink> {
            s_type: vk::StructureType::LOADER_DEVICE_CREATE_INFO,
            next: ptr::null(),
            function: vk::LayerFunction::LINK_INFO,
            layer_info: &raw mut link,
        };
        let mut data_callback = vk::LayerCreateInfo::<vk::LayerDeviceLink> {
            s_type: vk::StructureType::LOADER_DEVICE_CREATE_INFO,
            next: ptr::null(),
            function: LOADER_DATA_CALLBACK,
            layer_info: ptr::null_mut(),
        };
        let mut create_info = chain_with_link(&mut link_info, &mut data_callback);
        // SAFETY: `instance` is a live fake object.
        let mut physical_device = unsafe { FakeObject::sharing_dispatch_of(instance) };
        let mut device = ptr::null_mut();

        // SAFETY: `instance` is a live handle created through the layer.
        let create = unsafe { get_instance_proc_addr(instance, command::CREATE_DEVICE.as_ptr()) };
        // SAFETY: The pointer was resolved under the name `vkCreateDevice`.
        let create = unsafe { mem::transmute::<vk::Function, vk::CreateDevice>(create.unwrap()) };
        // SAFETY: The chain is valid and holds a link, and `device` is a valid out pointer.
        let result = unsafe {
            create(
                physical_device.handle(),
                (&raw mut create_info).cast_const().cast(),
                ptr::null(),
                &raw mut device,
            )
        };

        assert_eq!(result, vk::Result::SUCCESS);
        device
    }

    /// Resolves a device-level command through the layer.
    fn device_command(&self, name: &CStr) -> vk::VoidFunction {
        // SAFETY: `self.device` is a live handle created through the layer.
        unsafe { (self.get_device_proc_addr)(self.device, name.as_ptr()) }
    }

    /// Resolves `vkQueuePresentKHR` through the layer.
    fn queue_present(&self) -> vk::QueuePresentKHR {
        let present = self.device_command(command::QUEUE_PRESENT_KHR).unwrap();
        // SAFETY: The pointer was resolved under the name `vkQueuePresentKHR`.
        unsafe { mem::transmute::<vk::Function, vk::QueuePresentKHR>(present) }
    }

    /// Returns a queue of the session's device.
    fn queue(&self) -> FakeObject {
        // SAFETY: `self.device` is a live fake object.
        unsafe { FakeObject::sharing_dispatch_of(self.device) }
    }

    /// Returns how many frame intervals the layer has measured on the session's device.
    fn measured_intervals(&self) -> Option<u64> {
        // SAFETY: `self.device` is a live handle.
        let key = unsafe { DispatchKey::of(self.device) };
        let registry = registry::lock();
        let entry = registry.devices.get(key)?;
        Some(entry.pacer.intervals().count())
    }

    /// Destroys the device and the instance through the layer.
    fn end(self) {
        let destroy = self.device_command(command::DESTROY_DEVICE).unwrap();
        // SAFETY: The pointer was resolved under the name `vkDestroyDevice`.
        let destroy = unsafe { mem::transmute::<vk::Function, vk::DestroyDevice>(destroy) };
        // SAFETY: `self.device` is live and not used again.
        unsafe { destroy(self.device, ptr::null()) };

        // SAFETY: `self.instance` is a live handle created through the layer.
        let destroy = unsafe {
            (self.get_instance_proc_addr)(self.instance, command::DESTROY_INSTANCE.as_ptr())
        };
        // SAFETY: The pointer was resolved under the name `vkDestroyInstance`.
        let destroy =
            unsafe { mem::transmute::<vk::Function, vk::DestroyInstance>(destroy.unwrap()) };
        // SAFETY: `self.instance` is live and not used again.
        unsafe { destroy(self.instance, ptr::null()) };
    }
}

#[test]
fn given_a_newer_loader_when_negotiating_then_the_layers_version_is_agreed() {
    const NEWER_LOADER_VERSION: u32 = INTERFACE_VERSION + 3;
    let mut interface = vk::NegotiateLayerInterface {
        s_type: vk::NegotiateLayerStructType::INTERFACE_STRUCT,
        next: ptr::null_mut(),
        loader_layer_interface_version: NEWER_LOADER_VERSION,
        get_instance_proc_addr: None,
        get_device_proc_addr: None,
        get_physical_device_proc_addr: None,
    };

    // SAFETY: `interface` is a valid, exclusively borrowed negotiation structure.
    let result = unsafe { negotiate(&raw mut interface) };

    assert_eq!(result, vk::Result::SUCCESS);
    assert_eq!(interface.loader_layer_interface_version, INTERFACE_VERSION);
    assert!(interface.get_instance_proc_addr.is_some());
    assert!(interface.get_device_proc_addr.is_some());
}

#[test]
fn given_a_device_when_presenting_then_each_call_is_forwarded_and_each_interval_measured() {
    const PRESENTS: u64 = 3;
    let session = Session::start();
    let present = session.queue_present();
    let mut queue = session.queue();

    for _ in 0..PRESENTS {
        // SAFETY: `queue` shares the dispatch chain of the session's device.
        let result = unsafe { present(queue.handle(), ptr::null()) };
        assert_eq!(result, vk::Result::SUCCESS);
    }

    assert_eq!(FORWARDED_PRESENTS.get(), PRESENTS);
    assert_eq!(session.measured_intervals(), Some(PRESENTS - 1));
    session.end();
}

#[test]
fn given_a_command_the_layer_does_not_hook_when_resolved_then_the_next_layer_answers() {
    let session = Session::start();

    // SAFETY: `session.instance` is a live handle created through the layer.
    let instance_command = unsafe {
        (session.get_instance_proc_addr)(session.instance, ENUMERATE_PHYSICAL_DEVICES.as_ptr())
    };
    let device_command = session.device_command(ACQUIRE_NEXT_IMAGE_KHR);

    // Function pointers have no stable address to compare, so the answer is checked by calling
    // it. Both commands take no arguments in the fake.
    for function in [instance_command, device_command] {
        // SAFETY: The fake next layer returned `next_unhooked_command` for both names.
        unsafe { function.unwrap()() };
    }

    assert_eq!(UNHOOKED_CALLS.get(), 2);
    session.end();
}

#[test]
fn given_a_device_that_cannot_present_when_resolving_present_then_it_stays_absent() {
    CAN_PRESENT.set(false);
    let session = Session::start();

    assert!(session.device_command(command::QUEUE_PRESENT_KHR).is_none());
    session.end();
}

#[test]
fn given_a_device_when_destroyed_then_the_call_is_forwarded_and_the_state_dropped() {
    let session = Session::start();
    // SAFETY: `session.device` is a live handle.
    let key = unsafe { DispatchKey::of(session.device) };

    session.end();

    assert_eq!(FORWARDED_DEVICE_DESTROYS.get(), 1);
    assert!(registry::lock().devices.get(key).is_none());
}

/// Measures what the hook adds to one `vkQueuePresentKHR` call.
///
/// Run it with `cargo test --release -- --ignored --nocapture present_hook_overhead`.
#[test]
#[ignore = "a benchmark, not a check"]
fn present_hook_overhead() {
    const CALLS: u32 = 10_000_000;
    let session = Session::start();
    let hooked = session.queue_present();
    let mut queue = session.queue();
    let queue: vk::Queue = queue.handle();
    let present_info: *const c_void = ptr::null();

    let time = |present: vk::QueuePresentKHR| {
        let start = Instant::now();
        for _ in 0..CALLS {
            // SAFETY: `queue` shares the dispatch chain of the session's device.
            black_box(unsafe { black_box(present)(black_box(queue), present_info.cast()) });
        }
        start.elapsed() / CALLS
    };

    let direct = time(next_queue_present);
    let through_layer = time(hooked);

    println!(
        "vkQueuePresentKHR: {direct:?} direct, {through_layer:?} through the layer, \
         {:?} added per call",
        through_layer.saturating_sub(direct)
    );
    session.end();
}
