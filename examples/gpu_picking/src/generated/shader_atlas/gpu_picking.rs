// GENERATED FILE (do not edit directly)

//! generated from slang shader: gpu_picking.shader.slang

use serde::Serialize;

pub use super::gpu_picking_common::Cube;
pub use super::ray_march_cameras::RayMarchCamera;
#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::runtime::RuntimeShader;

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct GpuPickingParams {
    pub camera: RayMarchCamera,
    pub picked_object_id: u32,
    pub cube_count: u32,
    pub cubes: ReadAddr<Cube>,
}

impl GPUWrite for GpuPickingParams {}
const _: () = assert!(std::mem::size_of::<GpuPickingParams>() == 96);
const _: () = assert!(std::mem::offset_of!(GpuPickingParams, camera) == 0);
const _: () = assert!(std::mem::size_of::<RayMarchCamera>() == 80);
const _: () = assert!(std::mem::offset_of!(GpuPickingParams, picked_object_id) == 80);
const _: () = assert!(std::mem::size_of::<u32>() == 4);
const _: () = assert!(std::mem::offset_of!(GpuPickingParams, cube_count) == 84);
const _: () = assert!(std::mem::size_of::<u32>() == 4);
const _: () = assert!(std::mem::offset_of!(GpuPickingParams, cubes) == 88);
const _: () = assert!(std::mem::size_of::<ReadAddr<Cube>>() == 8);

pub struct Resources<'a> {
    pub params_buffer: &'a UniformBufferHandle<GpuPickingParams>,
}

#[derive(Debug, Clone, Copy)]
pub struct GpuPickingParamsData {
    pub camera: RayMarchCamera,
    pub picked_object_id: u32,
    pub cube_count: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct GpuPickingParamsBindings {
    pub cubes: ReadBufferBinding<Cube>,
}

impl GraphParamBindingSet for GpuPickingParamsBindings {
    type Pending = PendingParamBindings<Self>;

    fn pending() -> Self::Pending {
        Self::Pending::new()
    }
}

impl GraphBindingSet for GpuPickingParamsBindings {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.cubes.erased()));
    }
}
/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct GpuPickingParamsInput {
    pub camera: RayMarchCamera,
    pub picked_object_id: u32,
    pub cube_count: u32,
    pub cubes: ReadBufferBinding<Cube>,
}

impl GraphShaderParams for GpuPickingParams {
    type Data = GpuPickingParamsData;
    type Bindings = GpuPickingParamsBindings;
    type Input = GpuPickingParamsInput;

    fn input(data: &Self::Data, bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            camera: data.camera,
            picked_object_id: data.picked_object_id,
            cube_count: data.cube_count,
            cubes: bindings.cubes,
        }
    }

    fn assemble_input(input: &Self::Input, resolver: &BindingResolver<'_>) -> Self {
        Self {
            camera: input.camera,
            picked_object_id: input.picked_object_id,
            cube_count: input.cube_count,
            cubes: resolver.read_buf(input.cubes),
        }
    }
}

impl GraphBindingSet for GpuPickingParamsInput {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.cubes.erased()));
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
            "/shaders/compiled/gpu_picking.json"
        ));
        let vertex_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/gpu_picking.vert.spv"
        ));
        let fragment_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/gpu_picking.frag.spv"
        ));

        let shader = RuntimeShader::new(reflection_json, vertex_spv, fragment_spv)
            .expect("generated shader gpu_picking failed to import");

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
