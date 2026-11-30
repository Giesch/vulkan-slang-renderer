// GENERATED FILE (do not edit directly)

//! generated from slang shader: recipe_render.shader.slang

use serde::Serialize;

pub use super::shared::Solution;
#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::runtime::RuntimeShader;

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct RenderParams {
    pub solution: ReadAddr<Solution>,
    pub resolution: glam::Vec2,
}

impl GPUWrite for RenderParams {}
const _: () = assert!(std::mem::size_of::<RenderParams>() == 16);
const _: () = assert!(std::mem::offset_of!(RenderParams, solution) == 0);
const _: () = assert!(std::mem::size_of::<ReadAddr<Solution>>() == 8);
const _: () = assert!(std::mem::offset_of!(RenderParams, resolution) == 8);
const _: () = assert!(std::mem::size_of::<glam::Vec2>() == 8);

pub struct Resources<'a> {
    pub params_buffer: &'a UniformBufferHandle<RenderParams>,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderParamsData {
    pub resolution: glam::Vec2,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderParamsBindings {
    pub solution: ReadBufferBinding<Solution>,
}

impl GraphParamBindingSet for RenderParamsBindings {
    type Pending = PendingParamBindings<Self>;

    fn pending() -> Self::Pending {
        Self::Pending::new()
    }
}

impl GraphBindingSet for RenderParamsBindings {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.solution.erased()));
    }
}
/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct RenderParamsInput {
    pub solution: ReadBufferBinding<Solution>,
    pub resolution: glam::Vec2,
}

impl GraphShaderParams for RenderParams {
    type Data = RenderParamsData;
    type Bindings = RenderParamsBindings;
    type Input = RenderParamsInput;

    fn input(data: &Self::Data, bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            resolution: data.resolution,
            solution: bindings.solution,
        }
    }

    fn assemble_input(input: &Self::Input, resolver: &BindingResolver<'_>) -> Self {
        Self {
            solution: resolver.read_buf(input.solution),
            resolution: input.resolution,
        }
    }
}

impl GraphBindingSet for RenderParamsInput {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.solution.erased()));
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
            "/shaders/compiled/recipe_render.json"
        ));
        let vertex_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/recipe_render.vert.spv"
        ));
        let fragment_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/recipe_render.frag.spv"
        ));

        let shader = RuntimeShader::new(reflection_json, vertex_spv, fragment_spv)
            .expect("generated shader recipe_render failed to import");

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
