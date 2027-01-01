// GENERATED FILE (do not edit directly)

//! generated from slang shader: ray_marching.shader.slang

use serde::Serialize;

pub use super::mltrs::Projection;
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
pub struct RayMarchingParams {
    pub camera: RayMarchCamera,
    pub light_position: glam::Vec3,
    pub sphere_count: u32,
    pub box_count: u32,
    pub _padding_0: [u8; 4],
    pub resolution: glam::Vec2,
    pub spheres: ReadAddr<Sphere>,
    pub boxes: ReadAddr<BoxRect>,
}

impl GPUWrite for RayMarchingParams {}
const _: () = assert!(std::mem::size_of::<RayMarchingParams>() == 128);
const _: () = assert!(std::mem::offset_of!(RayMarchingParams, camera) == 0);
const _: () = assert!(std::mem::size_of::<RayMarchCamera>() == 80);
const _: () = assert!(std::mem::offset_of!(RayMarchingParams, light_position) == 80);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);
const _: () = assert!(std::mem::offset_of!(RayMarchingParams, sphere_count) == 92);
const _: () = assert!(std::mem::size_of::<u32>() == 4);
const _: () = assert!(std::mem::offset_of!(RayMarchingParams, box_count) == 96);
const _: () = assert!(std::mem::size_of::<u32>() == 4);
const _: () = assert!(std::mem::offset_of!(RayMarchingParams, resolution) == 104);
const _: () = assert!(std::mem::size_of::<glam::Vec2>() == 8);
const _: () = assert!(std::mem::offset_of!(RayMarchingParams, spheres) == 112);
const _: () = assert!(std::mem::size_of::<ReadAddr<Sphere>>() == 8);
const _: () = assert!(std::mem::offset_of!(RayMarchingParams, boxes) == 120);
const _: () = assert!(std::mem::size_of::<ReadAddr<BoxRect>>() == 8);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct BoxRect {
    pub transform: Projection,
    pub radii: glam::Vec3,
    pub _padding_0: [u8; 4],
    pub color: glam::Vec3,
    pub _padding_1: [u8; 4],
}

impl GPUWrite for BoxRect {}
const _: () = assert!(std::mem::size_of::<BoxRect>() == 96);
const _: () = assert!(std::mem::offset_of!(BoxRect, transform) == 0);
const _: () = assert!(std::mem::size_of::<Projection>() == 64);
const _: () = assert!(std::mem::offset_of!(BoxRect, radii) == 64);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);
const _: () = assert!(std::mem::offset_of!(BoxRect, color) == 80);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct Sphere {
    pub center: glam::Vec3,
    pub radius: f32,
    pub color: glam::Vec3,
    pub _padding_0: [u8; 4],
}

impl GPUWrite for Sphere {}
const _: () = assert!(std::mem::size_of::<Sphere>() == 32);
const _: () = assert!(std::mem::offset_of!(Sphere, center) == 0);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);
const _: () = assert!(std::mem::offset_of!(Sphere, radius) == 12);
const _: () = assert!(std::mem::size_of::<f32>() == 4);
const _: () = assert!(std::mem::offset_of!(Sphere, color) == 16);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);

pub struct Resources<'a> {
    pub params_buffer: &'a UniformBufferHandle<RayMarchingParams>,
}

impl GPURead for BoxRect {
    const GPU_SIZE: usize = 96;

    fn read_gpu(bytes: &[u8]) -> eros::Result<Self, GpuReadErrors> {
        eros::ensure!(
            bytes.len() == Self::GPU_SIZE,
            GpuByteLengthMismatch {
                type_name: "BoxRect",
                expected: Self::GPU_SIZE,
                actual: bytes.len(),
            }
        );

        Ok(Self {
            transform: GPURead::read_gpu(&bytes[0..64])?,
            radii: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[64..76])?),
            _padding_0: [0; 4],
            color: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[80..92])?),
            _padding_1: [0; 4],
        })
    }
}

impl GPURead for Sphere {
    const GPU_SIZE: usize = 32;

    fn read_gpu(bytes: &[u8]) -> eros::Result<Self, GpuReadErrors> {
        eros::ensure!(
            bytes.len() == Self::GPU_SIZE,
            GpuByteLengthMismatch {
                type_name: "Sphere",
                expected: Self::GPU_SIZE,
                actual: bytes.len(),
            }
        );

        Ok(Self {
            center: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[0..12])?),
            radius: GPURead::read_gpu(&bytes[12..16])?,
            color: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[16..28])?),
            _padding_0: [0; 4],
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RayMarchingParamsData {
    pub camera: RayMarchCamera,
    pub light_position: glam::Vec3,
    pub sphere_count: u32,
    pub box_count: u32,
    pub resolution: glam::Vec2,
}

#[derive(Debug, Clone, Copy)]
pub struct RayMarchingParamsBindings {
    pub spheres: ReadBufferBinding<Sphere>,
    pub boxes: ReadBufferBinding<BoxRect>,
}

impl GraphParamBindingSet for RayMarchingParamsBindings {
    type Pending = PendingParamBindings<Self>;

    fn pending() -> Self::Pending {
        Self::Pending::new()
    }
}

impl GraphBindingSet for RayMarchingParamsBindings {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.spheres.erased()));
        f(GraphBinding::Buffer(self.boxes.erased()));
    }
}
/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct RayMarchingParamsInput {
    pub camera: RayMarchCamera,
    pub light_position: glam::Vec3,
    pub sphere_count: u32,
    pub box_count: u32,
    pub resolution: glam::Vec2,
    pub spheres: ReadBufferBinding<Sphere>,
    pub boxes: ReadBufferBinding<BoxRect>,
}

impl GraphShaderParams for RayMarchingParams {
    type Data = RayMarchingParamsData;
    type Bindings = RayMarchingParamsBindings;
    type Input = RayMarchingParamsInput;

    fn input(data: &Self::Data, bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            camera: data.camera,
            light_position: data.light_position,
            sphere_count: data.sphere_count,
            box_count: data.box_count,
            resolution: data.resolution,
            spheres: bindings.spheres,
            boxes: bindings.boxes,
        }
    }

    fn assemble_input(input: &Self::Input, resolver: &BindingResolver<'_>) -> Self {
        Self {
            camera: input.camera,
            light_position: input.light_position,
            sphere_count: input.sphere_count,
            box_count: input.box_count,
            _padding_0: Default::default(),
            resolution: input.resolution,
            spheres: resolver.read_buf(input.spheres),
            boxes: resolver.read_buf(input.boxes),
        }
    }
}

impl GraphBindingSet for RayMarchingParamsInput {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.spheres.erased()));
        f(GraphBinding::Buffer(self.boxes.erased()));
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
            "/shaders/compiled/ray_marching.json"
        ));
        let vertex_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/ray_marching.vert.spv"
        ));
        let fragment_spv = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/ray_marching.frag.spv"
        ));

        let shader = RuntimeShader::new(reflection_json, vertex_spv, fragment_spv)
            .expect("generated shader ray_marching failed to import");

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
