// GENERATED FILE (do not edit directly)

//! generated from slang compute shader: particle_update.compute.slang

use serde::Serialize;

pub use super::particles::Particle;
#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::runtime::RuntimeComputeShader;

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
    pub shader: RuntimeComputeShader<NoPush>,
}

impl Shader {
    pub fn init() -> Self {
        let reflection_json = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/particle_update.comp.json"
        ));
        let compute_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/particle_update.comp.spv"
        ));

        let shader = RuntimeComputeShader::new(reflection_json, compute_spv)
            .expect("generated shader particle_update failed to import");

        Self { shader }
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

        ComputePipelineConfigBuilder {
            shader: self.shader.clone(),
            texture_handles,
            uniform_buffer_handles,
            storage_texture_handles,
        }
        .build()
    }
}
