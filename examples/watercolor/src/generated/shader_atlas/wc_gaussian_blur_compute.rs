// GENERATED FILE (do not edit directly)

//! generated from slang compute shader: wc_gaussian_blur.compute.slang

use serde::Serialize;

#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::runtime::RuntimeComputeShader;

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(8))]
pub struct BlurDispatch {
    pub input_tex: BindlessHandle<Sampler2D>,
    pub output_tex: BindlessHandle<RwTexture2D>,
    pub direction: glam::Vec2,
}

impl GPUWrite for BlurDispatch {}
const _: () = assert!(std::mem::size_of::<BlurDispatch>() == 24);
const _: () = assert!(std::mem::offset_of!(BlurDispatch, input_tex) == 0);
const _: () = assert!(std::mem::size_of::<BindlessHandle<Sampler2D>>() == 8);
const _: () = assert!(std::mem::offset_of!(BlurDispatch, output_tex) == 8);
const _: () = assert!(std::mem::size_of::<BindlessHandle<RwTexture2D>>() == 8);
const _: () = assert!(std::mem::offset_of!(BlurDispatch, direction) == 16);
const _: () = assert!(std::mem::size_of::<glam::Vec2>() == 8);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct Params {
    pub grid_size: glam::Vec2,
    pub _padding_0: [u8; 8],
}

impl GPUWrite for Params {}
const _: () = assert!(std::mem::size_of::<Params>() == 16);
const _: () = assert!(std::mem::offset_of!(Params, grid_size) == 0);
const _: () = assert!(std::mem::size_of::<glam::Vec2>() == 8);

pub struct Resources<'a> {
    pub params_buffer: &'a UniformBufferHandle<Params>,
}

impl GPURead for Params {
    const GPU_SIZE: usize = 16;

    fn read_gpu(bytes: &[u8]) -> eros::Result<Self, GpuReadErrors> {
        eros::ensure!(
            bytes.len() == Self::GPU_SIZE,
            GpuByteLengthMismatch {
                type_name: "Params",
                expected: Self::GPU_SIZE,
                actual: bytes.len(),
            }
        );

        Ok(Self {
            grid_size: GPURead::read_gpu(&bytes[0..8])?,
            _padding_0: [0; 8],
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BlurDispatchData {
    pub direction: glam::Vec2,
}

#[derive(Debug, Clone, Copy)]
pub struct BlurDispatchBindings {
    pub input_tex: SampledTexBinding,
    pub output_tex: StorageTexBinding,
}

impl GraphParamBindingSet for BlurDispatchBindings {
    type Pending = PendingParamBindings<Self>;

    fn pending() -> Self::Pending {
        Self::Pending::new()
    }
}

impl GraphBindingSet for BlurDispatchBindings {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::SampledTex(self.input_tex));
        f(GraphBinding::StorageTex(self.output_tex));
    }
}
/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct BlurDispatchInput {
    pub input_tex: SampledTexBinding,
    pub output_tex: StorageTexBinding,
    pub direction: glam::Vec2,
}

impl GraphShaderParams for BlurDispatch {
    type Data = BlurDispatchData;
    type Bindings = BlurDispatchBindings;
    type Input = BlurDispatchInput;

    fn input(data: &Self::Data, bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            direction: data.direction,
            input_tex: bindings.input_tex,
            output_tex: bindings.output_tex,
        }
    }

    fn assemble_input(input: &Self::Input, resolver: &BindingResolver<'_>) -> Self {
        Self {
            input_tex: resolver.sampled_tex(input.input_tex),
            output_tex: resolver.storage_tex(input.output_tex),
            direction: input.direction,
        }
    }
}

impl GraphBindingSet for BlurDispatchInput {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::SampledTex(self.input_tex));
        f(GraphBinding::StorageTex(self.output_tex));
    }
}

/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct ParamsInput {
    pub grid_size: glam::Vec2,
}

impl GraphShaderParams for Params {
    type Data = Self;
    type Bindings = ();
    type Input = ParamsInput;

    fn input(data: &Self::Data, _bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            grid_size: data.grid_size,
        }
    }

    fn assemble_input(input: &Self::Input, _resolver: &BindingResolver<'_>) -> Self {
        Self {
            grid_size: input.grid_size,
            _padding_0: Default::default(),
        }
    }
}

impl GraphBindingSet for ParamsInput {
    fn visit(&self, _f: &mut dyn FnMut(GraphBinding)) {}
}

impl mltrs::renderer::render_graph::PushConstantBlock for BlurDispatch {}
// 128 bytes is the vulkan-guaranteed maxPushConstantsSize
const _: () = assert!(std::mem::size_of::<BlurDispatch>() <= 128);

pub const WORKGROUP_SIZE: [u32; 3] = [16, 16, 1];

#[derive(Clone)]
pub struct Shader {
    pub shader: RuntimeComputeShader<PushBlock<BlurDispatch>>,
}

impl Shader {
    pub fn init() -> Self {
        let reflection_json = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/wc_gaussian_blur.comp.json"
        ));
        let compute_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/wc_gaussian_blur.comp.spv"
        ));

        let shader = RuntimeComputeShader::new(reflection_json, compute_spv)
            .expect("generated shader wc_gaussian_blur failed to import");

        Self { shader }
    }

    pub fn pipeline_config<'a>(
        &self,
        resources: Resources<'a>,
    ) -> ComputePipelineConfig<'a, PushBlock<BlurDispatch>> {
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
