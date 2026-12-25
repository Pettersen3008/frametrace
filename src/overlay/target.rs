// SPDX-License-Identifier: MIT

//! Drawing the HUD into the images of one swapchain.

use core::mem::offset_of;

use ash::vk;

use super::{
    geometry::{
        MAX_QUADS,
        Quad, //
    },
    gpu::{
        Gpu,
        HostBuffer, //
    },
    shared::{
        COLOR_RANGE,
        FRAME_CONSTANTS_SIZE,
        FRAME_CONSTANTS_STAGES,
        Shared, //
    },
};

/// Vertices in the strip that one [`Quad`] expands to.
const VERTICES_PER_QUAD: u32 = 4;

/// The most semaphores a present may wait on for the HUD to be drawn into it.
///
/// Applications pass one, or none. A present with more goes through without a HUD.
pub(super) const MAX_WAIT_SEMAPHORES: usize = 8;

/// The HUD only needs the image once the application's rendering into it has finished, so its
/// submission waits at the colour output stage.
const WAIT_STAGES: [vk::PipelineStageFlags; MAX_WAIT_SEMAPHORES] =
    [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT; MAX_WAIT_SEMAPHORES];

/// Draw slots beyond one per swapchain image, for the frame that is still on the GPU when the
/// next one is recorded.
const SPARE_SLOTS: usize = 1;

/// How long to wait for the GPU to finish the HUD's work before destroying its resources, in
/// nanoseconds.
const DRAIN_TIMEOUT_NANOS: u64 = 1_000_000_000;

/// Bytes of one vertex buffer.
const VERTEX_BUFFER_SIZE: usize = MAX_QUADS * size_of::<Quad>();

/// What a swapchain is, as far as drawing into it is concerned.
#[derive(Clone, Copy)]
pub(super) struct Surface {
    pub(super) swapchain: vk::SwapchainKHR,
    pub(super) format: vk::Format,
    pub(super) extent: vk::Extent2D,
}

/// One frame of HUD content, ready to draw.
pub(super) struct Frame<'a> {
    /// The shapes, in drawing order.
    pub(super) quads: &'a [Quad],
    /// Changes whenever `quads` does, so that unchanged shapes are not copied again.
    pub(super) generation: u64,
    /// Where the HUD's top left corner goes on the image, in pixels.
    pub(super) origin: [f32; 2],
}

/// Everything one HUD draw needs that cannot be shared with a draw still on the GPU.
struct Slot {
    commands: vk::CommandBuffer,
    /// Signalled when the GPU has finished this slot's last draw. Created signalled.
    idle: vk::Fence,
    vertices: HostBuffer,
    /// The [`Frame::generation`] that `vertices` holds, and its number of shapes.
    generation: Option<u64>,
    quad_count: u32,
}

/// The HUD's resources for one swapchain. A null handle marks a resource that does not exist yet.
pub(super) struct Target {
    extent: vk::Extent2D,
    /// Whether the image format stores sRGB, which the shaders must compensate for.
    is_srgb: bool,
    render_pass: vk::RenderPass,
    pipeline: vk::Pipeline,
    views: Vec<vk::ImageView>,
    framebuffers: Vec<vk::Framebuffer>,
    /// One semaphore per swapchain image, signalled by the HUD's draw into that image and waited
    /// on by the present that follows.
    ///
    /// It is per image because the presentation engine may hold on to a present's semaphore
    /// until that image is acquired again. Presenting an image a second time proves it was, so
    /// that is the one moment its semaphore is known to be free.
    drawn: Vec<vk::Semaphore>,
    pool: vk::CommandPool,
    /// The queue family `pool` belongs to. Draws are only submitted to queues of this family.
    pub(super) queue_family: u32,
    slots: Vec<Slot>,
    next_slot: usize,
}

impl Target {
    const fn null() -> Self {
        Self {
            extent: vk::Extent2D {
                width: 0,
                height: 0,
            },
            is_srgb: false,
            render_pass: vk::RenderPass::null(),
            pipeline: vk::Pipeline::null(),
            views: Vec::new(),
            framebuffers: Vec::new(),
            drawn: Vec::new(),
            pool: vk::CommandPool::null(),
            queue_family: 0,
            slots: Vec::new(),
            next_slot: 0,
        }
    }

    /// Creates the resources for drawing into `surface` from queues of `queue_family`.
    ///
    /// # Safety
    ///
    /// The device of `gpu` must be live, `surface` must describe a live swapchain of it whose
    /// images allow colour attachment use, and `shared` must belong to the same device.
    pub(super) unsafe fn create(
        gpu: &Gpu,
        shared: &Shared,
        surface: Surface,
        queue_family: u32,
    ) -> Result<Self, vk::Result> {
        let mut target = Self::null();
        // SAFETY: The caller's guarantees are the ones `fill` asks for.
        match unsafe { target.fill(gpu, shared, surface, queue_family) } {
            Ok(()) => Ok(target),
            Err(error) => {
                // SAFETY: `target` holds only what `fill` created, none of which was submitted.
                unsafe { target.destroy(&gpu.device) };
                Err(error)
            }
        }
    }

    /// Creates every resource. On failure, the ones already created stay in `self`.
    ///
    /// # Safety
    ///
    /// As for [`Target::create`], and `self` must hold nothing.
    unsafe fn fill(
        &mut self,
        gpu: &Gpu,
        shared: &Shared,
        surface: Surface,
        queue_family: u32,
    ) -> Result<(), vk::Result> {
        let device = &gpu.device;
        self.extent = surface.extent;
        self.is_srgb = is_srgb(surface.format);
        self.queue_family = queue_family;

        // SAFETY: The caller guarantees a live swapchain.
        let images = unsafe { gpu.swapchain_images(surface.swapchain) }?;
        let slot_count = images.len() + SPARE_SLOTS;

        // SAFETY: The caller guarantees a live device and matching `shared`. Each handle is
        // stored in `self` as soon as it exists, so a failure part way leaks nothing.
        unsafe {
            self.render_pass = create_render_pass(device, surface.format)?;
            self.pipeline = create_pipeline(device, shared, self.render_pass)?;

            for image in images {
                let view = device.create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(surface.format)
                        .subresource_range(COLOR_RANGE),
                    None,
                )?;
                self.views.push(view);

                let attachments = [view];
                let framebuffer = device.create_framebuffer(
                    &vk::FramebufferCreateInfo::default()
                        .render_pass(self.render_pass)
                        .attachments(&attachments)
                        .width(surface.extent.width)
                        .height(surface.extent.height)
                        .layers(1),
                    None,
                )?;
                self.framebuffers.push(framebuffer);
                self.drawn
                    .push(device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?);
            }

            self.pool = device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                    .queue_family_index(queue_family),
                None,
            )?;
            // CAST: A swapchain has a handful of images.
            let buffers = gpu.command_buffers(self.pool, slot_count as u32)?;

            for commands in buffers {
                // The slot enters the list before its other resources exist, so that `destroy`
                // sees them even if one of the calls below fails.
                self.slots.push(Slot {
                    commands,
                    idle: vk::Fence::null(),
                    vertices: HostBuffer::null(),
                    generation: None,
                    quad_count: 0,
                });
                let Some(slot) = self.slots.last_mut() else {
                    return Err(vk::Result::ERROR_UNKNOWN);
                };

                slot.idle = device.create_fence(
                    &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                    None,
                )?;
                slot.vertices = HostBuffer::create(
                    gpu,
                    VERTEX_BUFFER_SIZE,
                    vk::BufferUsageFlags::VERTEX_BUFFER,
                )?;
            }
        }

        Ok(())
    }

    /// Draws `frame` into the swapchain image `image_index` and submits the work to `queue`.
    ///
    /// The submission waits on `wait`, the semaphores the application's present would have
    /// waited on. Returns the semaphore the present has to wait on instead, or `None` if the
    /// HUD was not drawn this time, in which case nothing was submitted and `wait` is untouched.
    ///
    /// Returns `Err` if a submission failed in a way that leaves this target unusable.
    ///
    /// # Safety
    ///
    /// The device of `gpu` must be live and `shared` must belong to it. `queue` must be a
    /// graphics queue of [`Target::queue_family`] that no other thread is using. `wait` must
    /// hold live semaphores, at most [`MAX_WAIT_SEMAPHORES`], that are signalled or will be.
    /// The image must be in the present layout once `wait` is signalled.
    pub(super) unsafe fn draw(
        &mut self,
        gpu: &Gpu,
        shared: &Shared,
        frame: &Frame<'_>,
        queue: vk::Queue,
        image_index: u32,
        wait: &[vk::Semaphore],
    ) -> Result<Option<vk::Semaphore>, vk::Result> {
        let device = &gpu.device;
        let image = image_index as usize;
        let (Some(&framebuffer), Some(&drawn)) =
            (self.framebuffers.get(image), self.drawn.get(image))
        else {
            return Ok(None);
        };
        let Some(wait_stages) = WAIT_STAGES.get(..wait.len()) else {
            return Ok(None);
        };

        // Take the first slot whose previous draw the GPU has finished. If every slot is still
        // busy, skip the HUD for this frame rather than wait.
        let slot_count = self.slots.len();
        let free = (0..slot_count)
            .map(|step| (self.next_slot + step) % slot_count.max(1))
            // SAFETY: The caller guarantees a live device, and every slot's fence exists.
            .find(|&index| unsafe { device.get_fence_status(self.slots[index].idle) } == Ok(true));
        let Some(index) = free else {
            return Ok(None);
        };
        self.next_slot = (index + 1) % slot_count;
        let slot = &mut self.slots[index];

        if slot.generation != Some(frame.generation) {
            // CAST: `write` returns at most `MAX_QUADS`.
            slot.quad_count = slot.vertices.write(frame.quads) as u32;
            slot.generation = Some(frame.generation);
        }

        let area = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: self.extent,
        };
        let (width, height) = (self.extent.width as f32, self.extent.height as f32);
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width,
            height,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let constants = frame_constants([2.0 / width, 2.0 / height], frame.origin, self.is_srgb);

        // SAFETY: The slot's fence is signalled, so the GPU is done with its command buffer and
        // vertex buffer and both may be reused. Every handle belongs to this target or to
        // `shared`, on the caller's live device.
        unsafe {
            device.begin_command_buffer(
                slot.commands,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
            device.cmd_begin_render_pass(
                slot.commands,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(self.render_pass)
                    .framebuffer(framebuffer)
                    .render_area(area),
                vk::SubpassContents::INLINE,
            );
            device.cmd_bind_pipeline(
                slot.commands,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline,
            );
            device.cmd_set_viewport(slot.commands, 0, &[viewport]);
            device.cmd_set_scissor(slot.commands, 0, &[area]);
            device.cmd_bind_descriptor_sets(
                slot.commands,
                vk::PipelineBindPoint::GRAPHICS,
                shared.pipeline_layout,
                0,
                &[shared.descriptor_set],
                &[],
            );
            device.cmd_bind_vertex_buffers(slot.commands, 0, &[slot.vertices.buffer], &[0]);
            device.cmd_push_constants(
                slot.commands,
                shared.pipeline_layout,
                FRAME_CONSTANTS_STAGES,
                0,
                &constants,
            );
            device.cmd_draw(slot.commands, VERTICES_PER_QUAD, slot.quad_count, 0, 0);
            device.cmd_end_render_pass(slot.commands);
            device.end_command_buffer(slot.commands)?;
        }

        let buffers = [slot.commands];
        let signals = [drawn];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(wait)
            .wait_dst_stage_mask(wait_stages)
            .command_buffers(&buffers)
            .signal_semaphores(&signals);

        // SAFETY: The command buffer is fully recorded. The caller guarantees the queue and the
        // semaphores. The fence is reset right before the submission that signals it again, so
        // a failure in between is reported as an error and the caller retires this target.
        unsafe {
            device.reset_fences(&[slot.idle])?;
            device.queue_submit(queue, &[submit], slot.idle)?;
        }

        Ok(Some(drawn))
    }

    /// Waits for the GPU to finish this target's draws, then destroys every resource.
    ///
    /// Safe to call on a partly created value.
    ///
    /// # Safety
    ///
    /// `device` must be the live device the resources were created on, and the swapchain's
    /// images must still exist.
    pub(super) unsafe fn destroy(&mut self, device: &ash::Device) {
        let fences: Vec<vk::Fence> = self
            .slots
            .iter()
            .map(|slot| slot.idle)
            .filter(|&fence| fence != vk::Fence::null())
            .collect();

        // SAFETY: The caller guarantees the device. Once the fences are signalled, or the wait
        // has given up on a GPU that no longer answers, nothing uses the resources. Destroying a
        // null handle is a no-op, and the pool takes its command buffers with it.
        unsafe {
            if !fences.is_empty() {
                // A timeout or a lost device leaves nothing better to do than to carry on.
                let _ = device.wait_for_fences(&fences, true, DRAIN_TIMEOUT_NANOS);
            }
            for slot in &mut self.slots {
                device.destroy_fence(slot.idle, None);
                slot.vertices.destroy(device);
            }
            device.destroy_command_pool(self.pool, None);
            for &drawn in &self.drawn {
                device.destroy_semaphore(drawn, None);
            }
            for &framebuffer in &self.framebuffers {
                device.destroy_framebuffer(framebuffer, None);
            }
            for &view in &self.views {
                device.destroy_image_view(view, None);
            }
            device.destroy_pipeline(self.pipeline, None);
            device.destroy_render_pass(self.render_pass, None);
        }
        *self = Self::null();
    }
}

/// Returns whether `format` stores sRGB-encoded colour, which the GPU converts to on write.
fn is_srgb(format: vk::Format) -> bool {
    matches!(
        format,
        vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB | vk::Format::A8B8G8R8_SRGB_PACK32
    )
}

/// Returns the bytes of the shaders' `Frame` push constant block.
fn frame_constants(
    pixel_to_ndc: [f32; 2],
    origin: [f32; 2],
    target_is_srgb: bool,
) -> [u8; FRAME_CONSTANTS_SIZE as usize] {
    let words = [
        pixel_to_ndc[0].to_ne_bytes(),
        pixel_to_ndc[1].to_ne_bytes(),
        origin[0].to_ne_bytes(),
        origin[1].to_ne_bytes(),
        u32::from(target_is_srgb).to_ne_bytes(),
    ];

    let mut bytes = [0; FRAME_CONSTANTS_SIZE as usize];
    let (chunks, _) = bytes.as_chunks_mut::<{ size_of::<u32>() }>();
    for (chunk, word) in chunks.iter_mut().zip(words) {
        *chunk = word;
    }
    bytes
}

/// Creates a render pass that draws on top of a presentable image and leaves it presentable.
///
/// # Safety
///
/// `device` must be live.
unsafe fn create_render_pass(
    device: &ash::Device,
    format: vk::Format,
) -> Result<vk::RenderPass, vk::Result> {
    let attachments = [vk::AttachmentDescription::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::LOAD)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::PRESENT_SRC_KHR)
        .final_layout(vk::ImageLayout::PRESENT_SRC_KHR)];
    let color = [vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    }];
    let subpasses = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&color)];
    // The layout change into the subpass must wait for the stage the submission waits at.
    let dependencies = [vk::SubpassDependency::default()
        .src_subpass(vk::SUBPASS_EXTERNAL)
        .dst_subpass(0)
        .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
        .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
        .dst_access_mask(
            vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
        )];

    // SAFETY: The caller guarantees a live device, and the create info is fully initialised.
    unsafe {
        device.create_render_pass(
            &vk::RenderPassCreateInfo::default()
                .attachments(&attachments)
                .subpasses(&subpasses)
                .dependencies(&dependencies),
            None,
        )
    }
}

/// Creates the pipeline that draws [`Quad`]s in `render_pass`.
///
/// # Safety
///
/// `device` must be live, and `shared` and `render_pass` must belong to it.
unsafe fn create_pipeline(
    device: &ash::Device,
    shared: &Shared,
    render_pass: vk::RenderPass,
) -> Result<vk::Pipeline, vk::Result> {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(shared.vertex_shader)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(shared.fragment_shader)
            .name(c"main"),
    ];

    // One `Quad` per instance. The locations match the inputs of `shaders/hud.vert`.
    // CAST: The size and the field offsets of `Quad` are a few dozen bytes.
    let bindings = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: size_of::<Quad>() as u32,
        input_rate: vk::VertexInputRate::INSTANCE,
    }];
    let attribute = |location, format, offset: usize| vk::VertexInputAttributeDescription {
        location,
        binding: 0,
        format,
        offset: offset as u32,
    };
    let attributes = [
        attribute(0, vk::Format::R32G32B32A32_SFLOAT, offset_of!(Quad, rect)),
        attribute(1, vk::Format::R32G32B32A32_SFLOAT, offset_of!(Quad, params)),
        attribute(2, vk::Format::R8G8B8A8_UNORM, offset_of!(Quad, fill)),
        attribute(3, vk::Format::R8G8B8A8_UNORM, offset_of!(Quad, border)),
        attribute(4, vk::Format::R32_UINT, offset_of!(Quad, kind)),
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attributes);
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_STRIP);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    // The shaders output premultiplied colour. The image's own alpha is left as the game set it.
    let blend_attachments = [vk::PipelineColorBlendAttachmentState {
        blend_enable: vk::TRUE,
        src_color_blend_factor: vk::BlendFactor::ONE,
        dst_color_blend_factor: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        color_blend_op: vk::BlendOp::ADD,
        src_alpha_blend_factor: vk::BlendFactor::ZERO,
        dst_alpha_blend_factor: vk::BlendFactor::ONE,
        alpha_blend_op: vk::BlendOp::ADD,
        color_write_mask: vk::ColorComponentFlags::RGBA,
    }];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    let info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport)
        .rasterization_state(&rasterization)
        .multisample_state(&multisample)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(shared.pipeline_layout)
        .render_pass(render_pass)
        .subpass(0);

    // SAFETY: The caller guarantees the device and the handles in `info`, which is fully
    // initialised and outlives the call.
    let created =
        unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) };
    match created {
        Ok(pipelines) => pipelines.first().copied().ok_or(vk::Result::ERROR_UNKNOWN),
        Err((_, error)) => Err(error),
    }
}
