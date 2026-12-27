// GENERATED FILE (do not edit directly)

//! generated from slang shader: basic_triangle.shader.slang

use std::ffi::CString;
use std::io::Cursor;

use ash::util::read_spv;
#[allow(unused_imports)]
use eros::IntoUnion as _;
use serde::Serialize;

pub use super::mltrs::MVPMatrices;
#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
use mltrs::renderer::render_graph::GPUWrite;
use mltrs::renderer::*;
use mltrs::shaders::atlas::{PrecompiledShader, PrecompiledShaders, ShaderAtlasEntry};
use mltrs::shaders::json::{ReflectedPipelineLayout, ReflectionJson};

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct TriangleParams {
    pub mvp: MVPMatrices,
    pub vertices: ImmutableAddr<Vertex>,
    pub _padding_0: [u8; 8],
}

impl GPUWrite for TriangleParams {}
const _: () = assert!(std::mem::size_of::<TriangleParams>() == 208);
const _: () = assert!(std::mem::offset_of!(TriangleParams, mvp) == 0);
const _: () = assert!(std::mem::size_of::<MVPMatrices>() == 192);
const _: () = assert!(std::mem::offset_of!(TriangleParams, vertices) == 192);
const _: () = assert!(std::mem::size_of::<ImmutableAddr<Vertex>>() == 8);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct Vertex {
    pub position: glam::Vec3,
    pub _padding_0: [u8; 4],
    pub color: glam::Vec3,
    pub _padding_1: [u8; 4],
}

impl GPUWrite for Vertex {}
const _: () = assert!(std::mem::size_of::<Vertex>() == 32);
const _: () = assert!(std::mem::offset_of!(Vertex, position) == 0);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);
const _: () = assert!(std::mem::offset_of!(Vertex, color) == 16);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);

pub struct Resources<'a> {
    pub params_buffer: &'a UniformBufferHandle<TriangleParams>,
}

impl GPURead for Vertex {
    const GPU_SIZE: usize = 32;

    fn read_gpu(bytes: &[u8]) -> eros::Result<Self, GpuReadErrors> {
        if bytes.len() != Self::GPU_SIZE {
            return Err(GpuByteLengthMismatch {
                type_name: "Vertex",
                expected: Self::GPU_SIZE,
                actual: bytes.len(),
            })
            .union();
        }

        Ok(Self {
            position: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[0..12])?),
            _padding_0: [0; 4],
            color: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[16..28])?),
            _padding_1: [0; 4],
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TriangleParamsData {
    pub mvp: MVPMatrices,
}

#[derive(Debug, Clone, Copy)]
pub struct TriangleParamsBindings {
    pub vertices: ImmutableBufferBinding<Vertex>,
}

impl GraphParamBindingSet for TriangleParamsBindings {
    type Pending = PendingParamBindings<Self>;

    fn pending() -> Self::Pending {
        Self::Pending::new()
    }
}

impl GraphBindingSet for TriangleParamsBindings {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.vertices.erased()));
    }
}
/// Complete graph inputs before resource references resolve to GPU values.
#[derive(Debug, Clone, Copy)]
pub struct TriangleParamsInput {
    pub mvp: MVPMatrices,
    pub vertices: ImmutableBufferBinding<Vertex>,
}

impl GraphShaderParams for TriangleParams {
    type Data = TriangleParamsData;
    type Bindings = TriangleParamsBindings;
    type Input = TriangleParamsInput;

    fn input(data: &Self::Data, bindings: &Self::Bindings) -> Self::Input {
        Self::Input {
            mvp: data.mvp,
            vertices: bindings.vertices,
        }
    }

    fn assemble_input(input: &Self::Input, resolver: &BindingResolver<'_>) -> Self {
        Self {
            mvp: input.mvp,
            vertices: resolver.immutable_buf(input.vertices),
            _padding_0: Default::default(),
        }
    }
}

impl GraphBindingSet for TriangleParamsInput {
    fn visit(&self, f: &mut dyn FnMut(GraphBinding)) {
        f(GraphBinding::Buffer(self.vertices.erased()));
    }
}

#[derive(Clone)]
pub struct Shader {
    pub reflection_json: ReflectionJson,
}

impl Shader {
    pub fn init() -> Self {
        let json_str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/basic_triangle.json"
        ));

        let reflection_json: ReflectionJson = serde_json::from_str(json_str).unwrap();

        Self { reflection_json }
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

        PipelineConfig::from_generated(
            Box::new(self.clone()),
            texture_handles,
            uniform_buffer_handles,
            storage_texture_handles,
        )
    }

    fn vert_entry_point_name(&self) -> CString {
        let entry_point = self
            .reflection_json
            .vertex_entry_point
            .entry_point_name
            .clone();

        CString::new(entry_point).unwrap()
    }

    fn frag_entry_point_name(&self) -> CString {
        let entry_point = self
            .reflection_json
            .fragment_entry_point
            .entry_point_name
            .clone();

        CString::new(entry_point).unwrap()
    }

    fn vert_spv(&self) -> Vec<u32> {
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/basic_triangle.vert.spv"
        ));
        let byte_reader = &mut Cursor::new(bytes);
        read_spv(byte_reader).expect("failed to convert spv byte layout")
    }

    fn frag_spv(&self) -> Vec<u32> {
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/shaders/compiled/basic_triangle.frag.spv"
        ));
        let byte_reader = &mut Cursor::new(bytes);
        read_spv(byte_reader).expect("failed to convert spv byte layout")
    }
}

impl ShaderAtlasEntry for Shader {
    fn source_file_name(&self) -> &str {
        &self.reflection_json.source_file_name
    }

    fn layout_bindings(&self) -> Vec<Vec<LayoutDescription>> {
        self.reflection_json.layout_bindings()
    }

    fn precompiled_shaders(&self) -> PrecompiledShaders {
        let vert = PrecompiledShader {
            entry_point_name: self.vert_entry_point_name(),
            spv_bytes: self.vert_spv(),
        };

        let frag = PrecompiledShader {
            entry_point_name: self.frag_entry_point_name(),
            spv_bytes: self.frag_spv(),
        };

        PrecompiledShaders { vert, frag }
    }

    fn pipeline_layout(&self) -> &ReflectedPipelineLayout {
        &self.reflection_json.pipeline_layout
    }

    fn reflection_json(&self) -> &ReflectionJson {
        &self.reflection_json
    }
}
