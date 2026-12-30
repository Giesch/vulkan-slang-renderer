// GENERATED FILE (do not edit directly)

//! generated from slang shader: multi_mesh.shader.slang

use serde::Serialize;

pub use super::mltrs::MVPMatrices;
#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::runtime::RuntimeShader;

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct MultiMeshParams {
    pub mvp: MVPMatrices,
    pub tint: glam::Vec4,
    pub texture: BindlessHandle<Sampler2D>,
    pub vertices: ImmutableAddr<Vertex>,
}

impl GPUWrite for MultiMeshParams {}
const _: () = assert!(std::mem::size_of::<MultiMeshParams>() == 224);
const _: () = assert!(std::mem::offset_of!(MultiMeshParams, mvp) == 0);
const _: () = assert!(std::mem::size_of::<MVPMatrices>() == 192);
const _: () = assert!(std::mem::offset_of!(MultiMeshParams, tint) == 192);
const _: () = assert!(std::mem::size_of::<glam::Vec4>() == 16);
const _: () = assert!(std::mem::offset_of!(MultiMeshParams, texture) == 208);
const _: () = assert!(std::mem::size_of::<BindlessHandle<Sampler2D>>() == 8);
const _: () = assert!(std::mem::offset_of!(MultiMeshParams, vertices) == 216);
const _: () = assert!(std::mem::size_of::<ImmutableAddr<Vertex>>() == 8);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct Vertex {
    pub position: glam::Vec3,
    pub _padding_0: [u8; 4],
    pub normal: glam::Vec3,
    pub _padding_1: [u8; 4],
    pub uv0: glam::Vec2,
    pub _padding_2: [u8; 8],
}

impl GPUWrite for Vertex {}
const _: () = assert!(std::mem::size_of::<Vertex>() == 48);
const _: () = assert!(std::mem::offset_of!(Vertex, position) == 0);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);
const _: () = assert!(std::mem::offset_of!(Vertex, normal) == 16);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);
const _: () = assert!(std::mem::offset_of!(Vertex, uv0) == 32);
const _: () = assert!(std::mem::size_of::<glam::Vec2>() == 8);

pub struct Resources<'a> {
    pub params_buffer: &'a UniformBufferHandle<MultiMeshParams>,
}

impl GPURead for Vertex {
    const GPU_SIZE: usize = 48;

    fn read_gpu(bytes: &[u8]) -> eros::Result<Self, GpuReadErrors> {
        eros::ensure!(
            bytes.len() == Self::GPU_SIZE,
            GpuByteLengthMismatch {
                type_name: "Vertex",
                expected: Self::GPU_SIZE,
                actual: bytes.len(),
            }
        );

        Ok(Self {
            position: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[0..12])?),
            _padding_0: [0; 4],
            normal: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[16..28])?),
            _padding_1: [0; 4],
            uv0: GPURead::read_gpu(&bytes[32..40])?,
            _padding_2: [0; 8],
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MultiMeshParamsData {
    pub mvp: MVPMatrices,
    pub tint: glam::Vec4,
}

#[derive(Debug, Clone, Copy)]
pub struct MultiMeshParamsBindings {
    pub texture: SampledTexBinding,
    pub vertices: ImmutableBufferBinding<Vertex>,
}

impl GraphParamBindingSet for MultiMeshParamsBindings {
    type Pending = PendingParamBindings<Self>;

    fn pending() -> Self::Pending {
        Self::Pending::new()
    }
}

impl GraphBindingSet for MultiMeshParamsBindings {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::SampledTex(self.texture));
        f(GraphBinding::Buffer(self.vertices.erased()));
    }
}
/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct MultiMeshParamsInput {
    pub mvp: MVPMatrices,
    pub tint: glam::Vec4,
    pub texture: SampledTexBinding,
    pub vertices: ImmutableBufferBinding<Vertex>,
}

impl GraphShaderParams for MultiMeshParams {
    type Data = MultiMeshParamsData;
    type Bindings = MultiMeshParamsBindings;
    type Input = MultiMeshParamsInput;

    fn input(data: &Self::Data, bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            mvp: data.mvp,
            tint: data.tint,
            texture: bindings.texture,
            vertices: bindings.vertices,
        }
    }

    fn assemble_input(input: &Self::Input, resolver: &BindingResolver<'_>) -> Self {
        Self {
            mvp: input.mvp,
            tint: input.tint,
            texture: resolver.sampled_tex(input.texture),
            vertices: resolver.immutable_buf(input.vertices),
        }
    }
}

impl GraphBindingSet for MultiMeshParamsInput {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::SampledTex(self.texture));
        f(GraphBinding::Buffer(self.vertices.erased()));
    }
}

#[derive(Clone)]
pub struct Shader {
    pub shader: RuntimeShader<Graphics, NoPush>,
}

impl Shader {
    pub fn init() -> Self {
        let reflection_json = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/multi_mesh.json"
        ));
        let vertex_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/multi_mesh.vert.spv"
        ));
        let fragment_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/multi_mesh.frag.spv"
        ));

        let shader = RuntimeShader::new(reflection_json, vertex_spv, fragment_spv)
            .expect("generated shader multi_mesh failed to import");

        Self { shader }
    }

    pub fn pipeline_config<'a>(
        &self,
        resources: Resources<'a>,
    ) -> PipelineConfig<'a, Graphics, NoPush> {
        // NOTE each of these must be in descriptor set layout order in the reflection json

        #[rustfmt::skip]
        let texture_handles = vec![
        ];

        #[rustfmt::skip]
        let uniform_buffer_handles = vec![
            RawUniformBufferHandle::from_typed(resources.params_buffer),
        ];

        #[rustfmt::skip]
        let storage_texture_handles = vec![
        ];

        PipelineConfigBuilder {
            shader: self.shader.clone(),
            texture_handles,
            uniform_buffer_handles,
            storage_texture_handles,
        }
        .build()
    }
}
