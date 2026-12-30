// Mirror the renderer's private backend bounds on public APIs.
#![allow(private_bounds)]

pub mod addr;
pub mod bindless;
// Exercise production byte decoding without linking the graphics backend.
#[path = "../../../../../renderer/src/renderer/gpu_read.rs"]
pub mod gpu_read;
pub mod gpu_write;
pub mod render_graph;

pub use addr::*;
pub use bindless::*;
pub use render_graph::{
    BindingResolver, BufferBinding, GraphBinding, GraphBindingSet, GraphParamBindingSet,
    GraphShaderParams, ImmutableBufferBinding, PendingParamBindings, RawBufferBinding,
    ReadBufferBinding, SampledTexBinding, StorageTexBinding,
};

use std::marker::PhantomData;

pub struct UniformBufferHandle<T>(PhantomData<T>);
pub struct TextureHandle;
pub struct StorageTextureHandle;

pub struct RawUniformBufferHandle;
impl RawUniformBufferHandle {
    pub fn from_typed<T>(_: &UniformBufferHandle<T>) -> Self {
        Self
    }
}

pub struct NoPush;
pub struct PushBlock<P: self::gpu_write::PushConstantBlock>(PhantomData<P>);

pub trait PushSlot {}
impl PushSlot for NoPush {}
impl<P: self::gpu_write::PushConstantBlock> PushSlot for PushBlock<P> {}

pub trait DrawCall {}

pub trait GraphicsDrawCall: DrawCall {}

pub struct Graphics;

impl DrawCall for Graphics {}

impl GraphicsDrawCall for Graphics {}

pub struct GraphicsIndirect;

impl DrawCall for GraphicsIndirect {}

impl GraphicsDrawCall for GraphicsIndirect {}

pub struct PipelineConfig<'a, K: GraphicsDrawCall, P: PushSlot = NoPush>(
    PhantomData<(&'a (), K, P)>,
);

pub struct PipelineConfigBuilder<'a, K: GraphicsDrawCall, P: PushSlot = NoPush> {
    pub shader: crate::shaders::runtime::RuntimeShader<K, P>,
    pub texture_handles: Vec<&'a TextureHandle>,
    pub uniform_buffer_handles: Vec<RawUniformBufferHandle>,
    pub storage_texture_handles: Vec<&'a StorageTextureHandle>,
}

impl<'a, K: GraphicsDrawCall, P: PushSlot> PipelineConfigBuilder<'a, K, P> {
    pub fn build(self) -> PipelineConfig<'a, K, P> {
        PipelineConfig(PhantomData)
    }
}

pub struct ComputePipelineConfig<'a, P: PushSlot = NoPush>(PhantomData<(&'a (), P)>);

pub struct ComputePipelineConfigBuilder<'a, P: PushSlot = NoPush> {
    pub shader: crate::shaders::runtime::RuntimeComputeShader<P>,
    pub texture_handles: Vec<&'a TextureHandle>,
    pub uniform_buffer_handles: Vec<RawUniformBufferHandle>,
    pub storage_texture_handles: Vec<&'a StorageTextureHandle>,
}

impl<'a, P: PushSlot> ComputePipelineConfigBuilder<'a, P> {
    pub fn build(self) -> ComputePipelineConfig<'a, P> {
        ComputePipelineConfig(PhantomData)
    }
}
