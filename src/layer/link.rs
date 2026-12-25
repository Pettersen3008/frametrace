// SPDX-License-Identifier: MIT

//! Reads what the loader passes a layer through a create info's `pNext` chain.
//!
//! When an application creates an instance or a device, the loader appends its own structures to
//! the chain. One kind links to the next layer: each layer takes the link meant for it and moves
//! the chain on, so that the layer below finds its own link in turn. Another kind carries a
//! callback into the loader.

use ash::vk;

use super::abi::{
    ChainHeader,
    LayerCreateInfo,
    LayerDeviceLink,
    LayerFunction,
    LayerInstanceLink,
    SetDeviceLoaderData, //
};

/// A link to the next layer, as found in a loader create-info structure.
pub(super) trait Link: Copy {
    /// The structure type of the loader create info that carries this kind of link.
    const INFO_TYPE: vk::StructureType;

    /// Returns the link meant for the layer after the next one.
    fn next(&self) -> *mut Self;
}

impl Link for LayerInstanceLink {
    const INFO_TYPE: vk::StructureType = vk::StructureType::LOADER_INSTANCE_CREATE_INFO;

    fn next(&self) -> *mut Self {
        self.next
    }
}

impl Link for LayerDeviceLink {
    const INFO_TYPE: vk::StructureType = vk::StructureType::LOADER_DEVICE_CREATE_INFO;

    fn next(&self) -> *mut Self {
        self.next
    }
}

/// Takes this layer's link out of a create info's `pNext` chain and moves the chain on.
///
/// Returns `None` if the chain carries no link, which means the loader did not build it.
///
/// # Safety
///
/// `chain` must be null or point to a valid `pNext` chain. Every structure in it of type
/// `L::INFO_TYPE` must be a writable loader create info, and where its function is
/// [`LayerFunction::LINK_INFO`] its payload must be null or point to a valid `L`. The loader
/// guarantees this for the create info it passes to `vkCreateInstance` and `vkCreateDevice`.
pub(super) unsafe fn take<L: Link>(chain: *const ChainHeader) -> Option<L> {
    // SAFETY: The caller guarantees the chain, and that a link info's payload is a `*mut L`.
    let info = unsafe { find::<*mut L>(chain, L::INFO_TYPE, LayerFunction::LINK_INFO) }?;

    // SAFETY: `info` points to a live, writable loader structure. Its payload is checked for
    // null before it is read, and otherwise points to a valid `L`. No reference to either
    // exists.
    unsafe {
        let link = (*info).payload.as_ref().copied()?;
        (*info).payload = link.next();
        Some(link)
    }
}

/// Returns the loader's callback for readying dispatchable objects that a layer creates on the
/// device being created.
///
/// # Safety
///
/// `chain` must be null or point to the valid `pNext` chain of the create info the loader passes
/// to `vkCreateDevice`.
pub(super) unsafe fn device_loader_data_callback(
    chain: *const ChainHeader,
) -> Option<SetDeviceLoaderData> {
    // SAFETY: The caller guarantees the chain. In a device create info, the payload of a loader
    // data callback structure is a nullable `PFN_vkSetDeviceLoaderData`.
    let info = unsafe {
        find::<Option<SetDeviceLoaderData>>(
            chain,
            vk::StructureType::LOADER_DEVICE_CREATE_INFO,
            LayerFunction::LOADER_DATA_CALLBACK,
        )
    }?;

    // SAFETY: `info` points to a live loader structure with the payload type named above.
    unsafe { (*info).payload }
}

/// Walks a `pNext` chain to the first loader structure of type `s_type` that carries `function`.
///
/// # Safety
///
/// `chain` must be null or point to a valid `pNext` chain. Every structure in it of type `s_type`
/// must be a loader create info, whose payload is a `Payload` where its function is `function`.
unsafe fn find<Payload>(
    chain: *const ChainHeader,
    s_type: vk::StructureType,
    function: LayerFunction,
) -> Option<*mut LayerCreateInfo<Payload>> {
    let mut current = chain;

    while !current.is_null() {
        // SAFETY: `current` is non-null and, by the caller's guarantee, points to a structure
        // that starts with a `ChainHeader`.
        let (current_type, next) = unsafe { ((*current).s_type, (*current).next) };

        if current_type == s_type {
            // The loader owns this structure and expects layers to update it, even though the
            // chain is reached through a pointer to const.
            let info = current.cast_mut().cast::<LayerCreateInfo<Payload>>();

            // SAFETY: The structure has type `s_type`, so it is a loader create info, all of
            // which share the fields up to the payload.
            if unsafe { (*info).function } == function {
                return Some(info);
            }
        }

        current = next;
    }

    None
}
