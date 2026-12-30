// GENERATED FILE (do not edit directly)

//! generated from slang shader: sdf_2d.shader.slang

use serde::Serialize;

#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::runtime::RuntimeShader;

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct SDF2DParams {
    pub resolution: glam::Vec2,
    pub time: f32,
    pub beat_proximity: f32,
}

impl GPUWrite for SDF2DParams {}
const _: () = assert!(std::mem::size_of::<SDF2DParams>() == 16);
const _: () = assert!(std::mem::offset_of!(SDF2DParams, resolution) == 0);
const _: () = assert!(std::mem::size_of::<glam::Vec2>() == 8);
const _: () = assert!(std::mem::offset_of!(SDF2DParams, time) == 8);
const _: () = assert!(std::mem::size_of::<f32>() == 4);
const _: () = assert!(std::mem::offset_of!(SDF2DParams, beat_proximity) == 12);
const _: () = assert!(std::mem::size_of::<f32>() == 4);

pub struct Resources<'a> {
    pub params_buffer: &'a UniformBufferHandle<SDF2DParams>,
}

impl GPURead for SDF2DParams {
    const GPU_SIZE: usize = 16;

    fn read_gpu(bytes: &[u8]) -> eros::Result<Self, GpuReadErrors> {
        eros::ensure!(
            bytes.len() == Self::GPU_SIZE,
            GpuByteLengthMismatch {
                type_name: "SDF2DParams",
                expected: Self::GPU_SIZE,
                actual: bytes.len(),
            }
        );

        Ok(Self {
            resolution: GPURead::read_gpu(&bytes[0..8])?,
            time: GPURead::read_gpu(&bytes[8..12])?,
            beat_proximity: GPURead::read_gpu(&bytes[12..16])?,
        })
    }
}

/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct SDF2DParamsInput {
    pub resolution: glam::Vec2,
    pub time: f32,
    pub beat_proximity: f32,
}

impl GraphShaderParams for SDF2DParams {
    type Data = Self;
    type Bindings = ();
    type Input = SDF2DParamsInput;

    fn input(data: &Self::Data, _bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            resolution: data.resolution,
            time: data.time,
            beat_proximity: data.beat_proximity,
        }
    }

    fn assemble_input(input: &Self::Input, _resolver: &BindingResolver<'_>) -> Self {
        Self {
            resolution: input.resolution,
            time: input.time,
            beat_proximity: input.beat_proximity,
        }
    }
}

impl GraphBindingSet for SDF2DParamsInput {
    fn visit(&self, _f: &mut dyn FnMut(GraphBinding)) {}
}

#[derive(Clone)]
pub struct Shader {
    pub shader: RuntimeShader<Graphics, NoPush>,
}

impl Shader {
    pub fn init() -> Self {
        let reflection_json = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/sdf_2d.json"
        ));
        let vertex_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/sdf_2d.vert.spv"
        ));
        let fragment_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/sdf_2d.frag.spv"
        ));

        let shader = RuntimeShader::new(reflection_json, vertex_spv, fragment_spv)
            .expect("generated shader sdf_2d failed to import");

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
