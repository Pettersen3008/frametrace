// SPDX-License-Identifier: MIT

//! The resources every swapchain of a device draws the HUD with: the glyph atlas, the shaders
//! and the layouts that tie them together.

use std::io::Cursor;

use ash::vk;

use super::{
    font_data::{
        ATLAS_HEIGHT,
        ATLAS_PIXELS,
        ATLAS_WIDTH, //
    },
    gpu::{
        Gpu,
        HostBuffer, //
    },
};

/// The compiled vertex shader. Rebuild it with `tools/compile_shaders.sh`.
const VERTEX_SHADER: &[u8] = include_bytes!("../../shaders/hud.vert.spv");
/// The compiled fragment shader.
const FRAGMENT_SHADER: &[u8] = include_bytes!("../../shaders/hud.frag.spv");

/// Size in bytes of the push constant block the shaders declare as `Frame`.
pub(super) const FRAME_CONSTANTS_SIZE: u32 = 20;
/// The shader stages that read the push constants.
pub(super) const FRAME_CONSTANTS_STAGES: vk::ShaderStageFlags = vk::ShaderStageFlags::VERTEX;

/// The format of the atlas: one byte of coverage per texel.
const ATLAS_FORMAT: vk::Format = vk::Format::R8_UNORM;
/// How long to wait for the one-time atlas upload, in nanoseconds.
const UPLOAD_TIMEOUT_NANOS: u64 = 2_000_000_000;

/// The single colour layer and mip level of an image.
pub(super) const COLOR_RANGE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

/// Device-wide HUD resources. A null handle marks a resource that does not exist yet.
pub(super) struct Shared {
    pub(super) vertex_shader: vk::ShaderModule,
    pub(super) fragment_shader: vk::ShaderModule,
    pub(super) pipeline_layout: vk::PipelineLayout,
    /// The descriptor set that binds the atlas.
    pub(super) descriptor_set: vk::DescriptorSet,
    set_layout: vk::DescriptorSetLayout,
    descriptor_pool: vk::DescriptorPool,
    sampler: vk::Sampler,
    atlas: vk::Image,
    atlas_memory: vk::DeviceMemory,
    atlas_view: vk::ImageView,
}

impl Shared {
    const fn null() -> Self {
        Self {
            vertex_shader: vk::ShaderModule::null(),
            fragment_shader: vk::ShaderModule::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            descriptor_set: vk::DescriptorSet::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            descriptor_pool: vk::DescriptorPool::null(),
            sampler: vk::Sampler::null(),
            atlas: vk::Image::null(),
            atlas_memory: vk::DeviceMemory::null(),
            atlas_view: vk::ImageView::null(),
        }
    }

    /// Creates the resources and uploads the atlas through `queue`.
    ///
    /// Blocks until the upload has finished, so this belongs to start-up, not to every frame.
    ///
    /// # Safety
    ///
    /// The device of `gpu` must be live. `queue` must be one of its queues, belong to
    /// `queue_family`, support graphics, and not be in use by another thread.
    pub(super) unsafe fn create(
        gpu: &Gpu,
        queue: vk::Queue,
        queue_family: u32,
    ) -> Result<Self, vk::Result> {
        let mut shared = Self::null();
        // SAFETY: The caller's guarantees are the ones `fill` asks for.
        match unsafe { shared.fill(gpu, queue, queue_family) } {
            Ok(()) => Ok(shared),
            Err(error) => {
                // SAFETY: `shared` holds only what `fill` created, and none of it is in use:
                // the upload either never started or was waited for.
                unsafe { shared.destroy(&gpu.device) };
                Err(error)
            }
        }
    }

    /// Creates every resource. On failure, the ones already created stay in `self`.
    ///
    /// # Safety
    ///
    /// As for [`Shared::create`], and `self` must hold nothing.
    unsafe fn fill(
        &mut self,
        gpu: &Gpu,
        queue: vk::Queue,
        queue_family: u32,
    ) -> Result<(), vk::Result> {
        let device = &gpu.device;

        let vertex_code = read_shader(VERTEX_SHADER)?;
        let fragment_code = read_shader(FRAGMENT_SHADER)?;
        let atlas_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(ATLAS_FORMAT)
            .extent(vk::Extent3D {
                width: ATLAS_WIDTH,
                height: ATLAS_HEIGHT,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // Glyphs are drawn one texel to one pixel, where linear filtering returns the texel
        // itself. It only blends once the HUD is scaled.
        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let pool_sizes = [vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: 1,
        }];
        let constant_ranges = [vk::PushConstantRange {
            stage_flags: FRAME_CONSTANTS_STAGES,
            offset: 0,
            size: FRAME_CONSTANTS_SIZE,
        }];

        // SAFETY: The caller guarantees a live device. Every create info is fully initialised,
        // and each handle is used only after the call that created it succeeded.
        unsafe {
            self.vertex_shader = device.create_shader_module(
                &vk::ShaderModuleCreateInfo::default().code(&vertex_code),
                None,
            )?;
            self.fragment_shader = device.create_shader_module(
                &vk::ShaderModuleCreateInfo::default().code(&fragment_code),
                None,
            )?;

            self.atlas = device.create_image(&atlas_info, None)?;
            let requirements = device.get_image_memory_requirements(self.atlas);
            self.atlas_memory =
                gpu.allocate(requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
            device.bind_image_memory(self.atlas, self.atlas_memory, 0)?;
            self.atlas_view = device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(self.atlas)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(ATLAS_FORMAT)
                    .subresource_range(COLOR_RANGE),
                None,
            )?;
            self.sampler = device.create_sampler(&sampler_info, None)?;

            self.set_layout = device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?;
            let set_layouts = [self.set_layout];
            self.descriptor_pool = device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(1)
                    .pool_sizes(&pool_sizes),
                None,
            )?;
            self.descriptor_set = device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(self.descriptor_pool)
                        .set_layouts(&set_layouts),
                )?
                .first()
                .copied()
                .ok_or(vk::Result::ERROR_UNKNOWN)?;
            let atlas_binding = [vk::DescriptorImageInfo {
                sampler: self.sampler,
                image_view: self.atlas_view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            device.update_descriptor_sets(
                &[vk::WriteDescriptorSet::default()
                    .dst_set(self.descriptor_set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&atlas_binding)],
                &[],
            );

            self.pipeline_layout = device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&constant_ranges),
                None,
            )?;
        }

        // SAFETY: The atlas image exists and is bound to memory, and the caller guarantees the
        // queue.
        unsafe { upload_atlas(gpu, queue, queue_family, self.atlas) }
    }

    /// Destroys every resource. Safe to call on a partly created value.
    ///
    /// # Safety
    ///
    /// `device` must be the live device the resources were created on, and the GPU must be done
    /// using them.
    pub(super) unsafe fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: The caller guarantees the device and that nothing is in use. Destroying a null
        // handle is a no-op. The pool takes its descriptor set with it.
        unsafe {
            device.destroy_pipeline_layout(self.pipeline_layout, None);
            device.destroy_descriptor_pool(self.descriptor_pool, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
            device.destroy_sampler(self.sampler, None);
            device.destroy_image_view(self.atlas_view, None);
            device.destroy_image(self.atlas, None);
            device.free_memory(self.atlas_memory, None);
            device.destroy_shader_module(self.fragment_shader, None);
            device.destroy_shader_module(self.vertex_shader, None);
        }
        *self = Self::null();
    }
}

/// Converts embedded SPIR-V bytes into the aligned words Vulkan takes.
fn read_shader(bytes: &[u8]) -> Result<Vec<u32>, vk::Result> {
    ash::util::read_spv(&mut Cursor::new(bytes)).map_err(|_| vk::Result::ERROR_INVALID_SHADER_NV)
}

/// Copies the atlas pixels into `atlas` and leaves it ready for sampling.
///
/// # Safety
///
/// The device of `gpu` must be live. `atlas` must be an image of [`ATLAS_WIDTH`] by
/// [`ATLAS_HEIGHT`] texels in undefined layout. `queue` must belong to `queue_family`, support
/// graphics, and not be in use by another thread.
unsafe fn upload_atlas(
    gpu: &Gpu,
    queue: vk::Queue,
    queue_family: u32,
    atlas: vk::Image,
) -> Result<(), vk::Result> {
    let device = &gpu.device;

    // SAFETY: The caller guarantees a live device.
    let mut staging =
        unsafe { HostBuffer::create(gpu, ATLAS_PIXELS.len(), vk::BufferUsageFlags::TRANSFER_SRC) }?;
    staging.write(ATLAS_PIXELS);

    // SAFETY: The caller guarantees a live device.
    let created = unsafe {
        device.create_command_pool(
            &vk::CommandPoolCreateInfo::default().queue_family_index(queue_family),
            None,
        )
    };
    let result = created.and_then(|pool| {
        // SAFETY: `pool` was just created, so nothing else uses it, and the caller's guarantees
        // cover the rest.
        let result = unsafe { copy_to_atlas(gpu, queue, pool, staging.buffer, atlas) };
        // SAFETY: `copy_to_atlas` waited for its only submission, so the pool is idle.
        // Destroying the pool frees its command buffer.
        unsafe { device.destroy_command_pool(pool, None) };
        result
    });

    // SAFETY: The upload has finished or never ran, so the staging buffer is idle.
    unsafe { staging.destroy(device) };
    result
}

/// Records, submits and waits for the copy from `staging` to `atlas`.
///
/// # Safety
///
/// As for [`upload_atlas`]. `pool` must be an unused command pool of the queue's family, and
/// `staging` a buffer that holds the atlas pixels.
unsafe fn copy_to_atlas(
    gpu: &Gpu,
    queue: vk::Queue,
    pool: vk::CommandPool,
    staging: vk::Buffer,
    atlas: vk::Image,
) -> Result<(), vk::Result> {
    let device = &gpu.device;
    let layout_change = |from, to, source, destination| {
        vk::ImageMemoryBarrier::default()
            .old_layout(from)
            .new_layout(to)
            .src_access_mask(source)
            .dst_access_mask(destination)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(atlas)
            .subresource_range(COLOR_RANGE)
    };
    let before_copy = layout_change(
        vk::ImageLayout::UNDEFINED,
        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        vk::AccessFlags::empty(),
        vk::AccessFlags::TRANSFER_WRITE,
    );
    let after_copy = layout_change(
        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        vk::AccessFlags::TRANSFER_WRITE,
        vk::AccessFlags::SHADER_READ,
    );
    let region = vk::BufferImageCopy::default()
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        })
        .image_extent(vk::Extent3D {
            width: ATLAS_WIDTH,
            height: ATLAS_HEIGHT,
            depth: 1,
        });

    // SAFETY: The caller guarantees the pool, the queue and the two resources. The command
    // buffer is recorded completely before it is submitted, and the fence is waited for before
    // anything the submission uses is touched again.
    unsafe {
        let commands = *gpu
            .command_buffers(pool, 1)?
            .first()
            .ok_or(vk::Result::ERROR_UNKNOWN)?;
        let fence = device.create_fence(&vk::FenceCreateInfo::default(), None)?;

        let submitted = (|| {
            device.begin_command_buffer(
                commands,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
            device.cmd_pipeline_barrier(
                commands,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[before_copy],
            );
            device.cmd_copy_buffer_to_image(
                commands,
                staging,
                atlas,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            device.cmd_pipeline_barrier(
                commands,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[after_copy],
            );
            device.end_command_buffer(commands)?;

            let buffers = [commands];
            let submit = vk::SubmitInfo::default().command_buffers(&buffers);
            device.queue_submit(queue, &[submit], fence)?;
            device.wait_for_fences(&[fence], true, UPLOAD_TIMEOUT_NANOS)
        })();

        device.destroy_fence(fence, None);
        submitted
    }
}
