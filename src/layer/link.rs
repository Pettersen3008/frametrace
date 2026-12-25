// SPDX-License-Identifier: MIT

//! Finds the next layer in the chain the loader builds.
//!
//! When an application creates an instance or a device, the loader appends one link structure per
//! layer to the `pNext` chain of the create info. Each layer takes the link meant for it and moves
//! the chain on, so that the layer below finds its own link in turn.

use crate::vk;

/// A link to the next layer, as found in a loader create-info structure.
pub(super) trait Link: Copy {
    /// The structure type of the loader create info that carries this kind of link.
    const INFO_TYPE: vk::StructureType;

    /// Returns the link meant for the layer after the next one.
    fn next(&self) -> *mut Self;
}

impl Link for vk::LayerInstanceLink {
    const INFO_TYPE: vk::StructureType = vk::StructureType::LOADER_INSTANCE_CREATE_INFO;

    fn next(&self) -> *mut Self {
        self.next
    }
}

impl Link for vk::LayerDeviceLink {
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
/// `L::INFO_TYPE` must be a writable `vk::LayerCreateInfo<L>` whose `layer_info` is null or
/// points to a valid `L`. The loader guarantees this for the create info it passes to
/// `vkCreateInstance` and `vkCreateDevice`.
pub(super) unsafe fn take<L: Link>(chain: *const vk::BaseInStructure) -> Option<L> {
    let mut current = chain;

    while !current.is_null() {
        // SAFETY: `current` is non-null and, by the caller's guarantee, points to a structure
        // that starts with a `vk::BaseInStructure`.
        let (s_type, next) = unsafe { ((*current).s_type, (*current).next) };

        if s_type == L::INFO_TYPE {
            // The loader owns this structure and expects layers to advance it, even though the
            // chain is reached through a pointer to const.
            let info = current.cast_mut().cast::<vk::LayerCreateInfo<L>>();

            // SAFETY: The structure has type `L::INFO_TYPE`, so by the caller's guarantee it is
            // a `vk::LayerCreateInfo<L>`.
            let (function, layer_info) = unsafe { ((*info).function, (*info).layer_info) };

            if function == vk::LayerFunction::LINK_INFO && !layer_info.is_null() {
                // SAFETY: `layer_info` is non-null, so it points to a valid `L`, and `info` is
                // writable. No reference to either exists.
                return Some(unsafe {
                    let link = *layer_info;
                    (*info).layer_info = link.next();
                    link
                });
            }
        }

        current = next;
    }

    None
}
