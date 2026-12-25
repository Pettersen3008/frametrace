// SPDX-License-Identifier: MIT

//! Presents frames to a headless surface and saves the last one as an image.
//!
//! This exercises the layer against a real Vulkan driver without a window or a game, which makes
//! the HUD testable on any machine, over SSH or in a container:
//!
//! ```sh
//! FRAMETRACE=1 cargo run --release --example headless -- frame.bmp
//! ```
//!
//! Environment: `FRAMES` (default 1500), `WIDTH` and `HEIGHT` (default 2560 by 1440),
//! `FRAME_MICROS` (default 2000), `SRGB=1` for an sRGB swapchain format, and `VULKAN_LIBRARY`
//! for the path of the Vulkan loader.
//!
//! The image is read back after it was presented, which Vulkan does not promise to work. It does
//! on a headless surface, where nothing else consumes the image.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a development tool may panic"
)]

use core::{
    ffi::{
        c_char,
        c_int,
        c_void, //
    },
    mem,
    time::Duration, //
};
use std::{
    env,
    ffi::CString,
    fs,
    thread,
    time::Instant, //
};

use ash::{
    ext,
    khr,
    vk, //
};

unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// `RTLD_NOW`, which has this value on Linux and macOS.
const RTLD_NOW: c_int = 2;

/// Every this many frames, one frame takes [`SPIKE`] longer, to give the HUD a spike to show.
const SPIKE_INTERVAL: u32 = 400;
/// The extra time a spike frame takes.
const SPIKE: Duration = Duration::from_millis(20);

/// The colour frames are cleared to: a dark green, like a pitch seen from far away.
const CLEAR_COLOR: [f32; 4] = [0.07, 0.13, 0.10, 1.0];

/// The single colour layer and mip level of an image.
const COLOR_RANGE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

fn setting<T: core::str::FromStr>(name: &str, default: T) -> T {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn main() {
    let output = env::args().nth(1).unwrap_or_else(|| "frame.bmp".into());
    let frames: u32 = setting("FRAMES", 1500);
    let extent = vk::Extent2D {
        width: setting("WIDTH", 2560),
        height: setting("HEIGHT", 1440),
    };
    let frame_time = Duration::from_micros(setting("FRAME_MICROS", 2000));
    let want_srgb = setting("SRGB", 0) != 0;
    let default_library = if cfg!(target_os = "macos") {
        "libvulkan.1.dylib"
    } else {
        "libvulkan.so.1"
    };
    let library = CString::new(env::var("VULKAN_LIBRARY").unwrap_or(default_library.into()))
        .expect("the library path holds no NUL byte");

    // SAFETY: This program is the only user of every Vulkan object it creates, calls each command
    // with the arguments Vulkan asks for, waits for the GPU before it reuses or destroys anything
    // a submission refers to, and destroys objects before their parents. The one liberty it takes
    // is reading an image back after presenting it, as the module documentation explains.
    unsafe {
        let loader = dlopen(library.as_ptr(), RTLD_NOW);
        assert!(!loader.is_null(), "cannot open {library:?}");
        let get_instance_proc_addr = dlsym(loader, c"vkGetInstanceProcAddr".as_ptr());
        assert!(!get_instance_proc_addr.is_null(), "not a Vulkan loader");
        let entry = ash::Entry::from_static_fn(ash::StaticFn {
            get_instance_proc_addr: mem::transmute::<*mut c_void, vk::PFN_vkGetInstanceProcAddr>(
                get_instance_proc_addr,
            ),
        });

        // MoltenVK is a portability driver, which the loader only lists on request.
        let portability = entry
            .enumerate_instance_extension_properties(None)
            .unwrap()
            .iter()
            .any(|extension| {
                extension.extension_name_as_c_str() == Ok(khr::portability_enumeration::NAME)
            });
        let mut instance_extensions = vec![
            khr::surface::NAME.as_ptr(),
            ext::headless_surface::NAME.as_ptr(),
        ];
        let mut instance_flags = vk::InstanceCreateFlags::empty();
        if portability {
            instance_extensions.push(khr::portability_enumeration::NAME.as_ptr());
            instance_flags |= vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR;
        }
        let application = vk::ApplicationInfo::default()
            .application_name(c"frametrace-headless")
            .engine_name(c"Headless")
            .engine_version(vk::make_api_version(0, 1, 0, 0))
            .api_version(vk::API_VERSION_1_1);
        let instance = entry
            .create_instance(
                &vk::InstanceCreateInfo::default()
                    .application_info(&application)
                    .enabled_extension_names(&instance_extensions)
                    .flags(instance_flags),
                None,
            )
            .unwrap();

        let physical_device = *instance
            .enumerate_physical_devices()
            .unwrap()
            .first()
            .expect("a Vulkan device");
        let queue_family = instance
            .get_physical_device_queue_family_properties(physical_device)
            .iter()
            .position(|family| family.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            .expect("a graphics queue") as u32;
        let subset = instance
            .enumerate_device_extension_properties(physical_device)
            .unwrap()
            .iter()
            .any(|extension| {
                extension.extension_name_as_c_str() == Ok(khr::portability_subset::NAME)
            });
        let mut device_extensions = vec![khr::swapchain::NAME.as_ptr()];
        if subset {
            device_extensions.push(khr::portability_subset::NAME.as_ptr());
        }
        let priorities = [1.0];
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family)
            .queue_priorities(&priorities)];
        let device = instance
            .create_device(
                physical_device,
                &vk::DeviceCreateInfo::default()
                    .queue_create_infos(&queues)
                    .enabled_extension_names(&device_extensions),
                None,
            )
            .unwrap();
        let queue = device.get_device_queue(queue_family, 0);

        let surfaces = khr::surface::Instance::new(&entry, &instance);
        let surface = ext::headless_surface::Instance::new(&entry, &instance)
            .create_headless_surface(&vk::HeadlessSurfaceCreateInfoEXT::default(), None)
            .unwrap();
        let formats = surfaces
            .get_physical_device_surface_formats(physical_device, surface)
            .unwrap();
        let wanted_format = if want_srgb {
            vk::Format::B8G8R8A8_SRGB
        } else {
            vk::Format::B8G8R8A8_UNORM
        };
        let format = formats
            .iter()
            .find(|format| format.format == wanted_format)
            .expect("the surface supports the requested format");
        let capabilities = surfaces
            .get_physical_device_surface_capabilities(physical_device, surface)
            .unwrap();
        let present_modes = surfaces
            .get_physical_device_surface_present_modes(physical_device, surface)
            .unwrap();
        let present_mode = if present_modes.contains(&vk::PresentModeKHR::IMMEDIATE) {
            vk::PresentModeKHR::IMMEDIATE
        } else {
            vk::PresentModeKHR::FIFO
        };

        let swapchains = khr::swapchain::Device::new(&instance, &device);
        let swapchain = swapchains
            .create_swapchain(
                &vk::SwapchainCreateInfoKHR::default()
                    .surface(surface)
                    .min_image_count(capabilities.min_image_count.max(3))
                    .image_format(format.format)
                    .image_color_space(format.color_space)
                    .image_extent(extent)
                    .image_array_layers(1)
                    .image_usage(
                        vk::ImageUsageFlags::COLOR_ATTACHMENT
                            | vk::ImageUsageFlags::TRANSFER_SRC
                            | vk::ImageUsageFlags::TRANSFER_DST,
                    )
                    .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                    .pre_transform(capabilities.current_transform)
                    .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                    .present_mode(present_mode)
                    .clipped(true),
                None,
            )
            .unwrap();
        let images = swapchains.get_swapchain_images(swapchain).unwrap();

        let pool = device
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                    .queue_family_index(queue_family),
                None,
            )
            .unwrap();
        let commands = device
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
            .unwrap()[0];
        let acquired = device
            .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
            .unwrap();
        // One per image: a present may hold on to its semaphore until the image is acquired again.
        let rendered: Vec<vk::Semaphore> = images
            .iter()
            .map(|_| {
                device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .unwrap()
            })
            .collect();
        let done = device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .unwrap();

        let barrier = |image, from, to| {
            vk::ImageMemoryBarrier::default()
                .old_layout(from)
                .new_layout(to)
                .src_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
                .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(COLOR_RANGE)
        };
        let change_layout = |image, from, to| {
            device.cmd_pipeline_barrier(
                commands,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(image, from, to)],
            );
        };
        let begin = || {
            device
                .begin_command_buffer(
                    commands,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .unwrap();
        };
        let submit_and_wait = |wait: &[vk::Semaphore], signal: &[vk::Semaphore]| {
            device.end_command_buffer(commands).unwrap();
            let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
            let buffers = [commands];
            let mut submit = vk::SubmitInfo::default()
                .command_buffers(&buffers)
                .signal_semaphores(signal);
            if !wait.is_empty() {
                submit = submit.wait_semaphores(wait).wait_dst_stage_mask(&stages);
            }
            device.queue_submit(queue, &[submit], done).unwrap();
        };
        let wait_for_gpu = || {
            device.wait_for_fences(&[done], true, u64::MAX).unwrap();
            device.reset_fences(&[done]).unwrap();
        };

        let mut last_image = 0;
        let started = Instant::now();
        for frame in 0..frames {
            let (index, _) = swapchains
                .acquire_next_image(swapchain, u64::MAX, acquired, vk::Fence::null())
                .unwrap();
            let image = images[index as usize];

            begin();
            change_layout(
                image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            );
            device.cmd_clear_color_image(
                commands,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &vk::ClearColorValue {
                    float32: CLEAR_COLOR,
                },
                &[COLOR_RANGE],
            );
            change_layout(
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::PRESENT_SRC_KHR,
            );
            submit_and_wait(&[acquired], &[rendered[index as usize]]);

            let (wait, chains, indices) = ([rendered[index as usize]], [swapchain], [index]);
            swapchains
                .queue_present(
                    queue,
                    &vk::PresentInfoKHR::default()
                        .wait_semaphores(&wait)
                        .swapchains(&chains)
                        .image_indices(&indices),
                )
                .unwrap();
            wait_for_gpu();
            last_image = index;

            let is_spike = frame % SPIKE_INTERVAL == SPIKE_INTERVAL - 1;
            thread::sleep(frame_time + if is_spike { SPIKE } else { Duration::ZERO });
        }
        device.device_wait_idle().unwrap();
        let elapsed = started.elapsed();
        println!(
            "presented {frames} frames in {:.2} s, {:.0} frames per second",
            elapsed.as_secs_f64(),
            f64::from(frames) / elapsed.as_secs_f64()
        );

        // Read the last presented image back into host memory.
        let byte_count = u64::from(extent.width) * u64::from(extent.height) * 4;
        let readback = device
            .create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(byte_count)
                    .usage(vk::BufferUsageFlags::TRANSFER_DST),
                None,
            )
            .unwrap();
        let requirements = device.get_buffer_memory_requirements(readback);
        let visible =
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let memory_properties = instance.get_physical_device_memory_properties(physical_device);
        let memory_type = (0..memory_properties.memory_type_count)
            .find(|&index| {
                requirements.memory_type_bits & (1 << index) != 0
                    && memory_properties.memory_types[index as usize]
                        .property_flags
                        .contains(visible)
            })
            .expect("host-visible memory");
        let memory = device
            .allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(requirements.size)
                    .memory_type_index(memory_type),
                None,
            )
            .unwrap();
        device.bind_buffer_memory(readback, memory, 0).unwrap();

        let image = images[last_image as usize];
        begin();
        change_layout(
            image,
            vk::ImageLayout::PRESENT_SRC_KHR,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
        );
        device.cmd_copy_image_to_buffer(
            commands,
            image,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            readback,
            &[vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width: extent.width,
                    height: extent.height,
                    depth: 1,
                })],
        );
        submit_and_wait(&[], &[]);
        wait_for_gpu();

        let mapped = device
            .map_memory(memory, 0, byte_count, vk::MemoryMapFlags::empty())
            .unwrap();
        let pixels = core::slice::from_raw_parts(mapped.cast::<u8>(), byte_count as usize);
        fs::write(&output, bitmap(extent, pixels)).expect("the output file is writable");
        println!(
            "wrote {output}: {}x{}, format {}",
            extent.width,
            extent.height,
            format.format.as_raw()
        );

        device.free_memory(memory, None);
        device.destroy_buffer(readback, None);
        device.destroy_fence(done, None);
        for semaphore in rendered {
            device.destroy_semaphore(semaphore, None);
        }
        device.destroy_semaphore(acquired, None);
        device.destroy_command_pool(pool, None);
        swapchains.destroy_swapchain(swapchain, None);
        surfaces.destroy_surface(surface, None);
        device.destroy_device(None);
        instance.destroy_instance(None);
    }
}

/// Wraps BGRA `pixels`, top row first, in a 32-bit BMP file.
fn bitmap(extent: vk::Extent2D, pixels: &[u8]) -> Vec<u8> {
    /// Size of the file header and the info header together.
    const HEADER_SIZE: u32 = 14 + 40;

    let mut file = Vec::with_capacity(HEADER_SIZE as usize + pixels.len());
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&(HEADER_SIZE + pixels.len() as u32).to_le_bytes());
    file.extend_from_slice(&0_u32.to_le_bytes());
    file.extend_from_slice(&HEADER_SIZE.to_le_bytes());
    file.extend_from_slice(&40_u32.to_le_bytes());
    file.extend_from_slice(&(extent.width as i32).to_le_bytes());
    // A negative height marks the rows as stored top first.
    file.extend_from_slice(&(-(extent.height as i32)).to_le_bytes());
    file.extend_from_slice(&1_u16.to_le_bytes());
    file.extend_from_slice(&32_u16.to_le_bytes());
    file.extend_from_slice(&[0; 24]);
    file.extend_from_slice(pixels);
    file
}
