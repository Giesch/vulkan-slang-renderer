//! Typed errors for the renderer operations a caller could react to.
//!
//! Setup and swapchain failures (`Renderer::init`, `recreate_swapchain`,
//! `on_resize`) are reported as `eros::Result<T>` (AnyError) with context,
//! because crashing is the only sensible response to them. A frame submission
//! failure is the same AnyError union, carried by [`DrawError::Frame`].
//! Everything below is part of a typed set returned by a resource-creation,
//! readback, or graph path. `ash::vk::Result` is a member of most sets as-is.

use ash::vk;

pub use mltrs_render_graph::error::GraphFrameErrors;

pub use super::gpu_read::{
    GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag, InvalidReadbackRange,
};

/// Which bindless descriptor heap ran out of slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindlessHeapKind {
    Texture,
    StorageImage,
}

impl std::fmt::Display for BindlessHeapKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Texture => "texture",
            Self::StorageImage => "storage image",
        })
    }
}

/// Every slot of a bindless heap is taken. Slots are never released.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("bindless {kind} heap is full ({capacity} slots, and slots are never released)")]
pub struct BindlessHeapFull {
    pub kind: BindlessHeapKind,
    pub capacity: u32,
}

/// A texture was requested with a zero width or height.
///
/// Vulkan forbids zero-extent images, so every user-facing texture
/// constructor rejects this before any Vulkan call or allocation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("texture {texture} has a zero extent: {width}x{height}")]
pub struct ZeroTextureExtent {
    /// The texture's source file name, or a description for unnamed
    /// textures (eg. `R32G32B32A32_SFLOAT storage texture`).
    pub texture: String,
    pub width: u32,
    pub height: u32,
}

/// RGBA8 pixel data did not describe a valid image.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidRgbaPixels {
    #[error("expected a non-empty image, got {width}x{height}")]
    Empty { width: u32, height: u32 },
    #[error("image dimensions overflow: {width}x{height}")]
    DimensionsOverflow { width: u32, height: u32 },
    #[error("expected {expected} rgba bytes for {width}x{height}, got {actual}")]
    ByteLength {
        width: u32,
        height: u32,
        expected: usize,
        actual: usize,
    },
}

/// The mip level data passed to a texture constructor does not fit its extent and format.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidMipLevels {
    #[error("expected at least one mip level")]
    Empty,
    #[error("too many mip levels for extent: {levels} levels, at most {max} for {width}x{height}")]
    TooMany {
        levels: usize,
        max: u32,
        width: u32,
        height: u32,
    },
    #[error("mip level {level} has {bytes} bytes, expected {expected} for {format:?}")]
    ByteLength {
        level: usize,
        bytes: usize,
        expected: usize,
        format: vk::Format,
    },
}

/// The texture format has no block layout the renderer knows how to upload.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unsupported texture format: {format:?}")]
pub struct UnsupportedTextureFormat {
    pub format: vk::Format,
}

/// A singleton buffer was created from an empty slice.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a singleton buffer needs at least one element; vulkan cannot allocate an empty buffer")]
pub struct EmptySingletonBuffer;

/// The index data or vertex count passed to `create_index_buffer` is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidIndices {
    #[error("an index buffer needs at least one index; vulkan cannot allocate an empty buffer")]
    Empty,
    #[error("an index buffer needs a nonzero vertex count to index into")]
    ZeroVertexCount,
    #[error("{index_count} indices exceed u32::MAX")]
    TooMany { index_count: usize },
    /// Debug builds only: release builds skip the index scan.
    #[error(
        "index {position} of the index buffer is {vertex_index}, which is out of bounds \
         for a vertex count of {vertex_count}"
    )]
    OutOfBounds {
        /// The offending entry's position in the index data.
        position: usize,
        vertex_index: u32,
        vertex_count: u32,
    },
}

/// A uniform buffer was requested with no payload.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a uniform buffer needs a nonzero size")]
pub struct EmptyUniformBuffer;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidBufferBytes {
    #[error("a buffer element stride must be nonzero")]
    ZeroStride,
    #[error("a storage buffer needs at least one element; vulkan cannot allocate an empty buffer")]
    Empty,
    #[error("{bytes} bytes are not a whole number of {element_stride}-byte elements")]
    PartialElement { bytes: usize, element_stride: u32 },
    #[error("{count} initial elements do not fit a buffer of {len}")]
    TooManyInitialElements { count: usize, len: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StorageBufferWriteRejected {
    #[error("storage buffer slot {index} was dropped")]
    NotLive { index: usize },
    #[error("{bytes} bytes do not fit in a {capacity}-byte storage buffer")]
    ExceedsCapacity { bytes: usize, capacity: u64 },
}

pub type BufferBytesErrors = (
    InvalidBufferBytes,
    std::num::TryFromIntError,
    StorageBufferWriteRejected,
    vk::Result,
);

pub type BufferBytesWriteErrors = (InvalidBufferBytes, StorageBufferWriteRejected);

/// Debug builds only: the shader's vertex entry point takes unsupported
/// struct parameters or does not match the pipeline config's draw-call kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidShaderInterface {
    #[error(
        "pipeline for {shader}: vertex entry point '{entry_point}' takes the varying struct \
         parameter(s) {parameters:?}; vertex input structs are not supported. \
         Accept `uint vertexId : SV_VertexID` and pull vertices through an \
         `mltrs::ImmutableAddr<T>`, `mltrs::ReadAddr<T>`, or `mltrs::Addr<T>` binding"
    )]
    VertexStructParameters {
        shader: String,
        entry_point: String,
        parameters: Vec<String>,
    },
    #[error(
        "pipeline for {shader} was built as {draw_call_kind}, but its vertex entry point \
         '{entry_point}' {} SV_DrawIndex; codegen chooses the draw-call kind from reflection, \
         so the bindings are stale; regenerate them with `mltrs shaders compile`",
        if *.declares_draw_index { "reads" } else { "does not read" }
    )]
    DrawCallKindMismatch {
        shader: String,
        /// `std::any::type_name` of the config's draw-call marker (`Graphics` or `GraphicsIndirect`).
        draw_call_kind: &'static str,
        entry_point: String,
        /// Whether the entry point reads `SV_DrawIndex`.
        declares_draw_index: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PipelineResourceRejected {
    #[error(
        "pipeline for {shader}: the shader declares {expected} uniform buffer descriptor(s), \
         but the config supplies {actual} uniform buffer(s)"
    )]
    UniformBufferCount {
        shader: String,
        expected: usize,
        actual: usize,
    },
    #[error(
        "pipeline for {shader}: the shader declares {expected} texture descriptor(s), \
         but the config supplies {actual} texture(s)"
    )]
    TextureCount {
        shader: String,
        expected: usize,
        actual: usize,
    },
    #[error(
        "pipeline for {shader}: the shader declares {expected} storage image descriptor(s), \
         but the config supplies {actual} storage image(s)"
    )]
    StorageImageCount {
        shader: String,
        expected: usize,
        actual: usize,
    },
    #[error(
        "pipeline for {shader}: uniform buffer {index} (binding {binding}) holds \
         {actual} byte(s) in flight frame {frame}, but the shader reads {expected} byte(s)"
    )]
    UniformBufferSize {
        shader: String,
        index: usize,
        binding: u32,
        frame: usize,
        actual: u64,
        expected: u64,
    },
    #[error(
        "picking pipeline for {shader}: the config supplies {texture_count} texture(s) \
         and {storage_image_count} storage image(s), but picking pipelines bind no descriptor \
         textures or storage images; sample through a bindless Sampler2D.Handle field instead"
    )]
    PickingDescriptorImages {
        shader: String,
        texture_count: usize,
        storage_image_count: usize,
    },
}

/// The reflected bindless heap set index does not directly follow the reflected sets.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "bindless heap set index {heap_set} does not follow the {reflected_sets} reflected \
     descriptor set(s); appending it would leave a gap"
)]
pub struct BindlessHeapSetGap {
    pub heap_set: u32,
    pub reflected_sets: usize,
}

/// Debug builds only: compiling a shader from its slang source failed.
///
/// Debug builds compile every pipeline's shader from source (for hot reload),
/// so the slang diagnostics surface here. Release builds use the embedded SPIR-V
/// and never return this.
#[derive(Debug, thiserror::Error)]
#[error("failed to compile shader {shader} from source")]
pub struct ShaderSourceCompileFailed {
    pub shader: String,
    #[source]
    pub source: eros::ErrorUnionAdapter<mltrs_slang_reflection::PrepareShaderErrors>,
}

/// Errors from building a pipeline layout from a shader atlas entry.
///
/// `ShaderSourceCompileFailed` and `std::io::Error` (reading the freshly
/// compiled SPIR-V) occur only in debug builds.
pub type PipelineLayoutErrors = (
    ShaderSourceCompileFailed,
    std::io::Error,
    BindlessHeapSetGap,
    vk::Result,
);

/// Errors from [`Renderer::create_pipeline`](super::Renderer::create_pipeline).
///
/// `InvalidShaderInterface`, `ShaderSourceCompileFailed` and `std::io::Error`
/// occur only in debug builds.
pub type PipelineErrors = (
    InvalidShaderInterface,
    PipelineResourceRejected,
    ShaderSourceCompileFailed,
    std::io::Error,
    BindlessHeapSetGap,
    vk::Result,
);

pub type ComputePipelineErrors = (
    PipelineResourceRejected,
    ShaderSourceCompileFailed,
    std::io::Error,
    BindlessHeapSetGap,
    vk::Result,
);

/// Errors from the texture constructors that take pixel or mip data.
pub type TextureErrors = (
    ZeroTextureExtent,
    InvalidMipLevels,
    UnsupportedTextureFormat,
    BindlessHeapFull,
    vk::Result,
);

/// The checks a texture's extent, format and mip data must pass before any
/// Vulkan call: a subset of [`TextureErrors`].
pub type TextureDataErrors = (
    ZeroTextureExtent,
    InvalidMipLevels,
    UnsupportedTextureFormat,
);

/// Errors from creating a texture that only needs a heap slot and Vulkan objects.
pub type HeapResourceErrors = (BindlessHeapFull, vk::Result);

/// Errors from [`Renderer::create_storage_texture`](super::Renderer::create_storage_texture).
pub type StorageTextureErrors = (ZeroTextureExtent, BindlessHeapFull, vk::Result);

/// Errors from `create_singleton_buffer`.
pub type SingletonBufferErrors = (std::num::TryFromIntError, EmptySingletonBuffer, vk::Result);

/// Errors from `create_indirect_buffer`.
pub type IndirectBufferErrors = (std::num::TryFromIntError, vk::Result);

/// Errors from `create_index_buffer`.
pub type IndexBufferErrors = (InvalidIndices, vk::Result);

/// A readback dispatch's group count was zero or above the device limit.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidDispatchGroupCount {
    #[error("GPU readback dispatch group count is zero: {group_count:?}")]
    Zero { group_count: [u32; 3] },
    #[error("GPU readback dispatch group count {group_count:?} exceeds device limits {limits:?}")]
    ExceedsLimits {
        group_count: [u32; 3],
        limits: [u32; 3],
    },
}

/// The readback buffer has no host mapping.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("GPU readback buffer is not mapped")]
pub struct ReadbackBufferUnmapped;

/// Errors from [`Renderer::dispatch_readback`](super::Renderer::dispatch_readback).
pub type ReadbackErrors = (
    InvalidDispatchGroupCount,
    InvalidReadbackRange,
    ReadbackBufferUnmapped,
    vk::Result,
    GpuByteLengthMismatch,
    InvalidGpuEnumTag,
);

/// A graph upload was rejected before any write, submit, or commit.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UploadRejected {
    #[error("upload buffer {index} is no longer live")]
    NotLive { index: usize },
    #[error("upload buffer {index} has incompatible access kind")]
    IncompatibleKind { index: usize },
    #[error("upload buffer {index} is not mapped")]
    Unmapped { index: usize },
    #[error(
        "upload buffer {index} payload size {bytes} does not match logical capacity {capacity}"
    )]
    SizeMismatch {
        index: usize,
        bytes: usize,
        capacity: u64,
    },
}

/// A graph indirect draw was rejected before any work was queued.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndirectRejected {
    #[error("indirect buffer is no longer live")]
    BufferNotLive,
    #[error("indirect record layout does not match the backend")]
    LayoutMismatch,
    #[error("indirect offset or stride is misaligned")]
    Misaligned,
    #[error("indirect draw count {count} exceeds device restrictions (1..={max})")]
    DrawCountOutOfRange { count: u32, max: u32 },
    #[error("indirect draw exceeds buffer allocation")]
    ExceedsAllocation,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PushConstantsRejected {
    #[error("{family} pipeline {pipeline} is not live")]
    PipelineNotLive {
        family: &'static str,
        pipeline: usize,
    },
    #[error(
        "{family} pipeline {pipeline} expects {expected} of push constants, but the command supplies {found}"
    )]
    Mismatch {
        family: &'static str,
        pipeline: usize,
        expected: String,
        found: String,
    },
}

/// A graph draw named an index buffer that is no longer live. Because the
/// graph checks captured buffers before submission, this indicates an invalid
/// backend slot and is reported through [`DrawError::Frame`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("index buffer {index} is no longer live")]
pub struct IndexBufferNotLive {
    pub index: usize,
}

/// The error type of `mltrs::Game::draw` and the renderer's
/// [`FrameBackend::Error`](mltrs_render_graph::backend::FrameBackend::Error):
/// why a frame was not drawn.
///
/// - `Upload` and `Indirect` are rejected before anything is written, queued,
///   or submitted.
/// - `Frame` is a failure in frame submission itself (Vulkan, swapchain
///   recreation, debug-build shader hot reload); it holds the AnyError union
///   with its context and backtrace.
/// - `Graph` is one of the render graph's own per-frame errors
///   ([`GraphFrameErrors`]: a dropped buffer or a planning failure), still
///   typed: narrow it with `.as_ref()` / `.union()` on the adapter.
///
/// `PreparedRenderGraph::execute` and the direct-draw methods
/// (`FrameRenderer::submit_draws`, `draw_*`) return `Result<(), DrawError>`.
///
/// `DrawError` implements `std::error::Error`, so `?` into an
/// `eros::Result<T>` (AnyError) also compiles, but it wraps the whole enum as
/// one root error and hides the `Frame`/`Graph` union's context lines inside
/// it. Use [`DrawError::into_union`] where a `DrawError` becomes AnyError.
#[derive(Debug, thiserror::Error)]
pub enum DrawError {
    #[error(transparent)]
    Upload(#[from] UploadRejected),
    #[error(transparent)]
    Indirect(#[from] IndirectRejected),
    #[error("failed to draw frame")]
    Frame(#[source] eros::ErrorUnionAdapter),
    #[error(transparent)]
    Graph(eros::ErrorUnionAdapter<GraphFrameErrors>),
}

impl DrawError {
    /// Converts to an AnyError union without hiding diagnostics: the `Frame`
    /// and `Graph` adapters are unwrapped, so their context and backtrace
    /// stay visible in `{:?}` / `{:#?}` and `downcast_inner_ref` sees the
    /// original root. `Upload` and `Indirect` become new unions rooted at the
    /// [`UploadRejected`] / [`IndirectRejected`] value.
    ///
    /// This is an inherent method rather than `From<DrawError> for
    /// eros::ErrorUnion`, which would overlap eros's blanket
    /// `impl<E: Error> From<E> for ErrorUnion`.
    pub fn into_union(self) -> eros::ErrorUnion {
        match self {
            Self::Upload(error) => eros::ErrorUnion::new(error),
            Self::Indirect(error) => eros::ErrorUnion::new(error),
            Self::Frame(error) => error.union(),
            Self::Graph(error) => error.union().erase(),
        }
    }
}

impl From<eros::ErrorUnion> for DrawError {
    fn from(error: eros::ErrorUnion) -> Self {
        Self::Frame(error.adapter())
    }
}

/// Used by [`PreparedRenderGraph::execute`](mltrs_render_graph::PreparedRenderGraph::execute)
/// for the graph's own errors; keeps their type, context and backtrace.
impl From<eros::ErrorUnion<GraphFrameErrors>> for DrawError {
    fn from(error: eros::ErrorUnion<GraphFrameErrors>) -> Self {
        Self::Graph(error.adapter())
    }
}

/// The renderer's [`PreparationBackend::PrepareError`](mltrs_render_graph::backend::PreparationBackend::PrepareError):
/// allocating one graph texture failed.
/// `ZeroTextureExtent` never occurs here: graph validation rejects zero
/// extents first.
pub type GraphImageError = eros::ErrorUnionAdapter<StorageTextureErrors>;

#[cfg(test)]
mod draw_error_tests {
    use super::*;
    use mltrs_render_graph::error::BufferDropped;

    fn dropped() -> BufferDropped {
        BufferDropped {
            name: "particles".to_string(),
            kind: "Storage",
            slot: 3,
        }
    }

    #[test]
    fn graph_error_becomes_typed_graph_variant_with_context() {
        let error: eros::ErrorUnion<GraphFrameErrors> = eros::ErrorUnion::new(dropped());
        let error = DrawError::from(error.context("Draw scene"));
        let DrawError::Graph(adapter) = &error else {
            panic!("expected DrawError::Graph, got {error:#?}");
        };
        assert_eq!(adapter.as_ref().downcast_inner_ref(), Some(&dropped()));

        let union = error.into_union();
        assert_eq!(union.downcast_inner_ref(), Some(&dropped()));
        assert!(format!("{union:#?}").contains("Draw scene"), "{union:#?}");
    }

    #[test]
    fn frame_error_keeps_context_in_union() {
        let error = DrawError::from(eros::error!("device lost").context("Submit frame"));
        assert!(matches!(error, DrawError::Frame(_)), "{error:#?}");

        let report = format!("{:#?}", error.into_union());
        for line in ["device lost", "Submit frame"] {
            assert!(report.contains(line), "missing {line:?} in {report}");
        }
    }

    #[test]
    fn upload_rejection_is_the_union_root() {
        let rejected = UploadRejected::NotLive { index: 1 };
        let error = DrawError::from(rejected.clone());
        assert_eq!(error.into_union().downcast_inner_ref(), Some(&rejected));
    }
}
