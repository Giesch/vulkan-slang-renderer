// GENERATED FILE (do not edit directly)

//! generated from slang compute shader: particles.compute.slang

use std::ffi::CString;
use std::io::Cursor;

use ash::util::read_spv;
#[allow(unused_imports)]
use eros::IntoUnion as _;
use serde::Serialize;

pub use super::particle::Particle;
#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::atlas::{ComputeShaderAtlasEntry, PrecompiledShader};
use mltrs::shaders::json::{ComputeReflectionJson, ReflectedPipelineLayout};

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct SimParams {
    pub particles_in: ReadAddr<Particle>,
    pub particles_out: Addr<Particle>,
    pub delta_time: f32,
    pub _padding_0: [u8; 12],
}

impl GPUWrite for SimParams {}
const _: () = assert!(std::mem::size_of::<SimParams>() == 32);
const _: () = assert!(std::mem::offset_of!(SimParams, particles_in) == 0);
const _: () = assert!(std::mem::size_of::<ReadAddr<Particle>>() == 8);
const _: () = assert!(std::mem::offset_of!(SimParams, particles_out) == 8);
const _: () = assert!(std::mem::size_of::<Addr<Particle>>() == 8);
const _: () = assert!(std::mem::offset_of!(SimParams, delta_time) == 16);
const _: () = assert!(std::mem::size_of::<f32>() == 4);

pub struct Resources<'a> {
    pub sim_params_buffer: &'a UniformBufferHandle<SimParams>,
}

#[derive(Debug, Clone, Copy)]
pub struct SimParamsData {
    pub delta_time: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct SimParamsBindings {
    pub particles_in: ReadBufferBinding<Particle>,
    pub particles_out: BufferBinding<Particle>,
}

impl GraphParamBindingSet for SimParamsBindings {
    type Pending = PendingParamBindings<Self>;

    fn pending() -> Self::Pending {
        Self::Pending::new()
    }
}

impl GraphBindingSet for SimParamsBindings {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.particles_in.erased()));
        f(GraphBinding::Buffer(self.particles_out.erased()));
    }
}
/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct SimParamsInput {
    pub particles_in: ReadBufferBinding<Particle>,
    pub particles_out: BufferBinding<Particle>,
    pub delta_time: f32,
}

impl GraphShaderParams for SimParams {
    type Data = SimParamsData;
    type Bindings = SimParamsBindings;
    type Input = SimParamsInput;

    fn input(data: &Self::Data, bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            delta_time: data.delta_time,
            particles_in: bindings.particles_in,
            particles_out: bindings.particles_out,
        }
    }

    fn assemble_input(input: &Self::Input, resolver: &BindingResolver<'_>) -> Self {
        Self {
            particles_in: resolver.read_buf(input.particles_in),
            particles_out: resolver.buf(input.particles_out),
            delta_time: input.delta_time,
            _padding_0: Default::default(),
        }
    }
}

impl GraphBindingSet for SimParamsInput {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.particles_in.erased()));
        f(GraphBinding::Buffer(self.particles_out.erased()));
    }
}

pub const WORKGROUP_SIZE: [u32; 3] = [256, 1, 1];

#[derive(Clone)]
pub struct Shader {
    pub reflection_json: ComputeReflectionJson,
}

impl Shader {
    pub fn init() -> Self {
        let json_str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/particles.comp.json"
        ));

        let reflection_json: ComputeReflectionJson = serde_json::from_str(json_str).unwrap();

        Self { reflection_json }
    }

    pub fn pipeline_config<'a>(
        &self,
        resources: Resources<'a>,
    ) -> ComputePipelineConfig<'a, NoPush> {
        // NOTE each of these must be in descriptor set layout order in the reflection json

        #[rustfmt::skip]
        let texture_handles = vec![
        ];

        #[rustfmt::skip]
        let uniform_buffer_handles = vec![
            RawUniformBufferHandle::from_typed(resources.sim_params_buffer),
        ];

        #[rustfmt::skip]
        let storage_texture_handles = vec![
        ];

        ComputePipelineConfig::from_generated(
            Box::new(self.clone()),
            texture_handles,
            uniform_buffer_handles,
            storage_texture_handles,
        )
    }

    fn comp_entry_point_name(&self) -> CString {
        let entry_point = self
            .reflection_json
            .compute_entry_point
            .entry_point_name
            .clone();

        CString::new(entry_point).unwrap()
    }

    fn comp_spv(&self) -> Vec<u32> {
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/particles.comp.spv"
        ));
        let byte_reader = &mut Cursor::new(bytes);
        read_spv(byte_reader).expect("failed to convert spv byte layout")
    }
}

impl ComputeShaderAtlasEntry for Shader {
    fn source_file_name(&self) -> &str {
        &self.reflection_json.source_file_name
    }

    fn layout_bindings(&self) -> Vec<Vec<LayoutDescription>> {
        self.reflection_json.layout_bindings()
    }

    fn precompiled_compute_shader(&self) -> PrecompiledShader {
        PrecompiledShader {
            entry_point_name: self.comp_entry_point_name(),
            spv_bytes: self.comp_spv(),
        }
    }

    fn pipeline_layout(&self) -> &ReflectedPipelineLayout {
        &self.reflection_json.pipeline_layout
    }

    fn workgroup_size(&self) -> [u32; 3] {
        self.reflection_json.workgroup_size
    }

    fn reflection_json(&self) -> &ComputeReflectionJson {
        &self.reflection_json
    }
}
