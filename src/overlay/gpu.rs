// SPDX-License-Identifier: MIT

//! Access to the device below the layer, and the helpers every other part of the renderer needs.

use core::{
    ffi::c_void,
    ptr::{
        self,
        NonNull, //
    },
};

use ash::vk::{
    self,
    Handle, //
};

use crate::{
    layer::abi::SetDeviceLoaderData,
    telemetry::GpuId, //
};

/// The device as the next layer exposes it, with what the renderer needs to allocate from it.
pub(crate) struct Gpu {
    /// The next layer's device-level commands.
    pub(crate) device: ash::Device,
    /// The next layer's `vkGetSwapchainImagesKHR`.
    pub(crate) get_swapchain_images: vk::PFN_vkGetSwapchainImagesKHR,
    /// The loader's callback that prepares a dispatchable object a layer created.
    pub(crate) set_loader_data: SetDeviceLoaderData,
    /// The memory types of the physical device.
    pub(crate) memory: vk::PhysicalDeviceMemoryProperties,
    /// Which GPU the device runs on, for finding its telemetry.
    pub(crate) id: GpuId,
}

impl Gpu {
    /// Returns the images of `swapchain`.
    ///
    /// # Safety
    ///
    /// `swapchain` must be a live swapchain of this device.
    pub(super) unsafe fn swapchain_images(
        &self,
        swapchain: vk::SwapchainKHR,
    ) -> Result<Vec<vk::Image>, vk::Result> {
        let device = self.device.handle();
        let mut count = 0;

        // SAFETY: The caller guarantees a live swapchain. A null array asks for the count only.
        unsafe { (self.get_swapchain_images)(device, swapchain, &raw mut count, ptr::null_mut()) }
            .result()?;

        let mut images = vec![vk::Image::null(); count as usize];
        // SAFETY: `images` has room for `count` handles.
        unsafe {
            (self.get_swapchain_images)(device, swapchain, &raw mut count, images.as_mut_ptr())
        }
        .result()?;

        images.truncate(count as usize);
        Ok(images)
    }

    /// Allocates memory that satisfies `requirements` and has the property `flags`.
    ///
    /// # Safety
    ///
    /// The device must be live.
    pub(super) unsafe fn allocate(
        &self,
        requirements: vk::MemoryRequirements,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<vk::DeviceMemory, vk::Result> {
        let types = self
            .memory
            .memory_types
            .iter()
            .zip(0..self.memory.memory_type_count);
        let memory_type = types
            .into_iter()
            .find(|&(memory_type, index)| {
                requirements.memory_type_bits & (1 << index) != 0
                    && memory_type.property_flags.contains(flags)
            })
            .map(|(_, index)| index)
            .ok_or(vk::Result::ERROR_FEATURE_NOT_PRESENT)?;

        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type);
        // SAFETY: The caller guarantees a live device, and `info` is fully initialised.
        unsafe { self.device.allocate_memory(&info, None) }
    }

    /// Allocates `count` primary command buffers from `pool` and readies them for dispatch.
    ///
    /// A command buffer is a dispatchable object. The loader initialises the ones an application
    /// allocates, and a layer has to ask the loader to do the same for its own.
    ///
    /// # Safety
    ///
    /// `pool` must be a live command pool of this device that no other thread is using.
    pub(super) unsafe fn command_buffers(
        &self,
        pool: vk::CommandPool,
        count: u32,
    ) -> Result<Vec<vk::CommandBuffer>, vk::Result> {
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(count);
        // SAFETY: The caller guarantees a live pool with exclusive access.
        let buffers = unsafe { self.device.allocate_command_buffers(&info) }?;

        for buffer in &buffers {
            // SAFETY: `buffer` is a live dispatchable object of this device, which is what the
            // loader's callback expects. A dispatchable handle is a pointer to its object.
            let result = unsafe {
                (self.set_loader_data)(self.device.handle(), buffer.as_raw() as *mut c_void)
            };
            if result != vk::Result::SUCCESS {
                // SAFETY: The buffers were allocated from `pool` above and never submitted.
                unsafe { self.device.free_command_buffers(pool, &buffers) };
                return Err(result);
            }
        }

        Ok(buffers)
    }
}

/// A buffer in host-visible memory that stays mapped for its whole life.
///
/// # Invariants
///
/// While `buffer` is not null, `mapped` points to `size` writable bytes that live until
/// [`HostBuffer::destroy`].
pub(super) struct HostBuffer {
    pub(super) buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: NonNull<u8>,
    size: usize,
}

// SAFETY: `mapped` points into device memory this value owns. Nothing else holds the mapping, so
// the value can move to another thread like any other owner of a unique allocation.
unsafe impl Send for HostBuffer {}

impl HostBuffer {
    /// A buffer that holds nothing, which [`HostBuffer::destroy`] accepts.
    pub(super) const fn null() -> Self {
        // INVARIANT: `buffer` is null, so nothing is promised about `mapped`.
        Self {
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            mapped: NonNull::dangling(),
            size: 0,
        }
    }

    /// Creates a mapped buffer of `size` bytes for `usage`.
    ///
    /// # Safety
    ///
    /// The device of `gpu` must be live.
    pub(super) unsafe fn create(
        gpu: &Gpu,
        size: usize,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self, vk::Result> {
        let mut buffer = Self::null();
        // SAFETY: The caller guarantees a live device, and `buffer` holds nothing yet.
        match unsafe { buffer.fill(gpu, size, usage) } {
            Ok(()) => Ok(buffer),
            Err(error) => {
                // SAFETY: `buffer` holds only what `fill` created before it failed.
                unsafe { buffer.destroy(&gpu.device) };
                Err(error)
            }
        }
    }

    /// Creates the buffer's resources. On failure, the ones already created stay in `self`.
    ///
    /// # Safety
    ///
    /// The device of `gpu` must be live, and `self` must hold nothing.
    unsafe fn fill(
        &mut self,
        gpu: &Gpu,
        size: usize,
        usage: vk::BufferUsageFlags,
    ) -> Result<(), vk::Result> {
        let info = vk::BufferCreateInfo::default()
            .size(size as vk::DeviceSize)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let visible =
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;

        // SAFETY: The caller guarantees a live device. Each handle is used only after the call
        // that created it succeeded, and the memory is bound and mapped exactly once.
        let mapped = unsafe {
            self.buffer = gpu.device.create_buffer(&info, None)?;
            let requirements = gpu.device.get_buffer_memory_requirements(self.buffer);
            self.memory = gpu.allocate(requirements, visible)?;
            gpu.device.bind_buffer_memory(self.buffer, self.memory, 0)?;
            gpu.device
                .map_memory(self.memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())?
        };

        // INVARIANT: The mapping covers the whole allocation, which is at least `size` bytes,
        // and stays in place until `destroy` frees the memory.
        self.mapped = NonNull::new(mapped.cast()).ok_or(vk::Result::ERROR_MEMORY_MAP_FAILED)?;
        self.size = size;
        Ok(())
    }

    /// Copies `items` to the start of the buffer. Items that do not fit are left out.
    ///
    /// Returns how many items were written.
    pub(super) fn write<T: Copy>(&mut self, items: &[T]) -> usize {
        let count = items.len().min(self.size / size_of::<T>().max(1));
        if count == 0 {
            return 0;
        }

        // SAFETY: By the type invariant `mapped` is valid for `size` bytes, and `count` items of
        // `T` fit in that. Vulkan aligns mapped memory to at least 64 bytes, which is more than
        // any `T` used here needs. `items` is a separate allocation, so the ranges are disjoint.
        unsafe { ptr::copy_nonoverlapping(items.as_ptr(), self.mapped.as_ptr().cast(), count) };
        count
    }

    /// Frees the buffer and its memory. Safe to call on a partly created or null buffer.
    ///
    /// # Safety
    ///
    /// `device` must be the live device the buffer was created on, and the GPU must be done
    /// using the buffer.
    pub(super) unsafe fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: The caller guarantees the device and that the buffer is idle. Destroying a
        // null handle is a no-op, and freeing memory unmaps it.
        unsafe {
            device.destroy_buffer(self.buffer, None);
            device.free_memory(self.memory, None);
        }
        *self = Self::null();
    }
}
