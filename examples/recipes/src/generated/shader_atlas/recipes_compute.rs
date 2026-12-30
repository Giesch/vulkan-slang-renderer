// GENERATED FILE (do not edit directly)

//! generated from slang compute shader: recipes.compute.slang

use serde::Serialize;

pub use super::shared::Solution;
#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::runtime::RuntimeComputeShader;

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct IngredientParams {
    pub weights: [glam::IVec4; 4],
    pub calories: glam::IVec4,
    pub solution: Addr<Solution>,
    pub _padding_0: [u8; 8],
}

impl GPUWrite for IngredientParams {}
const _: () = assert!(std::mem::size_of::<IngredientParams>() == 96);
const _: () = assert!(std::mem::offset_of!(IngredientParams, weights) == 0);
const _: () = assert!(std::mem::size_of::<[glam::IVec4; 4]>() == 64);
const _: () = assert!(std::mem::offset_of!(IngredientParams, calories) == 64);
const _: () = assert!(std::mem::size_of::<glam::IVec4>() == 16);
const _: () = assert!(std::mem::offset_of!(IngredientParams, solution) == 80);
const _: () = assert!(std::mem::size_of::<Addr<Solution>>() == 8);

pub struct Resources<'a> {
    pub params_buffer: &'a UniformBufferHandle<IngredientParams>,
}

#[derive(Debug, Clone, Copy)]
pub struct IngredientParamsData {
    pub weights: [glam::IVec4; 4],
    pub calories: glam::IVec4,
}

#[derive(Debug, Clone, Copy)]
pub struct IngredientParamsBindings {
    pub solution: BufferBinding<Solution>,
}

impl GraphParamBindingSet for IngredientParamsBindings {
    type Pending = PendingParamBindings<Self>;

    fn pending() -> Self::Pending {
        Self::Pending::new()
    }
}

impl GraphBindingSet for IngredientParamsBindings {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.solution.erased()));
    }
}
/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct IngredientParamsInput {
    pub weights: [glam::IVec4; 4],
    pub calories: glam::IVec4,
    pub solution: BufferBinding<Solution>,
}

impl GraphShaderParams for IngredientParams {
    type Data = IngredientParamsData;
    type Bindings = IngredientParamsBindings;
    type Input = IngredientParamsInput;

    fn input(data: &Self::Data, bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            weights: data.weights,
            calories: data.calories,
            solution: bindings.solution,
        }
    }

    fn assemble_input(input: &Self::Input, resolver: &BindingResolver<'_>) -> Self {
        Self {
            weights: input.weights,
            calories: input.calories,
            solution: resolver.buf(input.solution),
            _padding_0: Default::default(),
        }
    }
}

impl GraphBindingSet for IngredientParamsInput {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.solution.erased()));
    }
}

pub const WORKGROUP_SIZE: [u32; 3] = [10, 10, 10];

#[derive(Clone)]
pub struct Shader {
    pub shader: RuntimeComputeShader<NoPush>,
}

impl Shader {
    pub fn init() -> Self {
        let reflection_json = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/recipes.comp.json"
        ));
        let compute_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/recipes.comp.spv"
        ));

        let shader = RuntimeComputeShader::new(reflection_json, compute_spv)
            .expect("generated shader recipes failed to import");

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
            RawUniformBufferHandle::from_typed(resources.params_buffer),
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
