// Public renderer APIs accept graph implementors through crate-private marker
// bounds. Keeping those bounds private prevents downstream backend-only impls.
#![allow(private_bounds)]

use std::collections::BTreeSet;
use std::ffi::{CStr, CString, c_char};
use std::fs::File;
use std::io::BufReader;
use std::mem::DropGuard;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ash::vk;
use eros::{Context as _, IntoUnion as _, ReshapeUnion as _, context};
use glam::Vec2;
use sdl3::sys::vulkan::SDL_Vulkan_DestroySurface;
use sdl3::video::Window;
use vk_mem::Alloc as _;

use crate::env_config::EnvConfig;
use crate::shaders;
use crate::shaders::runtime::{ComputeShaderInner, GraphicsShaderInner, PrecompiledShader};

use crate::shader_watcher;
use crate::shaders::SpvBytes as _;
use crate::shaders::json::ReflectedDescriptorSetLayout;
use log::*;

pub mod debug;
pub mod error;
pub use error::*;
mod platform;

pub mod gpu_read;
pub mod gpu_write;
use gpu_write::write_to_gpu_buffer;
pub(crate) use gpu_write::{GPUWrite, PushConstantBlock};

pub mod index_buffer;
pub use index_buffer::{IndexBufferHandle, IndexBufferIndex};
use index_buffer::{IndexBufferStorage, RawIndexBuffer};

pub mod texture;
pub use texture::*;

pub mod uniform_buffer;
pub use uniform_buffer::*;

pub mod storage_buffer;
pub use storage_buffer::*;

pub mod addr;
pub use addr::*;

pub mod bindless;
pub use bindless::*;

pub mod storage_texture;
pub use storage_texture::*;

pub mod pipeline;
pub use pipeline::*;

mod graph_backend;
mod indirect;
pub mod render_graph;
// GPU-data traits and graph push markers are exposed only under render_graph.
pub use render_graph::{
    BindingResolver, BufferBinding, ComputeNode, ComputeNodeWithPush, ComputePipelineKey,
    CpuUpdatedSlot, DrawIndexedIndirectCommand, DrawNode, GpuUpdatedSlot, GraphBinding,
    GraphBindingSet, GraphFormat, GraphNode, GraphParamBindingSet, GraphPipelinePush, GraphPush,
    GraphPushPayload, GraphShaderParams, GraphTex, GraphicsIndirectPipelineKey,
    GraphicsPipelineKey, ImmutableBufferBinding, ImmutableSlot, IndexBufferSlot, LoopCount,
    OptionalNode, PendingParamBindings, PendingPush, PickingCursor, PickingNode,
    PickingPipelineKey, PlanCtx, PreparedRenderGraph, PushValues, RawBufferBinding,
    ReadBufferBinding, RenderGraph, RepeatNode, ResourcePlanner, SampledTexBinding, SingletonSlot,
    StorageTexBinding, UniformSlot, UploadNode, dispatch, draw_index_range, draw_indexed,
    draw_indexed_indirect, draw_vertex_count, optional, picking, repeat, upload,
};

pub mod egui;
pub use egui::EguiIntegration;

pub mod facet_egui;

mod picking;
use picking::PickingResources;

mod descriptor_heap;
use descriptor_heap::DescriptorHeap;

#[cfg(test)]
mod failure_cleanup_tests;

/// the Vulkan API version required by the renderer and used to create the instance
const VULKAN_API_VERSION: u32 = vk::API_VERSION_1_3;

/// enables both the validation layer and debug utils logging
pub const ENABLE_VALIDATION: bool = cfg!(debug_assertions);
/// applies MSAA-like sampling within textures
const ENABLE_SAMPLE_SHADING: bool = false;

/// Max GPU frames executing concurrently, and the length of every per-frame
/// ring: command buffers, uniform/storage buffers, descriptor sets, acquire
/// semaphores, resolve images, picking readback.
///
/// Frame N blocks in wait_semaphores until frame_timeline reaches
/// N - MAX_FRAMES_IN_FLIGHT, and nothing indexed by `flight_slot` is touched
/// before that wait, which is what makes the reuse safe.
///
/// The one slot not covered by that wait is the ping-pong history read
/// (`Gpu::previous_addr`): frame N's compute reads what frame N-1's compute
/// wrote, and the next writer of that slot is frame N+1's compute. That pair
/// is ordered by the barrier at the top of each command buffer instead — see
/// `record_command_buffer`.
const MAX_FRAMES_IN_FLIGHT: usize = 2;

/// the subresource range of a single-mip color image
const COLOR_SUBRESOURCE_RANGE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

/// Maximum MSAA sample count to use.
/// The renderer will use the best supported sample count up to this limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaxMSAASamples {
    #[default]
    Max8,
    Max4,
    Max2,
    /// No multisampling: the main pass renders straight into the single-sample
    /// image that gets blitted to the swapchain, skipping the MSAA attachment
    /// and its resolve. Worth it for 2D sprite workloads with heavy overdraw,
    /// where the multisampled color attachment is mostly bandwidth cost.
    Off,
}

/// The application's choices for [`Renderer::init`]. Environment overrides
/// arrive separately, in [`EnvConfig`].
#[derive(Debug, Clone)]
pub struct RendererConfig {
    pub enable_egui: bool,
    /// Clamped to `0.25..=1.0`.
    pub render_scale: f32,
    pub max_msaa_samples: MaxMSAASamples,
    pub needs_stencil: bool,
    /// Recompile shaders from `shaders_source_dir` when a source file changes,
    /// in any build profile. `VKR_SHADER_HOT_RELOAD` overrides this when set.
    pub shader_hot_reload: bool,
    /// Absolute path of the slang source dir the shaders were generated from;
    /// empty when there is none, which disables hot reload.
    pub shaders_source_dir: PathBuf,
}

impl Default for RendererConfig {
    fn default() -> Self {
        Self {
            enable_egui: false,
            render_scale: 1.0,
            max_msaa_samples: MaxMSAASamples::default(),
            needs_stencil: false,
            shader_hot_reload: false,
            shaders_source_dir: PathBuf::new(),
        }
    }
}

pub struct Renderer {
    // fields that are created once
    /// the environment, parsed once at startup; see `env_config`
    env: EnvConfig,
    aspect_ratio: f32,
    width: f32,
    height: f32,
    total_frames: usize,
    /// The slang source dir hot reload recompiles from; `None` when hot reload
    /// is off or there is no source dir, and pipelines use precompiled SPIR-V.
    hot_reload_source_dir: Option<PathBuf>,
    /// Watches `hot_reload_source_dir`; `None` exactly when it is.
    shader_watcher: Option<shader_watcher::ShaderChanges>,
    /// Pipelines replaced by a hot reload, kept until the frame that last used
    /// them has retired.
    old_pipelines: Vec<(
        usize,
        vk::Pipeline,
        ash::vk::PipelineLayout,
        Vec<ash::vk::DescriptorSetLayout>,
    )>,
    #[expect(unused)]
    entry: ash::Entry,
    window: Window,
    instance: ash::Instance,
    debug_ext: vk::DebugUtilsMessengerEXT,
    surface_ext: ash::khr::surface::Instance,
    debug_loader: ash::ext::debug_utils::Instance,
    surface: vk::SurfaceKHR,
    physical_device: vk::PhysicalDevice,
    physical_device_properties: vk::PhysicalDeviceProperties,
    queue_family_indices: QueueFamilyIndices,
    device: ash::Device,
    /// ManuallyDrop because Renderer has a manual Drop impl: the allocator must be
    /// destroyed after all buffers/images are freed but before destroy_device.
    allocator: std::mem::ManuallyDrop<vk_mem::Allocator>,
    debug_utils_device: ash::ext::debug_utils::Device,
    graphics_queue: vk::Queue,
    presentation_queue: vk::Queue,
    swapchain_device_ext: ash::khr::swapchain::Device,
    msaa_samples: vk::SampleCountFlags,

    // fields that change, at least in theory
    image_format: vk::Format,
    image_extent: vk::Extent2D,
    swapchain: vk::SwapchainKHR,
    swapchain_images: Vec<vk::Image>,
    swapchain_image_views: Vec<vk::ImageView>,
    depth_format: vk::Format,
    /// the multisampled color attachment, resolved into `resolve_images`
    ///
    /// None when MSAA is off, in which case the main pass renders straight
    /// into this frame's resolve image and there's nothing to resolve.
    msaa_color: Option<MsaaColorImage>,
    depth_image: vk::Image,
    depth_image_memory: vk_mem::Allocation,
    depth_image_view: vk::ImageView,

    /// resolve images for upscaling, indexed by flight_slot
    render_scale: f32,
    render_extent: vk::Extent2D,
    resolve_images: [vk::Image; MAX_FRAMES_IN_FLIGHT],
    resolve_image_memories: [vk_mem::Allocation; MAX_FRAMES_IN_FLIGHT],
    resolve_image_views: [vk::ImageView; MAX_FRAMES_IN_FLIGHT],

    command_pool: vk::CommandPool,
    command_buffers: [vk::CommandBuffer; MAX_FRAMES_IN_FLIGHT],
    /// image semaphores indexed by flight_slot
    image_available: [vk::Semaphore; MAX_FRAMES_IN_FLIGHT],
    /// render finished semaphores indexed by image_index
    /// ie, one per swapchain image, not per frame-in-flight
    render_finished: Vec<vk::Semaphore>,
    /// timeline semaphore: the graphics submit for frame N signals value N (= total_frames)
    frame_timeline: vk::Semaphore,
    /// the one looping index for every per-frame resource: command buffers,
    /// uniform/storage buffers and the descriptor sets referencing them,
    /// acquire semaphores, resolve images, picking readback, egui texture frees
    /// (0..MAX_FRAMES_IN_FLIGHT)
    flight_slot: usize,

    pipelines: PipelineStorage,
    compute_pipelines: ComputePipelineStorage,
    index_buffers: IndexBufferStorage,
    textures: TextureStorage,
    descriptor_heap: DescriptorHeap,
    storage_textures: StorageTextureStorage,
    uniform_buffers: UniformBufferStorage,
    storage_buffers: StorageBufferStorage,
    singleton_buffers: SingletonBufferStorage,

    egui: Option<EguiIntegration>,
    text_input_active: bool,

    picking: Option<PickingResources>,
    last_picked_object_id: u32,
}

/// The multisampled color attachment; only allocated when MSAA is enabled.
struct MsaaColorImage {
    image: vk::Image,
    memory: vk_mem::Allocation,
    view: vk::ImageView,
}

fn calculate_render_extent(display_extent: vk::Extent2D, render_scale: f32) -> vk::Extent2D {
    vk::Extent2D {
        width: ((display_extent.width as f32 * render_scale) as u32).max(1),
        height: ((display_extent.height as f32 * render_scale) as u32).max(1),
    }
}

fn create_resolve_images(
    allocator: &vk_mem::Allocator,
    device: &ash::Device,
    render_extent: vk::Extent2D,
    color_format: vk::Format,
) -> Result<
    (
        [vk::Image; MAX_FRAMES_IN_FLIGHT],
        [vk_mem::Allocation; MAX_FRAMES_IN_FLIGHT],
        [vk::ImageView; MAX_FRAMES_IN_FLIGHT],
    ),
    vk::Result,
> {
    let image_options = ImageOptions {
        extent: render_extent,
        format: color_format,
        tiling: vk::ImageTiling::OPTIMAL,
        usage: vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::COLOR_ATTACHMENT,
        mip_levels: 1,
        msaa_samples: vk::SampleCountFlags::TYPE_1,
    };

    let results: [_; MAX_FRAMES_IN_FLIGHT] = (0..MAX_FRAMES_IN_FLIGHT)
        .map(|_| -> Result<_, vk::Result> {
            let (image, memory) = create_vk_image(allocator, image_options)?;
            let view =
                create_image_view(device, image, color_format, vk::ImageAspectFlags::COLOR, 1)?;
            Ok((image, memory, view))
        })
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .unwrap();

    let images = results.map(|(image, _, _)| image);
    let memories = results.map(|(_, memory, _)| memory);
    let views = results.map(|(_, _, view)| view);

    Ok((images, memories, views))
}

impl Renderer {
    /// The window's width divided by its height.
    pub fn aspect_ratio(&self) -> f32 {
        self.aspect_ratio
    }

    pub fn init(window: Window, env: EnvConfig, config: RendererConfig) -> eros::Result<Self> {
        let shader_hot_reload = env.resolve_shader_hot_reload(config.shader_hot_reload);
        let has_shaders_source_dir = !config.shaders_source_dir.as_os_str().is_empty();
        let hot_reload_source_dir =
            (shader_hot_reload && has_shaders_source_dir).then_some(config.shaders_source_dir);
        let shader_watcher = match &hot_reload_source_dir {
            Some(source_dir) => Some(shader_watcher::watch(source_dir)?),
            None => None,
        };

        let render_scale = config.render_scale.clamp(0.25, 1.0);

        let (window_width, window_height) = window.size();
        let aspect_ratio = window_width as f32 / window_height as f32;

        let entry = ash::Entry::linked();

        check_required_extensions(&entry)?;
        check_required_layers(&entry)?;

        let app_info = vk::ApplicationInfo::default()
            .application_name(c"Vulkan Tutorial")
            .engine_name(c"No Engine")
            .application_version(vk::make_api_version(0, 0, 1, 0))
            .engine_version(vk::make_api_version(0, 0, 1, 0))
            .api_version(VULKAN_API_VERSION);

        let mut enabled_extension_names = vec![];
        let window_required_extensions: Vec<_> = window
            .vulkan_instance_extensions()?
            .into_iter()
            .map(|s| CString::new(s).unwrap())
            .collect();
        for name in &window_required_extensions {
            enabled_extension_names.push(name.as_ptr())
        }
        enabled_extension_names.push(ash::ext::debug_utils::NAME.as_ptr());

        for platform_instance_ext in platform::ADDITIONAL_INSTANCE_EXTENSIONS {
            enabled_extension_names.push(platform_instance_ext.as_ptr());
        }

        let create_flags = platform::instance_create_flags();

        let mut enabled_layer_names = vec![];
        for layer_name in get_required_layers() {
            enabled_layer_names.push(layer_name.as_ptr())
        }

        let mut create_info = vk::InstanceCreateInfo::default()
            .application_info(&app_info)
            .enabled_layer_names(&enabled_layer_names)
            .enabled_extension_names(&enabled_extension_names)
            .flags(create_flags);
        let mut debug_create_info = debug::build_messenger_create_info();
        if ENABLE_VALIDATION {
            create_info = create_info.push_next(&mut debug_create_info);
        }

        let instance = unsafe { entry.create_instance(&create_info, None) }
            .context("Create Vulkan instance")?;
        let (debug_loader, debug_ext) =
            debug::maybe_create_debug_messager_extension(&entry, &instance, &debug_create_info);

        let surface_ext = ash::khr::surface::Instance::new(&entry, &instance);

        let surface = window
            .vulkan_create_surface(instance.handle())
            .context("Create window surface")?;

        let (physical_device, queue_family_indices, physical_device_properties) =
            choose_physical_device(&instance, &surface_ext, surface, env.prefer_integrated_gpu)
                .context("Choose physical device")?;
        let device = create_logical_device(&instance, physical_device, &queue_family_indices)
            .context("Create logical device")?;
        let debug_utils_device = ash::ext::debug_utils::Device::new(&instance, &device);

        let allocator = {
            let mut allocator_create_info =
                vk_mem::AllocatorCreateInfo::new(&instance, &device, physical_device);
            allocator_create_info.vulkan_api_version = VULKAN_API_VERSION;
            // matches the buffer_device_address feature enabled at device creation
            allocator_create_info.flags |= vk_mem::AllocatorCreateFlags::BUFFER_DEVICE_ADDRESS;
            std::mem::ManuallyDrop::new(
                unsafe { vk_mem::Allocator::new(allocator_create_info) }
                    .context("Create memory allocator")?,
            )
        };

        let descriptor_heap =
            DescriptorHeap::new(&device).context("Create bindless descriptor heap")?;

        let msaa_samples =
            get_max_usable_sample_count(physical_device_properties, config.max_msaa_samples);

        let graphics_queue = unsafe { device.get_device_queue(queue_family_indices.graphics, 0) };
        let presentation_queue =
            unsafe { device.get_device_queue(queue_family_indices.presentation, 0) };

        let swapchain_device_ext = ash::khr::swapchain::Device::new(&instance, &device);
        let CreatedSwapchain {
            swapchain,
            image_format,
            image_extent,
        } = create_swapchain(
            &window,
            &swapchain_device_ext,
            &surface_ext,
            surface,
            physical_device,
            &queue_family_indices,
        )
        .context("Create swapchain")?;

        let swapchain_images = unsafe { swapchain_device_ext.get_swapchain_images(swapchain)? };
        let swapchain_image_views =
            create_swapchain_image_views(&device, image_format, &swapchain_images)?;
        let (image_available, render_finished, frame_timeline) =
            create_sync_objects(&device, &swapchain_images)?;

        let depth_format = find_depth_format(&instance, physical_device, config.needs_stencil);

        let egui = if config.enable_egui {
            Some(
                EguiIntegration::new(&instance, physical_device, device.clone(), image_format)
                    .context("Create egui integration")?,
            )
        } else {
            None
        };

        let command_pool = create_command_pool(&device, &queue_family_indices)?;
        let command_buffers = create_command_buffers(&device, command_pool)?;

        // Calculate scaled render extent
        let render_extent = calculate_render_extent(image_extent, render_scale);

        // Create resolve images at render_extent
        let (resolve_images, resolve_image_memories, resolve_image_views) =
            create_resolve_images(&allocator, &device, render_extent, image_format)?;

        // Color and depth buffers at render_extent (scaled resolution)
        let msaa_color = create_color_image(
            &allocator,
            &device,
            render_extent,
            image_format,
            msaa_samples,
        )?;

        let (depth_image, depth_image_memory, depth_image_view) = create_depth_buffer_image(
            &allocator,
            &device,
            command_pool,
            graphics_queue,
            render_extent,
            msaa_samples,
            depth_format,
        )?;

        let pipelines = PipelineStorage::new();
        let compute_pipelines = ComputePipelineStorage::new();
        let index_buffers = IndexBufferStorage::new();
        let textures = TextureStorage::new();
        let uniform_buffers = UniformBufferStorage::new();
        let storage_buffers = StorageBufferStorage::new();
        let singleton_buffers = SingletonBufferStorage::new();

        Ok(Self {
            env,
            aspect_ratio,
            width: window_width as f32,
            height: window_height as f32,
            total_frames: 0,
            hot_reload_source_dir,
            shader_watcher,
            old_pipelines: vec![],
            window: window.clone(),
            entry,
            instance,
            debug_ext,
            surface_ext,
            debug_loader,
            surface,
            physical_device,
            physical_device_properties,
            queue_family_indices,
            device,
            allocator,
            debug_utils_device,
            graphics_queue,
            presentation_queue,
            swapchain_device_ext,
            msaa_samples,
            image_format,
            image_extent,
            swapchain,
            swapchain_images,
            swapchain_image_views,
            depth_format,
            msaa_color,
            depth_image,
            depth_image_memory,
            depth_image_view,
            render_scale,
            render_extent,
            resolve_images,
            resolve_image_memories,
            resolve_image_views,
            command_pool,
            command_buffers,
            image_available,
            render_finished,
            frame_timeline,
            flight_slot: 0,

            pipelines,
            compute_pipelines,
            index_buffers,
            textures,
            descriptor_heap,
            storage_textures: StorageTextureStorage::new(),
            uniform_buffers,
            storage_buffers,
            singleton_buffers,
            egui,
            picking: None,
            last_picked_object_id: 0,
            text_input_active: false,
        })
    }

    fn renderer_pipeline<D, P>(&self, handle: &PipelineHandle<D, P>) -> &RendererPipeline {
        self.pipelines.get(handle)
    }

    fn set_debug_name<T: vk::Handle>(&self, object: T, name: &str) {
        let c_name = CString::new(name).unwrap();
        let name_info = vk::DebugUtilsObjectNameInfoEXT::default()
            .object_handle(object)
            .object_name(&c_name);
        unsafe {
            self.debug_utils_device
                .set_debug_utils_object_name(&name_info)
                .ok();
        }
    }

    /// Create an sRGB, REPEAT-wrapped texture from a single image.
    pub fn create_texture(
        &mut self,
        source_file_name: impl Into<String>,
        image: RgbaPixels<'_>,
        texture_filter: TextureFilter,
    ) -> eros::Result<TextureHandle, TextureErrors> {
        self.create_texture_with_options(
            source_file_name,
            image,
            TextureOptions {
                sampler: SamplerOptions {
                    filter: texture_filter,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    }

    /// Create a texture with explicit image and sampler options
    ///
    /// The result is single-level with no mips, like [`Self::create_texture`].
    pub fn create_texture_with_options(
        &mut self,
        source_file_name: impl Into<String>,
        image: RgbaPixels<'_>,
        options: TextureOptions,
    ) -> eros::Result<TextureHandle, TextureErrors> {
        let extent = vk::Extent2D::default()
            .width(image.width())
            .height(image.height());

        self.create_texture_with_mips(
            source_file_name,
            texture_format(options.color_space),
            extent,
            &[image.bytes()],
            options.sampler,
        )
    }

    /// Create a texture from pre-baked mip level data, such as from a KTX2 file.
    ///
    /// `mip_data` must contain one entry per mip level, level 0 (largest) first;
    /// the extent of level `i` is derived as `(extent >> i).max(1)`, and each
    /// level's byte length must match that extent in `format`'s block layout.
    pub fn create_texture_with_mips(
        &mut self,
        source_file_name: impl Into<String>,
        format: vk::Format,
        extent: vk::Extent2D,
        mip_data: &[&[u8]],
        sampler_options: SamplerOptions,
    ) -> eros::Result<TextureHandle, TextureErrors> {
        let source_file_name = source_file_name.into();
        let texture = self
            .create_texture_from_levels(
                source_file_name.clone(),
                format,
                extent,
                mip_data,
                sampler_options,
            )
            .with_context(|| {
                format!(
                    "Create texture {source_file_name} ({format:?} {}x{}, {} mip levels)",
                    extent.width,
                    extent.height,
                    mip_data.len()
                )
            })?;

        let handle = self.register_texture(texture).union()?;

        Ok(handle)
    }

    fn register_texture(&mut self, texture: Texture) -> Result<TextureHandle, BindlessHeapFull> {
        let bindless_slot = match self.descriptor_heap.insert_texture(&self.device, &texture) {
            Ok(bindless_slot) => bindless_slot,
            Err(error) => {
                // the texture isn't in the slab yet, so nothing else would ever free it
                // if the heap turns out to be full
                self.destroy_texture(texture);
                return Err(error);
            }
        };

        Ok(self.textures.add(texture, bindless_slot))
    }

    fn create_texture_from_levels(
        &self,
        source_file_name: String,
        format: vk::Format,
        extent: vk::Extent2D,
        levels: &[&[u8]],
        sampler_options: SamplerOptions,
    ) -> eros::Result<Texture, TextureErrors> {
        let (texture_image, texture_image_memory) =
            self.upload_texture_levels(&source_file_name, format, extent, levels)?;

        let mip_levels = levels.len() as u32;
        let texture_image_view = create_image_view(
            &self.device,
            texture_image,
            format,
            vk::ImageAspectFlags::COLOR,
            mip_levels,
        )
        .union()?;

        let texture_sampler = create_texture_sampler(
            &self.device,
            self.physical_device_properties,
            sampler_options,
            mip_levels,
        )
        .union()?;

        Ok(Texture {
            source_file_name,
            image: texture_image,
            image_ownership: texture::ImageOwnership::Owned(texture_image_memory),
            mip_levels,
            image_view: texture_image_view,
            sampler: texture_sampler,
            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        })
    }

    /// Stages every mip level into one buffer, and copies them into a fresh
    /// image, which is left in `SHADER_READ_ONLY_OPTIMAL`.
    ///
    /// Every extent/format/level check runs first, before any Vulkan call.
    fn upload_texture_levels(
        &self,
        texture: &str,
        format: vk::Format,
        extent: vk::Extent2D,
        levels: &[&[u8]],
    ) -> eros::Result<(vk::Image, vk_mem::Allocation), TextureErrors> {
        let block = texture::validate_texture_levels(texture, format, extent, levels).widen()?;
        let mip_levels = levels.len() as u32;

        // vkCmdCopyBufferToImage requires each region's bufferOffset to be
        // a multiple of the texel block size and of 4
        let offset_alignment = (block.block_bytes as u64).max(4);
        let mut level_offsets = Vec::with_capacity(levels.len());
        let mut buffer_size: u64 = 0;
        for level in levels {
            let offset = buffer_size.next_multiple_of(offset_alignment);
            level_offsets.push(offset);
            buffer_size = offset + level.len() as u64;
        }

        let (staging_buffer, mut staging_buffer_memory) = create_memory_buffer(
            &self.allocator,
            buffer_size,
            vk::BufferUsageFlags::TRANSFER_SRC,
            BufferMemory::Staging,
        )
        .union()?;

        unsafe {
            let mapped_dst = self
                .allocator
                .map_memory(&mut staging_buffer_memory)
                .union()?;
            for (level, &offset) in levels.iter().zip(&level_offsets) {
                std::ptr::copy_nonoverlapping(
                    level.as_ptr(),
                    mapped_dst.add(offset as usize),
                    level.len(),
                );
            }
            self.allocator.unmap_memory(&mut staging_buffer_memory);
        }

        let image_options = ImageOptions {
            extent,
            format,
            tiling: vk::ImageTiling::OPTIMAL,
            // no TRANSFER_SRC: the levels are uploaded directly, never blitted
            usage: vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
            mip_levels,
            msaa_samples: vk::SampleCountFlags::TYPE_1,
        };
        let (vk_image, image_memory) = create_vk_image(&self.allocator, image_options).union()?;

        transition_image_layout(
            &self.device,
            self.command_pool,
            self.graphics_queue,
            vk_image,
            format,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            mip_levels,
        )
        .union()?;

        let regions: Vec<vk::BufferImageCopy> = level_offsets
            .iter()
            .enumerate()
            .map(|(i, &offset)| {
                let image_subresource = vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .mip_level(i as u32)
                    .base_array_layer(0)
                    .layer_count(1);

                let level_extent = mip_extent(extent, i);

                vk::BufferImageCopy::default()
                    .buffer_offset(offset)
                    .buffer_row_length(0)
                    .buffer_image_height(0)
                    .image_subresource(image_subresource)
                    .image_offset(vk::Offset3D::default())
                    .image_extent(level_extent.into())
            })
            .collect();

        copy_buffer_to_image(
            &self.device,
            self.command_pool,
            self.graphics_queue,
            staging_buffer,
            vk_image,
            &regions,
        )
        .union()?;

        transition_image_layout(
            &self.device,
            self.command_pool,
            self.graphics_queue,
            vk_image,
            format,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            mip_levels,
        )
        .union()?;

        unsafe {
            self.allocator
                .destroy_buffer(staging_buffer, &mut staging_buffer_memory);
        }

        Ok((vk_image, image_memory))
    }

    fn destroy_texture(&mut self, texture: Texture) {
        unsafe {
            self.device.destroy_sampler(texture.sampler, None);
            self.device.destroy_image_view(texture.image_view, None);
            if let texture::ImageOwnership::Owned(mut allocation) = texture.image_ownership {
                self.allocator.destroy_image(texture.image, &mut allocation);
            }
        }
    }

    fn destroy_storage_texture(&mut self, mut storage_texture: storage_texture::StorageTexture) {
        unsafe {
            self.device
                .destroy_image_view(storage_texture.image_view, None);
            self.allocator
                .destroy_image(storage_texture.image, &mut storage_texture.image_memory);
        }
    }

    fn register_storage_texture(
        &mut self,
        storage_texture: storage_texture::StorageTexture,
    ) -> Result<StorageTextureHandle, BindlessHeapFull> {
        let bindless_slot = match self
            .descriptor_heap
            .insert_storage_image(&self.device, storage_texture.image_view)
        {
            Ok(bindless_slot) => bindless_slot,
            Err(error) => {
                // the texture isn't in the slab yet, so nothing else would ever free it
                // if the heap turns out to be full
                self.destroy_storage_texture(storage_texture);
                return Err(error);
            }
        };

        Ok(self.storage_textures.add(storage_texture, bindless_slot))
    }

    #[context("Create {width}x{height} {format:?} storage texture")]
    pub fn create_storage_texture(
        &mut self,
        width: u32,
        height: u32,
        format: vk::Format,
    ) -> eros::Result<StorageTextureHandle, StorageTextureErrors> {
        texture::validate_texture_extent(
            || format!("{format:?} storage texture"),
            vk::Extent2D { width, height },
        )
        .union()?;

        let (image, image_memory) = create_vk_image(
            &self.allocator,
            ImageOptions {
                extent: vk::Extent2D { width, height },
                format,
                tiling: vk::ImageTiling::OPTIMAL,
                usage: vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_DST,
                mip_levels: 1,
                msaa_samples: vk::SampleCountFlags::TYPE_1,
            },
        )
        .union()?;

        transition_image_layout(
            &self.device,
            self.command_pool,
            self.graphics_queue,
            image,
            format,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::GENERAL,
            1,
        )
        .union()?;

        let image_view =
            create_image_view(&self.device, image, format, vk::ImageAspectFlags::COLOR, 1)
                .union()?;

        let storage_texture = storage_texture::StorageTexture {
            image,
            image_memory,
            image_view,
            format,
            width,
            height,
        };

        self.register_storage_texture(storage_texture).union()
    }

    /// Create a sampled TextureHandle that aliases the same image as the given storage texture.
    /// The image stays in GENERAL layout (valid for both storage and sampled access).
    pub fn storage_texture_as_sampled(
        &mut self,
        storage_texture_handle: &StorageTextureHandle,
    ) -> eros::Result<TextureHandle, HeapResourceErrors> {
        let st = self.storage_textures.get(storage_texture_handle);

        let image_view = create_image_view(
            &self.device,
            st.image,
            st.format,
            vk::ImageAspectFlags::COLOR,
            1,
        )
        .union()?;

        let sampler = create_texture_sampler(
            &self.device,
            self.physical_device_properties,
            SamplerOptions::default(),
            1,
        )
        .union()?;

        let texture = texture::Texture {
            source_file_name: "storage_texture_sampled_alias".to_string(),
            image: st.image,
            image_ownership: texture::ImageOwnership::Aliased,
            image_view,
            sampler,
            mip_levels: 1,
            image_layout: vk::ImageLayout::GENERAL,
        };

        let handle = self.register_texture(texture).union()?;

        Ok(handle)
    }

    pub fn clear_storage_texture(
        &self,
        handle: &StorageTextureHandle,
    ) -> eros::Result<(), (vk::Result,)> {
        let st = self.storage_textures.get(handle);

        let command_buffer = begin_single_time_commands(&self.device, self.command_pool).union()?;

        let subresource_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);

        unsafe {
            self.device.cmd_clear_color_image(
                command_buffer,
                st.image,
                vk::ImageLayout::GENERAL,
                &vk::ClearColorValue {
                    float32: Default::default(),
                },
                &[subresource_range],
            );
        }

        end_single_time_commands(
            &self.device,
            self.command_pool,
            self.graphics_queue,
            command_buffer,
        )
        .union()?;

        Ok(())
    }

    /// Upload CPU data to a storage texture via a staging buffer.
    /// The texture must already be in GENERAL layout (as created by `create_storage_texture`).
    pub fn write_storage_texture<T: GPUWrite>(
        &self,
        handle: &StorageTextureHandle,
        data: &[T],
    ) -> eros::Result<(), (vk::Result,)> {
        let st = self.storage_textures.get(handle);
        let buffer_size = std::mem::size_of_val(data) as u64;

        let (staging_buffer, mut staging_buffer_memory) = create_memory_buffer(
            &self.allocator,
            buffer_size,
            vk::BufferUsageFlags::TRANSFER_SRC,
            BufferMemory::Staging,
        )
        .union()?;

        unsafe { write_to_gpu_buffer(&self.allocator, &mut staging_buffer_memory, data).union()? };

        let command_buffer = begin_single_time_commands(&self.device, self.command_pool).union()?;

        // Transition GENERAL -> TRANSFER_DST_OPTIMAL
        let subresource_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);

        let barrier_to_transfer = vk::ImageMemoryBarrier2::default()
            .old_layout(vk::ImageLayout::GENERAL)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(st.image)
            .subresource_range(subresource_range)
            .src_stage_mask(vk::PipelineStageFlags2::NONE)
            .src_access_mask(vk::AccessFlags2::NONE)
            .dst_stage_mask(vk::PipelineStageFlags2::COPY)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE);

        cmd_barrier2(&self.device, command_buffer, &[barrier_to_transfer]);

        // Copy buffer to image
        let image_subresource = vk::ImageSubresourceLayers::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .mip_level(0)
            .base_array_layer(0)
            .layer_count(1);

        let extent = vk::Extent2D {
            width: st.width,
            height: st.height,
        };

        let region = vk::BufferImageCopy::default()
            .buffer_offset(0)
            .buffer_row_length(0)
            .buffer_image_height(0)
            .image_subresource(image_subresource)
            .image_offset(vk::Offset3D::default())
            .image_extent(extent.into());

        unsafe {
            self.device.cmd_copy_buffer_to_image(
                command_buffer,
                staging_buffer,
                st.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
        }

        // Transition TRANSFER_DST_OPTIMAL -> GENERAL
        let barrier_to_general = vk::ImageMemoryBarrier2::default()
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::GENERAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(st.image)
            .subresource_range(subresource_range)
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_READ);

        cmd_barrier2(&self.device, command_buffer, &[barrier_to_general]);

        end_single_time_commands(
            &self.device,
            self.command_pool,
            self.graphics_queue,
            command_buffer,
        )
        .union()?;

        unsafe {
            self.allocator
                .destroy_buffer(staging_buffer, &mut staging_buffer_memory);
        }

        Ok(())
    }

    #[context("Create uniform buffer of {}", std::any::type_name::<T>())]
    pub fn create_uniform_buffer<T: GPUWrite>(
        &mut self,
    ) -> eros::Result<UniformBufferHandle<T>, (vk::Result,)> {
        self.create_uniform_buffer_sized(std::mem::size_of::<T>() as u64)
    }

    /// A uniform buffer for an already-packed payload of exactly `byte_size`
    /// bytes per frame, such as one written by the render graph from bytes.
    #[context("Create uniform buffer of {byte_size} bytes")]
    pub fn create_uniform_buffer_bytes(
        &mut self,
        byte_size: u64,
    ) -> eros::Result<UniformBufferHandle<UniformBytes>, (EmptyUniformBuffer, vk::Result)> {
        eros::ensure!(byte_size != 0, EmptyUniformBuffer);

        self.create_uniform_buffer_sized(byte_size).widen()
    }

    fn create_uniform_buffer_sized<T>(
        &mut self,
        buffer_size: u64,
    ) -> eros::Result<UniformBufferHandle<T>, (vk::Result,)> {
        let mut buffers_per_frame: [Option<RawUniformBuffer>; MAX_FRAMES_IN_FLIGHT] =
            [const { None }; MAX_FRAMES_IN_FLIGHT];
        #[expect(clippy::needless_range_loop)]
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            let (buffer, allocation) = create_memory_buffer(
                &self.allocator,
                buffer_size,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                BufferMemory::PersistentlyMapped,
            )
            .union()?;

            let mapped_mem = self.allocator.get_allocation_info(&allocation).mapped_data;

            buffers_per_frame[i] = Some(RawUniformBuffer {
                buffer,
                byte_size: buffer_size,
                allocation,
                mapped_mem,
            });
        }
        let buffers_per_frame = buffers_per_frame.map(Option::unwrap);

        let handle = self.uniform_buffers.add(buffers_per_frame);

        Ok(handle)
    }

    #[expect(dead_code)]
    fn drop_uniform_buffer<T>(&mut self, uniform_buffer: UniformBufferHandle<T>) {
        let buffers_per_frame = self.uniform_buffers.take(uniform_buffer);
        for raw_uniform_buffer in buffers_per_frame {
            self.destroy_uniform_buffer(raw_uniform_buffer);
        }
    }

    fn destroy_uniform_buffer(&mut self, mut uniform_buffer: RawUniformBuffer) {
        unsafe {
            self.allocator
                .destroy_buffer(uniform_buffer.buffer, &mut uniform_buffer.allocation);
        }
    }

    #[context("Create cpu-updated buffer of {len} {}", std::any::type_name::<T>())]
    pub fn create_cpu_updated_buffer<T: GPUWrite>(
        &mut self,
        len: u32,
    ) -> eros::Result<CpuUpdatedBufferHandle<T>, (vk::Result,)> {
        let buffers_per_frame = self.create_storage_buffers_per_frame::<T>(len).union()?;

        Ok(self
            .storage_buffers
            .add(buffers_per_frame, len, element_stride_of::<T>()))
    }

    #[context("Create immutable buffer of {len} {}", std::any::type_name::<T>())]
    pub fn create_immutable_buffer<T: GPUWrite>(
        &mut self,
        len: u32,
    ) -> eros::Result<ImmutableBufferHandle<T>, (vk::Result,)> {
        let buffers_per_frame = self.create_storage_buffers_per_frame::<T>(len).union()?;

        Ok(self
            .storage_buffers
            .add_immutable(buffers_per_frame, len, element_stride_of::<T>()))
    }

    /// Create and initialize an indirect argument buffer.
    pub fn create_indirect_buffer(
        &mut self,
        commands: &[DrawIndexedIndirectCommand],
    ) -> eros::Result<ImmutableBufferHandle<DrawIndexedIndirectCommand>, IndirectBufferErrors> {
        let len = u32::try_from(commands.len()).union()?;
        let mut buffer = self.create_immutable_buffer(len).widen()?;
        self.write_immutable_all_frames(&mut buffer, commands);

        Ok(buffer)
    }

    #[context("Create gpu-updated buffer of {len} {}", std::any::type_name::<T>())]
    pub fn create_gpu_updated_buffer<T: GPUWrite>(
        &mut self,
        len: u32,
    ) -> eros::Result<GpuUpdatedBufferHandle<T>, (vk::Result,)> {
        let buffers_per_frame = self.create_storage_buffers_per_frame::<T>(len).union()?;

        Ok(self
            .storage_buffers
            .add_gpu_updated(buffers_per_frame, len, element_stride_of::<T>()))
    }

    #[context("Create singleton buffer of {} {}", data.len(), std::any::type_name::<T>())]
    pub fn create_singleton_buffer<T: GPUWrite>(
        &mut self,
        data: &[T],
    ) -> eros::Result<SingletonBufferHandle<T>, SingletonBufferErrors> {
        let len = u32::try_from(data.len()).union()?;
        eros::ensure!(len != 0, EmptySingletonBuffer);

        let raw_storage_buffer = self.create_raw_storage_buffer::<T>(len).union()?;
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                raw_storage_buffer.mapped_mem as *mut T,
                data.len(),
            );
        }

        Ok(self
            .singleton_buffers
            .add(raw_storage_buffer, len, element_stride_of::<T>()))
    }

    /// A singleton buffer uploaded from already-packed elements of
    /// `element_stride` bytes each, such as a plain-data host's vertices.
    /// `bytes` must hold a whole, nonzero number of elements.
    pub fn create_singleton_buffer_bytes(
        &mut self,
        bytes: &[u8],
        element_stride: u32,
    ) -> eros::Result<SingletonBufferHandle<BufferBytes>, BufferBytesErrors> {
        let len = element_count_of_bytes(bytes, element_stride).widen()?;
        let raw_storage_buffer = self
            .create_raw_storage_buffer_sized(bytes.len() as u64)
            .union()?;
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                raw_storage_buffer.mapped_mem.cast(),
                bytes.len(),
            );
        }

        Ok(self
            .singleton_buffers
            .add(raw_storage_buffer, len, element_stride))
    }

    /// An immutable buffer whose every flight slot starts as `bytes`: a whole,
    /// nonzero number of `element_stride`-byte elements.
    pub fn create_immutable_buffer_bytes(
        &mut self,
        bytes: &[u8],
        element_stride: u32,
    ) -> eros::Result<ImmutableBufferHandle<BufferBytes>, BufferBytesErrors> {
        let len = element_count_of_bytes(bytes, element_stride).widen()?;
        let buffers_per_frame = self
            .create_storage_buffers_per_frame_sized(bytes.len() as u64)
            .union()?;
        let handle = self
            .storage_buffers
            .add_immutable(buffers_per_frame, len, element_stride);
        self.storage_buffers
            .copy_bytes_all_frames(handle.index(), bytes)
            .union()?;

        Ok(handle)
    }

    /// A CPU-updated buffer of `len` elements of `element_stride` bytes, for
    /// graph uploads of already-packed bytes. Initialize it with
    /// [`Renderer::write_cpu_updated_bytes_all_frames`].
    pub fn create_cpu_updated_buffer_bytes(
        &mut self,
        len: u32,
        element_stride: u32,
    ) -> eros::Result<CpuUpdatedBufferHandle<BufferBytes>, BufferBytesErrors> {
        let byte_size = byte_size_of_elements(len, element_stride).union()?;
        let buffers_per_frame = self
            .create_storage_buffers_per_frame_sized(byte_size)
            .union()?;

        Ok(self
            .storage_buffers
            .add(buffers_per_frame, len, element_stride))
    }

    /// A GPU-updated buffer of `len` elements of `element_stride` bytes.
    /// Initialize it with [`Renderer::write_gpu_updated_bytes_all_frames`].
    pub fn create_gpu_updated_buffer_bytes(
        &mut self,
        len: u32,
        element_stride: u32,
    ) -> eros::Result<GpuUpdatedBufferHandle<BufferBytes>, BufferBytesErrors> {
        let byte_size = byte_size_of_elements(len, element_stride).union()?;
        let buffers_per_frame = self
            .create_storage_buffers_per_frame_sized(byte_size)
            .union()?;

        Ok(self
            .storage_buffers
            .add_gpu_updated(buffers_per_frame, len, element_stride))
    }

    /// Setup-time initialization of the leading elements of every flight
    /// slot. `bytes` must be whole elements that fit the buffer.
    pub fn write_cpu_updated_bytes_all_frames(
        &mut self,
        buf: &mut CpuUpdatedBufferHandle<BufferBytes>,
        bytes: &[u8],
    ) -> eros::Result<(), BufferBytesWriteErrors> {
        check_initial_bytes(bytes, buf.len(), buf.element_stride()).union()?;

        self.storage_buffers
            .copy_bytes_all_frames(buf.index(), bytes)
            .union()
    }

    /// Setup-time initialization of the leading elements of every flight
    /// slot; the only CPU write path a GPU-updated buffer has, safe because
    /// nothing is in flight yet. `bytes` must be whole elements that fit.
    pub fn write_gpu_updated_bytes_all_frames(
        &mut self,
        buf: &mut GpuUpdatedBufferHandle<BufferBytes>,
        bytes: &[u8],
    ) -> eros::Result<(), BufferBytesWriteErrors> {
        check_initial_bytes(bytes, buf.len(), buf.element_stride()).union()?;

        self.storage_buffers
            .copy_bytes_all_frames(buf.index(), bytes)
            .union()
    }

    fn create_storage_buffers_per_frame<T: GPUWrite>(
        &mut self,
        len: u32,
    ) -> Result<[RawStorageBuffer; MAX_FRAMES_IN_FLIGHT], vk::Result> {
        self.create_storage_buffers_per_frame_sized(len as u64 * size_of::<T>() as u64)
    }

    fn create_storage_buffers_per_frame_sized(
        &mut self,
        buffer_size: u64,
    ) -> Result<[RawStorageBuffer; MAX_FRAMES_IN_FLIGHT], vk::Result> {
        let mut buffers_per_frame: [Option<RawStorageBuffer>; MAX_FRAMES_IN_FLIGHT] =
            [const { None }; MAX_FRAMES_IN_FLIGHT];
        #[expect(clippy::needless_range_loop)]
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            buffers_per_frame[i] = Some(self.create_raw_storage_buffer_sized(buffer_size)?);
        }

        Ok(buffers_per_frame.map(Option::unwrap))
    }

    fn create_raw_storage_buffer<T: GPUWrite>(
        &mut self,
        len: u32,
    ) -> Result<RawStorageBuffer, vk::Result> {
        self.create_raw_storage_buffer_sized(len as u64 * size_of::<T>() as u64)
    }

    fn create_raw_storage_buffer_sized(
        &mut self,
        buffer_size: u64,
    ) -> Result<RawStorageBuffer, vk::Result> {
        let (buffer, allocation) = create_memory_buffer(
            &self.allocator,
            buffer_size,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                | vk::BufferUsageFlags::INDIRECT_BUFFER,
            BufferMemory::PersistentlyMapped,
        )?;

        let mapped_mem = self.allocator.get_allocation_info(&allocation).mapped_data;

        let device_address = unsafe {
            self.device
                .get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(buffer))
        };
        debug_assert_ne!(device_address, 0);

        Ok(RawStorageBuffer {
            buffer,
            byte_size: buffer_size,
            graph_upload: false,
            allocation,
            mapped_mem,
            device_address,
        })
    }

    pub fn singleton_addr<T>(
        &self,
        singleton_buffer: &SingletonBufferHandle<T>,
    ) -> ImmutableAddr<T> {
        self.singleton_buffers.addr(singleton_buffer)
    }

    pub fn singleton_addr_at<T>(
        &self,
        singleton_buffer: &SingletonBufferHandle<T>,
        index: u32,
    ) -> ImmutableAddr<T> {
        self.singleton_buffers.element_addr(singleton_buffer, index)
    }

    pub fn write_cpu_updated_all_frames<T: GPUWrite>(
        &mut self,
        buf: &mut CpuUpdatedBufferHandle<T>,
        data: &[T],
    ) {
        debug_assert!(data.len() <= buf.len() as usize);
        let len = data.len().min(buf.len() as usize);
        for frame in 0..MAX_FRAMES_IN_FLIGHT {
            let mapped = self.storage_buffers.get_mapped_mem_for_frame(buf, frame);
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), mapped, len);
            }
        }
    }

    pub fn write_immutable_all_frames<T: GPUWrite>(
        &mut self,
        buf: &mut ImmutableBufferHandle<T>,
        data: &[T],
    ) {
        debug_assert!(data.len() <= buf.len() as usize);
        let len = data.len().min(buf.len() as usize);

        for frame in 0..MAX_FRAMES_IN_FLIGHT {
            let mapped = self
                .storage_buffers
                .get_mapped_mem_for_frame_immutable(buf, frame);
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), mapped, len);
            }
        }
    }

    /// setup-time initialization for a GPU-updated buffer; its only CPU write
    /// path, safe because nothing is in flight yet
    pub fn write_gpu_updated_all_frames<T: GPUWrite>(
        &mut self,
        buf: &mut GpuUpdatedBufferHandle<T>,
        data: &[T],
    ) {
        debug_assert!(data.len() <= buf.len() as usize);
        let len = data.len().min(buf.len() as usize);
        for frame in 0..MAX_FRAMES_IN_FLIGHT {
            let mapped = self
                .storage_buffers
                .get_mapped_mem_for_frame_gpu_updated(buf, frame);
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), mapped, len);
            }
        }
    }

    #[expect(dead_code)]
    fn drop_storage_buffer<T>(&mut self, storage_buffer: CpuUpdatedBufferHandle<T>) {
        let buffers_per_frame = self.storage_buffers.take(storage_buffer);
        for raw_storage_buffer in buffers_per_frame {
            self.destroy_storage_buffer(raw_storage_buffer);
        }
    }

    #[expect(dead_code)]
    fn drop_immutable_buffer<T>(&mut self, immutable_buffer: ImmutableBufferHandle<T>) {
        let buffers_per_frame = self.storage_buffers.take_immutable(immutable_buffer);
        for raw_storage_buffer in buffers_per_frame {
            self.destroy_storage_buffer(raw_storage_buffer);
        }
    }

    #[expect(dead_code)]
    fn drop_singleton_buffer<T>(&mut self, singleton_buffer: SingletonBufferHandle<T>) {
        let raw_storage_buffer = self.singleton_buffers.take(singleton_buffer);
        self.destroy_storage_buffer(raw_storage_buffer);
    }

    #[expect(dead_code)]
    fn drop_gpu_updated_buffer<T>(&mut self, gpu_updated_buffer: GpuUpdatedBufferHandle<T>) {
        let buffers_per_frame = self.storage_buffers.take_gpu_updated(gpu_updated_buffer);
        for raw_storage_buffer in buffers_per_frame {
            self.destroy_storage_buffer(raw_storage_buffer);
        }
    }

    fn destroy_storage_buffer(&mut self, mut storage_buffer: RawStorageBuffer) {
        unsafe {
            self.allocator
                .destroy_buffer(storage_buffer.buffer, &mut storage_buffer.allocation);
        }
    }

    pub fn stencil_support(&self) -> Option<StencilSupport> {
        has_stencil_component(self.depth_format).then_some(StencilSupport(()))
    }

    pub fn create_pipeline<K: GraphicsDrawCall, P: PushSlot>(
        &mut self,
        config: PipelineConfig<K, P>,
    ) -> eros::Result<PipelineHandle<K, P>, PipelineErrors> {
        let shader = config.shader.inner().source_file_name().to_owned();
        let pipeline = self
            .init_pipeline(config)
            .with_context(|| format!("Create pipeline for {shader}"))?;
        let handle = self.pipelines.add(pipeline);

        Ok(handle)
    }

    /// Upload `indices` into a device-local index buffer for indexed draws.
    /// `vertex_count` is the length of the vertex buffer that the indices
    /// point into; the shader pulls the vertices themselves through an address.
    ///
    /// Empty indices and a zero vertex count are always rejected. Debug builds
    /// also reject any index `>= vertex_count`; release builds skip that scan.
    /// Index buffers live until renderer teardown.
    #[context(
        "Create index buffer of {} indices into {vertex_count} vertices",
        indices.len()
    )]
    pub fn create_index_buffer(
        &mut self,
        indices: &[u32],
        vertex_count: u32,
    ) -> eros::Result<IndexBufferHandle, IndexBufferErrors> {
        index_buffer::validate_indices(indices, vertex_count, cfg!(debug_assertions)).union()?;

        let (buffer, allocation) = upload_index_buffer(
            &self.allocator,
            &self.device,
            self.command_pool,
            self.graphics_queue,
            indices,
        )
        .union()?;

        Ok(self.index_buffers.add(RawIndexBuffer {
            buffer,
            allocation,
            index_count: indices.len() as u32,
        }))
    }

    #[expect(dead_code)]
    fn drop_index_buffer(&mut self, index_buffer: IndexBufferHandle) {
        let mut raw_index_buffer = self.index_buffers.take(index_buffer);
        unsafe {
            self.allocator
                .destroy_buffer(raw_index_buffer.buffer, &mut raw_index_buffer.allocation);
        }
    }

    pub fn create_picking_pipeline(
        &mut self,
        picking_config: PipelineConfig<Graphics, NoPush>,
    ) -> eros::Result<PickingPipelineHandle, PipelineErrors> {
        let shader = picking_config.shader.inner().source_file_name().to_owned();

        self.init_picking_pipeline(picking_config)
            .with_context(|| format!("Create picking pipeline for {shader}"))
    }

    fn init_picking_pipeline(
        &mut self,
        picking_config: PipelineConfig<Graphics, NoPush>,
    ) -> eros::Result<PickingPipelineHandle, PipelineErrors> {
        let picking_shader = picking_config.shader.inner();
        let layout_bindings = picking_shader.layout_bindings();
        let uniform_buffers_in_layout_frame_order: Vec<&[RawUniformBuffer; MAX_FRAMES_IN_FLIGHT]> =
            picking_config
                .uniform_buffer_handles
                .iter()
                .map(|raw_handle| self.uniform_buffers.get_raw(raw_handle))
                .collect();

        // Picking pipelines bind no descriptor textures or storage images;
        // picking shaders sample through bindless handles instead. Validated
        // before initializing PickingResources or allocating pipeline objects.
        reject_picking_descriptor_images(
            picking_shader.source_file_name(),
            picking_config.texture_handles.len(),
            picking_config.storage_texture_handles.len(),
        )
        .union()?;
        validate_pipeline_resources(
            picking_shader.source_file_name(),
            &layout_bindings,
            &uniform_frame_byte_sizes(&uniform_buffers_in_layout_frame_order),
            0,
            0,
        )
        .union()?;

        // Lazily initialize picking resources on first use
        if self.picking.is_none() {
            self.picking = Some(
                PickingResources::init(&self.allocator, &self.device, self.render_extent)
                    .union()?,
            );
        }

        let device = &self.device;
        let picking_pipeline_layout = ShaderPipelineLayout::create_from_atlas(
            device,
            self.descriptor_heap.layout(),
            picking_shader,
            self.hot_reload_source_dir.as_deref(),
        )
        .widen()?;
        let picking_pipeline_layout = DropGuard::new(picking_pipeline_layout, |layout| unsafe {
            destroy_pipeline_layout_objects(
                device,
                layout.pipeline_layout,
                &layout.descriptor_set_layouts,
            );
        });

        // picking renders ids into a uint target with no depth attachment, so
        // blending is meaningless and the depth-stencil state is ignored
        // entirely (depth_write is set false as the honest value)
        let picking_raster_state = RasterState {
            blend: BlendMode::Opaque,
            depth_test: DepthCompare::Disabled,
            depth_write: false,
            ..Default::default()
        };
        let picking_pipeline = create_graphics_pipeline(
            device,
            picking::PICKING_FORMAT,
            None, // no depth attachment for picking
            vk::SampleCountFlags::TYPE_1,
            &picking_pipeline_layout,
            &picking_raster_state,
        )
        .union()?;
        let picking_pipeline = DropGuard::new(picking_pipeline, |pipeline| unsafe {
            device.destroy_pipeline(pipeline, None);
        });

        let descriptor_pool = create_descriptor_pool(device, &picking_pipeline_layout).union()?;
        let descriptor_pool = DropGuard::new(descriptor_pool, |pool| unsafe {
            device.destroy_descriptor_pool(pool, None);
        });

        let set_layouts: Vec<_> = picking_pipeline_layout
            .descriptor_set_layouts
            .iter()
            .map(|entry| entry.0)
            .collect();
        let descriptor_sets = create_descriptor_sets(
            device,
            *descriptor_pool,
            &set_layouts,
            &uniform_buffers_in_layout_frame_order,
            &[],
            &[],
            layout_bindings,
        )
        .union()?;

        let renderer_pipeline = RendererPipeline {
            layout: DropGuard::dismiss(picking_pipeline_layout),
            pipeline: DropGuard::dismiss(picking_pipeline),
            descriptor_pool: DropGuard::dismiss(descriptor_pool),
            descriptor_sets,
            shader: Arc::clone(picking_shader),
            raster_state: picking_raster_state,
        };

        let handle = self.pipelines.add_picking(renderer_pipeline);

        Ok(handle)
    }

    fn destroy_pipeline(&mut self, pipeline: RendererPipeline) {
        unsafe {
            // this also destroys the sets from the pool
            self.device
                .destroy_descriptor_pool(pipeline.descriptor_pool, None);

            for &(desc_set_layout, _) in &pipeline.layout.descriptor_set_layouts {
                self.device
                    .destroy_descriptor_set_layout(desc_set_layout, None);
            }

            self.device.destroy_pipeline(pipeline.pipeline, None);
            self.device
                .destroy_pipeline_layout(pipeline.layout.pipeline_layout, None);
        }
    }

    pub fn create_compute_pipeline<P: PushSlot>(
        &mut self,
        config: ComputePipelineConfig<P>,
    ) -> eros::Result<PipelineHandle<Compute, P>, ComputePipelineErrors> {
        let shader = config.shader.inner().source_file_name().to_owned();

        self.init_compute_pipeline(config)
            .with_context(|| format!("Create compute pipeline for {shader}"))
    }

    fn init_compute_pipeline<P: PushSlot>(
        &mut self,
        config: ComputePipelineConfig<P>,
    ) -> eros::Result<PipelineHandle<Compute, P>, ComputePipelineErrors> {
        let shader = Arc::clone(config.shader.inner());
        let layout_bindings = shader.layout_bindings();

        let textures: Vec<&Texture> = config
            .texture_handles
            .iter()
            .map(|handle| self.textures.get(handle))
            .collect();

        let uniform_buffers_in_layout_frame_order: Vec<&[RawUniformBuffer; MAX_FRAMES_IN_FLIGHT]> =
            config
                .uniform_buffer_handles
                .iter()
                .map(|raw_handle| self.uniform_buffers.get_raw(raw_handle))
                .collect();

        let storage_images: Vec<&storage_texture::StorageTexture> = config
            .storage_texture_handles
            .iter()
            .map(|handle| self.storage_textures.get(handle))
            .collect();

        // Validated before allocating the pipeline layout or vk::Pipeline.
        validate_pipeline_resources(
            shader.source_file_name(),
            &layout_bindings,
            &uniform_frame_byte_sizes(&uniform_buffers_in_layout_frame_order),
            textures.len(),
            storage_images.len(),
        )
        .union()?;

        let device = &self.device;
        let pipeline_layout = ComputeShaderPipelineLayout::create_from_atlas(
            device,
            self.descriptor_heap.layout(),
            &shader,
            self.hot_reload_source_dir.as_deref(),
        )
        .widen()?;
        let pipeline_layout = DropGuard::new(pipeline_layout, |layout| unsafe {
            destroy_pipeline_layout_objects(
                device,
                layout.pipeline_layout,
                &layout.descriptor_set_layouts,
            );
        });

        let pipeline = create_compute_vk_pipeline(device, &pipeline_layout).union()?;
        let pipeline = DropGuard::new(pipeline, |pipeline| unsafe {
            device.destroy_pipeline(pipeline, None);
        });

        self.set_debug_name(
            *pipeline,
            debug::clean_shader_name(shader.source_file_name()),
        );

        let descriptor_pool =
            create_descriptor_pool_from_layouts(device, &pipeline_layout.descriptor_set_layouts)
                .union()?;
        let descriptor_pool = DropGuard::new(descriptor_pool, |pool| unsafe {
            device.destroy_descriptor_pool(pool, None);
        });

        let set_layouts: Vec<_> = pipeline_layout
            .descriptor_set_layouts
            .iter()
            .map(|t| t.0)
            .collect();
        let descriptor_sets = create_descriptor_sets(
            device,
            *descriptor_pool,
            &set_layouts,
            &uniform_buffers_in_layout_frame_order,
            &textures,
            &storage_images,
            layout_bindings,
        )
        .union()?;

        let compute_renderer_pipeline = ComputeRendererPipeline {
            layout: DropGuard::dismiss(pipeline_layout),
            pipeline: DropGuard::dismiss(pipeline),
            descriptor_pool: DropGuard::dismiss(descriptor_pool),
            descriptor_sets,
            shader,
        };

        let handle = self.compute_pipelines.add(compute_renderer_pipeline);

        Ok(handle)
    }

    fn destroy_compute_pipeline(&mut self, pipeline: ComputeRendererPipeline) {
        unsafe {
            self.device
                .destroy_descriptor_pool(pipeline.descriptor_pool, None);

            for &(desc_set_layout, _) in &pipeline.layout.descriptor_set_layouts {
                self.device
                    .destroy_descriptor_set_layout(desc_set_layout, None);
            }

            self.device.destroy_pipeline(pipeline.pipeline, None);
            self.device
                .destroy_pipeline_layout(pipeline.layout.pipeline_layout, None);
        }
    }

    fn init_pipeline<K: GraphicsDrawCall, P: PushSlot>(
        &mut self,
        config: PipelineConfig<K, P>,
    ) -> eros::Result<RendererPipeline, PipelineErrors> {
        let shader = Arc::clone(config.shader.inner());
        let layout_bindings = shader.layout_bindings();

        let textures: Vec<&Texture> = config
            .texture_handles
            .iter()
            .map(|handle| self.textures.get(handle))
            .collect();

        let uniform_buffers_in_layout_frame_order: Vec<&[RawUniformBuffer; MAX_FRAMES_IN_FLIGHT]> =
            config
                .uniform_buffer_handles
                .iter()
                .map(|raw_handle| self.uniform_buffers.get_raw(raw_handle))
                .collect();

        let storage_images: Vec<&storage_texture::StorageTexture> = config
            .storage_texture_handles
            .iter()
            .map(|handle| self.storage_textures.get(handle))
            .collect();

        // Validated before allocating the pipeline layout or vk::Pipeline.
        validate_pipeline_resources(
            shader.source_file_name(),
            &layout_bindings,
            &uniform_frame_byte_sizes(&uniform_buffers_in_layout_frame_order),
            textures.len(),
            storage_images.len(),
        )
        .union()?;

        let device = &self.device;
        let pipeline_layout = ShaderPipelineLayout::create_from_atlas(
            device,
            self.descriptor_heap.layout(),
            &shader,
            self.hot_reload_source_dir.as_deref(),
        )
        .widen()?;
        let pipeline_layout = DropGuard::new(pipeline_layout, |layout| unsafe {
            destroy_pipeline_layout_objects(
                device,
                layout.pipeline_layout,
                &layout.descriptor_set_layouts,
            );
        });

        let pipeline = create_graphics_pipeline(
            device,
            self.image_format,
            Some(self.depth_format),
            self.msaa_samples,
            &pipeline_layout,
            &config.raster_state,
        )
        .union()?;
        let pipeline = DropGuard::new(pipeline, |pipeline| unsafe {
            device.destroy_pipeline(pipeline, None);
        });

        self.set_debug_name(
            *pipeline,
            debug::clean_shader_name(shader.source_file_name()),
        );

        let descriptor_pool = create_descriptor_pool(device, &pipeline_layout).union()?;
        let descriptor_pool = DropGuard::new(descriptor_pool, |pool| unsafe {
            device.destroy_descriptor_pool(pool, None);
        });

        let set_layouts: Vec<_> = pipeline_layout
            .descriptor_set_layouts
            .iter()
            .map(|entry| entry.0)
            .collect();
        let descriptor_sets = create_descriptor_sets(
            device,
            *descriptor_pool,
            &set_layouts,
            &uniform_buffers_in_layout_frame_order,
            &textures,
            &storage_images,
            layout_bindings,
        )
        .union()?;

        Ok(RendererPipeline {
            layout: DropGuard::dismiss(pipeline_layout),
            pipeline: DropGuard::dismiss(pipeline),
            descriptor_pool: DropGuard::dismiss(descriptor_pool),
            descriptor_sets,
            raster_state: config.raster_state,
            shader,
        })
    }

    fn record_compute_commands(
        &self,
        command_buffer: vk::CommandBuffer,
        pending_compute: &[PendingComputeCommand],
    ) {
        for cmd in pending_compute {
            match cmd {
                PendingComputeCommand::Dispatch {
                    pipeline_index,
                    group_count,
                    push_constants,
                } => {
                    let compute_pipeline = self.compute_pipelines.get_by_index(*pipeline_index);

                    let shader_name =
                        debug::clean_shader_name(compute_pipeline.shader.source_file_name());
                    let label_name = CString::new(shader_name).unwrap();
                    let label = vk::DebugUtilsLabelEXT::default()
                        .label_name(&label_name)
                        .color([0.4, 0.8, 0.4, 1.0]);
                    unsafe {
                        self.debug_utils_device
                            .cmd_begin_debug_utils_label(command_buffer, &label);
                    }

                    let descriptor_sets_per_frame =
                        compute_pipeline.layout.descriptor_set_layouts.len();
                    let compute_descriptor_sets = compute_pipeline
                        .descriptor_sets
                        .chunks(descriptor_sets_per_frame)
                        .nth(self.flight_slot)
                        .unwrap();

                    unsafe {
                        self.device.cmd_bind_pipeline(
                            command_buffer,
                            vk::PipelineBindPoint::COMPUTE,
                            compute_pipeline.pipeline,
                        );

                        self.device.cmd_bind_descriptor_sets(
                            command_buffer,
                            vk::PipelineBindPoint::COMPUTE,
                            compute_pipeline.layout.pipeline_layout,
                            0,
                            compute_descriptor_sets,
                            &[],
                        );
                    }

                    self.cmd_bind_texture_heap(
                        command_buffer,
                        vk::PipelineBindPoint::COMPUTE,
                        compute_pipeline.layout.pipeline_layout,
                        compute_pipeline.layout.bindless_heap_set,
                    );

                    self.cmd_push_constants(
                        command_buffer,
                        compute_pipeline.layout.pipeline_layout,
                        compute_pipeline.layout.push_constant_range,
                        push_constants.as_ref(),
                        shader_name,
                    );

                    unsafe {
                        self.device.cmd_dispatch(
                            command_buffer,
                            group_count[0],
                            group_count[1],
                            group_count[2],
                        );
                    }

                    unsafe {
                        self.debug_utils_device
                            .cmd_end_debug_utils_label(command_buffer);
                    }
                }

                PendingComputeCommand::Barrier {
                    src_stage,
                    dst_stage,
                    src_access,
                    dst_access,
                } => cmd_memory_barrier2(
                    &self.device,
                    command_buffer,
                    *src_stage,
                    *src_access,
                    *dst_stage,
                    *dst_access,
                ),
            }
        }
    }

    /// The viewport width to record; normally `render_extent.width`.
    ///
    /// With `VKR_INJECT_VALIDATION_FAULT` set this is deliberately invalid, so
    /// that `scripts/headless-sweep.sh --self-test` can confirm the sweep still
    /// detects a fault. Worth the branch: a sweep that has silently stopped
    /// detecting looks exactly like a passing one, and the alternative is a
    /// procedure that someone has to remember to run by hand.
    ///
    /// Debug builds only, like validation itself.
    fn viewport_width(&self) -> f32 {
        if cfg!(debug_assertions) && self.env.inject_validation_fault {
            // exceeds maxViewportDimensions: VUID-VkViewport-width-01771
            1e9
        } else {
            self.render_extent.width as f32
        }
    }

    /// Negative height maps clip-space +Y to the top of the framebuffer,
    /// so shaders apply Y-up (`directx`) projections unchanged.
    fn flipped_viewport(&self, width: f32) -> vk::Viewport {
        let height = self.render_extent.height as f32;
        vk::Viewport::default()
            .x(0.0)
            .y(height)
            .width(width)
            .height(-height)
            .min_depth(0.0)
            .max_depth(1.0)
    }

    fn record_command_buffer(
        &mut self,
        pending_draws: &[PendingDrawCommand],
        image_index: u32,
        picking_config: Option<&PickingDrawConfig>,
        pending_compute: &[PendingComputeCommand],
    ) -> Result<(), vk::Result> {
        let command_buffer = self.command_buffers[self.flight_slot];

        let begin_info = vk::CommandBufferBeginInfo::default();
        unsafe {
            self.device
                .begin_command_buffer(command_buffer, &begin_info)?;
        }

        if !pending_compute.is_empty() {
            // Cross-frame ordering for compute. A barrier's first synchronization
            // scope covers every command earlier in submission order on this queue,
            // including earlier submits, so this orders frame N's compute after
            // frame N-1's compute *and* graphics — both the RAW that
            // `Gpu::previous_addr` needs and the WAR that the ping-pong ring needs —
            // without making frame N wait for all of frame N-1 to retire.
            cmd_memory_barrier2(
                &self.device,
                command_buffer,
                vk::PipelineStageFlags2::COMPUTE_SHADER
                    | vk::PipelineStageFlags2::VERTEX_SHADER
                    | vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
            );
        }

        self.record_compute_commands(command_buffer, pending_compute);

        if !pending_compute.is_empty() {
            cmd_memory_barrier2(
                &self.device,
                command_buffer,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_WRITE,
                vk::PipelineStageFlags2::VERTEX_SHADER
                    | vk::PipelineStageFlags2::FRAGMENT_SHADER
                    | vk::PipelineStageFlags2::DRAW_INDIRECT,
                vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::INDIRECT_COMMAND_READ,
            );
        }

        // PICKING RENDER PASS (before main pass)
        if let (Some(picking_config), Some(picking)) = (picking_config, self.picking.as_ref()) {
            let label_name = c"Picking";
            let label = vk::DebugUtilsLabelEXT::default()
                .label_name(label_name)
                .color([0.8, 0.4, 0.4, 1.0]);
            unsafe {
                self.debug_utils_device
                    .cmd_begin_debug_utils_label(command_buffer, &label);
            }
            let picking_pipeline = self.pipelines.get_picking(&picking_config.picking_handle);
            let picking_image = picking.images[self.flight_slot];
            let picking_render_area = vk::Rect2D::default()
                .offset(vk::Offset2D::default())
                .extent(self.render_extent);

            // transition the picking image for rendering;
            // the previous readback copy from this image was 2 frames ago
            let barrier_to_attachment = vk::ImageMemoryBarrier2::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(picking_image)
                .subresource_range(COLOR_SUBRESOURCE_RANGE)
                .src_stage_mask(vk::PipelineStageFlags2::COPY)
                .src_access_mask(vk::AccessFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE);
            cmd_barrier2(&self.device, command_buffer, &[barrier_to_attachment]);

            let picking_clear = vk::ClearValue {
                color: vk::ClearColorValue {
                    uint32: [0, 0, 0, 0],
                },
            };
            let picking_color_attachment = vk::RenderingAttachmentInfo::default()
                .image_view(picking.image_views[self.flight_slot])
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(picking_clear);
            let picking_color_attachments = [picking_color_attachment];
            let picking_rendering_info = vk::RenderingInfo::default()
                .render_area(picking_render_area)
                .layer_count(1)
                .color_attachments(&picking_color_attachments);

            unsafe {
                self.device
                    .cmd_begin_rendering(command_buffer, &picking_rendering_info);

                self.device.cmd_bind_pipeline(
                    command_buffer,
                    vk::PipelineBindPoint::GRAPHICS,
                    picking_pipeline.pipeline,
                );
            }

            let viewport = self.flipped_viewport(self.render_extent.width as f32);
            let viewports = [viewport];
            unsafe { self.device.cmd_set_viewport(command_buffer, 0, &viewports) };

            let scissor = vk::Rect2D::default()
                .offset(vk::Offset2D::default())
                .extent(self.render_extent);
            let scissors = [scissor];
            unsafe { self.device.cmd_set_scissor(command_buffer, 0, &scissors) };

            let picking_descriptor_sets =
                self.picking_descriptor_sets_for_frame(&picking_config.picking_handle);
            unsafe {
                self.device.cmd_bind_descriptor_sets(
                    command_buffer,
                    vk::PipelineBindPoint::GRAPHICS,
                    picking_pipeline.layout.pipeline_layout,
                    0,
                    picking_descriptor_sets,
                    &[],
                );
            }

            self.cmd_bind_texture_heap(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                picking_pipeline.layout.pipeline_layout,
                picking_pipeline.layout.bindless_heap_set,
            );

            unsafe {
                self.device.cmd_draw(command_buffer, 3, 1, 0, 0);
                self.device.cmd_end_rendering(command_buffer);
            }

            // transition the picking image for the readback copy
            let barrier_to_copy = vk::ImageMemoryBarrier2::default()
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(picking_image)
                .subresource_range(COLOR_SUBRESOURCE_RANGE)
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_READ);
            cmd_barrier2(&self.device, command_buffer, &[barrier_to_copy]);

            // Copy 1 pixel from picking image to readback buffer
            let mouse_x =
                picking_config.mouse_pixel[0].min(self.render_extent.width.saturating_sub(1));
            let mouse_y =
                picking_config.mouse_pixel[1].min(self.render_extent.height.saturating_sub(1));

            let region = vk::BufferImageCopy::default()
                .buffer_offset(0)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(0)
                        .base_array_layer(0)
                        .layer_count(1),
                )
                .image_offset(vk::Offset3D {
                    x: mouse_x as i32,
                    y: mouse_y as i32,
                    z: 0,
                })
                .image_extent(vk::Extent3D {
                    width: 1,
                    height: 1,
                    depth: 1,
                });

            unsafe {
                self.device.cmd_copy_image_to_buffer(
                    command_buffer,
                    picking.images[self.flight_slot],
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    picking.readback_buffers[self.flight_slot],
                    &[region],
                );
            }

            unsafe {
                self.debug_utils_device
                    .cmd_end_debug_utils_label(command_buffer);
            }
        }

        // MAIN RENDER PASS
        {
            let label = vk::DebugUtilsLabelEXT::default()
                .label_name(c"Main")
                .color([1.0, 1.0, 1.0, 1.0]);
            unsafe {
                self.debug_utils_device
                    .cmd_begin_debug_utils_label(command_buffer, &label);
            }
        }

        // Main rendering uses render_extent (scaled resolution)
        let render_area = vk::Rect2D::default()
            .offset(vk::Offset2D::default())
            .extent(self.render_extent);

        // transition attachments for rendering
        // (replaces the implicit transitions and entry dependency of the old render pass;
        // the MSAA color and depth images are shared by all frames in flight)
        // None when MSAA is off; there's no separate multisampled image to transition
        let color_barrier = self.msaa_color.as_ref().map(|msaa_color| {
            vk::ImageMemoryBarrier2::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(msaa_color.image)
                .subresource_range(COLOR_SUBRESOURCE_RANGE)
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
        });

        let mut depth_aspect = vk::ImageAspectFlags::DEPTH;
        if has_stencil_component(self.depth_format) {
            depth_aspect |= vk::ImageAspectFlags::STENCIL;
        }
        let depth_barrier = vk::ImageMemoryBarrier2::default()
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(self.depth_image)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: depth_aspect,
                ..COLOR_SUBRESOURCE_RANGE
            })
            .src_stage_mask(vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS)
            .src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
            .dst_stage_mask(
                vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
            )
            .dst_access_mask(
                vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                    | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
            );

        // the previous use of this frame's resolve image was the upscale blit read
        let resolve_barrier = vk::ImageMemoryBarrier2::default()
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(self.resolve_images[self.flight_slot])
            .subresource_range(COLOR_SUBRESOURCE_RANGE)
            .src_stage_mask(vk::PipelineStageFlags2::BLIT)
            .src_access_mask(vk::AccessFlags2::NONE)
            .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE);

        let attachment_barriers: Vec<_> = color_barrier
            .into_iter()
            .chain([depth_barrier, resolve_barrier])
            .collect();
        cmd_barrier2(&self.device, command_buffer, &attachment_barriers);

        let clear_color = vk::ClearValue {
            color: vk::ClearColorValue {
                float32: [0.0, 0.0, 0.0, 0.0],
            },
        };
        let clear_depth_stencil = vk::ClearValue {
            depth_stencil: vk::ClearDepthStencilValue {
                depth: 1.0,
                stencil: 0,
            },
        };

        // With MSAA: color renders at msaa_samples and resolves into this frame's
        // resolve image; the multisampled contents themselves are never read,
        // so they don't need storing.
        // Without MSAA: the pass renders (and stores) straight into the resolve image,
        // skipping the resolve entirely.
        // Either way the upscale blit below consumes the resolve image.
        let color_attachment = match self.msaa_color.as_ref().map(|msaa| msaa.view) {
            Some(msaa_color_view) => vk::RenderingAttachmentInfo::default()
                .image_view(msaa_color_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .resolve_mode(vk::ResolveModeFlags::AVERAGE)
                .resolve_image_view(self.resolve_image_views[self.flight_slot])
                .resolve_image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .store_op(vk::AttachmentStoreOp::DONT_CARE),

            None => vk::RenderingAttachmentInfo::default()
                .image_view(self.resolve_image_views[self.flight_slot])
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .store_op(vk::AttachmentStoreOp::STORE),
        }
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .clear_value(clear_color);
        let color_attachments = [color_attachment];
        let depth_attachment = vk::RenderingAttachmentInfo::default()
            .image_view(self.depth_image_view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::DONT_CARE)
            .clear_value(clear_depth_stencil);
        let mut rendering_info = vk::RenderingInfo::default()
            .render_area(render_area)
            .layer_count(1)
            .color_attachments(&color_attachments)
            .depth_attachment(&depth_attachment);
        // Pipelines declare a stencil attachment format iff the depth format
        // has a stencil aspect; the render pass instance must match. The same
        // attachment info serves both slots.
        if has_stencil_component(self.depth_format) {
            rendering_info = rendering_info.stencil_attachment(&depth_attachment);
        }

        // BEGIN RENDERING
        unsafe {
            self.device
                .cmd_begin_rendering(command_buffer, &rendering_info);
        }

        // Use render_extent for game rendering (scaled resolution)
        let viewport = self.flipped_viewport(self.viewport_width());
        let viewports = [viewport];
        unsafe { self.device.cmd_set_viewport(command_buffer, 0, &viewports) };

        let scissor = vk::Rect2D::default()
            .offset(vk::Offset2D::default())
            .extent(self.render_extent);
        let scissors = [scissor];
        unsafe { self.device.cmd_set_scissor(command_buffer, 0, &scissors) };

        // consecutive indexed draws often share an index buffer
        let mut last_bound_index_buffer: Option<vk::Buffer> = None;

        for pending_draw in pending_draws {
            let PendingDrawCommand::Draw {
                pipeline_index,
                draw_call,
                push_constants,
            } = pending_draw;
            let pipeline = self.pipelines.get_by_index(*pipeline_index);

            let shader_name = debug::clean_shader_name(pipeline.shader.source_file_name());
            let label_name = CString::new(shader_name).unwrap();
            let label = vk::DebugUtilsLabelEXT::default()
                .label_name(&label_name)
                .color([1.0, 1.0, 1.0, 1.0]);
            unsafe {
                self.debug_utils_device
                    .cmd_begin_debug_utils_label(command_buffer, &label);
            }

            unsafe {
                self.device.cmd_bind_pipeline(
                    command_buffer,
                    vk::PipelineBindPoint::GRAPHICS,
                    pipeline.pipeline,
                );
            }

            // vertex data is pulled through buffer addresses, so the only
            // fixed-function buffer bound by a draw is its index buffer
            if let Some(index_buffer) = draw_call.index_buffer() {
                let index_buffer_changed = last_bound_index_buffer != Some(index_buffer);
                if index_buffer_changed {
                    unsafe {
                        self.device.cmd_bind_index_buffer(
                            command_buffer,
                            index_buffer,
                            0,
                            vk::IndexType::UINT32,
                        );
                    }

                    last_bound_index_buffer = Some(index_buffer);
                }
            }

            let descriptor_sets = self.descriptor_sets_for_frame(*pipeline_index);
            unsafe {
                self.device.cmd_bind_descriptor_sets(
                    command_buffer,
                    vk::PipelineBindPoint::GRAPHICS,
                    pipeline.layout.pipeline_layout,
                    0,
                    descriptor_sets,
                    &[],
                );
            }

            self.cmd_bind_texture_heap(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                pipeline.layout.pipeline_layout,
                pipeline.layout.bindless_heap_set,
            );

            self.cmd_push_constants(
                command_buffer,
                pipeline.layout.pipeline_layout,
                pipeline.layout.push_constant_range,
                push_constants.as_ref(),
                shader_name,
            );

            match draw_call {
                DrawCallConfig::VertexCount(vertex_count) => unsafe {
                    self.device.cmd_draw(command_buffer, *vertex_count, 1, 0, 0);
                },

                DrawCallConfig::Indexed {
                    first_index,
                    index_count,
                    ..
                } => unsafe {
                    self.device.cmd_draw_indexed(
                        command_buffer,
                        *index_count,
                        1,
                        *first_index,
                        0,
                        0,
                    );
                },

                DrawCallConfig::IndexedIndirect {
                    args_buffer,
                    offset,
                    draw_count,
                    ..
                } => unsafe {
                    self.device.cmd_draw_indexed_indirect(
                        command_buffer,
                        *args_buffer,
                        *offset,
                        *draw_count,
                        size_of::<DrawIndexedIndirectCommand>() as u32,
                    );
                },
            }

            unsafe {
                self.debug_utils_device
                    .cmd_end_debug_utils_label(command_buffer);
            }
        }

        // END MAIN RENDERING
        unsafe { self.device.cmd_end_rendering(command_buffer) };

        // transition this frame's resolve image for the upscale blit read
        // (replaces the old render pass's TRANSFER_SRC final layout and exit dependency)
        let resolve_to_blit_src = vk::ImageMemoryBarrier2::default()
            .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(self.resolve_images[self.flight_slot])
            .subresource_range(COLOR_SUBRESOURCE_RANGE)
            .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::BLIT)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_READ);
        cmd_barrier2(&self.device, command_buffer, &[resolve_to_blit_src]);

        unsafe {
            self.debug_utils_device
                .cmd_end_debug_utils_label(command_buffer);
        }

        // BLIT FROM RESOLVE IMAGE TO SWAPCHAIN (upscale step)
        {
            let label = vk::DebugUtilsLabelEXT::default()
                .label_name(c"Blit")
                .color([0.4, 0.4, 0.8, 1.0]);
            unsafe {
                self.debug_utils_device
                    .cmd_begin_debug_utils_label(command_buffer, &label);
            }
        }
        let swapchain_image = self.swapchain_images[image_index as usize];
        {
            // Transition swapchain image from UNDEFINED to TRANSFER_DST
            let barrier_to_transfer = vk::ImageMemoryBarrier2::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(swapchain_image)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::BLIT)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE);

            cmd_barrier2(&self.device, command_buffer, &[barrier_to_transfer]);

            // Blit from resolve_image to swapchain_image
            let src_subresource = vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .mip_level(0)
                .base_array_layer(0)
                .layer_count(1);

            let blit = vk::ImageBlit::default()
                .src_offsets([
                    vk::Offset3D::default(),
                    vk::Offset3D {
                        x: self.render_extent.width as i32,
                        y: self.render_extent.height as i32,
                        z: 1,
                    },
                ])
                .src_subresource(src_subresource)
                .dst_offsets([
                    vk::Offset3D::default(),
                    vk::Offset3D {
                        x: self.image_extent.width as i32,
                        y: self.image_extent.height as i32,
                        z: 1,
                    },
                ])
                .dst_subresource(src_subresource);

            unsafe {
                self.device.cmd_blit_image(
                    command_buffer,
                    self.resolve_images[self.flight_slot],
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    swapchain_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[blit],
                    vk::Filter::LINEAR,
                );
            }

            // With egui active the swapchain image is rendered to once more (the egui
            // overlay loads and draws on top); otherwise it goes straight to present.
            let barrier_to_next = if self.egui.is_some() {
                vk::ImageMemoryBarrier2::default()
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .src_stage_mask(vk::PipelineStageFlags2::BLIT)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(
                        vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    )
            } else {
                vk::ImageMemoryBarrier2::default()
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                    .src_stage_mask(vk::PipelineStageFlags2::BLIT)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    // presentation waits on the render_finished semaphore, not this barrier
                    .dst_stage_mask(vk::PipelineStageFlags2::NONE)
                    .dst_access_mask(vk::AccessFlags2::NONE)
            }
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(swapchain_image)
            .subresource_range(COLOR_SUBRESOURCE_RANGE);

            cmd_barrier2(&self.device, command_buffer, &[barrier_to_next]);
        }

        unsafe {
            self.debug_utils_device
                .cmd_end_debug_utils_label(command_buffer);
        }

        // EGUI RENDERING (separate 1-sample rendering for egui overlay)
        //
        // NOTE egui_ash_renderer records its own pipeline and descriptor binds
        // into our command buffer, which clobbers the bindless heap binding
        // (see cmd_bind_texture_heap). That's only harmless because egui is
        // recorded last — a pass added after this one has to rebind.
        if let Some(egui) = &mut self.egui {
            let label = vk::DebugUtilsLabelEXT::default()
                .label_name(c"Egui")
                .color([0.8, 0.8, 0.4, 1.0]);
            unsafe {
                self.debug_utils_device
                    .cmd_begin_debug_utils_label(command_buffer, &label);
            }

            let render_area = vk::Rect2D::default()
                .offset(vk::Offset2D::default())
                .extent(self.image_extent);
            // draws over the blitted frame on the swapchain image
            let egui_color_attachment = vk::RenderingAttachmentInfo::default()
                .image_view(self.swapchain_image_views[image_index as usize])
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let egui_color_attachments = [egui_color_attachment];
            let egui_rendering_info = vk::RenderingInfo::default()
                .render_area(render_area)
                .layer_count(1)
                .color_attachments(&egui_color_attachments);

            unsafe {
                self.device
                    .cmd_begin_rendering(command_buffer, &egui_rendering_info);
            }

            // Draw egui overlay (begin_frame is idempotent, safe to call if already begun)
            let screen_size = [self.width, self.height];
            egui.begin_frame(screen_size);
            let wants_keyboard_input = egui.end_frame_and_draw(
                self.graphics_queue,
                self.command_pool,
                command_buffer,
                self.image_extent,
                self.flight_slot,
            );

            // Toggle SDL text input based on whether egui has a text field focused
            if wants_keyboard_input && !self.text_input_active {
                unsafe { sdl3::sys::keyboard::SDL_StartTextInput(self.window.raw()) };
                self.text_input_active = true;
            } else if !wants_keyboard_input && self.text_input_active {
                unsafe { sdl3::sys::keyboard::SDL_StopTextInput(self.window.raw()) };
                self.text_input_active = false;
            }

            unsafe { self.device.cmd_end_rendering(command_buffer) };

            // transition the swapchain image for presentation
            let barrier_to_present = vk::ImageMemoryBarrier2::default()
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(swapchain_image)
                .subresource_range(COLOR_SUBRESOURCE_RANGE)
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                // presentation waits on the render_finished semaphore, not this barrier
                .dst_stage_mask(vk::PipelineStageFlags2::NONE)
                .dst_access_mask(vk::AccessFlags2::NONE);
            cmd_barrier2(&self.device, command_buffer, &[barrier_to_present]);

            unsafe {
                self.debug_utils_device
                    .cmd_end_debug_utils_label(command_buffer);
            }
        }

        unsafe { self.device.end_command_buffer(command_buffer)? };

        Ok(())
    }

    fn descriptor_sets_for_frame(
        &self,
        pipeline_index: GraphicsPipelineIndex,
    ) -> &[vk::DescriptorSet] {
        // see create_descriptor_sets
        let pipeline = self.pipelines.get_by_index(pipeline_index);
        let descriptor_sets_per_frame = pipeline.layout.descriptor_set_layouts.len();
        pipeline
            .descriptor_sets
            .chunks(descriptor_sets_per_frame)
            .nth(self.flight_slot)
            .unwrap()
    }

    /// Binds the bindless texture heap for a pipeline that declares a handle.
    fn cmd_bind_texture_heap(
        &self,
        command_buffer: vk::CommandBuffer,
        bind_point: vk::PipelineBindPoint,
        pipeline_layout: vk::PipelineLayout,
        bindless_heap_set: Option<u32>,
    ) {
        let Some(first_set) = bindless_heap_set else {
            return;
        };

        // every frame in flight uses the one bindless set; see DescriptorHeap
        let sets = [self.descriptor_heap.set()];
        unsafe {
            self.device.cmd_bind_descriptor_sets(
                command_buffer,
                bind_point,
                pipeline_layout,
                first_set,
                &sets,
                &[],
            );
        }
    }

    /// Writes a draw's or a dispatch's push constant payload.
    fn cmd_push_constants(
        &self,
        command_buffer: vk::CommandBuffer,
        pipeline_layout: vk::PipelineLayout,
        push_constant_range: Option<vk::PushConstantRange>,
        payload: Option<&PushConstantBytes>,
        shader_name: &str,
    ) {
        match (push_constant_range, payload) {
            (None, None) => {}

            (Some(range), Some(payload)) => unsafe {
                self.device.cmd_push_constants(
                    command_buffer,
                    pipeline_layout,
                    range.stage_flags,
                    range.offset,
                    payload.as_slice(),
                );
            },

            (Some(_), None) | (None, Some(_)) => unreachable!(
                "push constant range and payload disagree for '{shader_name}', which \
                 PipelineHandle's push slot is supposed to make impossible",
            ),
        }
    }

    fn picking_descriptor_sets_for_frame(
        &self,
        handle: &PickingPipelineHandle,
    ) -> &[vk::DescriptorSet] {
        let pipeline = self.pipelines.get_picking(handle);
        let descriptor_sets_per_frame = pipeline.layout.descriptor_set_layouts.len();
        pipeline
            .descriptor_sets
            .chunks(descriptor_sets_per_frame)
            .nth(self.flight_slot)
            .unwrap()
    }

    fn draw_frame(
        &mut self,
        pending_draws: Vec<PendingDrawCommand>,
        picking_config: Option<PickingDrawConfig>,
        pending_compute: Vec<PendingComputeCommand>,
        gpu_update: impl FnOnce(&mut Gpu),
        on_submitted: impl FnOnce(),
    ) -> eros::Result<()> {
        // The slot that the draws were queued against
        let queue_flight_slot = self.flight_slot;

        let shader_hot_reload = self.shader_watcher.is_some();
        if shader_hot_reload {
            let mut graphics_indices: Vec<GraphicsPipelineIndex> = pending_draws
                .iter()
                .map(|cmd| match cmd {
                    PendingDrawCommand::Draw { pipeline_index, .. } => *pipeline_index,
                })
                .collect();
            graphics_indices.sort_unstable();
            graphics_indices.dedup();

            let mut compute_indices: Vec<ComputePipelineIndex> = pending_compute
                .iter()
                .filter_map(|cmd| match cmd {
                    PendingComputeCommand::Dispatch { pipeline_index, .. } => Some(*pipeline_index),
                    _ => None,
                })
                .collect();
            compute_indices.sort_unstable();
            compute_indices.dedup();

            self.check_for_shader_recompile(&graphics_indices, &compute_indices)?;
        }

        let command_buffer = self.command_buffers[self.flight_slot];

        // This frame's frame_timeline value. total_frames is only bumped once the
        // acquire below succeeds, which keeps total_frames equal to the highest
        // value signalled by any submit. Bumping it earlier would leave a gap on
        // every ERROR_OUT_OF_DATE_KHR return, and two gaps in a row -- easy to hit
        // while drag-resizing -- would leave a later frame waiting forever on a
        // value that nothing ever signals.
        let frame_value = self.total_frames as u64 + 1;

        // 1. Wait until frame (N - MAX_FRAMES_IN_FLIGHT)'s graphics submit retires
        //    (command buffer and per-frame slot reuse).
        //    Frames 1 and 2 wait on value 0, trivially satisfied.
        let semaphores = [self.frame_timeline];
        let values = [frame_value.saturating_sub(MAX_FRAMES_IN_FLIGHT as u64)];
        let wait_info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        unsafe { self.device.wait_semaphores(&wait_info, u64::MAX)? };

        // 2. Acquire swapchain image (can block on vsync)
        let (image_index, swapchain_was_suboptimal_on_image_acquire) = unsafe {
            match self.swapchain_device_ext.acquire_next_image(
                self.swapchain,
                u64::MAX,
                self.image_available[self.flight_slot],
                vk::Fence::null(),
            ) {
                Ok(tup) => tup,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    return self.recreate_swapchain();
                }
                Err(other_error) => {
                    return Err(other_error.into());
                }
            }
        };

        self.total_frames += 1;

        // 3. CPU buffer writes, after the wait that proves this slot's last user
        //    has retired
        debug_assert_eq!(
            self.flight_slot, queue_flight_slot,
            "flight slot changed between queueing and Gpu construction; \
             queue-time minted addresses now point at the wrong frame's buffer"
        );
        let mut gpu = Gpu {
            flight_slot: self.flight_slot,
            uniform_buffers: &mut self.uniform_buffers,
            storage_buffers: &mut self.storage_buffers,
            singleton_buffers: &self.singleton_buffers,
        };
        gpu_update(&mut gpu);

        // 3a. Read picking result from staging buffer (written 2 frames ago, now safe to read)
        if let Some(picking) = &self.picking {
            let id = unsafe { *picking.readback_mapped[self.flight_slot] };
            self.last_picked_object_id = id;
        }

        // 4. Free egui textures (must be after the timeline wait)
        if let Some(egui) = &mut self.egui {
            egui.free_pending_textures(self.flight_slot);
        }

        // Compute + graphics in one command buffer: compute runs first with
        // barriers, then graphics reads its results in the same frame.
        unsafe {
            self.device
                .reset_command_buffer(command_buffer, Default::default())?;
        }
        self.record_command_buffer(
            &pending_draws,
            image_index,
            picking_config.as_ref(),
            &pending_compute,
        )?;

        let submit_command_buffers =
            [vk::CommandBufferSubmitInfo::default().command_buffer(command_buffer)];

        let image_available_wait = vk::SemaphoreSubmitInfo::default()
            .semaphore(self.image_available[self.flight_slot])
            .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT);
        let render_finished_signal = vk::SemaphoreSubmitInfo::default()
            .semaphore(self.render_finished[image_index as usize])
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS);
        let frame_timeline_signal = vk::SemaphoreSubmitInfo::default()
            .semaphore(self.frame_timeline)
            .value(frame_value)
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS);

        // Cross-frame compute ordering is a barrier at the top of the command
        // buffer (see record_command_buffer), not a semaphore, so the submit
        // needs nothing beyond the swapchain and frame timeline.
        let wait_semaphores = [image_available_wait];
        let signal_semaphores = [render_finished_signal, frame_timeline_signal];

        let submit_info = vk::SubmitInfo2::default()
            .wait_semaphore_infos(&wait_semaphores)
            .command_buffer_infos(&submit_command_buffers)
            .signal_semaphore_infos(&signal_semaphores);
        unsafe {
            self.device
                .queue_submit2(self.graphics_queue, &[submit_info], vk::Fence::null())?;
        }

        on_submitted();

        // 6. Advance the frame slot BEFORE present
        //    This ensures that if present triggers swapchain recreation (early return),
        //    the next frame won't reuse the same slot whose semaphores
        //    are still signaled from this frame's submit.
        //
        //    This must stay after the Gpu construction above.
        //    This should remain the only write to flight_slot outside Renderer::new.
        self.flight_slot = (self.flight_slot + 1) % MAX_FRAMES_IN_FLIGHT;

        let swapchains = [self.swapchain];
        let image_indices = [image_index];
        let present_wait = [self.render_finished[image_index as usize]];
        let present_info = vk::PresentInfoKHR::default()
            .wait_semaphores(&present_wait)
            .swapchains(&swapchains)
            .image_indices(&image_indices);
        unsafe {
            match self
                .swapchain_device_ext
                .queue_present(self.presentation_queue, &present_info)
            {
                Ok(false) => {
                    // not suboptimal, aka fine, or optimal i guess
                }
                Ok(true) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    // suboptimal (vk::Result::SUBOPTIMAL_KHR) or out of date
                    return self.recreate_swapchain();
                }
                Err(other_error) => {
                    return Err(other_error.into());
                }
            }
        }

        if swapchain_was_suboptimal_on_image_acquire {
            return self.recreate_swapchain();
        }

        Ok(())
    }

    /// Run one diagnostic compute dispatch and decode every output element.
    ///
    /// This drains all GPU work, clears the current output slot, uploads inputs
    /// through `prepare`, and blocks until the dispatch completes. It does not
    /// acquire a swapchain image or advance frame/flight counters. The shader
    /// must keep its writes within the output allocation. This is a diagnostic
    /// path, not an asynchronous frame-loop readback API.
    #[context(
        "GPU readback of {} {} with group count {group_count:?}",
        output.len(),
        std::any::type_name::<T>()
    )]
    pub fn dispatch_readback<T: gpu_read::GPURead + GPUWrite, P: PushConstantBlock>(
        &mut self,
        pipeline: &PipelineHandle<Compute, PushBlock<P>>,
        output: &GpuUpdatedBufferHandle<T>,
        group_count: [u32; 3],
        prepare: impl FnOnce(&mut Gpu<'_>, Addr<T>) -> P,
    ) -> eros::Result<Vec<T>, ReadbackErrors> {
        if group_count.contains(&0) {
            eros::bail!(InvalidDispatchGroupCount::Zero { group_count });
        }

        let limits = self
            .physical_device_properties
            .limits
            .max_compute_work_group_count;
        if group_count
            .into_iter()
            .zip(limits)
            .any(|(count, limit)| count > limit)
        {
            eros::bail!(InvalidDispatchGroupCount::ExceedsLimits {
                group_count,
                limits,
            });
        }

        let raw = self
            .storage_buffers
            .readback_buffer(output, self.flight_slot);
        let byte_len = gpu_read::readback_byte_len(
            output.len() as usize,
            T::GPU_SIZE,
            size_of::<T>(),
            raw.byte_size,
        )
        .union()?;
        if raw.mapped_mem.is_null() {
            eros::bail!(ReadbackBufferUnmapped);
        }

        let mapped = raw.mapped_mem.cast::<u8>();
        let address = Addr::from_raw(raw.device_address);
        self.drain_gpu().widen()?;

        // SAFETY: the checked range is inside a coherent mapped allocation;
        // drain_gpu completed all previous accesses. Initialize even padding and
        // fields that the shader might leave unwritten before exposing bytes.
        unsafe { std::ptr::write_bytes(mapped, 0, byte_len) };

        let push = prepare(
            &mut Gpu {
                flight_slot: self.flight_slot,
                uniform_buffers: &mut self.uniform_buffers,
                storage_buffers: &mut self.storage_buffers,
                singleton_buffers: &self.singleton_buffers,
            },
            address,
        );

        let commands = [PendingComputeCommand::Dispatch {
            pipeline_index: pipeline.index(),
            group_count,
            push_constants: Some(PushConstantBytes::from_value(&push)),
        }];

        // Reuse the drained current slot's command buffer. No temporary Vulkan
        // resources need cleanup if recording or submission returns an error.
        let command_buffer = self.command_buffers[self.flight_slot];
        unsafe {
            self.device
                .reset_command_buffer(command_buffer, vk::CommandBufferResetFlags::empty())
                .union()?;
            self.device
                .begin_command_buffer(
                    command_buffer,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .union()?;
        }

        self.record_compute_commands(command_buffer, &commands);
        cmd_memory_barrier2(
            &self.device,
            command_buffer,
            vk::PipelineStageFlags2::COMPUTE_SHADER,
            vk::AccessFlags2::SHADER_WRITE,
            vk::PipelineStageFlags2::HOST,
            vk::AccessFlags2::HOST_READ,
        );

        unsafe {
            self.device.end_command_buffer(command_buffer).union()?;

            let infos = [vk::CommandBufferSubmitInfo::default().command_buffer(command_buffer)];
            let submits = [vk::SubmitInfo2::default().command_buffer_infos(&infos)];
            self.device
                .queue_submit2(self.graphics_queue, &submits, vk::Fence::null())
                .union()?;

            // If waiting fails, do not read memory or free pending resources.
            // The renderer still owns this command buffer and output allocation.
            self.device.device_wait_idle().union()?;
        }

        // SAFETY: completion plus the shader-write -> host-read dependency makes
        // initialized coherent mapped bytes readable. No typed GPU reference is
        // created, and the decoder returns only owned values.
        let bytes = unsafe { std::slice::from_raw_parts(mapped, byte_len) };

        // `as_chunks` needs a const generic argument,
        // and an associated const of a type parameter cannot be one on stable.
        bytes
            .chunks_exact(T::GPU_SIZE)
            .map(T::read_gpu)
            .collect::<eros::Result<Vec<T>, gpu_read::GpuReadErrors>>()
            .widen()
    }

    pub fn drain_gpu(&mut self) -> eros::Result<(), (vk::Result,)> {
        unsafe { self.device.device_wait_idle() }.union()
    }

    // to be called on window resize
    #[context("Recreate swapchain")]
    pub fn recreate_swapchain(&mut self) -> eros::Result<()> {
        unsafe { self.device.device_wait_idle()? }

        // NOTE: the timeline semaphores are monotonic and must NOT be recreated here —
        // resetting their values to 0 would deadlock the next frame's waits.

        self.cleanup_swapchain();
        unsafe {
            self.device.destroy_image_view(self.depth_image_view, None);
            self.allocator
                .destroy_image(self.depth_image, &mut self.depth_image_memory);
        }
        if let Some(mut msaa_color) = self.msaa_color.take() {
            unsafe {
                self.device.destroy_image_view(msaa_color.view, None);
                self.allocator
                    .destroy_image(msaa_color.image, &mut msaa_color.memory);
            }
        }
        unsafe {
            for i in 0..MAX_FRAMES_IN_FLIGHT {
                self.device
                    .destroy_image_view(self.resolve_image_views[i], None);
                self.allocator
                    .destroy_image(self.resolve_images[i], &mut self.resolve_image_memories[i]);
            }
        }

        let CreatedSwapchain {
            swapchain,
            image_format,
            image_extent,
        } = create_swapchain(
            &self.window,
            &self.swapchain_device_ext,
            &self.surface_ext,
            self.surface,
            self.physical_device,
            &self.queue_family_indices,
        )?;
        self.swapchain = swapchain;
        self.image_format = image_format;
        self.image_extent = image_extent;

        // Recalculate render extent
        self.render_extent = calculate_render_extent(image_extent, self.render_scale);

        self.swapchain_images =
            unsafe { self.swapchain_device_ext.get_swapchain_images(swapchain)? };

        self.swapchain_image_views =
            create_swapchain_image_views(&self.device, self.image_format, &self.swapchain_images)?;

        // Recreate resolve images at render_extent (one per frame-in-flight)
        let (resolve_images, resolve_image_memories, resolve_image_views) = create_resolve_images(
            &self.allocator,
            &self.device,
            self.render_extent,
            self.image_format,
        )?;
        self.resolve_images = resolve_images;
        self.resolve_image_memories = resolve_image_memories;
        self.resolve_image_views = resolve_image_views;

        // Depth and color at render_extent
        let (depth_image, depth_image_memory, depth_image_view) = create_depth_buffer_image(
            &self.allocator,
            &self.device,
            self.command_pool,
            self.graphics_queue,
            self.render_extent,
            self.msaa_samples,
            self.depth_format,
        )?;
        self.depth_image = depth_image;
        self.depth_image_memory = depth_image_memory;
        self.depth_image_view = depth_image_view;

        self.msaa_color = create_color_image(
            &self.allocator,
            &self.device,
            self.render_extent,
            self.image_format,
            self.msaa_samples,
        )?;

        if let Some(picking) = &mut self.picking {
            picking.recreate_images(&self.allocator, &self.device, self.render_extent)?;
        }

        Ok(())
    }

    fn cleanup_swapchain(&mut self) {
        unsafe {
            for image_view in &self.swapchain_image_views {
                self.device.destroy_image_view(*image_view, None);
            }

            // NOTE this also frees the images
            self.swapchain_device_ext
                .destroy_swapchain(self.swapchain, None);
        }
    }

    fn check_for_shader_recompile(
        &mut self,
        graphics_pipeline_indices: &[GraphicsPipelineIndex],
        compute_pipeline_indices: &[ComputePipelineIndex],
    ) -> eros::Result<()> {
        // drop old graphics reloaded pipelines for frames that are no longer needed
        let mut to_remove = vec![];
        for (i, (old_frame, old_pipeline, old_pipeline_layout, old_descriptor_set_layouts)) in
            self.old_pipelines.iter().enumerate()
        {
            let unused = *old_frame < self.total_frames.saturating_sub(MAX_FRAMES_IN_FLIGHT);
            if !unused {
                continue;
            }

            unsafe {
                self.device.destroy_pipeline(*old_pipeline, None);
                self.device
                    .destroy_pipeline_layout(*old_pipeline_layout, None);
            }

            for &desc_set_layout in old_descriptor_set_layouts {
                unsafe {
                    self.device
                        .destroy_descriptor_set_layout(desc_set_layout, None);
                }
            }

            to_remove.push(i);
        }
        to_remove.sort_unstable();
        for i in to_remove.into_iter().rev() {
            self.old_pipelines.swap_remove(i);
        }

        // recompile shaders if necessary
        let Some(shader_watcher) = &mut self.shader_watcher else {
            return Ok(());
        };

        let edit_events = shader_watcher.events()?;
        if !edit_events.is_empty() {
            info!("recompiling shaders...");
            for &graphics_index in graphics_pipeline_indices {
                self.try_shader_recompile(graphics_index)?;
            }
            for &compute_index in compute_pipeline_indices {
                self.try_compute_shader_recompile(compute_index)?;
            }
        }

        Ok(())
    }

    // shader hot reload
    //
    // Each reload builds the replacement vk::Pipeline before touching the live
    // one, so a reload that fails anywhere leaves the previous pipeline intact
    // and drawing, and only a replaced pipeline is ever queued for destruction.
    fn try_shader_recompile(&mut self, pipeline_index: GraphicsPipelineIndex) -> eros::Result<()> {
        let render_pipeline = self.pipelines.get_by_index(pipeline_index);

        let new_layout = match ShaderPipelineLayout::create_from_atlas(
            &self.device,
            self.descriptor_heap.layout(),
            &render_pipeline.shader,
            self.hot_reload_source_dir.as_deref(),
        ) {
            Ok(layout) => layout,
            Err(err) => {
                error!("failed to compile shaders: {err:#?}");
                return Ok(());
            }
        };

        // rebuild with the state this pipeline was created with, not the
        // default — otherwise a reloaded shader silently reverts to
        // alpha-blend / back-cull / depth-less
        let new_pipeline = match create_graphics_pipeline(
            &self.device,
            self.image_format,
            Some(self.depth_format),
            self.msaa_samples,
            &new_layout,
            &render_pipeline.raster_state,
        ) {
            Ok(pipeline) => pipeline,
            Err(err) => {
                let name = render_pipeline.shader.source_file_name();
                error!("failed to rebuild the pipeline for reloaded shader {name}: {err}");
                self.destroy_unused_pipeline_layout(
                    new_layout.pipeline_layout,
                    &new_layout.descriptor_set_layouts,
                );
                return Ok(());
            }
        };

        let render_pipeline_mut = self.pipelines.get_mut_by_index(pipeline_index);
        let old_layout = std::mem::replace(&mut render_pipeline_mut.layout, new_layout);
        let old_pipeline = std::mem::replace(&mut render_pipeline_mut.pipeline, new_pipeline);
        self.retire_replaced_pipeline(
            old_pipeline,
            old_layout.pipeline_layout,
            &old_layout.descriptor_set_layouts,
        );

        info!("finished recompiling shaders");

        Ok(())
    }

    fn try_compute_shader_recompile(
        &mut self,
        compute_pipeline_index: ComputePipelineIndex,
    ) -> eros::Result<()> {
        let compute_pipeline = self.compute_pipelines.get_by_index(compute_pipeline_index);
        let name = compute_pipeline.shader.source_file_name();

        let new_layout = match ComputeShaderPipelineLayout::create_from_atlas(
            &self.device,
            self.descriptor_heap.layout(),
            &compute_pipeline.shader,
            self.hot_reload_source_dir.as_deref(),
        ) {
            Ok(layout) => layout,
            Err(err) => {
                error!("failed to compile compute shader: {err:#?}");
                return Ok(());
            }
        };

        let new_pipeline = match create_compute_vk_pipeline(&self.device, &new_layout) {
            Ok(pipeline) => pipeline,
            Err(err) => {
                error!("failed to rebuild the pipeline for reloaded compute shader {name}: {err}");
                self.destroy_unused_pipeline_layout(
                    new_layout.pipeline_layout,
                    &new_layout.descriptor_set_layouts,
                );
                return Ok(());
            }
        };

        info!("finished recompiling compute shader: {name}");

        let compute_pipeline_mut = self
            .compute_pipelines
            .get_mut_by_index(compute_pipeline_index);
        let old_layout = std::mem::replace(&mut compute_pipeline_mut.layout, new_layout);
        let old_pipeline = std::mem::replace(&mut compute_pipeline_mut.pipeline, new_pipeline);
        self.retire_replaced_pipeline(
            old_pipeline,
            old_layout.pipeline_layout,
            &old_layout.descriptor_set_layouts,
        );

        Ok(())
    }

    /// Queues a pipeline that a hot reload replaced for destruction once the
    /// frames that may still be using it have retired.
    fn retire_replaced_pipeline(
        &mut self,
        pipeline: vk::Pipeline,
        pipeline_layout: vk::PipelineLayout,
        descriptor_set_layouts: &[(vk::DescriptorSetLayout, DescriptorCounts)],
    ) {
        let descriptor_set_layouts = descriptor_set_layouts
            .iter()
            .map(|&(descriptor_set_layout, _)| descriptor_set_layout)
            .collect();
        self.old_pipelines.push((
            self.total_frames,
            pipeline,
            pipeline_layout,
            descriptor_set_layouts,
        ));
    }

    /// Destroys the layout objects a hot reload created for a pipeline it then
    /// failed to build. Nothing has recorded against them, so no frame wait is
    /// needed.
    fn destroy_unused_pipeline_layout(
        &self,
        pipeline_layout: vk::PipelineLayout,
        descriptor_set_layouts: &[(vk::DescriptorSetLayout, DescriptorCounts)],
    ) {
        unsafe {
            destroy_pipeline_layout_objects(&self.device, pipeline_layout, descriptor_set_layouts);
        }
    }

    pub fn on_resize(&mut self) -> eros::Result<()> {
        self.recreate_swapchain()?;

        let (width, height) = (self.image_extent.width, self.image_extent.height);
        self.aspect_ratio = width as f32 / height as f32;
        self.width = width as f32;
        self.height = height as f32;

        Ok(())
    }

    /// Get mutable access to the egui integration for event handling
    pub fn egui(&mut self) -> Option<&mut EguiIntegration> {
        self.egui.as_mut()
    }

    /// Begin the egui frame early, before command buffer recording.
    /// This allows games to build egui UI before draw_frame is called.
    /// Idempotent: safe to call multiple times per frame.
    pub fn begin_egui_frame(&mut self) {
        if let Some(egui) = &mut self.egui {
            let screen_size = [self.width, self.height];
            egui.begin_frame(screen_size);
        }
    }

    /// Get a clone of the egui context for building UI.
    /// Returns None if egui is disabled.
    pub fn egui_context(&self) -> Option<::egui::Context> {
        self.egui.as_ref().map(|e| e.ctx.clone())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // this is necessary to avoid validation errors after a panic
        let _ = unsafe { self.device.device_wait_idle() };

        unsafe {
            for semaphore in &self.render_finished {
                self.device.destroy_semaphore(*semaphore, None);
            }
            for semaphore in &self.image_available {
                self.device.destroy_semaphore(*semaphore, None);
            }
            self.device.destroy_semaphore(self.frame_timeline, None);

            self.device.destroy_command_pool(self.command_pool, None);

            self.device.destroy_image_view(self.depth_image_view, None);
            self.allocator
                .destroy_image(self.depth_image, &mut self.depth_image_memory);

            if let Some(mut msaa_color) = self.msaa_color.take() {
                self.device.destroy_image_view(msaa_color.view, None);
                self.allocator
                    .destroy_image(msaa_color.image, &mut msaa_color.memory);
            }

            for i in 0..MAX_FRAMES_IN_FLIGHT {
                self.device
                    .destroy_image_view(self.resolve_image_views[i], None);
                self.allocator
                    .destroy_image(self.resolve_images[i], &mut self.resolve_image_memories[i]);
            }

            for (_frame, old_pipeline, old_pipeline_layout, old_descriptor_set_layouts) in
                &self.old_pipelines
            {
                self.device.destroy_pipeline(*old_pipeline, None);
                self.device
                    .destroy_pipeline_layout(*old_pipeline_layout, None);

                for &desc_set_layout in old_descriptor_set_layouts {
                    self.device
                        .destroy_descriptor_set_layout(desc_set_layout, None);
                }
            }

            if let Some(picking) = self.picking.take() {
                picking.destroy(&self.allocator, &self.device);
            }

            self.cleanup_swapchain();

            self.descriptor_heap.destroy(&self.device);

            for texture in self.textures.take_all() {
                self.destroy_texture(texture);
            }
            for storage_texture in self.storage_textures.take_all() {
                self.destroy_storage_texture(storage_texture);
            }
            for pipeline in self.pipelines.take_all() {
                self.destroy_pipeline(pipeline);
            }
            for mut index_buffer in self.index_buffers.take_all() {
                self.allocator
                    .destroy_buffer(index_buffer.buffer, &mut index_buffer.allocation);
            }
            for compute_pipeline in self.compute_pipelines.take_all() {
                self.destroy_compute_pipeline(compute_pipeline);
            }
            for buffers_per_frame in self.uniform_buffers.take_all() {
                for uniform_buffer in buffers_per_frame {
                    self.destroy_uniform_buffer(uniform_buffer);
                }
            }
            for buffers_per_frame in self.storage_buffers.take_all() {
                for storage_buffer in buffers_per_frame {
                    self.destroy_storage_buffer(storage_buffer);
                }
            }
            for storage_buffer in self.singleton_buffers.take_all() {
                self.destroy_storage_buffer(storage_buffer);
            }

            // Drop egui before device destruction so it can clean up its Vulkan resources
            drop(self.egui.take());

            // All allocations must be freed by this point; VMA reports leaks here.
            std::mem::ManuallyDrop::drop(&mut self.allocator);

            self.device.destroy_device(None);

            // NOTE This must be called before dropping the sdl window,
            // which means that the Renderer must be dropped before the window.
            // That should happen by default, since Renderer::init requires a window,
            // and rust drops variables in reverse initialization order.
            SDL_Vulkan_DestroySurface(self.instance.handle(), self.surface, std::ptr::null());

            if ENABLE_VALIDATION {
                self.debug_loader
                    .destroy_debug_utils_messenger(self.debug_ext, None);
            }

            self.instance.destroy_instance(None);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFilter {
    Linear,
    Nearest,
}

/// How texture coordinates outside [0, 1] are resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureWrap {
    Repeat,
    ClampToEdge,
    MirroredRepeat,
}

/// How the sampler interprets the texture's stored 8-bit values.
///
/// `Srgb` applies the sRGB→linear transfer on sample (the right choice for
/// authored color images); `Unorm` hands the raw value to the shader, which is
/// what fixed-function pipelines that do their own math on raw values need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureColorSpace {
    #[default]
    Srgb,
    Unorm,
}

/// Settings that live in the `VkSampler` rather than the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SamplerOptions {
    pub filter: TextureFilter,
    pub wrap_u: TextureWrap,
    pub wrap_v: TextureWrap,
}

impl Default for SamplerOptions {
    fn default() -> Self {
        Self {
            filter: TextureFilter::Linear,
            wrap_u: TextureWrap::Repeat,
            wrap_v: TextureWrap::Repeat,
        }
    }
}

/// Options for [`Renderer::create_texture_with_options`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextureOptions {
    pub sampler: SamplerOptions,
    pub color_space: TextureColorSpace,
}

/// Borrowed RGBA8 texel data
/// four bytes per texel, rows top to bottom, no padding
#[derive(Debug, Clone, Copy)]
pub struct RgbaPixels<'a> {
    width: u32,
    height: u32,
    bytes: &'a [u8],
}

impl<'a> RgbaPixels<'a> {
    pub fn new(width: u32, height: u32, bytes: &'a [u8]) -> Result<Self, InvalidRgbaPixels> {
        if width == 0 || height == 0 {
            return Err(InvalidRgbaPixels::Empty { width, height });
        }

        // u32 * u32 * 4 overflows u32 but not usize on the 64-bit targets that
        // this builds for; checked anyway so a 32-bit build can't wrap into a
        // too-small expectation that a short buffer would satisfy
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|texels| texels.checked_mul(4))
            .ok_or(InvalidRgbaPixels::DimensionsOverflow { width, height })?;

        if bytes.len() != expected {
            return Err(InvalidRgbaPixels::ByteLength {
                width,
                height,
                expected,
                actual: bytes.len(),
            });
        }

        Ok(Self {
            width,
            height,
            bytes,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

fn get_required_layers() -> Vec<&'static std::ffi::CStr> {
    if ENABLE_VALIDATION {
        vec![c"VK_LAYER_KHRONOS_validation"]
    } else {
        vec![]
    }
}

fn check_required_layers(entry: &ash::Entry) -> eros::Result<()> {
    let required_layers = get_required_layers();
    let available_layers = unsafe { entry.enumerate_instance_layer_properties()? };

    for required_layer in required_layers {
        let mut found = false;
        for prop in &available_layers {
            let layer_name = vk_str_bytes(&prop.layer_name);
            if layer_name == required_layer.to_bytes() {
                found = true;
                break;
            }
        }

        if !found {
            let required_layer = required_layer.to_string_lossy();
            eros::bail!("missing required layer: {required_layer}");
        }
    }

    Ok(())
}

fn check_required_extensions(entry: &ash::Entry) -> eros::Result<()> {
    let mut required_extensions = vec![ash::khr::surface::NAME, platform::OS_SURFACE_EXT];

    required_extensions.push(ash::ext::debug_utils::NAME);

    let available_extensions = unsafe { entry.enumerate_instance_extension_properties(None)? };

    for required_ext in &required_extensions {
        let mut found = false;
        for prop in &available_extensions {
            let ext_name: Vec<u8> = vk_str_bytes(&prop.extension_name);
            if ext_name == required_ext.to_bytes() {
                found = true;
                break;
            }
        }

        if !found {
            let required_layer = required_ext.to_string_lossy();
            eros::bail!("missing required extension: {required_layer}");
        }
    }

    Ok(())
}

/// trims a null-terminated c string from vulkan to only include
/// non-null bytes for comparison with CStr constants
fn vk_str_bytes(vk_str: &[c_char]) -> Vec<u8> {
    vk_str
        .iter()
        .map(|byte| *byte as u8)
        .take_while(|byte| *byte != b'\0')
        .collect()
}

struct QueueFamilyIndices {
    graphics: u32,
    presentation: u32,
}

impl QueueFamilyIndices {
    fn find(
        instance: &ash::Instance,
        surface_ext: &ash::khr::surface::Instance,
        surface: vk::SurfaceKHR,
        physical_device: vk::PhysicalDevice,
    ) -> Result<Option<Self>, vk::Result> {
        let queue_families =
            unsafe { instance.get_physical_device_queue_family_properties(physical_device) };

        let mut graphics = None;
        let mut presentation = None;

        for (i, family) in queue_families.iter().enumerate() {
            // NOTE this also implies vk::QueueFlags::TRANSFER
            if family.queue_flags.contains(vk::QueueFlags::GRAPHICS) {
                debug_assert!(
                    family.queue_flags.contains(vk::QueueFlags::COMPUTE),
                    "Graphics queue family must also support compute"
                );
                graphics = Some(i as u32);
            }

            let supports_presentation = unsafe {
                surface_ext.get_physical_device_surface_support(
                    physical_device,
                    i as u32,
                    surface,
                )?
            };
            if supports_presentation {
                presentation = Some(i as u32)
            }
        }

        let indices = match (graphics, presentation) {
            (Some(graphics), Some(presentation)) => Some(Self {
                graphics,
                presentation,
            }),
            _ => None,
        };

        Ok(indices)
    }
}

const REQUIRED_DEVICE_EXTENSIONS: [&CStr; 1] = [
    // always required
    vk::KHR_SWAPCHAIN_NAME,
    // NOTE shader draw parameters (required by slang's generated spirv after 2025.10)
    // is core in 1.1; the feature bit is enabled via PhysicalDeviceVulkan11Features
];

fn choose_physical_device(
    instance: &ash::Instance,
    surface_ext: &ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
    prefer_integrated: Option<bool>,
) -> eros::Result<(
    vk::PhysicalDevice,
    QueueFamilyIndices,
    vk::PhysicalDeviceProperties,
)> {
    let physical_devices: Vec<vk::PhysicalDevice> =
        unsafe { instance.enumerate_physical_devices()? };

    // this corresponds to the tutorial's 'isDeviceSuitable'
    let mut devices_with_indices_and_props = vec![];
    for physical_device in physical_devices {
        let props = unsafe { instance.get_physical_device_properties(physical_device) };

        if props.api_version < VULKAN_API_VERSION {
            let device_name = device_name_as_string(props);
            let major = vk::api_version_major(props.api_version);
            let minor = vk::api_version_minor(props.api_version);
            log::warn!("skipping device {device_name}: Vulkan {major}.{minor} < 1.3");

            continue;
        }

        let indices = QueueFamilyIndices::find(instance, surface_ext, surface, physical_device)?;
        let Some(indices) = indices else {
            continue;
        };

        let supports_extensions =
            check_device_extension_support(instance, physical_device, &REQUIRED_DEVICE_EXTENSIONS)?;
        if !supports_extensions {
            continue;
        }

        let swapchain_support =
            SwapChainSupportDetails::query(surface_ext, surface, physical_device)?;
        let swapchain_adequate =
            !swapchain_support.formats.is_empty() && !swapchain_support.present_modes.is_empty();
        if !swapchain_adequate {
            continue;
        }

        let mut vulkan_11_features = vk::PhysicalDeviceVulkan11Features::default();
        let mut vulkan_12_features = vk::PhysicalDeviceVulkan12Features::default();
        let mut vulkan_13_features = vk::PhysicalDeviceVulkan13Features::default();
        let mut features2 = vk::PhysicalDeviceFeatures2::default()
            .push_next(&mut vulkan_11_features)
            .push_next(&mut vulkan_12_features)
            .push_next(&mut vulkan_13_features);
        unsafe { instance.get_physical_device_features2(physical_device, &mut features2) };
        let features = features2.features;

        let missing_features: Vec<&str> = [
            (features.sampler_anisotropy, "samplerAnisotropy"),
            (features.texture_compression_bc, "textureCompressionBC"),
            (
                features.shader_sampled_image_array_dynamic_indexing,
                "shaderSampledImageArrayDynamicIndexing",
            ),
            (
                features.shader_storage_image_array_dynamic_indexing,
                "shaderStorageImageArrayDynamicIndexing",
            ),
            (features.multi_draw_indirect, "multiDrawIndirect"),
            (
                vulkan_11_features.shader_draw_parameters,
                "shaderDrawParameters",
            ),
            (vulkan_12_features.timeline_semaphore, "timelineSemaphore"),
            (
                vulkan_12_features.buffer_device_address,
                "bufferDeviceAddress",
            ),
            (vulkan_12_features.descriptor_indexing, "descriptorIndexing"),
            (
                vulkan_12_features.runtime_descriptor_array,
                "runtimeDescriptorArray",
            ),
            (
                vulkan_12_features.shader_sampled_image_array_non_uniform_indexing,
                "shaderSampledImageArrayNonUniformIndexing",
            ),
            (
                vulkan_12_features.shader_storage_image_array_non_uniform_indexing,
                "shaderStorageImageArrayNonUniformIndexing",
            ),
            (
                vulkan_12_features.descriptor_binding_partially_bound,
                "descriptorBindingPartiallyBound",
            ),
            (
                vulkan_12_features.descriptor_binding_sampled_image_update_after_bind,
                "descriptorBindingSampledImageUpdateAfterBind",
            ),
            (
                vulkan_12_features.descriptor_binding_storage_image_update_after_bind,
                "descriptorBindingStorageImageUpdateAfterBind",
            ),
            (
                vulkan_12_features.descriptor_binding_update_unused_while_pending,
                "descriptorBindingUpdateUnusedWhilePending",
            ),
            (vulkan_13_features.dynamic_rendering, "dynamicRendering"),
            (vulkan_13_features.synchronization2, "synchronization2"),
        ]
        .into_iter()
        .filter(|(supported, _name)| *supported != vk::TRUE)
        .map(|(_supported, name)| name)
        .collect();

        if !missing_features.is_empty() {
            log::warn!(
                "skipping device {}: missing required features: {}",
                device_name_as_string(props),
                missing_features.join(", ")
            );
            continue;
        }

        let undersized_limits = undersized_limits(instance, physical_device);
        if !undersized_limits.is_empty() {
            log::warn!(
                "skipping device {}: descriptor limits too small for the bindless \
                 texture heap: {}",
                device_name_as_string(props),
                undersized_limits.join(", ")
            );
            continue;
        }

        // Require that every texture format we use can be sampled
        let unsupported_formats: Vec<String> = TEXTURE_FORMATS
            .iter()
            .filter(|(format, _block)| {
                find_supported_format(
                    instance,
                    physical_device,
                    &[*format],
                    vk::ImageTiling::OPTIMAL,
                    texture_format_features(),
                )
                .is_none()
            })
            .map(|(format, _block)| format!("{format:?}"))
            .collect();

        if !unsupported_formats.is_empty() {
            log::warn!(
                "skipping device {}: cannot sample texture formats: {}",
                device_name_as_string(props),
                unsupported_formats.join(", ")
            );
            continue;
        }

        devices_with_indices_and_props.push((physical_device, indices, props));
    }

    devices_with_indices_and_props.sort_by_key(|(_physical_device, _indices, props)| {
        match props.device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU if prefer_integrated == Some(true) => 1,
            vk::PhysicalDeviceType::INTEGRATED_GPU if prefer_integrated == Some(true) => 0,
            vk::PhysicalDeviceType::DISCRETE_GPU => 0,
            vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
            vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
            vk::PhysicalDeviceType::CPU => 3,
            vk::PhysicalDeviceType::OTHER => 4,
            _ => 5,
        }
    });

    let Some(chosen_device) = devices_with_indices_and_props.into_iter().next() else {
        eros::bail!(
            "no suitable graphics device available \
             (requires Vulkan 1.3 with dynamicRendering, synchronization2, \
             timelineSemaphore and bufferDeviceAddress, the descriptor-indexing \
             features and limits used by the bindless texture heap \
             (runtimeDescriptorArray, partially-bound and update-after-bind \
             sampled and storage images), plus linear-filtered sampling of the RGBA8 and \
             BC7 texture formats)"
        );
    };

    if let Some(prefer_integrated) = prefer_integrated {
        let preferred_type = if prefer_integrated {
            vk::PhysicalDeviceType::INTEGRATED_GPU
        } else {
            vk::PhysicalDeviceType::DISCRETE_GPU
        };
        let chosen_device_name = device_name_as_string(chosen_device.2);
        if chosen_device.2.device_type == preferred_type {
            log::info!("using device: {chosen_device_name}");
        } else {
            log::warn!(
                "no suitable {preferred_type:?} available, using device: {chosen_device_name}"
            );
        }
    }

    #[cfg(debug_assertions)]
    {
        let chosen_device_name = device_name_as_string(chosen_device.2);
        log::trace!("using device: {chosen_device_name}");
    }

    Ok(chosen_device)
}

/// Names the update-after-bind limits reported by this device as too small to hold
/// `MAX_BINDLESS_TEXTURES`, each with its value; empty means the device is fine.
///
/// A combined image sampler consumes a sampler descriptor *and* a sampled-image
/// descriptor, so all four of those update-after-bind limits apply. The heap's
/// storage-image binding adds the two storage-image limits.
pub fn undersized_limits(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> Vec<String> {
    let mut vulkan_12_properties = vk::PhysicalDeviceVulkan12Properties::default();
    let mut properties2 =
        vk::PhysicalDeviceProperties2::default().push_next(&mut vulkan_12_properties);
    unsafe { instance.get_physical_device_properties2(physical_device, &mut properties2) };

    [
        (
            vulkan_12_properties.max_per_stage_descriptor_update_after_bind_samplers,
            "maxPerStageDescriptorUpdateAfterBindSamplers",
        ),
        (
            vulkan_12_properties.max_per_stage_descriptor_update_after_bind_sampled_images,
            "maxPerStageDescriptorUpdateAfterBindSampledImages",
        ),
        (
            vulkan_12_properties.max_descriptor_set_update_after_bind_samplers,
            "maxDescriptorSetUpdateAfterBindSamplers",
        ),
        (
            vulkan_12_properties.max_descriptor_set_update_after_bind_sampled_images,
            "maxDescriptorSetUpdateAfterBindSampledImages",
        ),
        (
            vulkan_12_properties.max_per_stage_descriptor_update_after_bind_storage_images,
            "maxPerStageDescriptorUpdateAfterBindStorageImages",
        ),
        (
            vulkan_12_properties.max_descriptor_set_update_after_bind_storage_images,
            "maxDescriptorSetUpdateAfterBindStorageImages",
        ),
    ]
    .into_iter()
    .filter(|(limit, _name)| *limit < descriptor_heap::MAX_BINDLESS_TEXTURES)
    .map(|(limit, name)| {
        format!(
            "{name} is {limit}, need {}",
            descriptor_heap::MAX_BINDLESS_TEXTURES
        )
    })
    .collect()
}

fn device_name_as_string(props: vk::PhysicalDeviceProperties) -> String {
    let device_name_bytes: Vec<u8> = props
        .device_name
        .into_iter()
        .filter(|&i| i != 0)
        .map(|i| i as u8)
        .collect();

    String::from_utf8_lossy(&device_name_bytes).to_string()
}

const PREFERRED_SURFACE_FORMAT: vk::SurfaceFormatKHR = vk::SurfaceFormatKHR {
    format: vk::Format::B8G8R8A8_SRGB,
    color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR,
};

fn choose_swap_surface_format(swapchain: &SwapChainSupportDetails) -> vk::SurfaceFormatKHR {
    if swapchain.formats.contains(&PREFERRED_SURFACE_FORMAT) {
        return PREFERRED_SURFACE_FORMAT;
    }

    swapchain.fallback_format
}

fn choose_swap_present_mode(available_modes: &[vk::PresentModeKHR]) -> vk::PresentModeKHR {
    if available_modes.contains(&vk::PresentModeKHR::MAILBOX) {
        // burns battery on mobile or a laptop, good otherwise
        return vk::PresentModeKHR::MAILBOX;
    }

    // aka vsync; guaranteed to be supported
    vk::PresentModeKHR::FIFO
}

fn check_device_extension_support(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    required_extensions: &[&'static CStr],
) -> Result<bool, vk::Result> {
    let mut required_extensions: BTreeSet<Vec<u8>> = required_extensions
        .iter()
        .map(|&cstr| cstr.to_bytes().to_owned())
        .collect();

    let device_ext_props =
        unsafe { instance.enumerate_device_extension_properties(physical_device)? };
    for prop in device_ext_props {
        let bytes = vk_str_bytes(&prop.extension_name);
        required_extensions.remove(&bytes);
    }

    Ok(required_extensions.is_empty())
}

fn choose_swap_extent(window: &Window, capabilities: &vk::SurfaceCapabilitiesKHR) -> vk::Extent2D {
    // u32::MAX is used as a sentinel value that means 'refer to the bounds'
    if capabilities.current_extent.width != u32::MAX {
        return capabilities.current_extent;
    }

    let (sdl_width, sdl_height) = window.size_in_pixels();

    let width = sdl_width.clamp(
        capabilities.min_image_extent.width,
        capabilities.max_image_extent.width,
    );

    let height = sdl_height.clamp(
        capabilities.min_image_extent.height,
        capabilities.max_image_extent.height,
    );

    vk::Extent2D { width, height }
}

struct CreatedSwapchain {
    swapchain: vk::SwapchainKHR,
    image_format: vk::Format,
    image_extent: vk::Extent2D,
}

fn create_swapchain(
    window: &Window,
    swapchain_device_ext: &ash::khr::swapchain::Device,
    surface_ext: &ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
    physical_device: vk::PhysicalDevice,
    queue_family_indices: &QueueFamilyIndices,
) -> Result<CreatedSwapchain, vk::Result> {
    let swapchain_support = SwapChainSupportDetails::query(surface_ext, surface, physical_device)?;

    let surface_format = choose_swap_surface_format(&swapchain_support);
    let present_mode = choose_swap_present_mode(&swapchain_support.present_modes);
    let image_extent = choose_swap_extent(window, &swapchain_support.capabilities);

    // the number of images in the swapchain
    // going too low can result in the application blocking on the GPU
    let desired_image_count = swapchain_support.capabilities.min_image_count + 1;
    let max_image_count = swapchain_support.capabilities.max_image_count;
    // 0 is a sentinel value meaning no maximum
    let max_image_count = if max_image_count == 0 {
        u32::MAX
    } else {
        max_image_count
    };
    let image_count = desired_image_count.clamp(0, max_image_count);

    let create_info = vk::SwapchainCreateInfoKHR::default()
        .surface(surface)
        .min_image_count(image_count)
        .image_format(surface_format.format)
        .image_color_space(surface_format.color_space)
        .image_extent(image_extent)
        .image_array_layers(1) // only not one for stereoscopic 3D (VR?)
        .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST); // TRANSFER_DST for render scaling blit

    let create_info_indices = [
        queue_family_indices.graphics,
        queue_family_indices.presentation,
    ];
    let create_info = if queue_family_indices.graphics != queue_family_indices.presentation {
        // different queue families; the uncommon case
        // the tutorial recommends avoiding concurrent sharing mode if possible
        // but this involves the ownership portion of the vulkan API
        create_info
            .image_sharing_mode(vk::SharingMode::CONCURRENT)
            .queue_family_indices(&create_info_indices)
    } else {
        // same queue family; the common case
        create_info.image_sharing_mode(vk::SharingMode::EXCLUSIVE)
    };

    let create_info = create_info
        // no flip / rotation on swapchain images
        .pre_transform(swapchain_support.capabilities.current_transform)
        // for window transparency
        .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
        .present_mode(present_mode)
        .clipped(true)
        // used during resizing & similar swapchain recreations
        .old_swapchain(vk::SwapchainKHR::null());

    let swapchain = unsafe { swapchain_device_ext.create_swapchain(&create_info, None)? };

    Ok(CreatedSwapchain {
        swapchain,
        image_format: surface_format.format,
        image_extent,
    })
}

fn create_logical_device(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    indices: &QueueFamilyIndices,
) -> Result<ash::Device, vk::Result> {
    let unique_queue_families = BTreeSet::from([indices.graphics, indices.presentation]);

    let mut queue_create_infos = vec![];
    let queue_priorities = [1.0];
    for index in unique_queue_families {
        let queue_create_info = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(index)
            .queue_priorities(&queue_priorities);

        queue_create_infos.push(queue_create_info);
    }

    let mut features = vk::PhysicalDeviceFeatures::default()
        .sampler_anisotropy(true)
        // BC7, for the ktx2 textures; see format_block_info
        .texture_compression_bc(true)
        // for indexing the bindless texture heap by a value loaded from a buffer
        .shader_sampled_image_array_dynamic_indexing(true)
        .shader_storage_image_array_dynamic_indexing(true)
        // cmd_draw_indexed_indirect with a draw count above 1
        .multi_draw_indirect(true)
        .sample_rate_shading(ENABLE_SAMPLE_SHADING);
    if cfg!(debug_assertions) {
        // features used by shader println
        features = features
            .fragment_stores_and_atomics(true)
            .vertex_pipeline_stores_and_atomics(true)
            .shader_int64(true);
    }

    // required by slang's generated spirv after 2025.10
    //   the feature is required by the 2024 roadmap
    //   https://registry.khronos.org/vulkan/specs/latest/html/vkspec.html#profile-features-roadmap-2024
    let mut vulkan_11_features =
        vk::PhysicalDeviceVulkan11Features::default().shader_draw_parameters(true);

    let mut vulkan_12_features = vk::PhysicalDeviceVulkan12Features::default()
        .timeline_semaphore(true)
        .buffer_device_address(true)
        // the bindless texture heap: slang lowers DescriptorHandle<T> to an
        // unbounded UniformConstant array, backed here by a fixed-size,
        // partially-bound set written after it has been bound
        .descriptor_indexing(true)
        .runtime_descriptor_array(true)
        // the getDescriptorFromHandle override decorates every heap access
        // NonUniform; see crates/slang-reflection/src/bindless_options.slang
        .shader_sampled_image_array_non_uniform_indexing(true)
        .shader_storage_image_array_non_uniform_indexing(true)
        .descriptor_binding_partially_bound(true)
        .descriptor_binding_sampled_image_update_after_bind(true)
        .descriptor_binding_storage_image_update_after_bind(true)
        .descriptor_binding_update_unused_while_pending(true);
    if cfg!(debug_assertions) {
        // features used by shader println
        vulkan_12_features = vulkan_12_features
            .vulkan_memory_model(true)
            .vulkan_memory_model_device_scope(true)
            .storage_buffer8_bit_access(true);
    }

    let mut vulkan_13_features = vk::PhysicalDeviceVulkan13Features::default()
        .dynamic_rendering(true)
        .synchronization2(true);

    let mut features2 = vk::PhysicalDeviceFeatures2::default()
        .features(features)
        .push_next(&mut vulkan_11_features)
        .push_next(&mut vulkan_12_features)
        .push_next(&mut vulkan_13_features);

    let enabled_extension_names: Vec<_> = REQUIRED_DEVICE_EXTENSIONS
        .iter()
        .map(|cstr| cstr.as_ptr())
        .collect();

    let create_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_create_infos)
        .enabled_extension_names(&enabled_extension_names)
        .push_next(&mut features2);

    let device = unsafe { instance.create_device(physical_device, &create_info, None)? };

    Ok(device)
}

struct SwapChainSupportDetails {
    capabilities: vk::SurfaceCapabilitiesKHR,
    formats: Vec<vk::SurfaceFormatKHR>,
    fallback_format: vk::SurfaceFormatKHR,
    present_modes: Vec<vk::PresentModeKHR>,
}

impl SwapChainSupportDetails {
    fn query(
        surface_ext: &ash::khr::surface::Instance,
        surface: vk::SurfaceKHR,
        physical_device: vk::PhysicalDevice,
    ) -> Result<Self, vk::Result> {
        let capabilities = unsafe {
            surface_ext.get_physical_device_surface_capabilities(physical_device, surface)?
        };

        let formats =
            unsafe { surface_ext.get_physical_device_surface_formats(physical_device, surface)? };
        let fallback_format = formats
            .first()
            .copied()
            .expect("physical device had no surface formats");

        let present_modes = unsafe {
            surface_ext.get_physical_device_surface_present_modes(physical_device, surface)?
        };

        Ok(Self {
            capabilities,
            formats,
            fallback_format,
            present_modes,
        })
    }
}

fn create_swapchain_image_views(
    device: &ash::Device,
    image_format: vk::Format,
    swapchain_images: &[vk::Image],
) -> Result<Vec<vk::ImageView>, vk::Result> {
    let mut swapchain_image_views = Vec::with_capacity(swapchain_images.len());
    for &image in swapchain_images {
        let image_view =
            create_image_view(device, image, image_format, vk::ImageAspectFlags::COLOR, 1)?;
        swapchain_image_views.push(image_view);
    }

    Ok(swapchain_image_views)
}

/// usage: read_shader_spv("triangle.vert.spv");
#[expect(unused)]
fn read_shader_spv(shader_name: &str) -> Result<Vec<u32>, std::io::Error> {
    let shader_path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "shaders",
        "compiled",
        shader_name,
    ]
    .iter()
    .collect();

    let mut spv_file = BufReader::new(File::open(&shader_path)?);
    let vk_bytes = ash::util::read_spv(&mut spv_file)?;

    Ok(vk_bytes)
}

fn vk_cull_mode(cull: CullMode) -> vk::CullModeFlags {
    match cull {
        CullMode::Back => vk::CullModeFlags::BACK,
        CullMode::Front => vk::CullModeFlags::FRONT,
        CullMode::None => vk::CullModeFlags::NONE,
    }
}

/// (depth_test_enable, compare op). The compare op is ignored when the test is
/// disabled; LESS is passed so the disabled case stays a pure no-op.
fn vk_depth_compare(depth_test: DepthCompare) -> (bool, vk::CompareOp) {
    match depth_test {
        DepthCompare::Less => (true, vk::CompareOp::LESS),
        DepthCompare::LessEqual => (true, vk::CompareOp::LESS_OR_EQUAL),
        DepthCompare::Always => (true, vk::CompareOp::ALWAYS),
        DepthCompare::Disabled => (false, vk::CompareOp::LESS),
    }
}

fn vk_color_write_mask(color_write: [bool; 4]) -> vk::ColorComponentFlags {
    let channels = [
        vk::ColorComponentFlags::R,
        vk::ColorComponentFlags::G,
        vk::ColorComponentFlags::B,
        vk::ColorComponentFlags::A,
    ];

    let mut mask = vk::ColorComponentFlags::empty();
    for (&enabled, channel) in color_write.iter().zip(channels) {
        if enabled {
            mask |= channel;
        }
    }

    mask
}

/// The blend half of [`vk::PipelineColorBlendAttachmentState`], split out of
/// `create_graphics_pipeline` so it is testable without a live device — the
/// same shape as [`vk_cull_mode`] / [`vk_depth_compare`] / [`vk_color_write_mask`].
///
/// The blend op is always ADD
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VkBlendState {
    enable: bool,
    src_color: vk::BlendFactor,
    dst_color: vk::BlendFactor,
    src_alpha: vk::BlendFactor,
    dst_alpha: vk::BlendFactor,
}

/// The factors are ignored when `enable` is false; the disabled case carries the
/// SRC_ALPHA/ONE_MINUS_SRC_ALPHA pair that was hardcoded before raster state
/// became configurable, so disabling stays a pure no-op.
fn vk_blend_state(blend: BlendMode) -> VkBlendState {
    const ALPHA: VkBlendState = VkBlendState {
        enable: true,
        src_color: vk::BlendFactor::SRC_ALPHA,
        dst_color: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        src_alpha: vk::BlendFactor::SRC_ALPHA,
        dst_alpha: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
    };

    match blend {
        BlendMode::Alpha => ALPHA,
        BlendMode::DstAlpha => VkBlendState {
            enable: true,
            src_color: vk::BlendFactor::DST_ALPHA,
            dst_color: vk::BlendFactor::ONE_MINUS_DST_ALPHA,
            src_alpha: vk::BlendFactor::DST_ALPHA,
            dst_alpha: vk::BlendFactor::ONE_MINUS_DST_ALPHA,
        },
        BlendMode::Opaque => VkBlendState {
            enable: false,
            ..ALPHA
        },
    }
}

/// Returns (stencil_test_enable, front-and-back StencilOpState).
fn vk_stencil_state(stencil: StencilMode) -> (bool, vk::StencilOpState) {
    match stencil.0 {
        StencilModeKind::Disabled => (false, vk::StencilOpState::default()),
        // depth_fail_op stays KEEP: a fragment behind opaque geometry must
        // not mark stencil.
        StencilModeKind::Write { reference } => (
            true,
            vk::StencilOpState {
                fail_op: vk::StencilOp::KEEP,
                pass_op: vk::StencilOp::REPLACE,
                depth_fail_op: vk::StencilOp::KEEP,
                compare_op: vk::CompareOp::ALWAYS,
                compare_mask: 0xFF,
                write_mask: 0xFF,
                reference: reference as u32,
            },
        ),
        StencilModeKind::TestEqual { reference } => (
            true,
            vk::StencilOpState {
                fail_op: vk::StencilOp::KEEP,
                pass_op: vk::StencilOp::KEEP,
                depth_fail_op: vk::StencilOp::KEEP,
                compare_op: vk::CompareOp::EQUAL,
                compare_mask: 0xFF,
                write_mask: 0,
                reference: reference as u32,
            },
        ),
    }
}

fn create_graphics_pipeline(
    device: &ash::Device,
    color_format: vk::Format,
    depth_format: Option<vk::Format>,
    msaa_samples: vk::SampleCountFlags,
    pipeline_layout: &ShaderPipelineLayout,
    raster_state: &RasterState,
) -> Result<vk::Pipeline, vk::Result> {
    let vert_shader_spv = &pipeline_layout.vertex_shader.spv_bytes;
    let frag_shader_spv = &pipeline_layout.fragment_shader.spv_bytes;

    let vert_create_info = vk::ShaderModuleCreateInfo::default().code(vert_shader_spv);
    let frag_create_info = vk::ShaderModuleCreateInfo::default().code(frag_shader_spv);

    // the modules only live for this call, whether the pipeline builds or not
    let vert_shader = unsafe { device.create_shader_module(&vert_create_info, None)? };
    let vert_shader = DropGuard::new(vert_shader, |module| unsafe {
        device.destroy_shader_module(module, None);
    });
    let frag_shader = unsafe { device.create_shader_module(&frag_create_info, None)? };
    let frag_shader = DropGuard::new(frag_shader, |module| unsafe {
        device.destroy_shader_module(module, None);
    });

    let vert_create_info = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::VERTEX)
        .module(*vert_shader)
        .name(&pipeline_layout.vertex_shader.entry_point_name);
    let frag_create_info = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::FRAGMENT)
        .module(*frag_shader)
        .name(&pipeline_layout.fragment_shader.entry_point_name);
    let stages = [vert_create_info, frag_create_info];

    let dynamic_states = vec![vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic_state =
        vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    // vertex data is pulled through buffer device addresses, so there is no
    // fixed-function vertex input
    let vertex_input_state = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&[])
        .vertex_attribute_descriptions(&[]);

    let input_assembly_state = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST)
        .primitive_restart_enable(false);

    // relying on dynamic state to fill these in during draw
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);

    let rasterization_state = vk::PipelineRasterizationStateCreateInfo::default()
        .depth_clamp_enable(false)
        .rasterizer_discard_enable(false)
        .polygon_mode(vk::PolygonMode::FILL)
        .line_width(1.0)
        .cull_mode(vk_cull_mode(raster_state.cull))
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .depth_bias_enable(false);

    let multisample_state = vk::PipelineMultisampleStateCreateInfo::default()
        .sample_shading_enable(ENABLE_SAMPLE_SHADING)
        .min_sample_shading(if ENABLE_SAMPLE_SHADING { 0.2 } else { 0.0 })
        .rasterization_samples(msaa_samples);

    // color blend per attached framebuffer
    let blend = vk_blend_state(raster_state.blend);
    let color_blend_attachment = vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(blend.enable)
        .color_blend_op(vk::BlendOp::ADD)
        .alpha_blend_op(vk::BlendOp::ADD)
        .src_color_blend_factor(blend.src_color)
        .dst_color_blend_factor(blend.dst_color)
        .src_alpha_blend_factor(blend.src_alpha)
        .dst_alpha_blend_factor(blend.dst_alpha)
        .color_write_mask(vk_color_write_mask(raster_state.color_write));

    let color_attachments = [color_blend_attachment];
    // global color blending
    let color_blend_state = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&color_attachments);

    let (depth_test_enable, depth_compare_op) = vk_depth_compare(raster_state.depth_test);
    let (stencil_test_enable, stencil_op_state) = vk_stencil_state(raster_state.stencil);
    let depth_stencil_state = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(depth_test_enable)
        .depth_write_enable(raster_state.depth_write)
        .depth_compare_op(depth_compare_op)
        .depth_bounds_test_enable(false)
        .stencil_test_enable(stencil_test_enable)
        .front(stencil_op_state)
        .back(stencil_op_state);

    // Dynamic rendering requires the pipeline's stencil attachment format to
    // match the render pass instance: the depth format itself when it has a
    // stencil aspect (begin_rendering binds it then), UNDEFINED otherwise.
    let stencil_format = depth_format
        .filter(|&format| has_stencil_component(format))
        .unwrap_or(vk::Format::UNDEFINED);
    let color_attachment_formats = [color_format];
    let mut rendering_info = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_attachment_formats)
        .depth_attachment_format(depth_format.unwrap_or(vk::Format::UNDEFINED))
        .stencil_attachment_format(stencil_format);

    let pipeline_info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input_state)
        .input_assembly_state(&input_assembly_state)
        .viewport_state(&viewport_state)
        .rasterization_state(&rasterization_state)
        .multisample_state(&multisample_state)
        .color_blend_state(&color_blend_state)
        .dynamic_state(&dynamic_state)
        .layout(pipeline_layout.pipeline_layout)
        .depth_stencil_state(&depth_stencil_state)
        .push_next(&mut rendering_info);

    let graphics_pipelines = unsafe {
        device.create_graphics_pipelines(vk::PipelineCache::null(), &[pipeline_info], None)
    };
    let graphics_pipelines = graphics_pipelines.map_err(|(pipelines, err)| {
        unsafe { destroy_created_pipelines(device, &pipelines) };
        err
    })?;

    Ok(graphics_pipelines[0])
}

/// A failed batch create can still return non-null handles for the
/// pipelines it did build.
unsafe fn destroy_created_pipelines(device: &ash::Device, pipelines: &[vk::Pipeline]) {
    for &pipeline in pipelines {
        if pipeline != vk::Pipeline::null() {
            unsafe { device.destroy_pipeline(pipeline, None) };
        }
    }
}

/// Destroys a pipeline layout and its owned descriptor set layouts.
/// `descriptor_set_layouts` must not contain the borrowed bindless heap layout.
unsafe fn destroy_pipeline_layout_objects(
    device: &ash::Device,
    pipeline_layout: vk::PipelineLayout,
    descriptor_set_layouts: &[(vk::DescriptorSetLayout, DescriptorCounts)],
) {
    unsafe {
        device.destroy_pipeline_layout(pipeline_layout, None);
        destroy_descriptor_set_layouts(device, descriptor_set_layouts);
    }
}

unsafe fn destroy_descriptor_set_layouts(
    device: &ash::Device,
    descriptor_set_layouts: &[(vk::DescriptorSetLayout, DescriptorCounts)],
) {
    for &(descriptor_set_layout, _) in descriptor_set_layouts {
        unsafe { device.destroy_descriptor_set_layout(descriptor_set_layout, None) };
    }
}

/// Builds `pipeline_layout`'s compute pipeline. The shader module only lives
/// for the call, failure included.
fn create_compute_vk_pipeline(
    device: &ash::Device,
    pipeline_layout: &ComputeShaderPipelineLayout,
) -> Result<vk::Pipeline, vk::Result> {
    let shader_module_create_info =
        vk::ShaderModuleCreateInfo::default().code(&pipeline_layout.compute_shader.spv_bytes);
    let shader_module = unsafe { device.create_shader_module(&shader_module_create_info, None)? };
    let shader_module = DropGuard::new(shader_module, |module| unsafe {
        device.destroy_shader_module(module, None);
    });

    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(*shader_module)
        .name(&pipeline_layout.compute_shader.entry_point_name);

    let compute_pipeline_create_info = vk::ComputePipelineCreateInfo::default()
        .stage(stage)
        .layout(pipeline_layout.pipeline_layout);

    let compute_pipelines = unsafe {
        device.create_compute_pipelines(
            vk::PipelineCache::null(),
            &[compute_pipeline_create_info],
            None,
        )
    };
    let compute_pipelines = compute_pipelines.map_err(|(pipelines, err)| {
        unsafe { destroy_created_pipelines(device, &pipelines) };
        err
    })?;

    Ok(compute_pipelines[0])
}

fn create_command_pool(
    device: &ash::Device,
    queue_family_indicies: &QueueFamilyIndices,
) -> Result<vk::CommandPool, vk::Result> {
    let pool_info = vk::CommandPoolCreateInfo::default()
        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
        .queue_family_index(queue_family_indicies.graphics);

    let command_pool = unsafe { device.create_command_pool(&pool_info, None)? };

    Ok(command_pool)
}

fn create_command_buffers(
    device: &ash::Device,
    command_pool: vk::CommandPool,
) -> Result<[vk::CommandBuffer; MAX_FRAMES_IN_FLIGHT], vk::Result> {
    let alloc_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(command_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(MAX_FRAMES_IN_FLIGHT as u32);

    let buffers = unsafe { device.allocate_command_buffers(&alloc_info)? };

    Ok(buffers.try_into().unwrap())
}

fn create_sync_objects(
    device: &ash::Device,
    swapchain_images: &[vk::Image],
) -> Result<
    (
        [vk::Semaphore; MAX_FRAMES_IN_FLIGHT],
        Vec<vk::Semaphore>,
        vk::Semaphore,
    ),
    vk::Result,
> {
    let mut image_available: [Option<vk::Semaphore>; MAX_FRAMES_IN_FLIGHT] =
        [const { None }; MAX_FRAMES_IN_FLIGHT];
    #[expect(clippy::needless_range_loop)]
    for i in 0..MAX_FRAMES_IN_FLIGHT {
        image_available[i] = Some(unsafe { device.create_semaphore(&Default::default(), None)? });
    }
    let image_available = image_available.map(Option::unwrap);

    let mut render_finished = Vec::with_capacity(swapchain_images.len());
    for _image in swapchain_images {
        let semaphore = unsafe { device.create_semaphore(&Default::default(), None)? };
        render_finished.push(semaphore);
    }

    let frame_timeline = create_timeline_semaphore(device)?;

    Ok((image_available, render_finished, frame_timeline))
}

fn create_timeline_semaphore(device: &ash::Device) -> Result<vk::Semaphore, vk::Result> {
    let mut type_info = vk::SemaphoreTypeCreateInfo::default()
        .semaphore_type(vk::SemaphoreType::TIMELINE)
        .initial_value(0);
    let create_info = vk::SemaphoreCreateInfo::default().push_next(&mut type_info);
    Ok(unsafe { device.create_semaphore(&create_info, None)? })
}

fn upload_index_buffer(
    allocator: &vk_mem::Allocator,
    device: &ash::Device,
    command_pool: vk::CommandPool,
    graphics_queue: vk::Queue,
    indices: &[u32],
) -> Result<(vk::Buffer, vk_mem::Allocation), vk::Result> {
    let buffer_size = std::mem::size_of_val(indices) as u64;
    let (staging_buffer, mut staging_buffer_memory) = create_memory_buffer(
        allocator,
        buffer_size,
        vk::BufferUsageFlags::TRANSFER_SRC,
        BufferMemory::Staging,
    )?;

    unsafe { write_to_gpu_buffer(allocator, &mut staging_buffer_memory, indices)? };

    let (index_buffer, index_buffer_memory) = create_memory_buffer(
        allocator,
        buffer_size,
        vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::INDEX_BUFFER,
        BufferMemory::DeviceLocal,
    )?;

    copy_memory_buffer(
        device,
        command_pool,
        staging_buffer,
        index_buffer,
        buffer_size,
        graphics_queue,
    )?;

    unsafe {
        allocator.destroy_buffer(staging_buffer, &mut staging_buffer_memory);
    }

    Ok((index_buffer, index_buffer_memory))
}

fn copy_memory_buffer(
    device: &ash::Device,
    command_pool: vk::CommandPool,
    src_buffer: vk::Buffer,
    dst_buffer: vk::Buffer,
    size: vk::DeviceSize,
    graphics_queue: vk::Queue,
) -> Result<(), vk::Result> {
    // NOTE it would be better to have a second command pool for transfers,
    // that also uses 'create transient'
    let command_buffer = begin_single_time_commands(device, command_pool)?;

    let regions = [vk::BufferCopy::default().size(size)];
    unsafe { device.cmd_copy_buffer(command_buffer, src_buffer, dst_buffer, &regions) };

    end_single_time_commands(device, command_pool, graphics_queue, command_buffer)?;

    Ok(())
}

/// How a buffer's memory will be accessed, translated to VMA allocation flags.
#[derive(Clone, Copy)]
pub(super) enum BufferMemory {
    /// GPU-only memory (index buffer targets)
    DeviceLocal,
    /// CPU-written upload source, transiently mapped and destroyed after the copy
    Staging,
    /// CPU-written per-frame buffer, persistently mapped (uniform/storage buffers)
    PersistentlyMapped,
    /// GPU-written, CPU-read, persistently mapped (picking readback)
    Readback,
}

impl BufferMemory {
    fn allocation_create_info(self) -> vk_mem::AllocationCreateInfo {
        use vk_mem::{AllocationCreateFlags as Flags, MemoryUsage};

        let mut info = vk_mem::AllocationCreateInfo {
            usage: MemoryUsage::AutoPreferDevice,
            ..Default::default()
        };

        match self {
            Self::DeviceLocal => {}
            Self::Staging => {
                info.usage = MemoryUsage::AutoPreferHost;
                info.flags = Flags::HOST_ACCESS_SEQUENTIAL_WRITE;
            }
            Self::PersistentlyMapped => {
                info.usage = MemoryUsage::Auto;
                info.flags = Flags::HOST_ACCESS_SEQUENTIAL_WRITE | Flags::MAPPED;
            }
            Self::Readback => {
                info.usage = MemoryUsage::AutoPreferHost;
                info.flags = Flags::HOST_ACCESS_RANDOM | Flags::MAPPED;
            }
        }

        // Mapped writes never flush, so require coherent memory for all host access
        if !matches!(self, Self::DeviceLocal) {
            info.required_flags = vk::MemoryPropertyFlags::HOST_COHERENT;
        }

        info
    }
}

pub(super) fn create_memory_buffer(
    allocator: &vk_mem::Allocator,
    buffer_size: vk::DeviceSize,
    buffer_usage: vk::BufferUsageFlags,
    memory: BufferMemory,
) -> Result<(vk::Buffer, vk_mem::Allocation), vk::Result> {
    let buffer_create_info = vk::BufferCreateInfo::default()
        .size(buffer_size)
        .usage(buffer_usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);

    let allocation_create_info = memory.allocation_create_info();
    let (buffer, allocation) =
        unsafe { allocator.create_buffer(&buffer_create_info, &allocation_create_info)? };

    Ok((buffer, allocation))
}

fn descriptor_pool_sizes(
    sets_across_frames: u32,
    total_counts: &DescriptorCounts,
) -> Vec<vk::DescriptorPoolSize> {
    [
        vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::UNIFORM_BUFFER)
            .descriptor_count(sets_across_frames * total_counts.uniform_buffers),
        vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(sets_across_frames * total_counts.combined_texture_samplers),
        vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::SAMPLED_IMAGE)
            .descriptor_count(sets_across_frames * total_counts.sampled_images),
        vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::STORAGE_IMAGE)
            .descriptor_count(sets_across_frames * total_counts.storage_images),
    ]
    .into_iter()
    .filter(|s| s.descriptor_count != 0)
    .collect()
}

fn create_descriptor_pool_from_layouts(
    device: &ash::Device,
    descriptor_set_layouts: &[(ash::vk::DescriptorSetLayout, DescriptorCounts)],
) -> Result<vk::DescriptorPool, vk::Result> {
    let descriptor_sets_per_frame = descriptor_set_layouts.len() as u32;
    let sets_across_frames = descriptor_sets_per_frame * MAX_FRAMES_IN_FLIGHT as u32;

    let total_counts: DescriptorCounts = descriptor_set_layouts.iter().map(|tup| tup.1).sum();

    let pool_sizes = descriptor_pool_sizes(sets_across_frames, &total_counts);

    let pool_create_info = vk::DescriptorPoolCreateInfo::default()
        .pool_sizes(&pool_sizes)
        .max_sets(sets_across_frames);

    let pool = unsafe { device.create_descriptor_pool(&pool_create_info, None)? };

    Ok(pool)
}

fn create_descriptor_pool(
    device: &ash::Device,
    pipeline_layout: &ShaderPipelineLayout,
) -> Result<vk::DescriptorPool, vk::Result> {
    let descriptor_sets_per_frame = pipeline_layout.descriptor_set_layouts.len() as u32;
    let sets_across_frames = descriptor_sets_per_frame * MAX_FRAMES_IN_FLIGHT as u32;

    let total_counts: DescriptorCounts = pipeline_layout
        .descriptor_set_layouts
        .iter()
        .map(|tup| tup.1)
        .sum();

    let pool_sizes = descriptor_pool_sizes(sets_across_frames, &total_counts);

    let pool_create_info = vk::DescriptorPoolCreateInfo::default()
        .pool_sizes(&pool_sizes)
        .max_sets(sets_across_frames);

    let pool = unsafe { device.create_descriptor_pool(&pool_create_info, None)? };

    Ok(pool)
}

#[derive(Debug)]
pub enum LayoutDescription {
    Uniform(UniformBufferDescription),
    Texture(TextureDescription),
    StorageImage(StorageImageDescription),
}

#[derive(Debug)]
pub struct UniformBufferDescription {
    pub size: u64,
    pub binding: u32,
    // the number of descriptors in the descriptor set
    pub descriptor_count: u32,
}

#[derive(Debug)]
pub struct TextureDescription {
    pub binding: u32,
    // the number of descriptors in the descriptor set
    pub descriptor_count: u32,
    // true for SAMPLED_IMAGE (separate texture), false for COMBINED_IMAGE_SAMPLER
    pub sampled_image_only: bool,
}

#[derive(Debug)]
pub struct StorageImageDescription {
    pub layout: vk::ImageLayout,
    pub binding: u32,
    pub descriptor_count: u32,
}

/// Checks the resources a pipeline config supplies against the shader's
/// descriptor set layouts, before any Vulkan object for the pipeline exists.
/// `create_descriptor_sets` indexes the supplied slices by layout position
/// and writes each uniform descriptor with the reflected size as its range,
/// so a short slice or an undersized buffer must be rejected here.
///
/// `uniform_frame_byte_sizes` holds, in layout order, each supplied uniform
/// buffer's logical size in every flight frame. Every frame is checked,
/// because each one backs its own descriptor set.
fn validate_pipeline_resources(
    shader_name: &str,
    layout_bindings: &[Vec<LayoutDescription>],
    uniform_frame_byte_sizes: &[[u64; MAX_FRAMES_IN_FLIGHT]],
    texture_count: usize,
    storage_image_count: usize,
) -> Result<(), PipelineResourceRejected> {
    let descriptions = || layout_bindings.iter().flatten();
    let uniform_descriptions: Vec<&UniformBufferDescription> = descriptions()
        .filter_map(|description| match description {
            LayoutDescription::Uniform(uniform) => Some(uniform),
            _ => None,
        })
        .collect();
    let reflected_texture_count = descriptions()
        .filter(|description| matches!(description, LayoutDescription::Texture(_)))
        .count();
    let reflected_storage_image_count = descriptions()
        .filter(|description| matches!(description, LayoutDescription::StorageImage(_)))
        .count();

    let uniform_count_matches = uniform_frame_byte_sizes.len() == uniform_descriptions.len();
    if !uniform_count_matches {
        return Err(PipelineResourceRejected::UniformBufferCount {
            shader: shader_name.to_owned(),
            expected: uniform_descriptions.len(),
            actual: uniform_frame_byte_sizes.len(),
        });
    }

    let texture_count_matches = texture_count == reflected_texture_count;
    if !texture_count_matches {
        return Err(PipelineResourceRejected::TextureCount {
            shader: shader_name.to_owned(),
            expected: reflected_texture_count,
            actual: texture_count,
        });
    }

    let storage_image_count_matches = storage_image_count == reflected_storage_image_count;
    if !storage_image_count_matches {
        return Err(PipelineResourceRejected::StorageImageCount {
            shader: shader_name.to_owned(),
            expected: reflected_storage_image_count,
            actual: storage_image_count,
        });
    }

    for (index, (description, frame_byte_sizes)) in uniform_descriptions
        .iter()
        .zip(uniform_frame_byte_sizes)
        .enumerate()
    {
        for (frame, &byte_size) in frame_byte_sizes.iter().enumerate() {
            let undersized = byte_size < description.size;
            if undersized {
                return Err(PipelineResourceRejected::UniformBufferSize {
                    shader: shader_name.to_owned(),
                    index,
                    binding: description.binding,
                    frame,
                    actual: byte_size,
                    expected: description.size,
                });
            }
        }
    }

    Ok(())
}

/// A picking pipeline binds only its uniform buffers, so a config that
/// supplies descriptor textures or storage images is rejected rather than
/// having them silently dropped.
fn reject_picking_descriptor_images(
    shader_name: &str,
    texture_count: usize,
    storage_image_count: usize,
) -> Result<(), PipelineResourceRejected> {
    let supplies_images = texture_count != 0 || storage_image_count != 0;
    if supplies_images {
        return Err(PipelineResourceRejected::PickingDescriptorImages {
            shader: shader_name.to_owned(),
            texture_count,
            storage_image_count,
        });
    }

    Ok(())
}

/// Each uniform buffer's logical size in every flight frame, for
/// [`validate_pipeline_resources`].
fn uniform_frame_byte_sizes(
    uniform_buffers_in_layout_frame_order: &[&[RawUniformBuffer; MAX_FRAMES_IN_FLIGHT]],
) -> Vec<[u64; MAX_FRAMES_IN_FLIGHT]> {
    uniform_buffers_in_layout_frame_order
        .iter()
        .map(|frames| frames.each_ref().map(|buffer| buffer.byte_size))
        .collect()
}

fn create_descriptor_sets(
    device: &ash::Device,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set_layouts: &[vk::DescriptorSetLayout],
    uniform_buffers_in_layout_frame_order: &[&[RawUniformBuffer; MAX_FRAMES_IN_FLIGHT]],
    textures: &[&Texture],
    storage_images: &[&storage_texture::StorageTexture],
    layout_bindings: Vec<Vec<LayoutDescription>>,
) -> Result<Vec<vk::DescriptorSet>, vk::Result> {
    // this vec and the resulting vec of descriptor sets are arranged like this:
    // [
    //     frame_0_set_0_binding_0,
    //     frame_0_set_0_binding_1,
    //     frame_0_set_1_binding_0,
    //     frame_0_set_1_binding_1,
    //     frame_1_set_0_binding_0,
    //     frame_1_set_0_binding_1,
    //     frame_1_set_1_binding_0,
    //     frame_1_set_1_binding_1,
    // ]
    let mut set_layouts = vec![];
    for _frame in 0..MAX_FRAMES_IN_FLIGHT {
        for &descriptor_set_layout in descriptor_set_layouts {
            // i = frame * descriptor_set_layouts.len() + layout_offset;
            set_layouts.push(descriptor_set_layout);
        }
    }
    let alloc_info = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(descriptor_pool)
        .set_layouts(&set_layouts);
    let descriptor_sets = unsafe { device.allocate_descriptor_sets(&alloc_info)? };

    for frame in 0..MAX_FRAMES_IN_FLIGHT {
        let mut uniform_buffer_index = 0;
        let mut texture_index = 0;
        let mut storage_image_index = 0;

        #[expect(clippy::needless_range_loop)]
        for layout_offset in 0..descriptor_set_layouts.len() {
            let ds = frame * descriptor_set_layouts.len() + layout_offset;
            let dst_set = descriptor_sets[ds];
            let layout_descriptions = &layout_bindings[layout_offset];

            for description in layout_descriptions {
                match description {
                    LayoutDescription::Uniform(uniform_buffer_description) => {
                        let raw_uniform_buffers_by_frame =
                            uniform_buffers_in_layout_frame_order[uniform_buffer_index];
                        let uniform_buffer = raw_uniform_buffers_by_frame[frame].buffer;

                        let buffer_info = vk::DescriptorBufferInfo::default()
                            .offset(0)
                            .buffer(uniform_buffer)
                            .range(uniform_buffer_description.size);
                        let buffer_info = [buffer_info];
                        let uniform_buffer_write = vk::WriteDescriptorSet::default()
                            .dst_set(dst_set)
                            .dst_binding(uniform_buffer_description.binding)
                            .dst_array_element(0)
                            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                            .descriptor_count(uniform_buffer_description.descriptor_count)
                            .buffer_info(&buffer_info);

                        let writes = [uniform_buffer_write];
                        unsafe { device.update_descriptor_sets(&writes, &[]) };
                        uniform_buffer_index += 1;
                    }

                    LayoutDescription::Texture(texture_description) => {
                        let texture = textures[texture_index];

                        let descriptor_type = if texture_description.sampled_image_only {
                            vk::DescriptorType::SAMPLED_IMAGE
                        } else {
                            vk::DescriptorType::COMBINED_IMAGE_SAMPLER
                        };

                        let image_info = vk::DescriptorImageInfo::default()
                            .image_layout(texture.image_layout)
                            .image_view(texture.image_view)
                            .sampler(texture.sampler);
                        let image_info = [image_info];
                        let image_write = vk::WriteDescriptorSet::default()
                            .dst_set(dst_set)
                            .dst_binding(texture_description.binding)
                            .dst_array_element(0)
                            .descriptor_type(descriptor_type)
                            .descriptor_count(texture_description.descriptor_count)
                            .image_info(&image_info);

                        let writes = [image_write];
                        unsafe { device.update_descriptor_sets(&writes, &[]) };
                        texture_index += 1;
                    }

                    LayoutDescription::StorageImage(storage_image_description) => {
                        let storage_image = storage_images[storage_image_index];

                        let image_info = vk::DescriptorImageInfo::default()
                            .image_layout(storage_image_description.layout)
                            .image_view(storage_image.image_view);
                        let image_info = [image_info];
                        let image_write = vk::WriteDescriptorSet::default()
                            .dst_set(dst_set)
                            .dst_binding(storage_image_description.binding)
                            .dst_array_element(0)
                            .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                            .descriptor_count(storage_image_description.descriptor_count)
                            .image_info(&image_info);

                        let writes = [image_write];
                        unsafe { device.update_descriptor_sets(&writes, &[]) };
                        storage_image_index += 1;
                    }
                }
            }
        }
    }

    Ok(descriptor_sets)
}

/// The single place where a runtime-uploaded texture's format is decided. Both
/// variants are 4 bytes per texel, so only the sampling transfer differs.
fn texture_format(color_space: TextureColorSpace) -> vk::Format {
    match color_space {
        TextureColorSpace::Srgb => vk::Format::R8G8B8A8_SRGB,
        TextureColorSpace::Unorm => vk::Format::R8G8B8A8_UNORM,
    }
}

/// The memory layout of a texture format,
/// in terms of the block unit used for size and alignment calculations.
/// For uncompressed formats, a 'block' is a single texel.
#[derive(Debug, Clone, Copy)]
pub struct FormatBlockInfo {
    pub block_bytes: u32,
    /// texels per block horizontally; 1 for uncompressed formats
    pub block_width: u32,
    /// texels per block vertically; 1 for uncompressed formats
    pub block_height: u32,
}

impl FormatBlockInfo {
    const RGBA8: Self = Self {
        block_bytes: 4,
        block_width: 1,
        block_height: 1,
    };

    const BC7: Self = Self {
        block_bytes: 16,
        block_width: 4,
        block_height: 4,
    };
}

/// The whitelist of texture formats supported for uploads, with the block
/// layout used to store each format's levels. Block-compressed formats (eg. BC7)
/// can be added here as needed.
///
/// `choose_physical_device` proves every entry is samplable before accepting a
/// device, so nothing downstream re-checks the device.
///
/// NOTE anything block-compressed added here needs its device feature enabled
/// in `create_logical_device` and required in `choose_physical_device`, or the
/// format is unusable no matter what this list says.
const TEXTURE_FORMATS: [(vk::Format, FormatBlockInfo); 4] = [
    (vk::Format::R8G8B8A8_SRGB, FormatBlockInfo::RGBA8),
    (vk::Format::R8G8B8A8_UNORM, FormatBlockInfo::RGBA8),
    // needs textureCompressionBC
    (vk::Format::BC7_SRGB_BLOCK, FormatBlockInfo::BC7),
    (vk::Format::BC7_UNORM_BLOCK, FormatBlockInfo::BC7),
];

/// What every format in [`TEXTURE_FORMATS`] has to support to be uploaded and
/// sampled.
fn texture_format_features() -> vk::FormatFeatureFlags {
    vk::FormatFeatureFlags::SAMPLED_IMAGE
        | vk::FormatFeatureFlags::TRANSFER_DST
        | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR
}

/// The block layout used by `format` to store its levels, or `None` if `format`
/// is not uploaded by the renderer. See [`TEXTURE_FORMATS`].
pub fn format_block_info(format: vk::Format) -> Option<FormatBlockInfo> {
    TEXTURE_FORMATS
        .iter()
        .find(|(candidate, _block)| *candidate == format)
        .map(|(_format, block)| *block)
}

/// The extent of mip level `level`, halved per level and clamped at 1.
pub fn mip_extent(extent: vk::Extent2D, level: usize) -> vk::Extent2D {
    vk::Extent2D {
        width: (extent.width >> level).max(1),
        height: (extent.height >> level).max(1),
    }
}

/// The exact byte length occupied by one level of `extent` in `block`'s layout.
/// In whole blocks, so a compressed level rounds its dimensions up.
pub fn level_byte_len(block: FormatBlockInfo, extent: vk::Extent2D) -> usize {
    extent.width.div_ceil(block.block_width) as usize
        * extent.height.div_ceil(block.block_height) as usize
        * block.block_bytes as usize
}

#[derive(Clone, Copy)]
pub(super) struct ImageOptions {
    extent: vk::Extent2D,
    format: vk::Format,
    tiling: vk::ImageTiling,
    usage: vk::ImageUsageFlags,
    mip_levels: u32,
    msaa_samples: vk::SampleCountFlags,
}

pub(super) fn create_vk_image(
    allocator: &vk_mem::Allocator,
    options: ImageOptions,
) -> Result<(vk::Image, vk_mem::Allocation), vk::Result> {
    let image_create_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .extent(options.extent.into())
        .mip_levels(options.mip_levels)
        .array_layers(1)
        .format(options.format)
        .tiling(options.tiling)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .usage(options.usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .samples(options.msaa_samples);

    let allocation_create_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::AutoPreferDevice,
        ..Default::default()
    };
    let (vk_image, allocation) =
        unsafe { allocator.create_image(&image_create_info, &allocation_create_info)? };

    Ok((vk_image, allocation))
}

fn begin_single_time_commands(
    device: &ash::Device,
    command_pool: vk::CommandPool,
) -> Result<vk::CommandBuffer, vk::Result> {
    let command_buffer_allocate_info = vk::CommandBufferAllocateInfo::default()
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_pool(command_pool)
        .command_buffer_count(1);
    let command_buffers =
        unsafe { device.allocate_command_buffers(&command_buffer_allocate_info)? };
    let command_buffer = command_buffers[0];

    let begin_info =
        vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    unsafe { device.begin_command_buffer(command_buffer, &begin_info)? };

    Ok(command_buffer)
}

fn end_single_time_commands(
    device: &ash::Device,
    command_pool: vk::CommandPool,
    graphics_queue: vk::Queue,
    command_buffer: vk::CommandBuffer,
) -> Result<(), vk::Result> {
    let command_buffers = [command_buffer];

    unsafe { device.end_command_buffer(command_buffer)? };

    let command_buffer_infos =
        [vk::CommandBufferSubmitInfo::default().command_buffer(command_buffer)];
    let submit_info = vk::SubmitInfo2::default().command_buffer_infos(&command_buffer_infos);
    let submits = [submit_info];
    unsafe {
        device.queue_submit2(graphics_queue, &submits, vk::Fence::null())?;
        device.device_wait_idle()?;
    }
    unsafe { device.free_command_buffers(command_pool, &command_buffers) };

    Ok(())
}

fn cmd_barrier2(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    image_barriers: &[vk::ImageMemoryBarrier2],
) {
    let dependency_info = vk::DependencyInfo::default().image_memory_barriers(image_barriers);
    unsafe { device.cmd_pipeline_barrier2(command_buffer, &dependency_info) };
}

/// A global memory barrier, covering buffer and image memory alike
fn cmd_memory_barrier2(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    src_stage: vk::PipelineStageFlags2,
    src_access: vk::AccessFlags2,
    dst_stage: vk::PipelineStageFlags2,
    dst_access: vk::AccessFlags2,
) {
    let memory_barriers = [vk::MemoryBarrier2::default()
        .src_stage_mask(src_stage)
        .src_access_mask(src_access)
        .dst_stage_mask(dst_stage)
        .dst_access_mask(dst_access)];
    let dependency_info = vk::DependencyInfo::default().memory_barriers(&memory_barriers);
    unsafe { device.cmd_pipeline_barrier2(command_buffer, &dependency_info) };
}

fn transition_image_layout(
    device: &ash::Device,
    command_pool: vk::CommandPool,
    graphics_queue: vk::Queue,
    image: vk::Image,
    format: vk::Format,
    old_layout: vk::ImageLayout,
    new_layout: vk::ImageLayout,
    mip_levels: u32,
) -> Result<(), vk::Result> {
    let command_buffer = begin_single_time_commands(device, command_pool)?;

    let subresource_range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(0)
        .level_count(mip_levels)
        .base_array_layer(0)
        .layer_count(1);
    let mut barrier = vk::ImageMemoryBarrier2::default()
        .old_layout(old_layout)
        .new_layout(new_layout)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(subresource_range);

    match (old_layout, new_layout) {
        (vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL) => {
            barrier.src_stage_mask = vk::PipelineStageFlags2::NONE;
            barrier.src_access_mask = vk::AccessFlags2::NONE;

            barrier.dst_stage_mask = vk::PipelineStageFlags2::ALL_TRANSFER;
            barrier.dst_access_mask = vk::AccessFlags2::TRANSFER_WRITE;
        }

        (vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL) => {
            barrier.src_stage_mask = vk::PipelineStageFlags2::ALL_TRANSFER;
            barrier.src_access_mask = vk::AccessFlags2::TRANSFER_WRITE;

            barrier.dst_stage_mask = vk::PipelineStageFlags2::FRAGMENT_SHADER;
            barrier.dst_access_mask = vk::AccessFlags2::SHADER_READ;
        }

        (vk::ImageLayout::UNDEFINED, vk::ImageLayout::GENERAL) => {
            barrier.src_stage_mask = vk::PipelineStageFlags2::NONE;
            barrier.src_access_mask = vk::AccessFlags2::NONE;

            barrier.dst_stage_mask = vk::PipelineStageFlags2::COMPUTE_SHADER;
            barrier.dst_access_mask = vk::AccessFlags2::NONE;
        }

        (vk::ImageLayout::UNDEFINED, vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL) => {
            barrier.subresource_range.aspect_mask = vk::ImageAspectFlags::DEPTH;

            if has_stencil_component(format) {
                barrier.subresource_range.aspect_mask |= vk::ImageAspectFlags::STENCIL;
            }

            barrier.src_stage_mask = vk::PipelineStageFlags2::NONE;
            barrier.src_access_mask = vk::AccessFlags2::NONE;

            barrier.dst_stage_mask = vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS;
            barrier.dst_access_mask = vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE;
        }

        transition => {
            // every caller passes one of the transitions above
            unreachable!("layout transition: {transition:?} not supported");
        }
    }

    // https://docs.vulkan.org/spec/latest/chapters/synchronization.html#synchronization-access-types-supported
    cmd_barrier2(device, command_buffer, &[barrier]);

    end_single_time_commands(device, command_pool, graphics_queue, command_buffer)?;

    Ok(())
}

fn copy_buffer_to_image(
    device: &ash::Device,
    command_pool: vk::CommandPool,
    graphics_queue: vk::Queue,
    buffer: vk::Buffer,
    image: vk::Image,
    regions: &[vk::BufferImageCopy],
) -> Result<(), vk::Result> {
    let command_buffer = begin_single_time_commands(device, command_pool)?;

    unsafe {
        device.cmd_copy_buffer_to_image(
            command_buffer,
            buffer,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            regions,
        )
    };

    end_single_time_commands(device, command_pool, graphics_queue, command_buffer)?;

    Ok(())
}

pub(super) fn create_image_view(
    device: &ash::Device,
    image: vk::Image,
    format: vk::Format,
    aspect_mask: vk::ImageAspectFlags,
    mip_levels: u32,
) -> Result<vk::ImageView, vk::Result> {
    let components = vk::ComponentMapping::default()
        // NOTE these are the default
        .r(vk::ComponentSwizzle::IDENTITY)
        .g(vk::ComponentSwizzle::IDENTITY)
        .b(vk::ComponentSwizzle::IDENTITY)
        .a(vk::ComponentSwizzle::IDENTITY);

    let subresource_range = vk::ImageSubresourceRange::default()
        .aspect_mask(aspect_mask)
        .base_mip_level(0)
        .level_count(mip_levels)
        .base_array_layer(0)
        .layer_count(1);

    let create_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(format)
        .components(components)
        .subresource_range(subresource_range);

    let image_view = unsafe { device.create_image_view(&create_info, None)? };

    Ok(image_view)
}

fn vk_address_mode(wrap: TextureWrap) -> vk::SamplerAddressMode {
    match wrap {
        TextureWrap::Repeat => vk::SamplerAddressMode::REPEAT,
        TextureWrap::ClampToEdge => vk::SamplerAddressMode::CLAMP_TO_EDGE,
        TextureWrap::MirroredRepeat => vk::SamplerAddressMode::MIRRORED_REPEAT,
    }
}

fn create_texture_sampler(
    device: &ash::Device,
    physical_device_properties: vk::PhysicalDeviceProperties,
    options: SamplerOptions,
    mip_levels: u32,
) -> Result<vk::Sampler, vk::Result> {
    let filter = match options.filter {
        TextureFilter::Linear => vk::Filter::LINEAR,
        TextureFilter::Nearest => vk::Filter::NEAREST,
    };
    let mipped = mip_levels > 1;
    // anisotropy only means something with a mip chain to sample across
    let max_anisotropy = if mipped {
        physical_device_properties.limits.max_sampler_anisotropy
    } else {
        1.0
    };
    let max_lod = if mipped { vk::LOD_CLAMP_NONE } else { 0.0 };
    let create_info = vk::SamplerCreateInfo::default()
        .mag_filter(filter)
        .min_filter(filter)
        .address_mode_u(vk_address_mode(options.wrap_u))
        .address_mode_v(vk_address_mode(options.wrap_v))
        .address_mode_w(vk_address_mode(options.wrap_u))
        .anisotropy_enable(mipped)
        .max_anisotropy(max_anisotropy)
        .border_color(vk::BorderColor::INT_OPAQUE_BLACK)
        .unnormalized_coordinates(false)
        .compare_enable(false)
        .compare_op(vk::CompareOp::ALWAYS)
        .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
        .mip_lod_bias(0.0)
        .min_lod(0.0)
        .max_lod(max_lod);

    let sampler = unsafe { device.create_sampler(&create_info, None)? };

    Ok(sampler)
}

fn create_depth_buffer_image(
    allocator: &vk_mem::Allocator,
    device: &ash::Device,
    command_pool: vk::CommandPool,
    graphics_queue: vk::Queue,
    swapchain_extent: vk::Extent2D,
    msaa_samples: vk::SampleCountFlags,
    depth_format: vk::Format,
) -> Result<(vk::Image, vk_mem::Allocation, vk::ImageView), vk::Result> {
    let mip_levels = 1;

    let image_options = ImageOptions {
        extent: swapchain_extent,
        format: depth_format,
        tiling: vk::ImageTiling::OPTIMAL,
        usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
        mip_levels,
        msaa_samples,
    };

    let (depth_image, depth_image_memory) = create_vk_image(allocator, image_options)?;

    let mut aspect = vk::ImageAspectFlags::DEPTH;
    if has_stencil_component(depth_format) {
        aspect |= vk::ImageAspectFlags::STENCIL;
    }
    let depth_image_view =
        create_image_view(device, depth_image, depth_format, aspect, mip_levels)?;

    transition_image_layout(
        device,
        command_pool,
        graphics_queue,
        depth_image,
        depth_format,
        vk::ImageLayout::UNDEFINED,
        vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
        mip_levels,
    )?;

    Ok((depth_image, depth_image_memory, depth_image_view))
}

fn find_supported_format(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    candidates: &[vk::Format],
    tiling: vk::ImageTiling,
    features: vk::FormatFeatureFlags,
) -> Option<vk::Format> {
    for &format in candidates {
        let format_properties =
            unsafe { instance.get_physical_device_format_properties(physical_device, format) };

        if tiling == vk::ImageTiling::LINEAR
            && (format_properties.linear_tiling_features & features) == features
        {
            return Some(format);
        }

        if tiling == vk::ImageTiling::OPTIMAL
            && (format_properties.optimal_tiling_features & features) == features
        {
            return Some(format);
        }
    }

    None
}

fn find_depth_format(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    needs_stencil: bool,
) -> vk::Format {
    let candidates: &[vk::Format] = if needs_stencil {
        &[
            vk::Format::D32_SFLOAT_S8_UINT,
            vk::Format::D24_UNORM_S8_UINT,
        ]
    } else {
        &[
            vk::Format::D32_SFLOAT,
            vk::Format::D32_SFLOAT_S8_UINT,
            vk::Format::D24_UNORM_S8_UINT,
        ]
    };
    let tiling = vk::ImageTiling::OPTIMAL;
    let features = vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT;

    find_supported_format(instance, physical_device, candidates, tiling, features)
        .expect("no supported depth format available")
}

fn has_stencil_component(format: vk::Format) -> bool {
    [
        vk::Format::D32_SFLOAT_S8_UINT,
        vk::Format::D24_UNORM_S8_UINT,
    ]
    .contains(&format)
}

fn get_max_usable_sample_count(
    physical_device_properties: vk::PhysicalDeviceProperties,
    max_msaa_samples: MaxMSAASamples,
) -> vk::SampleCountFlags {
    let vk::PhysicalDeviceLimits {
        framebuffer_color_sample_counts,
        framebuffer_depth_sample_counts,
        ..
    } = physical_device_properties.limits;
    let counts = framebuffer_color_sample_counts & framebuffer_depth_sample_counts;

    let descending_options: &[vk::SampleCountFlags] = match max_msaa_samples {
        MaxMSAASamples::Max8 => &[
            vk::SampleCountFlags::TYPE_8,
            vk::SampleCountFlags::TYPE_4,
            vk::SampleCountFlags::TYPE_2,
        ],
        MaxMSAASamples::Max4 => &[vk::SampleCountFlags::TYPE_4, vk::SampleCountFlags::TYPE_2],
        MaxMSAASamples::Max2 => &[vk::SampleCountFlags::TYPE_2],
        MaxMSAASamples::Off => &[],
    };

    for option in descending_options {
        if counts.contains(*option) {
            return *option;
        }
    }

    // no multisampling: the main pass renders directly into the resolve image
    // and skips the resolve attachment entirely (see record_command_buffer)
    vk::SampleCountFlags::TYPE_1
}

/// Allocates the multisampled color attachment.
/// Returns None when MSAA is off; the main pass then renders straight
/// into the frame's resolve image.
fn create_color_image(
    allocator: &vk_mem::Allocator,
    device: &ash::Device,
    swapchain_extent: vk::Extent2D,
    color_format: vk::Format,
    msaa_samples: vk::SampleCountFlags,
) -> Result<Option<MsaaColorImage>, vk::Result> {
    if msaa_samples == vk::SampleCountFlags::TYPE_1 {
        return Ok(None);
    }

    let mip_levels = 1;
    let image_options = ImageOptions {
        extent: swapchain_extent,
        format: color_format,
        tiling: vk::ImageTiling::OPTIMAL,
        usage: vk::ImageUsageFlags::TRANSIENT_ATTACHMENT | vk::ImageUsageFlags::COLOR_ATTACHMENT,
        mip_levels,
        msaa_samples,
    };

    let (image, memory) = create_vk_image(allocator, image_options)?;

    let view = create_image_view(
        device,
        image,
        color_format,
        vk::ImageAspectFlags::COLOR,
        mip_levels,
    )?;

    Ok(Some(MsaaColorImage {
        image,
        memory,
        view,
    }))
}

/// Hot reload swaps SPIR-V and pipeline layouts, but the Rust structs
/// generated at build time (offsets, bindings, workgroup sizes) cannot be
/// updated at runtime. If the reloaded shader's reflected interface changed,
/// writing through the old structs would silently corrupt GPU data — fail
/// loudly instead.
fn assert_shader_interface_unchanged<T: serde::Serialize>(
    embedded: &T,
    fresh: &T,
    source_file_name: &str,
) {
    let embedded = serde_json::to_value(embedded).expect("serialize embedded reflection");
    let fresh = serde_json::to_value(fresh).expect("serialize fresh reflection");
    if embedded != fresh {
        panic!(
            "shader interface changed: '{source_file_name}'\n\
             The reloaded shader's reflected layout no longer matches the Rust \
             structs generated at build time, so hot reload cannot apply this \
             change safely.\n\
             Run `just shaders` and rebuild (restart `just dev`)."
        );
    }
}

struct ShaderPipelineLayout {
    vertex_shader: PrecompiledShader,
    fragment_shader: PrecompiledShader,

    // NOTE the renderer is expected to clean up these fields correctly
    // they need special handling during hot reload
    pipeline_layout: ash::vk::PipelineLayout,
    descriptor_set_layouts: Vec<(ash::vk::DescriptorSetLayout, DescriptorCounts)>,

    /// Where the bindless texture heap sits in `pipeline_layout`
    /// needs to be rebound after every `cmd_bind_pipeline`.
    bindless_heap_set: Option<u32>,

    /// The single `All`-stage range declared by this pipeline's push block, if any.
    push_constant_range: Option<vk::PushConstantRange>,
}

impl ShaderPipelineLayout {
    /// Compiles `shader` from its slang source when hot reload is on, and
    /// otherwise loads its precompiled SPIR-V without invoking slang.
    fn create_from_atlas(
        device: &ash::Device,
        bindless_heap_layout: vk::DescriptorSetLayout,
        shader: &GraphicsShaderInner,
        hot_reload_source_dir: Option<&Path>,
    ) -> eros::Result<Self, PipelineLayoutErrors> {
        let Some(shaders_source_dir) = hot_reload_source_dir else {
            return Self::from_precompiled(device, bindless_heap_layout, shader);
        };

        let shaders::ReflectedShader {
            vertex_shader,
            fragment_shader,
            reflection_json,
        } = shaders::dev_compile_slang_shaders(shader.source_file_name(), shaders_source_dir)
            .map_err(|error| ShaderSourceCompileFailed {
                shader: shader.source_file_name().to_owned(),
                source: error.adapter(),
            })
            .union()?;

        assert_shader_interface_unchanged(
            shader.reflection_json(),
            &reflection_json,
            shader.source_file_name(),
        );

        let vertex_shader = PrecompiledShader {
            spv_bytes: vertex_shader.spv_bytes().union()?,
            entry_point_name: vertex_shader.entry_point_name,
        };

        let fragment_shader = PrecompiledShader {
            spv_bytes: fragment_shader.spv_bytes().union()?,
            entry_point_name: fragment_shader.entry_point_name,
        };

        // checked before vk_create so a panic cannot leak created layouts
        let push_constant_range =
            single_push_constant_range(&reflection_json.pipeline_layout.push_constant_ranges);
        let (pipeline_layout, descriptor_set_layouts) = unsafe {
            reflection_json
                .pipeline_layout
                .vk_create(device, bindless_heap_layout)
                .widen()?
        };

        Ok(ShaderPipelineLayout {
            vertex_shader,
            fragment_shader,
            pipeline_layout,
            descriptor_set_layouts,
            bindless_heap_set: reflection_json.pipeline_layout.bindless_heap_set,
            push_constant_range,
        })
    }

    fn from_precompiled(
        device: &ash::Device,
        bindless_heap_layout: vk::DescriptorSetLayout,
        shader: &GraphicsShaderInner,
    ) -> eros::Result<Self, PipelineLayoutErrors> {
        let precompiled = shader.precompiled_shaders();
        let reflected_layout = shader.pipeline_layout();

        let push_constant_range =
            single_push_constant_range(&reflected_layout.push_constant_ranges);
        let (pipeline_layout, descriptor_set_layouts) = unsafe {
            reflected_layout
                .vk_create(device, bindless_heap_layout)
                .widen()?
        };

        Ok(ShaderPipelineLayout {
            vertex_shader: precompiled.vert,
            fragment_shader: precompiled.frag,
            pipeline_layout,
            descriptor_set_layouts,
            bindless_heap_set: reflected_layout.bindless_heap_set,
            push_constant_range,
        })
    }
}

pub(crate) struct ComputeShaderPipelineLayout {
    compute_shader: PrecompiledShader,

    // NOTE the renderer is expected to clean up these fields correctly
    // they need special handling during hot reload
    pipeline_layout: ash::vk::PipelineLayout,
    descriptor_set_layouts: Vec<(ash::vk::DescriptorSetLayout, DescriptorCounts)>,

    /// see [`ShaderPipelineLayout::bindless_heap_set`]
    bindless_heap_set: Option<u32>,

    /// see [`ShaderPipelineLayout::push_constant_range`]
    push_constant_range: Option<vk::PushConstantRange>,
}

impl ComputeShaderPipelineLayout {
    /// see [`ShaderPipelineLayout::create_from_atlas`]
    fn create_from_atlas(
        device: &ash::Device,
        bindless_heap_layout: vk::DescriptorSetLayout,
        shader: &ComputeShaderInner,
        hot_reload_source_dir: Option<&Path>,
    ) -> eros::Result<Self, PipelineLayoutErrors> {
        let Some(shaders_source_dir) = hot_reload_source_dir else {
            return Self::from_precompiled(device, bindless_heap_layout, shader);
        };

        let shaders::ReflectedComputeShader {
            compute_shader,
            reflection_json,
        } = shaders::dev_compile_slang_compute_shaders(
            shader.source_file_name(),
            shaders_source_dir,
        )
        .map_err(|error| ShaderSourceCompileFailed {
            shader: shader.source_file_name().to_owned(),
            source: error.adapter(),
        })
        .union()?;

        assert_shader_interface_unchanged(
            shader.reflection_json(),
            &reflection_json,
            shader.source_file_name(),
        );

        let compute_shader = PrecompiledShader {
            spv_bytes: compute_shader.spv_bytes().union()?,
            entry_point_name: compute_shader.entry_point_name,
        };

        // checked before vk_create so a panic cannot leak created layouts
        let push_constant_range =
            single_push_constant_range(&reflection_json.pipeline_layout.push_constant_ranges);
        let (pipeline_layout, descriptor_set_layouts) = unsafe {
            reflection_json
                .pipeline_layout
                .vk_create(device, bindless_heap_layout)
                .widen()?
        };

        Ok(ComputeShaderPipelineLayout {
            compute_shader,
            pipeline_layout,
            descriptor_set_layouts,
            bindless_heap_set: reflection_json.pipeline_layout.bindless_heap_set,
            push_constant_range,
        })
    }

    fn from_precompiled(
        device: &ash::Device,
        bindless_heap_layout: vk::DescriptorSetLayout,
        shader: &ComputeShaderInner,
    ) -> eros::Result<Self, PipelineLayoutErrors> {
        let precompiled = shader.precompiled_compute_shader();
        let reflected_layout = shader.pipeline_layout();

        let push_constant_range =
            single_push_constant_range(&reflected_layout.push_constant_ranges);
        let (pipeline_layout, descriptor_set_layouts) = unsafe {
            reflected_layout
                .vk_create(device, bindless_heap_layout)
                .widen()?
        };

        Ok(ComputeShaderPipelineLayout {
            compute_shader: precompiled,
            pipeline_layout,
            descriptor_set_layouts,
            bindless_heap_set: reflected_layout.bindless_heap_set,
            push_constant_range,
        })
    }
}

pub trait ReflectionLayoutBindings {
    fn layout_bindings(&self) -> Vec<Vec<LayoutDescription>>;
}

impl ReflectionLayoutBindings for shaders::json::ReflectionJson {
    fn layout_bindings(&self) -> Vec<Vec<LayoutDescription>> {
        shaders::json::layout_bindings_from_pipeline_layout(&self.pipeline_layout)
    }
}

impl ReflectionLayoutBindings for shaders::json::ComputeReflectionJson {
    fn layout_bindings(&self) -> Vec<Vec<LayoutDescription>> {
        shaders::json::layout_bindings_from_pipeline_layout(&self.pipeline_layout)
    }
}

trait ToVk {
    type Vk;

    fn to_vk(&self) -> Self::Vk;
}

impl ToVk for shaders::json::ReflectedDescriptorSetLayoutBinding {
    type Vk = vk::DescriptorSetLayoutBinding<'static>;

    fn to_vk(&self) -> vk::DescriptorSetLayoutBinding<'static> {
        vk::DescriptorSetLayoutBinding::default()
            .stage_flags(self.stage_flags.to_vk())
            .binding(self.binding)
            .descriptor_count(self.descriptor_count)
            .descriptor_type(self.descriptor_type.to_vk())
    }
}

impl ToVk for shaders::json::ReflectedBindingType {
    type Vk = vk::DescriptorType;

    fn to_vk(&self) -> vk::DescriptorType {
        match self {
            Self::Sampler => vk::DescriptorType::SAMPLER,
            Self::Texture => vk::DescriptorType::SAMPLED_IMAGE,
            Self::ConstantBuffer => vk::DescriptorType::UNIFORM_BUFFER,
            Self::CombinedTextureSampler => vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            Self::StorageImage => vk::DescriptorType::STORAGE_IMAGE,
        }
    }
}

fn create_descriptor_set_layout(
    device: &ash::Device,
    reflected: &ReflectedDescriptorSetLayout,
) -> Result<vk::DescriptorSetLayout, vk::Result> {
    let binding_ranges: Vec<_> = reflected.binding_ranges.iter().map(|b| b.to_vk()).collect();
    let create_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding_ranges);

    unsafe { device.create_descriptor_set_layout(&create_info, None) }
}

trait VkCreate {
    /// The bindless heap layout is appended for shaders that declare a texture handle.
    /// The bindless heap is separate from the ones returned here.
    unsafe fn vk_create(
        &self,
        device: &ash::Device,
        bindless_heap_layout: vk::DescriptorSetLayout,
    ) -> eros::Result<
        (
            vk::PipelineLayout,
            Vec<(vk::DescriptorSetLayout, DescriptorCounts)>,
        ),
        (BindlessHeapSetGap, vk::Result),
    >;
}

impl VkCreate for shaders::json::ReflectedPipelineLayout {
    unsafe fn vk_create(
        &self,
        device: &ash::Device,
        bindless_heap_layout: vk::DescriptorSetLayout,
    ) -> eros::Result<
        (
            vk::PipelineLayout,
            Vec<(vk::DescriptorSetLayout, DescriptorCounts)>,
        ),
        (BindlessHeapSetGap, vk::Result),
    > {
        if let Some(heap_set) = self.bindless_heap_set {
            // slang places the heap immediately after the reflected sets, so
            // appending is enough and no empty placeholder layouts are needed.
            eros::ensure!(
                heap_set as usize == self.descriptor_set_layouts.len(),
                BindlessHeapSetGap {
                    heap_set,
                    reflected_sets: self.descriptor_set_layouts.len(),
                }
            );
        }

        let mut descriptor_set_layouts = DropGuard::new(
            Vec::with_capacity(self.descriptor_set_layouts.len()),
            |set_layouts: Vec<_>| unsafe { destroy_descriptor_set_layouts(device, &set_layouts) },
        );
        for reflected_set_layout in &self.descriptor_set_layouts {
            let counts = DescriptorCounts::from_descriptor_set_layout(reflected_set_layout);
            let created_set_layout =
                create_descriptor_set_layout(device, reflected_set_layout).union()?;
            descriptor_set_layouts.push((created_set_layout, counts));
        }

        let push_constant_ranges: Vec<_> = self
            .push_constant_ranges
            .iter()
            .map(|r| r.to_vk())
            .collect();

        let mut set_layouts: Vec<_> = descriptor_set_layouts.iter().map(|t| t.0).collect();
        if self.bindless_heap_set.is_some() {
            set_layouts.push(bindless_heap_layout);
        }

        let pipeline_layout_info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&set_layouts)
            .push_constant_ranges(&push_constant_ranges);

        let pipeline_layout = unsafe {
            device
                .create_pipeline_layout(&pipeline_layout_info, None)
                .union()?
        };

        Ok((pipeline_layout, DropGuard::dismiss(descriptor_set_layouts)))
    }
}

// how many descriptors there are of each kind in a set layout, for creating the pool
#[derive(Debug, Clone, Copy)]
struct DescriptorCounts {
    uniform_buffers: u32,
    combined_texture_samplers: u32,
    sampled_images: u32,
    storage_images: u32,
}

impl std::iter::Sum for DescriptorCounts {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        let mut sum = Self::ZERO;
        for counts in iter {
            sum = sum + counts;
        }

        sum
    }
}

impl std::ops::Add for DescriptorCounts {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self {
            uniform_buffers: self.uniform_buffers + rhs.uniform_buffers,
            combined_texture_samplers: self.combined_texture_samplers
                + rhs.combined_texture_samplers,
            sampled_images: self.sampled_images + rhs.sampled_images,
            storage_images: self.storage_images + rhs.storage_images,
        }
    }
}

impl DescriptorCounts {
    const ZERO: Self = Self {
        uniform_buffers: 0,
        combined_texture_samplers: 0,
        sampled_images: 0,
        storage_images: 0,
    };

    fn from_descriptor_set_layout(set_layout: &ReflectedDescriptorSetLayout) -> Self {
        let mut uniform_buffers = 0;
        let mut combined_texture_samplers = 0;
        let mut sampled_images = 0;
        let mut storage_images = 0;
        for binding in &set_layout.binding_ranges {
            match binding.descriptor_type {
                shaders::json::ReflectedBindingType::ConstantBuffer => {
                    uniform_buffers += 1;
                }
                shaders::json::ReflectedBindingType::CombinedTextureSampler => {
                    combined_texture_samplers += 1;
                }
                shaders::json::ReflectedBindingType::StorageImage => {
                    storage_images += 1;
                }
                shaders::json::ReflectedBindingType::Sampler => {
                    // Separate sampler — not currently used, counted for pool allocation
                }
                shaders::json::ReflectedBindingType::Texture => {
                    sampled_images += 1;
                }
            }
        }

        Self {
            uniform_buffers,
            combined_texture_samplers,
            sampled_images,
            storage_images,
        }
    }
}

fn single_push_constant_range(
    ranges: &[shaders::json::ReflectedPushConstantRange],
) -> Option<vk::PushConstantRange> {
    assert!(
        ranges.len() <= 1,
        "expected at most one push constant range, got {}",
        ranges.len()
    );

    ranges.first().map(|range| range.to_vk())
}

impl ToVk for shaders::json::ReflectedPushConstantRange {
    type Vk = vk::PushConstantRange;

    fn to_vk(&self) -> vk::PushConstantRange {
        vk::PushConstantRange::default()
            .stage_flags(self.stage_flags.to_vk())
            .offset(self.offset)
            .size(self.size)
    }
}

impl ToVk for shaders::json::ReflectedStageFlags {
    type Vk = vk::ShaderStageFlags;

    fn to_vk(&self) -> vk::ShaderStageFlags {
        match self {
            Self::Vertex => vk::ShaderStageFlags::VERTEX,
            Self::Fragment => vk::ShaderStageFlags::FRAGMENT,
            Self::Compute => vk::ShaderStageFlags::COMPUTE,
            Self::All => vk::ShaderStageFlags::ALL,
            Self::Empty => vk::ShaderStageFlags::empty(),
        }
    }
}

/// The stride of a typed buffer's elements, which codegen asserts matches
/// the shader's std430 array stride.
fn element_stride_of<T>() -> u32 {
    u32::try_from(size_of::<T>()).expect("a GPU element type is smaller than 4 GiB")
}

/// The byte size of `len` elements of `element_stride` bytes, rejecting an
/// empty buffer, which vulkan cannot allocate.
fn byte_size_of_elements(len: u32, element_stride: u32) -> Result<u64, InvalidBufferBytes> {
    if element_stride == 0 {
        return Err(InvalidBufferBytes::ZeroStride);
    }

    if len == 0 {
        return Err(InvalidBufferBytes::Empty);
    }

    Ok(u64::from(len) * u64::from(element_stride))
}

/// The element count of `bytes`: a whole, nonzero number of
/// `element_stride`-byte elements.
fn element_count_of_bytes(
    bytes: &[u8],
    element_stride: u32,
) -> eros::Result<u32, (InvalidBufferBytes, std::num::TryFromIntError)> {
    eros::ensure!(element_stride > 0, InvalidBufferBytes::ZeroStride);
    if bytes.is_empty() {
        eros::bail!(InvalidBufferBytes::Empty);
    }
    let whole_elements = bytes.len().is_multiple_of(element_stride as usize);
    eros::ensure!(
        whole_elements,
        InvalidBufferBytes::PartialElement {
            bytes: bytes.len(),
            element_stride,
        }
    );

    u32::try_from(bytes.len() / element_stride as usize).union()
}

/// Setup-time initial bytes are whole elements that fit `len` of them.
fn check_initial_bytes(
    bytes: &[u8],
    len: u32,
    element_stride: u32,
) -> Result<(), InvalidBufferBytes> {
    let count = bytes.len() / element_stride as usize;
    let whole_elements = bytes.len().is_multiple_of(element_stride as usize);
    if !whole_elements {
        return Err(InvalidBufferBytes::PartialElement {
            bytes: bytes.len(),
            element_stride,
        });
    }

    let exceeds_capacity = count > len as usize;
    if exceeds_capacity {
        return Err(InvalidBufferBytes::TooManyInitialElements { count, len });
    }

    Ok(())
}

/// the interface used by a game to update gpu resources during a renderer draw call
pub struct Gpu<'f> {
    flight_slot: usize,
    uniform_buffers: &'f mut UniformBufferStorage,
    storage_buffers: &'f mut StorageBufferStorage,
    singleton_buffers: &'f SingletonBufferStorage,
}

impl<'f> Gpu<'f> {
    pub fn write_uniform<T: GPUWrite>(
        &mut self,
        uniform_buffer: &mut UniformBufferHandle<T>,
        data: T,
    ) {
        let mapped_mem = self
            .uniform_buffers
            .get_mapped_mem_for_frame(uniform_buffer, self.flight_slot);

        *mapped_mem = data;
    }

    pub fn write_cpu_updated<T: GPUWrite>(
        &mut self,
        storage_buffer: &mut CpuUpdatedBufferHandle<T>,
        data: &[T],
    ) {
        debug_assert!(data.len() <= storage_buffer.len() as usize);
        let len_to_copy = data.len().min(storage_buffer.len() as usize);

        let mapped_mem = self
            .storage_buffers
            .get_mapped_mem_for_frame(storage_buffer, self.flight_slot);

        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), mapped_mem, len_to_copy);
        }
    }

    pub fn write_immutable<T: GPUWrite>(
        &mut self,
        immutable_buffer: &mut ImmutableBufferHandle<T>,
        data: &[T],
    ) {
        debug_assert!(data.len() <= immutable_buffer.len() as usize);
        let len_to_copy = data.len().min(immutable_buffer.len() as usize);

        let mapped_mem = self
            .storage_buffers
            .get_mapped_mem_for_frame_immutable(immutable_buffer, self.flight_slot);

        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), mapped_mem, len_to_copy);
        }
    }

    /// A pointer to the current frame's buffer
    pub fn addr<T>(&self, storage_buffer: &CpuUpdatedBufferHandle<T>) -> Addr<T> {
        Addr::from_raw(
            self.storage_buffers
                .get_device_address_for_frame(storage_buffer, self.flight_slot),
        )
    }

    /// A pointer to the current frame's ping-pong buffer
    ///
    /// We distinguish between current and previous only for GPU-updated buffers,
    /// as these are the only ones that can read the previous frame's output.
    pub fn current_addr<T>(&self, gpu_updated_buffer: &GpuUpdatedBufferHandle<T>) -> Addr<T> {
        Addr::from_raw(
            self.storage_buffers
                .get_device_address_for_frame_gpu_updated(gpu_updated_buffer, self.flight_slot),
        )
    }

    /// A pointer to the previous frame's ping-pong buffer
    ///
    /// We distinguish between current and previous only for GPU-updated buffers,
    /// as these are the only ones that can read the previous frame's output.
    pub fn previous_addr<T>(&self, gpu_updated_buffer: &GpuUpdatedBufferHandle<T>) -> ReadAddr<T> {
        let prev_frame = (self.flight_slot + MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT;
        ReadAddr::from_raw(
            self.storage_buffers
                .get_device_address_for_frame_gpu_updated(gpu_updated_buffer, prev_frame),
        )
    }

    pub fn current_immutable_addr<T>(
        &self,
        immutable_buffer: &ImmutableBufferHandle<T>,
    ) -> ImmutableAddr<T> {
        self.storage_buffers
            .immutable_addr_for_frame(immutable_buffer, self.flight_slot)
    }

    pub fn current_immutable_addr_at<T>(
        &self,
        immutable_buffer: &ImmutableBufferHandle<T>,
        index: u32,
    ) -> ImmutableAddr<T> {
        self.storage_buffers.immutable_element_addr_for_frame(
            immutable_buffer,
            self.flight_slot,
            index,
        )
    }

    pub fn singleton_addr<T>(
        &self,
        singleton_buffer: &SingletonBufferHandle<T>,
    ) -> ImmutableAddr<T> {
        self.singleton_buffers.addr(singleton_buffer)
    }

    pub fn singleton_addr_at<T>(
        &self,
        singleton_buffer: &SingletonBufferHandle<T>,
        index: u32,
    ) -> ImmutableAddr<T> {
        self.singleton_buffers.element_addr(singleton_buffer, index)
    }
}

enum PendingComputeCommand {
    Dispatch {
        pipeline_index: ComputePipelineIndex,
        group_count: [u32; 3],
        /// `None` means "this pipeline does not declare a push block"
        push_constants: Option<PushConstantBytes>,
    },
    Barrier {
        src_stage: vk::PipelineStageFlags2,
        dst_stage: vk::PipelineStageFlags2,
        src_access: vk::AccessFlags2,
        dst_access: vk::AccessFlags2,
    },
}

enum PendingDrawCommand {
    Draw {
        pipeline_index: GraphicsPipelineIndex,
        draw_call: DrawCallConfig,
        /// `None` means "this pipeline does not declare a push block"
        push_constants: Option<PushConstantBytes>,
    },
}

/// A push constant payload captured at queue time.
#[derive(Clone, Copy)]
struct PushConstantBytes {
    bytes: [u8; shaders::json::MAX_PUSH_CONSTANT_BYTES],
    len: u32,
}

impl PushConstantBytes {
    fn from_value<P: PushConstantBlock>(value: &P) -> Self {
        const {
            assert!(
                size_of::<P>() <= shaders::json::MAX_PUSH_CONSTANT_BYTES,
                "push constant block exceeds the 128-byte guaranteed budget"
            )
        };

        let mut bytes = [0u8; shaders::json::MAX_PUSH_CONSTANT_BYTES];
        unsafe {
            std::ptr::copy_nonoverlapping(
                (value as *const P).cast::<u8>(),
                bytes.as_mut_ptr(),
                size_of::<P>(),
            );
        }

        Self {
            bytes,
            len: size_of::<P>() as u32,
        }
    }

    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

/// A reference to the renderer for use in a game's draw callback
pub struct FrameRenderer<'f> {
    renderer: &'f mut Renderer,
    pending_draws: Vec<PendingDrawCommand>,
    pending_compute: Vec<PendingComputeCommand>,
}

impl<'f> FrameRenderer<'f> {
    pub fn new(renderer: &'f mut Renderer) -> Self {
        Self {
            renderer,
            pending_draws: vec![],
            pending_compute: vec![],
        }
    }

    pub fn aspect_ratio(&self) -> f32 {
        self.renderer.aspect_ratio
    }

    pub fn window_resolution(&self) -> Vec2 {
        Vec2::new(self.renderer.width, self.renderer.height)
    }

    /// Returns the internal render resolution (may be lower than display with render scaling)
    pub fn render_resolution(&self) -> Vec2 {
        Vec2::new(
            self.renderer.render_extent.width as f32,
            self.renderer.render_extent.height as f32,
        )
    }

    /// Returns the current render scale (0.25 to 1.0)
    pub fn render_scale(&self) -> f32 {
        self.renderer.render_scale
    }

    pub fn current_immutable_addr<T>(
        &self,
        immutable_buffer: &ImmutableBufferHandle<T>,
    ) -> ImmutableAddr<T> {
        self.renderer
            .storage_buffers
            .immutable_addr_for_frame(immutable_buffer, self.renderer.flight_slot)
    }

    pub fn current_immutable_addr_at<T>(
        &self,
        immutable_buffer: &ImmutableBufferHandle<T>,
        index: u32,
    ) -> ImmutableAddr<T> {
        self.renderer
            .storage_buffers
            .immutable_element_addr_for_frame(immutable_buffer, self.renderer.flight_slot, index)
    }

    pub fn singleton_addr<T>(
        &self,
        singleton_buffer: &SingletonBufferHandle<T>,
    ) -> ImmutableAddr<T> {
        self.renderer.singleton_buffers.addr(singleton_buffer)
    }

    pub fn singleton_addr_at<T>(
        &self,
        singleton_buffer: &SingletonBufferHandle<T>,
        index: u32,
    ) -> ImmutableAddr<T> {
        self.renderer
            .singleton_buffers
            .element_addr(singleton_buffer, index)
    }

    /// Queue a compute dispatch, inserting a barrier with a previous one.
    pub fn dispatch(&mut self, pipeline: &PipelineHandle<Compute, NoPush>, group_count: [u32; 3]) {
        self.push_dispatch(pipeline, group_count, None);
    }

    /// [`Self::dispatch`], with a per-dispatch push constant block
    pub fn dispatch_with_push_constants<P: PushConstantBlock>(
        &mut self,
        pipeline: &PipelineHandle<Compute, PushBlock<P>>,
        group_count: [u32; 3],
        push: &P,
    ) {
        self.push_dispatch(
            pipeline,
            group_count,
            Some(PushConstantBytes::from_value(push)),
        );
    }

    fn push_dispatch<P>(
        &mut self,
        pipeline: &PipelineHandle<Compute, P>,
        group_count: [u32; 3],
        push_constants: Option<PushConstantBytes>,
    ) {
        self.queue_dispatch_raw(pipeline.index(), group_count, push_constants);
    }

    /// The index-level dispatch queue shared with the render graph. Keeps the
    /// positional barrier rule: a dispatch directly after a dispatch gets a
    /// global compute-to-compute barrier between them.
    fn queue_dispatch_raw(
        &mut self,
        pipeline_index: ComputePipelineIndex,
        group_count: [u32; 3],
        push_constants: Option<PushConstantBytes>,
    ) {
        match self.pending_compute.last() {
            Some(PendingComputeCommand::Dispatch { .. }) => {
                self.push_compute_barrier();
            }
            Some(PendingComputeCommand::Barrier { .. }) => {}
            None => {}
        }

        self.pending_compute.push(PendingComputeCommand::Dispatch {
            pipeline_index,
            group_count,
            push_constants,
        });
    }

    fn push_compute_barrier(&mut self) {
        self.pending_compute.push(PendingComputeCommand::Barrier {
            src_stage: vk::PipelineStageFlags2::COMPUTE_SHADER,
            dst_stage: vk::PipelineStageFlags2::COMPUTE_SHADER,
            src_access: vk::AccessFlags2::SHADER_WRITE,
            dst_access: vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
        });
    }

    /// the vk buffer behind an index buffer handle; destroying the buffer
    /// consumes its handle, so a handle always names a live buffer
    fn index_vk_buffer(&self, indices: &IndexBufferHandle) -> vk::Buffer {
        self.renderer
            .index_buffers
            .get_by_index(indices.index().raw())
            .expect("an IndexBufferHandle names a live index buffer")
            .buffer
    }

    /// queue a draw of every index in `indices`
    pub fn queue_draw_indexed(
        &mut self,
        pipeline: &PipelineHandle<Graphics, NoPush>,
        indices: &IndexBufferHandle,
    ) {
        self.push_index_range_draw(pipeline, indices, 0, indices.index_count(), None);
    }

    /// [`Self::queue_draw_indexed`], with a per-draw push constant block
    pub fn queue_draw_indexed_with_push_constants<P: PushConstantBlock>(
        &mut self,
        pipeline: &PipelineHandle<Graphics, PushBlock<P>>,
        indices: &IndexBufferHandle,
        push: &P,
    ) {
        self.push_index_range_draw(
            pipeline,
            indices,
            0,
            indices.index_count(),
            Some(PushConstantBytes::from_value(push)),
        );
    }

    /// queue a draw of `index_count` indices of `indices`, starting at `first_index`
    pub fn queue_draw_index_range(
        &mut self,
        pipeline: &PipelineHandle<Graphics, NoPush>,
        indices: &IndexBufferHandle,
        first_index: u32,
        index_count: u32,
    ) {
        self.push_index_range_draw(pipeline, indices, first_index, index_count, None);
    }

    /// [`Self::queue_draw_index_range`], with a per-draw push constant block
    pub fn queue_draw_index_range_with_push_constants<P: PushConstantBlock>(
        &mut self,
        pipeline: &PipelineHandle<Graphics, PushBlock<P>>,
        indices: &IndexBufferHandle,
        first_index: u32,
        index_count: u32,
        push: &P,
    ) {
        self.push_index_range_draw(
            pipeline,
            indices,
            first_index,
            index_count,
            Some(PushConstantBytes::from_value(push)),
        );
    }

    fn push_index_range_draw<P>(
        &mut self,
        pipeline: &PipelineHandle<Graphics, P>,
        indices: &IndexBufferHandle,
        first_index: u32,
        index_count: u32,
        push_constants: Option<PushConstantBytes>,
    ) {
        // `assert!`, not `debug_assert!`: an index past the end of the index
        // buffer would feed an arbitrary SV_VertexID into the shader's vertex
        // pull, a buffer-device-address load that `robustBufferAccess` does
        // not clamp. The check is one add and compare per draw.
        assert!(
            range_in_bounds(first_index, index_count, indices.index_count()),
            "index range [{first_index}, {first_index} + {index_count}) out of bounds \
             for pipeline {} (index count {})",
            self.renderer
                .renderer_pipeline(pipeline)
                .shader
                .source_file_name(),
            indices.index_count(),
        );

        self.pending_draws.push(PendingDrawCommand::Draw {
            pipeline_index: pipeline.index(),
            draw_call: DrawCallConfig::Indexed {
                index_buffer: self.index_vk_buffer(indices),
                first_index,
                index_count,
            },
            push_constants,
        });
    }

    /// Queues one cmd_draw_indexed_indirect over `draw_count` argument records,
    /// starting at element `first_command` of `args`, reading `indices`
    ///
    /// The shader reads `SV_DrawIndex` to tell the sub-draws apart.
    pub fn queue_draw_indexed_indirect(
        &mut self,
        pipeline: &PipelineHandle<GraphicsIndirect, NoPush>,
        indices: &IndexBufferHandle,
        args: &ImmutableBufferHandle<DrawIndexedIndirectCommand>,
        first_command: u32,
        draw_count: u32,
    ) {
        self.push_indexed_indirect_draw(pipeline, indices, args, first_command, draw_count, None);
    }

    /// [`Self::queue_draw_indexed_indirect`], with a per-command push constant block,
    /// set for the whole multi-draw command
    pub fn queue_draw_indexed_indirect_with_push_constants<P: PushConstantBlock>(
        &mut self,
        pipeline: &PipelineHandle<GraphicsIndirect, PushBlock<P>>,
        indices: &IndexBufferHandle,
        args: &ImmutableBufferHandle<DrawIndexedIndirectCommand>,
        first_command: u32,
        draw_count: u32,
        push: &P,
    ) {
        self.push_indexed_indirect_draw(
            pipeline,
            indices,
            args,
            first_command,
            draw_count,
            Some(PushConstantBytes::from_value(push)),
        );
    }

    fn push_indexed_indirect_draw<P>(
        &mut self,
        pipeline: &PipelineHandle<GraphicsIndirect, P>,
        indices: &IndexBufferHandle,
        args: &ImmutableBufferHandle<DrawIndexedIndirectCommand>,
        first_command: u32,
        draw_count: u32,
        push_constants: Option<PushConstantBytes>,
    ) {
        // `assert!`, not `debug_assert!`: the command processor fetches these
        // records outside the descriptor model, so `robustBufferAccess` does
        // not clamp a fetch past the end of the allocation. The index ranges
        // inside each record cannot be checked at all.
        assert!(
            draw_count > 0,
            "an indirect draw needs at least one command"
        );
        assert!(
            range_in_bounds(first_command, draw_count, args.len()),
            "command range [{first_command}, {first_command} + {draw_count}) out of bounds \
             for an argument buffer of {} command(s)",
            args.len(),
        );

        let offset = args.element_byte_offset(first_command);
        let args_buffer = self
            .renderer
            .storage_buffers
            .vk_buffer_for_frame_immutable(args, self.renderer.flight_slot);

        let draw_call = DrawCallConfig::IndexedIndirect {
            index_buffer: self.index_vk_buffer(indices),
            args_buffer,
            offset,
            draw_count,
        };
        self.pending_draws.push(PendingDrawCommand::Draw {
            pipeline_index: pipeline.index(),
            draw_call,
            push_constants,
        });
    }

    /// queue a vertex-count draw with no index buffer
    pub fn queue_draw_vertex_count(
        &mut self,
        pipeline: &PipelineHandle<Graphics, NoPush>,
        vertex_count: u32,
    ) {
        self.push_vertex_count_draw(pipeline, vertex_count, None);
    }

    /// [`Self::queue_draw_vertex_count`], with a per-draw push constant block
    pub fn queue_draw_vertex_count_with_push_constants<P: PushConstantBlock>(
        &mut self,
        pipeline: &PipelineHandle<Graphics, PushBlock<P>>,
        vertex_count: u32,
        push: &P,
    ) {
        self.push_vertex_count_draw(
            pipeline,
            vertex_count,
            Some(PushConstantBytes::from_value(push)),
        );
    }

    fn push_vertex_count_draw<P>(
        &mut self,
        pipeline: &PipelineHandle<Graphics, P>,
        vertex_count: u32,
        push_constants: Option<PushConstantBytes>,
    ) {
        self.pending_draws.push(PendingDrawCommand::Draw {
            pipeline_index: pipeline.index(),
            draw_call: DrawCallConfig::VertexCount(vertex_count),
            push_constants,
        });
    }

    /// submit all queued draws as this frame's rendering
    pub fn submit_draws(self, gpu_update: impl FnOnce(&mut Gpu)) -> Result<(), DrawError> {
        self.draw_frame(None, gpu_update)
    }

    pub fn draw_indexed(
        mut self,
        pipeline_handle: &PipelineHandle<Graphics, NoPush>,
        indices: &IndexBufferHandle,
        gpu_update: impl FnOnce(&mut Gpu),
    ) -> Result<(), DrawError> {
        self.queue_draw_indexed(pipeline_handle, indices);

        self.submit_draws(gpu_update)
    }

    pub fn draw_vertex_count(
        mut self,
        pipeline_handle: &PipelineHandle<Graphics, NoPush>,
        vertex_count: u32,
        gpu_update: impl FnOnce(&mut Gpu),
    ) -> Result<(), DrawError> {
        self.queue_draw_vertex_count(pipeline_handle, vertex_count);

        self.submit_draws(gpu_update)
    }

    pub fn draw_vertex_count_with_picking(
        mut self,
        main_pipeline: &PipelineHandle<Graphics, NoPush>,
        vertex_count: u32,
        picking_pipeline: &PickingPipelineHandle,
        mouse_position: [f32; 2],
        gpu_update: impl FnOnce(&mut Gpu),
    ) -> Result<(), DrawError> {
        // picking is still single-draw: it hasn't been integrated with the multi-draw queue
        debug_assert!(
            self.pending_draws.is_empty(),
            "draw_vertex_count_with_picking does not support queued draws"
        );

        let render_scale = self.renderer.render_scale;
        let mouse_pixel = [
            (mouse_position[0] * render_scale) as u32,
            (mouse_position[1] * render_scale) as u32,
        ];
        let picking_config = PickingDrawConfig {
            picking_handle: PickingPipelineHandle {
                index: picking_pipeline.index,
            },
            mouse_pixel,
        };
        self.queue_draw_vertex_count(main_pipeline, vertex_count);

        self.draw_frame(Some(picking_config), gpu_update)
    }

    pub fn picked_object_id(&self) -> u32 {
        self.renderer.last_picked_object_id
    }

    fn draw_frame(
        self,
        picking_config: Option<PickingDrawConfig>,
        gpu_update: impl FnOnce(&mut Gpu),
    ) -> Result<(), DrawError> {
        self.draw_frame_with_submission(picking_config, gpu_update, || {})
    }

    fn draw_frame_with_submission(
        self,
        picking_config: Option<PickingDrawConfig>,
        gpu_update: impl FnOnce(&mut Gpu),
        on_submitted: impl FnOnce(),
    ) -> Result<(), DrawError> {
        self.renderer
            .draw_frame(
                self.pending_draws,
                picking_config,
                self.pending_compute,
                gpu_update,
                on_submitted,
            )
            .map_err(DrawError::from)
    }
}

/// true if [first, first + count) fits in a buffer of `total` elements
fn range_in_bounds(first: u32, count: u32, total: u32) -> bool {
    first.checked_add(count).is_some_and(|end| end <= total)
}

#[derive(Debug, Clone, Copy)]
enum DrawCallConfig {
    VertexCount(u32),
    Indexed {
        index_buffer: vk::Buffer,
        first_index: u32,
        index_count: u32,
    },
    IndexedIndirect {
        index_buffer: vk::Buffer,
        args_buffer: vk::Buffer,
        offset: vk::DeviceSize,
        draw_count: u32,
    },
}

impl DrawCallConfig {
    /// The index buffer bound by an indexed draw call, or `None` for a vertex-count draw call.
    fn index_buffer(&self) -> Option<vk::Buffer> {
        match self {
            Self::VertexCount(_) => None,
            Self::Indexed { index_buffer, .. } | Self::IndexedIndirect { index_buffer, .. } => {
                Some(*index_buffer)
            }
        }
    }
}

struct PickingDrawConfig {
    picking_handle: PickingPipelineHandle,
    mouse_pixel: [u32; 2],
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{
        BlendMode, CullMode, DepthCompare, GPUWrite, PushConstantBlock, PushConstantBytes,
        RasterState, StencilSupport, byte_size_of_elements, check_initial_bytes,
        element_count_of_bytes, range_in_bounds, vk_blend_state, vk_color_write_mask, vk_cull_mode,
        vk_depth_compare, vk_stencil_state,
    };
    use super::{
        LayoutDescription, MAX_FRAMES_IN_FLIGHT, StorageImageDescription, TextureDescription,
        UniformBufferDescription, assert_shader_interface_unchanged,
        reject_picking_descriptor_images, validate_pipeline_resources,
    };

    /// byte buffers are validated before any allocation
    #[test]
    fn byte_buffer_sizes_are_whole_nonzero_elements() {
        assert_eq!(element_count_of_bytes(&[0; 48], 24).unwrap(), 2);
        for (bytes, stride, expected) in [
            (&[0u8; 48][..], 0, "stride must be nonzero"),
            (&[], 24, "at least one element"),
            (&[0; 50], 24, "not a whole number of 24-byte elements"),
        ] {
            let error = element_count_of_bytes(bytes, stride).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }

        assert_eq!(byte_size_of_elements(3, 24).unwrap(), 72);
        assert_eq!(
            byte_size_of_elements(u32::MAX, u32::MAX).unwrap(),
            u64::from(u32::MAX) * u64::from(u32::MAX)
        );
        for (len, stride, expected) in [(0, 24, "at least one element"), (3, 0, "nonzero")] {
            let error = byte_size_of_elements(len, stride).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn byte_buffer_validation_errors_remain_typed() {
        let error = element_count_of_bytes(&[0; 50], 24).unwrap_err();
        assert_eq!(
            error.downcast_inner_ref(),
            Some(&super::InvalidBufferBytes::PartialElement {
                bytes: 50,
                element_stride: 24,
            })
        );
        assert_eq!(
            byte_size_of_elements(0, 24),
            Err(super::InvalidBufferBytes::Empty)
        );
        assert_eq!(
            byte_size_of_elements(3, 0),
            Err(super::InvalidBufferBytes::ZeroStride)
        );
        assert_eq!(
            check_initial_bytes(&[0; 40], 4, 8),
            Err(super::InvalidBufferBytes::TooManyInitialElements { count: 5, len: 4 })
        );
    }

    #[test]
    fn initial_bytes_are_whole_elements_that_fit() {
        check_initial_bytes(&[], 4, 8).unwrap();
        check_initial_bytes(&[0; 32], 4, 8).unwrap();
        for (bytes, expected) in [
            (&[0u8; 12][..], "not a whole number of 8-byte elements"),
            (&[0; 40], "5 initial elements do not fit a buffer of 4"),
        ] {
            let error = check_initial_bytes(bytes, 4, 8).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn cull_mode_mapping() {
        assert_eq!(vk_cull_mode(CullMode::Back), vk::CullModeFlags::BACK);
        assert_eq!(vk_cull_mode(CullMode::Front), vk::CullModeFlags::FRONT);
        assert_eq!(vk_cull_mode(CullMode::None), vk::CullModeFlags::NONE);
    }

    #[test]
    fn depth_compare_mapping() {
        assert_eq!(
            vk_depth_compare(DepthCompare::Less),
            (true, vk::CompareOp::LESS)
        );
        assert_eq!(
            vk_depth_compare(DepthCompare::LessEqual),
            (true, vk::CompareOp::LESS_OR_EQUAL)
        );
        assert_eq!(
            vk_depth_compare(DepthCompare::Always),
            (true, vk::CompareOp::ALWAYS)
        );
        // the compare op is ignored when the test is off
        assert!(!vk_depth_compare(DepthCompare::Disabled).0);
    }

    #[test]
    fn color_write_mask_mapping() {
        assert_eq!(
            vk_color_write_mask([true; 4]),
            vk::ColorComponentFlags::RGBA
        );
        assert_eq!(
            vk_color_write_mask([false; 4]),
            vk::ColorComponentFlags::empty()
        );
        assert_eq!(
            vk_color_write_mask([true, false, false, false]),
            vk::ColorComponentFlags::R
        );
        // the mask is in RGBA order, so only alpha is off here
        assert_eq!(
            vk_color_write_mask([true, true, true, false]),
            vk::ColorComponentFlags::R | vk::ColorComponentFlags::G | vk::ColorComponentFlags::B
        );
    }

    #[test]
    fn stencil_write_bakes_replace_with_keep_on_depth_fail() {
        let (enable, state) = vk_stencil_state(StencilSupport(()).write(1));
        assert!(enable);
        assert_eq!(state.compare_op, vk::CompareOp::ALWAYS);
        assert_eq!(state.pass_op, vk::StencilOp::REPLACE);
        assert_eq!(state.fail_op, vk::StencilOp::KEEP);
        // a fragment behind opaque geometry must not mark stencil
        assert_eq!(state.depth_fail_op, vk::StencilOp::KEEP);
        assert_eq!(state.compare_mask, 0xFF);
        assert_eq!(state.write_mask, 0xFF);
        assert_eq!(state.reference, 1);
    }

    #[test]
    fn stencil_test_equal_bakes_equal_with_no_writes() {
        let (enable, state) = vk_stencil_state(StencilSupport(()).test_equal(1));
        assert!(enable);
        assert_eq!(state.compare_op, vk::CompareOp::EQUAL);
        assert_eq!(state.pass_op, vk::StencilOp::KEEP);
        assert_eq!(state.fail_op, vk::StencilOp::KEEP);
        assert_eq!(state.depth_fail_op, vk::StencilOp::KEEP);
        assert_eq!(state.compare_mask, 0xFF);
        assert_eq!(state.write_mask, 0);
        assert_eq!(state.reference, 1);
    }

    /// The default must reproduce the pipeline state that was hardcoded in
    /// create_graphics_pipeline before raster state became configurable.
    #[test]
    fn raster_state_default_matches_original_hardcoded_pipeline() {
        let default = RasterState::default();

        assert_eq!(vk_cull_mode(default.cull), vk::CullModeFlags::BACK);
        assert_eq!(
            vk_blend_state(default.blend),
            vk_blend_state(BlendMode::Alpha)
        );
        assert!(vk_blend_state(default.blend).enable);
        assert_eq!(
            vk_color_write_mask(default.color_write),
            vk::ColorComponentFlags::RGBA
        );
        assert_eq!(
            vk_depth_compare(default.depth_test),
            (true, vk::CompareOp::LESS)
        );
        assert!(default.depth_write);
        let (stencil_test_enable, stencil_op_state) = vk_stencil_state(default.stencil);
        assert!(!stencil_test_enable);
        let vk::StencilOpState {
            fail_op,
            pass_op,
            depth_fail_op,
            compare_op,
            compare_mask,
            write_mask,
            reference,
        } = stencil_op_state;
        assert_eq!(fail_op, vk::StencilOp::default());
        assert_eq!(pass_op, vk::StencilOp::default());
        assert_eq!(depth_fail_op, vk::StencilOp::default());
        assert_eq!(compare_op, vk::CompareOp::default());
        assert_eq!(compare_mask, 0);
        assert_eq!(write_mask, 0);
        assert_eq!(reference, 0);
    }

    /// The predicate guards two queue paths: an index sub-range against an
    /// index buffer's index count, and an indirect command range against an
    /// argument buffer's element count.
    #[test]
    fn range_bounds_check() {
        // in range
        assert!(range_in_bounds(0, 36, 108));
        assert!(range_in_bounds(90, 18, 108));
        // exact fit
        assert!(range_in_bounds(0, 108, 108));
        // off by one over
        assert!(!range_in_bounds(91, 18, 108));
        assert!(!range_in_bounds(0, 109, 108));
        // u32 overflow must not wrap into range
        assert!(!range_in_bounds(u32::MAX, 2, 108));
        assert!(!range_in_bounds(2, u32::MAX, 108));
        // empty range at the end is in bounds
        assert!(range_in_bounds(108, 0, 108));
    }

    /// Stands in for a generated push block.
    #[repr(C, align(16))]
    struct TestPushBlock {
        scale: f32,
        flags: u32,
        offset: [f32; 2],
    }

    impl GPUWrite for TestPushBlock {}
    impl PushConstantBlock for TestPushBlock {}

    #[test]
    fn push_constant_bytes_round_trip() {
        const _: () = assert!(size_of::<TestPushBlock>() == 16);

        let block = TestPushBlock {
            scale: 2.5,
            flags: 0xDEAD_BEEF,
            offset: [1.0, -1.0],
        };
        let payload = PushConstantBytes::from_value(&block);

        assert_eq!(payload.len as usize, size_of::<TestPushBlock>());

        let expected: Vec<u8> = [
            2.5f32.to_le_bytes(),
            0xDEAD_BEEFu32.to_le_bytes(),
            1.0f32.to_le_bytes(),
            (-1.0f32).to_le_bytes(),
        ]
        .concat();
        assert_eq!(payload.as_slice(), expected.as_slice());

        // the rest of the inline buffer stays untouched
        assert!(
            payload.bytes[payload.len as usize..]
                .iter()
                .all(|b| *b == 0)
        );
    }

    // `validate_pipeline_resources` runs before any pipeline allocation, so
    // these layouts exercise it with no GPU.

    fn uniform(size: u64, binding: u32) -> LayoutDescription {
        LayoutDescription::Uniform(UniformBufferDescription {
            size,
            binding,
            descriptor_count: 1,
        })
    }

    fn texture(binding: u32) -> LayoutDescription {
        LayoutDescription::Texture(TextureDescription {
            binding,
            descriptor_count: 1,
            sampled_image_only: false,
        })
    }

    fn storage_image(binding: u32) -> LayoutDescription {
        LayoutDescription::StorageImage(StorageImageDescription {
            layout: vk::ImageLayout::GENERAL,
            binding,
            descriptor_count: 1,
        })
    }

    /// one 64-byte uniform in set 0; a texture and a storage image in set 1
    fn mixed_layout() -> Vec<Vec<LayoutDescription>> {
        vec![vec![uniform(64, 0)], vec![texture(0), storage_image(1)]]
    }

    fn resource_error(
        layout: &[Vec<LayoutDescription>],
        uniform_frame_byte_sizes: &[[u64; MAX_FRAMES_IN_FLIGHT]],
        texture_count: usize,
        storage_image_count: usize,
    ) -> String {
        match validate_pipeline_resources(
            "test.shader.slang",
            layout,
            uniform_frame_byte_sizes,
            texture_count,
            storage_image_count,
        ) {
            Ok(()) => panic!("the resources were accepted"),
            Err(err) => err.to_string(),
        }
    }

    #[test]
    fn pipeline_resource_rejections_remain_typed() {
        let error = validate_pipeline_resources("test.shader.slang", &mixed_layout(), &[], 1, 1)
            .unwrap_err();
        assert_eq!(
            error,
            super::PipelineResourceRejected::UniformBufferCount {
                shader: "test.shader.slang".to_owned(),
                expected: 1,
                actual: 0,
            }
        );

        let error = reject_picking_descriptor_images("picking.shader.slang", 1, 0).unwrap_err();
        assert_eq!(
            error,
            super::PipelineResourceRejected::PickingDescriptorImages {
                shader: "picking.shader.slang".to_owned(),
                texture_count: 1,
                storage_image_count: 0,
            }
        );
    }

    #[test]
    fn matching_pipeline_resources_are_accepted() {
        validate_pipeline_resources(
            "test.shader.slang",
            &mixed_layout(),
            &[[64; MAX_FRAMES_IN_FLIGHT]],
            1,
            1,
        )
        .unwrap();

        // a larger buffer is fine: the descriptor range is the reflected size
        validate_pipeline_resources(
            "test.shader.slang",
            &mixed_layout(),
            &[[128; MAX_FRAMES_IN_FLIGHT]],
            1,
            1,
        )
        .unwrap();
    }

    #[test]
    fn a_uniform_buffer_count_mismatch_is_rejected() {
        let err = resource_error(&mixed_layout(), &[], 1, 1);
        assert!(
            err.contains("declares 1 uniform buffer descriptor(s)")
                && err.contains("supplies 0 uniform buffer(s)"),
            "{err}"
        );

        let two = [[64; MAX_FRAMES_IN_FLIGHT]; 2];
        let err = resource_error(&mixed_layout(), &two, 1, 1);
        assert!(err.contains("supplies 2 uniform buffer(s)"), "{err}");
    }

    #[test]
    fn a_texture_count_mismatch_is_rejected() {
        let err = resource_error(&mixed_layout(), &[[64; MAX_FRAMES_IN_FLIGHT]], 0, 1);
        assert!(
            err.contains("declares 1 texture descriptor(s)")
                && err.contains("supplies 0 texture(s)"),
            "{err}"
        );
    }

    #[test]
    fn a_storage_image_count_mismatch_is_rejected() {
        let err = resource_error(&mixed_layout(), &[[64; MAX_FRAMES_IN_FLIGHT]], 1, 2);
        assert!(
            err.contains("declares 1 storage image descriptor(s)")
                && err.contains("supplies 2 storage image(s)"),
            "{err}"
        );
    }

    #[test]
    fn an_undersized_uniform_buffer_is_rejected() {
        let err = resource_error(&mixed_layout(), &[[32; MAX_FRAMES_IN_FLIGHT]], 1, 1);
        assert!(
            err.contains("uniform buffer 0 (binding 0) holds 32 byte(s) in flight frame 0")
                && err.contains("the shader reads 64 byte(s)"),
            "{err}"
        );
    }

    /// Every flight frame backs its own descriptor set, so a buffer that is
    /// large enough in frame 0 but not in a later frame is still rejected.
    #[test]
    fn an_undersized_uniform_buffer_in_a_later_flight_frame_is_rejected() {
        let last_frame = MAX_FRAMES_IN_FLIGHT - 1;
        let mut frame_byte_sizes = [64; MAX_FRAMES_IN_FLIGHT];
        frame_byte_sizes[last_frame] = 16;

        let err = resource_error(&mixed_layout(), &[frame_byte_sizes], 1, 1);
        assert!(
            err.contains(&format!("holds 16 byte(s) in flight frame {last_frame}")),
            "{err}"
        );
    }

    /// The checked uniform pairs with its own description, in layout order.
    #[test]
    fn uniform_buffers_are_checked_in_layout_order() {
        let layout = vec![vec![uniform(16, 0)], vec![uniform(256, 3)]];
        let sizes = [[256; MAX_FRAMES_IN_FLIGHT], [16; MAX_FRAMES_IN_FLIGHT]];

        let err = resource_error(&layout, &sizes, 0, 0);
        assert!(
            err.contains("uniform buffer 1 (binding 3) holds 16 byte(s)"),
            "{err}"
        );
    }

    #[test]
    fn picking_accepts_a_config_without_descriptor_images() {
        reject_picking_descriptor_images("picking.shader.slang", 0, 0).unwrap();
    }

    #[test]
    fn picking_rejects_supplied_descriptor_images() {
        for (textures, storage_images) in [(1, 0), (0, 1)] {
            let err =
                reject_picking_descriptor_images("picking.shader.slang", textures, storage_images)
                    .unwrap_err()
                    .to_string();
            assert!(
                err.contains("picking pipeline for picking.shader.slang")
                    && err.contains(&format!(
                        "supplies {textures} texture(s) and {storage_images} storage image(s)"
                    ))
                    && err.contains("bindless Sampler2D.Handle"),
                "{err}"
            );
        }
    }

    /// Hot reload keeps the Rust structs generated at build time, so a
    /// reloaded shader whose reflected interface drifted must panic.
    #[test]
    fn unchanged_shader_interface_passes_hot_reload() {
        let reflection: crate::shaders::json::ReflectionJson = serde_json::from_str(include_str!(
            "../../slang-reflection/src/fixtures/basic_triangle.json"
        ))
        .unwrap();

        assert_shader_interface_unchanged(&reflection, &reflection.clone(), "basic_triangle");
    }

    #[test]
    #[should_panic(expected = "shader interface changed: 'basic_triangle'")]
    fn drifted_shader_interface_panics_on_hot_reload() {
        let embedded: crate::shaders::json::ReflectionJson = serde_json::from_str(include_str!(
            "../../slang-reflection/src/fixtures/basic_triangle.json"
        ))
        .unwrap();
        let mut fresh = embedded.clone();
        fresh.pipeline_layout.descriptor_set_layouts[0].binding_ranges[0].size += 16;

        assert_shader_interface_unchanged(&embedded, &fresh, "basic_triangle");
    }
}
