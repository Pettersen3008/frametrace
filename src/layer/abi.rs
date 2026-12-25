// SPDX-License-Identifier: MIT

//! The loader-layer interface: the part of the Vulkan ABI that `vk_layer.h` defines.
//!
//! `ash` covers the Vulkan API itself. It leaves out the structures that only the loader and
//! layers exchange, so they are declared here.

use core::ffi::{
    CStr,
    c_void, //
};

use ash::vk;

/// A Vulkan command whose signature has been erased, as the `Get*ProcAddr` commands return it.
pub(crate) type Function = unsafe extern "system" fn();

/// Names of the commands the layer hooks or looks up in the next layer.
pub(crate) mod command {
    use super::CStr;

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
    /// `vkGetDeviceQueue`.
    pub(crate) const GET_DEVICE_QUEUE: &CStr = c"vkGetDeviceQueue";
    /// `vkGetDeviceQueue2`.
    pub(crate) const GET_DEVICE_QUEUE2: &CStr = c"vkGetDeviceQueue2";
    /// `vkCreateSwapchainKHR`.
    pub(crate) const CREATE_SWAPCHAIN_KHR: &CStr = c"vkCreateSwapchainKHR";
    /// `vkDestroySwapchainKHR`.
    pub(crate) const DESTROY_SWAPCHAIN_KHR: &CStr = c"vkDestroySwapchainKHR";
    /// `vkGetSwapchainImagesKHR`.
    pub(crate) const GET_SWAPCHAIN_IMAGES_KHR: &CStr = c"vkGetSwapchainImagesKHR";
    /// `vkQueuePresentKHR`.
    pub(crate) const QUEUE_PRESENT_KHR: &CStr = c"vkQueuePresentKHR";
    /// `vkGetPhysicalDeviceProperties`.
    pub(crate) const GET_PHYSICAL_DEVICE_PROPERTIES: &CStr = c"vkGetPhysicalDeviceProperties";
    /// `vkGetPhysicalDeviceMemoryProperties`.
    pub(crate) const GET_PHYSICAL_DEVICE_MEMORY_PROPERTIES: &CStr =
        c"vkGetPhysicalDeviceMemoryProperties";
    /// `vkGetPhysicalDeviceQueueFamilyProperties`.
    pub(crate) const GET_PHYSICAL_DEVICE_QUEUE_FAMILY_PROPERTIES: &CStr =
        c"vkGetPhysicalDeviceQueueFamilyProperties";
}

/// The header every structure in a `pNext` chain starts with (`VkBaseInStructure`).
#[repr(C)]
pub(crate) struct ChainHeader {
    /// `sType`.
    pub(crate) s_type: vk::StructureType,
    /// `pNext`.
    pub(crate) next: *const ChainHeader,
}

/// `VkLayerFunction`: what a loader create-info structure carries.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LayerFunction(pub(crate) i32);

impl LayerFunction {
    /// `VK_LAYER_LINK_INFO`: the structure links to the next layer.
    pub(crate) const LINK_INFO: Self = Self(0);
    /// `VK_LOADER_DATA_CALLBACK`: the structure carries the loader's callback for readying
    /// dispatchable objects that a layer creates.
    pub(crate) const LOADER_DATA_CALLBACK: Self = Self(1);
}

/// `VkLayerInstanceLink`: the next layer's instance-level entry points.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LayerInstanceLink {
    /// `pNext`: the link for the layer after the next one.
    pub(crate) next: *mut LayerInstanceLink,
    /// `pfnNextGetInstanceProcAddr`.
    pub(crate) get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    /// `pfnNextGetPhysicalDeviceProcAddr`, which the layer never calls.
    pub(crate) get_physical_device_proc_addr: vk::PFN_vkVoidFunction,
}

/// `VkLayerDeviceLink`: the next layer's device-level entry points.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LayerDeviceLink {
    /// `pNext`: the link for the layer after the next one.
    pub(crate) next: *mut LayerDeviceLink,
    /// `pfnNextGetInstanceProcAddr`.
    pub(crate) get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    /// `pfnNextGetDeviceProcAddr`.
    pub(crate) get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
}

/// `PFN_vkSetDeviceLoaderData`: readies a dispatchable `object` that a layer created on `device`.
pub(crate) type SetDeviceLoaderData =
    unsafe extern "system" fn(device: vk::Device, object: *mut c_void) -> vk::Result;

/// `VkLayerInstanceCreateInfo` and `VkLayerDeviceCreateInfo`.
///
/// The loader adds several of these to the `pNext` chain of a create info. In C the last field is
/// a union, and `function` says which member is meant. `Payload` is that member's type. Every
/// member the layer reads is one pointer wide and sits at the start of the union, and the layer
/// only ever reads structures the loader allocated, so the union needs no definition here.
#[repr(C)]
pub(crate) struct LayerCreateInfo<Payload> {
    /// `sType`.
    pub(crate) s_type: vk::StructureType,
    /// `pNext`.
    pub(crate) next: *const ChainHeader,
    /// `function`: selects the meaning of `payload`.
    pub(crate) function: LayerFunction,
    /// `u`: the union member that `function` selects.
    pub(crate) payload: Payload,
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
    pub(crate) get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    /// `pfnGetDeviceProcAddr`.
    pub(crate) get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    /// `pfnGetPhysicalDeviceProcAddr`.
    pub(crate) get_physical_device_proc_addr: vk::PFN_vkVoidFunction,
}
