// SPDX-License-Identifier: MIT

//! The subset of the Vulkan ABI that the layer touches.
//!
//! The definitions mirror `vulkan_core.h` and `vk_layer.h`. Structures that the layer only
//! forwards to the next layer are opaque, so a layout mistake in them is impossible.

use core::ffi::{
    c_char,
    c_void, //
};

/// `VkResult`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Result(pub(crate) i32);

impl Result {
    /// `VK_SUCCESS`.
    pub(crate) const SUCCESS: Self = Self(0);
    /// `VK_ERROR_INITIALIZATION_FAILED`.
    pub(crate) const ERROR_INITIALIZATION_FAILED: Self = Self(-3);
    /// `VK_ERROR_UNKNOWN`.
    pub(crate) const ERROR_UNKNOWN: Self = Self(-13);
}

/// `VkStructureType`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StructureType(pub(crate) i32);

impl StructureType {
    /// `VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO`.
    pub(crate) const LOADER_INSTANCE_CREATE_INFO: Self = Self(47);
    /// `VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO`.
    pub(crate) const LOADER_DEVICE_CREATE_INFO: Self = Self(48);
}

/// A type that a dispatchable Vulkan handle points to.
///
/// # Safety
///
/// Every live object of an implementing type must start with a pointer-sized dispatch word, as
/// the loader requires of all dispatchable objects.
pub(crate) unsafe trait Dispatchable {}

/// The object behind a `VkInstance`.
#[repr(C)]
pub(crate) struct InstanceT {
    _opaque: [u8; 0],
}

/// The object behind a `VkPhysicalDevice`.
#[repr(C)]
pub(crate) struct PhysicalDeviceT {
    _opaque: [u8; 0],
}

/// The object behind a `VkDevice`.
#[repr(C)]
pub(crate) struct DeviceT {
    _opaque: [u8; 0],
}

/// The object behind a `VkQueue`.
#[repr(C)]
pub(crate) struct QueueT {
    _opaque: [u8; 0],
}

// SAFETY: The Vulkan loader places a dispatch pointer at the start of every instance.
unsafe impl Dispatchable for InstanceT {}
// SAFETY: As above, for physical devices.
unsafe impl Dispatchable for PhysicalDeviceT {}
// SAFETY: As above, for devices.
unsafe impl Dispatchable for DeviceT {}
// SAFETY: As above, for queues.
unsafe impl Dispatchable for QueueT {}

/// `VkInstance`.
pub(crate) type Instance = *mut InstanceT;
/// `VkPhysicalDevice`.
pub(crate) type PhysicalDevice = *mut PhysicalDeviceT;
/// `VkDevice`.
pub(crate) type Device = *mut DeviceT;
/// `VkQueue`.
pub(crate) type Queue = *mut QueueT;

/// `VkAllocationCallbacks`, only ever forwarded.
#[repr(C)]
pub(crate) struct AllocationCallbacks {
    _opaque: [u8; 0],
}

/// `VkInstanceCreateInfo`, only ever forwarded. Starts with a [`BaseInStructure`] header.
#[repr(C)]
pub(crate) struct InstanceCreateInfo {
    _opaque: [u8; 0],
}

/// `VkDeviceCreateInfo`, only ever forwarded. Starts with a [`BaseInStructure`] header.
#[repr(C)]
pub(crate) struct DeviceCreateInfo {
    _opaque: [u8; 0],
}

/// `VkPresentInfoKHR`, only ever forwarded.
#[repr(C)]
pub(crate) struct PresentInfoKHR {
    _opaque: [u8; 0],
}

/// `VkBaseInStructure`: the header shared by every structure in a `pNext` chain.
#[repr(C)]
pub(crate) struct BaseInStructure {
    /// `sType`.
    pub(crate) s_type: StructureType,
    /// `pNext`.
    pub(crate) next: *const BaseInStructure,
}

/// A Vulkan command whose signature has been erased.
pub(crate) type Function = unsafe extern "system" fn();

/// `PFN_vkVoidFunction`: what the `Get*ProcAddr` commands return.
pub(crate) type VoidFunction = Option<Function>;

/// `PFN_vkGetInstanceProcAddr`.
pub(crate) type GetInstanceProcAddr =
    unsafe extern "system" fn(instance: Instance, name: *const c_char) -> VoidFunction;

/// `PFN_vkGetDeviceProcAddr`.
pub(crate) type GetDeviceProcAddr =
    unsafe extern "system" fn(device: Device, name: *const c_char) -> VoidFunction;

/// `PFN_vkCreateInstance`.
pub(crate) type CreateInstance = unsafe extern "system" fn(
    create_info: *const InstanceCreateInfo,
    allocator: *const AllocationCallbacks,
    instance: *mut Instance,
) -> Result;

/// `PFN_vkDestroyInstance`.
pub(crate) type DestroyInstance =
    unsafe extern "system" fn(instance: Instance, allocator: *const AllocationCallbacks);

/// `PFN_vkCreateDevice`.
pub(crate) type CreateDevice = unsafe extern "system" fn(
    physical_device: PhysicalDevice,
    create_info: *const DeviceCreateInfo,
    allocator: *const AllocationCallbacks,
    device: *mut Device,
) -> Result;

/// `PFN_vkDestroyDevice`.
pub(crate) type DestroyDevice =
    unsafe extern "system" fn(device: Device, allocator: *const AllocationCallbacks);

/// `PFN_vkQueuePresentKHR`.
pub(crate) type QueuePresentKHR =
    unsafe extern "system" fn(queue: Queue, present_info: *const PresentInfoKHR) -> Result;

/// Names of the commands the layer hooks or looks up in the next layer.
pub(crate) mod command {
    use core::ffi::CStr;

    /// `vkGetInstanceProcAddr`.
    pub(crate) const GET_INSTANCE_PROC_ADDR: &CStr = c"vkGetInstanceProcAddr";
    /// `vkGetDeviceProcAddr`.
    pub(crate) const GET_DEVICE_PROC_ADDR: &CStr = c"vkGetDeviceProcAddr";
    /// `vkCreateInstance`.
    pub(crate) const CREATE_INSTANCE: &CStr = c"vkCreateInstance";
    /// `vkDestroyInstance`.
    pub(crate) const DESTROY_INSTANCE: &CStr = c"vkDestroyInstance";
    /// `vkCreateDevice`.
    pub(crate) const CREATE_DEVICE: &CStr = c"vkCreateDevice";
    /// `vkDestroyDevice`.
    pub(crate) const DESTROY_DEVICE: &CStr = c"vkDestroyDevice";
    /// `vkQueuePresentKHR`.
    pub(crate) const QUEUE_PRESENT_KHR: &CStr = c"vkQueuePresentKHR";
}

/// `VkLayerFunction`: what a loader create-info structure carries.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LayerFunction(pub(crate) i32);

impl LayerFunction {
    /// `VK_LAYER_LINK_INFO`: the structure links to the next layer.
    pub(crate) const LINK_INFO: Self = Self(0);
}

/// `VkLayerInstanceLink`: the next layer's instance-level entry points.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LayerInstanceLink {
    /// `pNext`: the link for the layer after the next one.
    pub(crate) next: *mut LayerInstanceLink,
    /// `pfnNextGetInstanceProcAddr`.
    pub(crate) get_instance_proc_addr: Option<GetInstanceProcAddr>,
    /// `pfnNextGetPhysicalDeviceProcAddr`, which the layer never calls.
    pub(crate) get_physical_device_proc_addr: VoidFunction,
}

/// `VkLayerDeviceLink`: the next layer's device-level entry points.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LayerDeviceLink {
    /// `pNext`: the link for the layer after the next one.
    pub(crate) next: *mut LayerDeviceLink,
    /// `pfnNextGetInstanceProcAddr`.
    pub(crate) get_instance_proc_addr: Option<GetInstanceProcAddr>,
    /// `pfnNextGetDeviceProcAddr`.
    pub(crate) get_device_proc_addr: Option<GetDeviceProcAddr>,
}

/// `VkLayerInstanceCreateInfo` and `VkLayerDeviceCreateInfo`, which differ only in the link type.
///
/// The loader adds one of these to the `pNext` chain of the create info for each layer.
#[repr(C)]
pub(crate) struct LayerCreateInfo<Link> {
    /// `sType`.
    pub(crate) s_type: StructureType,
    /// `pNext`.
    pub(crate) next: *const BaseInStructure,
    /// `function`: selects the meaning of the union that follows.
    pub(crate) function: LayerFunction,
    /// `u.pLayerInfo`: the first member of the C union, valid when `function` is
    /// [`LayerFunction::LINK_INFO`]. The layer only reads structures the loader allocated, so the
    /// other, same-sized or larger, union members need no definition here.
    pub(crate) layer_info: *mut Link,
}

/// `VkNegotiateLayerStructType`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NegotiateLayerStructType(pub(crate) i32);

impl NegotiateLayerStructType {
    /// `LAYER_NEGOTIATE_INTERFACE_STRUCT`.
    pub(crate) const INTERFACE_STRUCT: Self = Self(1);
}

/// `VkNegotiateLayerInterface`: how the loader and the layer agree on an interface version.
#[repr(C)]
pub struct NegotiateLayerInterface {
    /// `sType`.
    pub(crate) s_type: NegotiateLayerStructType,
    /// `pNext`.
    pub(crate) next: *mut c_void,
    /// `loaderLayerInterfaceVersion`: the loader's version on entry, the agreed one on return.
    pub(crate) loader_layer_interface_version: u32,
    /// `pfnGetInstanceProcAddr`.
    pub(crate) get_instance_proc_addr: Option<GetInstanceProcAddr>,
    /// `pfnGetDeviceProcAddr`.
    pub(crate) get_device_proc_addr: Option<GetDeviceProcAddr>,
    /// `pfnGetPhysicalDeviceProcAddr`.
    pub(crate) get_physical_device_proc_addr: VoidFunction,
}
