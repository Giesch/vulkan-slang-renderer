//! Shaders imported from precompiled SPIR-V and reflection JSON. Generated
//! shader bindings and plain-data hosts both build pipelines from these.
//!
//! Every shader comes from codegen: the Rust codegen templates' generated
//! `Shader::init()` or the Roc platform host. Hand-written runtime shaders are
//! not supported, so `RuntimeShader::new` and `RuntimeComputeShader::new`
//! are hidden from the docs. They check the shader interface against the
//! draw-call kind and push slot in debug builds only; release builds trust
//! codegen. A pipeline config can only be built from one of these witnesses,
//! so pipeline creation does not repeat the checks.

use std::ffi::CString;
use std::marker::PhantomData;
use std::sync::Arc;

use eros::{IntoUnion, ReshapeUnion};

use crate::renderer::LayoutDescription;
use crate::renderer::pipeline::{GraphicsDrawCall, NoPush, PushSlot};

use super::json::{
    ComputeReflectionJson, ReflectedPipelineLayout, ReflectionJson,
    layout_bindings_from_pipeline_layout,
};

/// A precompiled shader stage could not be decoded.
#[derive(Debug, thiserror::Error)]
#[error("{stage} SPIR-V is not a valid module: {source}")]
pub struct InvalidSpirv {
    pub stage: &'static str,
    #[source]
    pub source: std::io::Error,
}

#[derive(Debug, thiserror::Error)]
#[error("entry point name {name:?} contains a NUL byte: {source}")]
pub struct InvalidEntryPointName {
    pub name: String,
    #[source]
    pub source: std::ffi::NulError,
}

#[derive(Debug, thiserror::Error)]
#[error(
    "shader {shader_name}: vertex entry point '{entry_point_name}' takes the varying struct \
    parameter(s) {parameter_names:?}; vertex input structs are not supported. \
    Accept `uint vertexId : SV_VertexID` and pull vertices through an \
    `mltrs::ImmutableAddr<T>`, `mltrs::ReadAddr<T>`, or `mltrs::Addr<T>` binding"
)]
pub struct InvalidShaderVertexInput {
    pub shader_name: String,
    pub entry_point_name: String,
    pub parameter_names: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
#[error(
    "shader {shader_name} was imported as {draw_kind}, but its vertex entry point \
    '{entry_point_name}' {} SV_DrawIndex; the generated shader bindings are stale; regenerate them \
    (`mltrs shaders compile`)",
    if *.declares_draw_index { "reads" } else { "does not read" },
)]
pub struct ShaderDrawKindMismatch {
    pub shader_name: String,
    pub entry_point_name: String,
    pub draw_kind: &'static str,
    pub declares_draw_index: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum InvalidShaderPushSlot {
    #[error("shader {shader_name} declares {count} push constant ranges; at most one is supported")]
    MultipleRanges { shader_name: String, count: usize },

    #[error(
        "shader {shader_name} was imported with push slot {push_slot}, which expects {}, \
        but the shader declares {}; the generated shader bindings are stale; regenerate them \
        (`mltrs shaders compile`)",
        describe_push_bytes(*.expected_bytes),
        describe_push_bytes(*.declared_bytes),
    )]
    Mismatch {
        shader_name: String,
        push_slot: &'static str,
        expected_bytes: Option<u32>,
        declared_bytes: Option<u32>,
    },
}

pub type RuntimeShaderErrors = (
    serde_json::Error,
    InvalidSpirv,
    InvalidEntryPointName,
    InvalidShaderVertexInput,
    ShaderDrawKindMismatch,
    InvalidShaderPushSlot,
);

pub(crate) struct PrecompiledShaders {
    pub vert: PrecompiledShader,
    pub frag: PrecompiledShader,
}

pub(crate) struct PrecompiledShader {
    pub entry_point_name: CString,
    pub spv_bytes: Vec<u32>,
}

/// A graphics shader whose vertex entry point agrees with the draw-call kind
/// `K` and whose push constant range agrees with the push slot `P`.
///
/// Cloning shares the imported SPIR-V and reflection.
pub struct RuntimeShader<K: GraphicsDrawCall, P: PushSlot = NoPush> {
    inner: Arc<GraphicsShaderInner>,
    _marker: PhantomData<fn() -> (K, P)>,
}

// not derived, so it does not require `K: Clone` or `P: Clone`
impl<K: GraphicsDrawCall, P: PushSlot> Clone for RuntimeShader<K, P> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            _marker: PhantomData,
        }
    }
}

impl<K: GraphicsDrawCall, P: PushSlot> RuntimeShader<K, P> {
    /// `reflection_json` is the compiler's reflection output for the shader;
    /// the SPIR-V slices are its vertex and fragment stages. When shader hot
    /// reload is on, the renderer recompiles it from its `source_file_name` in
    /// the hot reload source dir.
    ///
    /// For generated code only (the Rust codegen templates and the Roc
    /// platform host), not hand-written shaders.
    ///
    /// Rejects malformed reflection JSON or invalid SPIR-V. Debug builds also
    /// reject vertex struct parameters, an `SV_DrawIndex` mismatch with `K`,
    /// or a push constant range mismatch with `P`; codegen already decided
    /// these, so release builds skip the checks.
    #[doc(hidden)]
    pub fn new(
        reflection_json: &str,
        vertex_spv: &[u8],
        fragment_spv: &[u8],
    ) -> eros::Result<Self, RuntimeShaderErrors> {
        let reflection: ReflectionJson = serde_json::from_str(reflection_json).union()?;
        if cfg!(debug_assertions) {
            validate_vertex_entry_point::<K>(&reflection).widen()?;
            validate_push_slot::<P>(&reflection.source_file_name, &reflection.pipeline_layout)
                .union()?;
        }

        let inner = GraphicsShaderInner {
            vertex_entry_point_name: entry_point_name(
                &reflection.vertex_entry_point.entry_point_name,
            )
            .union()?,
            fragment_entry_point_name: entry_point_name(
                &reflection.fragment_entry_point.entry_point_name,
            )
            .union()?,
            vertex_spv: read_spv(vertex_spv, "vertex").union()?,
            fragment_spv: read_spv(fragment_spv, "fragment").union()?,
            reflection,
        };

        Ok(Self {
            inner: Arc::new(inner),
            _marker: PhantomData,
        })
    }

    pub(crate) fn inner(&self) -> &Arc<GraphicsShaderInner> {
        &self.inner
    }
}

fn validate_vertex_entry_point<K: GraphicsDrawCall>(
    reflection: &ReflectionJson,
) -> eros::Result<(), (InvalidShaderVertexInput, ShaderDrawKindMismatch)> {
    let shader_name = &reflection.source_file_name;
    let vertex_entry_point = &reflection.vertex_entry_point;

    let struct_parameters = vertex_entry_point.struct_parameter_names();
    if !struct_parameters.is_empty() {
        eros::bail!(InvalidShaderVertexInput {
            shader_name: shader_name.clone(),
            entry_point_name: vertex_entry_point.entry_point_name.clone(),
            parameter_names: struct_parameters.into_iter().map(str::to_owned).collect(),
        });
    }

    let declares_draw_index = vertex_entry_point.declares_draw_index();
    eros::ensure!(
        declares_draw_index == K::DECLARES_DRAW_INDEX,
        ShaderDrawKindMismatch {
            shader_name: shader_name.clone(),
            entry_point_name: vertex_entry_point.entry_point_name.clone(),
            draw_kind: std::any::type_name::<K>(),
            declares_draw_index,
        }
    );

    Ok(())
}

/// Checks the shader's push constant range against `P`. Reflection emits at
/// most one range, at offset 0; `DynamicPush` defers size matching to
/// `PlainRenderGraph` and per-frame submission.
fn validate_push_slot<P: PushSlot>(
    shader_name: &str,
    pipeline_layout: &ReflectedPipelineLayout,
) -> Result<(), InvalidShaderPushSlot> {
    let ranges = &pipeline_layout.push_constant_ranges;
    if ranges.len() > 1 {
        return Err(InvalidShaderPushSlot::MultipleRanges {
            shader_name: shader_name.to_owned(),
            count: ranges.len(),
        });
    }

    let Some(expected_bytes) = P::EXPECTED_PUSH_BYTES else {
        return Ok(());
    };

    let declared_bytes = ranges.first().map(|range| range.size);
    if declared_bytes != expected_bytes {
        return Err(InvalidShaderPushSlot::Mismatch {
            shader_name: shader_name.to_owned(),
            push_slot: std::any::type_name::<P>(),
            expected_bytes,
            declared_bytes,
        });
    }

    Ok(())
}

fn describe_push_bytes(bytes: Option<u32>) -> String {
    match bytes {
        None => "no push constant block".to_owned(),
        Some(bytes) => format!("a push constant block of {bytes} bytes"),
    }
}

/// Imported shader state shared across [`RuntimeShader`] clones and retained
/// by each pipeline for hot reload.
pub(crate) struct GraphicsShaderInner {
    reflection: ReflectionJson,
    vertex_entry_point_name: CString,
    fragment_entry_point_name: CString,
    vertex_spv: Vec<u32>,
    fragment_spv: Vec<u32>,
}

impl GraphicsShaderInner {
    pub(crate) fn source_file_name(&self) -> &str {
        &self.reflection.source_file_name
    }

    /// used in hot reload to detect interface changes that require a rebuild
    pub(crate) fn reflection_json(&self) -> &ReflectionJson {
        &self.reflection
    }

    /// one set of descriptions per descriptor set
    pub(crate) fn layout_bindings(&self) -> Vec<Vec<LayoutDescription>> {
        layout_bindings_from_pipeline_layout(&self.reflection.pipeline_layout)
    }

    /// used when hot reload is off
    pub(crate) fn precompiled_shaders(&self) -> PrecompiledShaders {
        PrecompiledShaders {
            vert: PrecompiledShader {
                entry_point_name: self.vertex_entry_point_name.clone(),
                spv_bytes: self.vertex_spv.clone(),
            },
            frag: PrecompiledShader {
                entry_point_name: self.fragment_entry_point_name.clone(),
                spv_bytes: self.fragment_spv.clone(),
            },
        }
    }

    pub(crate) fn pipeline_layout(&self) -> &ReflectedPipelineLayout {
        &self.reflection.pipeline_layout
    }
}

/// A compute shader whose push constant range agrees with the push slot `P`.
///
/// Cloning shares the imported SPIR-V and reflection.
pub struct RuntimeComputeShader<P: PushSlot = NoPush> {
    inner: Arc<ComputeShaderInner>,
    _marker: PhantomData<fn() -> P>,
}

// not derived, so it does not require `P: Clone`
impl<P: PushSlot> Clone for RuntimeComputeShader<P> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            _marker: PhantomData,
        }
    }
}

impl<P: PushSlot> RuntimeComputeShader<P> {
    /// `reflection_json` is the compiler's compute reflection output for the
    /// shader; `compute_spv` is its compute stage. When shader hot reload is
    /// on, the renderer recompiles it from its `source_file_name` in the hot
    /// reload source dir.
    ///
    /// For generated code only (the Rust codegen templates and the Roc
    /// platform host), not hand-written shaders.
    ///
    /// Rejects malformed reflection JSON or invalid SPIR-V. Debug builds also
    /// reject a push constant range mismatch with `P`; codegen already decided
    /// it, so release builds skip the check.
    #[doc(hidden)]
    pub fn new(
        reflection_json: &str,
        compute_spv: &[u8],
    ) -> eros::Result<Self, RuntimeShaderErrors> {
        let reflection: ComputeReflectionJson = serde_json::from_str(reflection_json).union()?;

        if cfg!(debug_assertions) {
            validate_push_slot::<P>(&reflection.source_file_name, &reflection.pipeline_layout)
                .union()?;
        }

        let inner = ComputeShaderInner {
            compute_entry_point_name: entry_point_name(
                &reflection.compute_entry_point.entry_point_name,
            )
            .union()?,
            compute_spv: read_spv(compute_spv, "compute").union()?,
            reflection,
        };

        Ok(Self {
            inner: Arc::new(inner),
            _marker: PhantomData,
        })
    }

    pub(crate) fn inner(&self) -> &Arc<ComputeShaderInner> {
        &self.inner
    }
}

/// The compute twin of [`GraphicsShaderInner`].
pub(crate) struct ComputeShaderInner {
    reflection: ComputeReflectionJson,
    compute_entry_point_name: CString,
    compute_spv: Vec<u32>,
}

impl ComputeShaderInner {
    pub(crate) fn source_file_name(&self) -> &str {
        &self.reflection.source_file_name
    }

    pub(crate) fn reflection_json(&self) -> &ComputeReflectionJson {
        &self.reflection
    }

    pub(crate) fn layout_bindings(&self) -> Vec<Vec<LayoutDescription>> {
        layout_bindings_from_pipeline_layout(&self.reflection.pipeline_layout)
    }

    pub(crate) fn precompiled_compute_shader(&self) -> PrecompiledShader {
        PrecompiledShader {
            entry_point_name: self.compute_entry_point_name.clone(),
            spv_bytes: self.compute_spv.clone(),
        }
    }

    pub(crate) fn pipeline_layout(&self) -> &ReflectedPipelineLayout {
        &self.reflection.pipeline_layout
    }
}

fn read_spv(bytes: &[u8], stage: &'static str) -> Result<Vec<u32>, InvalidSpirv> {
    let mut cursor = std::io::Cursor::new(bytes);

    ash::util::read_spv(&mut cursor).map_err(|source| InvalidSpirv { stage, source })
}

fn entry_point_name(name: &str) -> Result<CString, InvalidEntryPointName> {
    CString::new(name).map_err(|source| InvalidEntryPointName {
        name: name.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use mltrs_slang_reflection::json::{
        EntryPointParameter, ReflectedPushConstantRange, ReflectedStageFlags,
        ScalarEntryPointParameter, ScalarType, SemanticScalarEntryPointParameter,
    };

    use super::*;
    use crate::renderer::gpu_write::{GPUWrite, PushConstantBlock};
    use crate::renderer::pipeline::{DynamicPush, Graphics, GraphicsIndirect, PushBlock};

    /// reflection whose vertex stage reads only `SV_VertexID`, pulling its
    /// vertices through an `ImmutableAddr<Vertex>`
    const REFLECTION: &str =
        include_str!("../../../slang-reflection/src/fixtures/basic_triangle.json");
    const COMPUTE_REFLECTION: &str =
        include_str!("../../../../examples/recipes/shaders/compiled/recipes.comp.json");

    #[repr(C)]
    struct EightBytePush {
        _scale: [f32; 2],
    }
    impl GPUWrite for EightBytePush {}
    impl PushConstantBlock for EightBytePush {}

    #[repr(C)]
    struct SixteenBytePush {
        _scale: [f32; 4],
    }
    impl GPUWrite for SixteenBytePush {}
    impl PushConstantBlock for SixteenBytePush {}

    fn spv_module() -> Vec<u8> {
        // magic number, version, generator, bound, schema
        [0x0723_0203u32, 0x0001_0000, 0, 1, 0]
            .iter()
            .flat_map(|word| word.to_ne_bytes())
            .collect()
    }

    fn vertex_pulling() -> ReflectionJson {
        serde_json::from_str(REFLECTION).unwrap()
    }

    /// the vertex-pulling reflection, with `SV_DrawIndex` read as well
    fn draw_index_reading() -> ReflectionJson {
        let mut reflection = vertex_pulling();
        reflection
            .vertex_entry_point
            .parameters
            .push(EntryPointParameter::Scalar(
                ScalarEntryPointParameter::Semantic(SemanticScalarEntryPointParameter {
                    parameter_name: "drawIndex".into(),
                    semantic_name: "SV_DRAWINDEX".into(),
                    scalar_type: ScalarType::Uint32,
                }),
            ));

        reflection
    }

    /// the vertex-pulling reflection, with the fragment stage's varying struct
    /// also taken by the vertex stage, as a fixed-function vertex input would be
    fn vertex_struct_input() -> ReflectionJson {
        let mut reflection = vertex_pulling();
        let struct_input = reflection.fragment_entry_point.parameters[0].clone();
        assert!(matches!(struct_input, EntryPointParameter::Struct(_)));
        reflection.vertex_entry_point.parameters.push(struct_input);

        reflection
    }

    fn with_push_range(mut layout: ReflectedPipelineLayout, size: u32) -> ReflectedPipelineLayout {
        layout
            .push_constant_ranges
            .push(ReflectedPushConstantRange {
                stage_flags: ReflectedStageFlags::All,
                offset: 0,
                size,
            });

        layout
    }

    /// the vertex-pulling reflection with an 8-byte push constant block
    fn eight_byte_push() -> ReflectionJson {
        let mut reflection = vertex_pulling();
        reflection.pipeline_layout = with_push_range(reflection.pipeline_layout, 8);

        reflection
    }

    fn compute_with_push(size: u32) -> String {
        let mut reflection: ComputeReflectionJson =
            serde_json::from_str(COMPUTE_REFLECTION).unwrap();
        reflection.pipeline_layout = with_push_range(reflection.pipeline_layout, size);

        serde_json::to_string(&reflection).unwrap()
    }

    fn import<K: GraphicsDrawCall, P: PushSlot>(
        reflection: &ReflectionJson,
    ) -> eros::Result<RuntimeShader<K, P>, RuntimeShaderErrors> {
        let module = spv_module();
        let reflection = serde_json::to_string(reflection).unwrap();

        RuntimeShader::new(&reflection, &module, &module)
    }

    fn import_error<K: GraphicsDrawCall, P: PushSlot>(reflection: &ReflectionJson) -> String {
        match import::<K, P>(reflection) {
            Ok(_) => panic!("the shader was accepted"),
            Err(err) => err.to_string(),
        }
    }

    fn compute_import_error<P: PushSlot>(reflection: &str) -> String {
        match RuntimeComputeShader::<P>::new(reflection, &spv_module()) {
            Ok(_) => panic!("the compute shader was accepted"),
            Err(err) => err.to_string(),
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn import_errors_preserve_typed_details() {
        let error = import::<Graphics, NoPush>(&vertex_struct_input())
            .err()
            .unwrap();
        let error = error.narrow::<InvalidShaderVertexInput, _>().unwrap();
        assert_eq!(error.shader_name, "basic_triangle.shader.slang");
        assert_eq!(error.entry_point_name, "vertexMain");
        assert_eq!(error.parameter_names, ["fragVertex"]);

        let error = import::<Graphics, NoPush>(&draw_index_reading())
            .err()
            .unwrap();
        let error = error.narrow::<ShaderDrawKindMismatch, _>().unwrap();
        assert!(error.declares_draw_index);
        assert_eq!(error.draw_kind, std::any::type_name::<Graphics>());

        let error = import::<Graphics, PushBlock<SixteenBytePush>>(&eight_byte_push())
            .err()
            .unwrap();
        let error = error.narrow::<InvalidShaderPushSlot, _>().unwrap();
        assert!(matches!(
            error,
            InvalidShaderPushSlot::Mismatch {
                expected_bytes: Some(16),
                declared_bytes: Some(8),
                ..
            }
        ));

        let mut reflection = eight_byte_push();
        reflection.pipeline_layout = with_push_range(reflection.pipeline_layout, 8);
        let error = import::<Graphics, DynamicPush>(&reflection).err().unwrap();
        let error = error.narrow::<InvalidShaderPushSlot, _>().unwrap();
        assert!(matches!(
            error,
            InvalidShaderPushSlot::MultipleRanges { count: 2, .. }
        ));
    }

    #[test]
    fn decoding_errors_preserve_typed_details() {
        let module = spv_module();
        let error = RuntimeShader::<Graphics>::new("{", &module, &module)
            .err()
            .unwrap();
        assert!(error.narrow::<serde_json::Error, _>().is_ok());

        let error = RuntimeComputeShader::<NoPush>::new(COMPUTE_REFLECTION, &[0])
            .err()
            .unwrap();
        let error = error.narrow::<InvalidSpirv, _>().unwrap();
        assert_eq!(error.stage, "compute");

        let mut reflection = vertex_pulling();
        reflection.fragment_entry_point.entry_point_name = "frag\0Main".into();
        let error = import::<Graphics, NoPush>(&reflection).err().unwrap();
        let error = error.narrow::<InvalidEntryPointName, _>().unwrap();
        assert_eq!(error.name, "frag\0Main");
        assert_eq!(error.source.nul_position(), 4);
    }

    #[test]
    fn runtime_shader_describes_the_reflected_entry_points() {
        let module = spv_module();
        let shader = RuntimeShader::<Graphics>::new(REFLECTION, &module, &module).unwrap();

        assert_eq!(shader.inner().layout_bindings().len(), 1);
        assert_eq!(
            shader
                .inner()
                .precompiled_shaders()
                .vert
                .entry_point_name
                .to_str()
                .unwrap(),
            "vertexMain"
        );
    }

    #[test]
    fn misaligned_spirv_is_rejected() {
        let mut module = spv_module();
        module.push(0);
        let err = match RuntimeShader::<Graphics>::new(REFLECTION, &module, &spv_module()) {
            Ok(_) => panic!("misaligned SPIR-V was accepted"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("vertex SPIR-V"), "{err}");
    }

    #[test]
    fn misaligned_fragment_spirv_is_rejected() {
        let mut module = spv_module();
        module.push(0);
        let err = match RuntimeShader::<Graphics>::new(REFLECTION, &spv_module(), &module) {
            Ok(_) => panic!("misaligned SPIR-V was accepted"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("fragment SPIR-V"), "{err}");
    }

    /// word-aligned, but the first word is not the SPIR-V magic number
    #[test]
    fn spirv_without_the_magic_number_is_rejected() {
        let not_spirv: Vec<u8> = [0xDEAD_BEEFu32, 0x0001_0000, 0, 1, 0]
            .iter()
            .flat_map(|word| word.to_ne_bytes())
            .collect();

        let err = match RuntimeShader::<Graphics>::new(REFLECTION, &not_spirv, &spv_module()) {
            Ok(_) => panic!("SPIR-V without the magic number was accepted"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("vertex SPIR-V"), "{err}");

        let err = match RuntimeComputeShader::<NoPush>::new(COMPUTE_REFLECTION, &not_spirv) {
            Ok(_) => panic!("SPIR-V without the magic number was accepted"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("compute SPIR-V"), "{err}");
    }

    #[test]
    fn an_entry_point_name_with_a_nul_byte_is_rejected() {
        let mut reflection = vertex_pulling();
        reflection.fragment_entry_point.entry_point_name = "frag\0Main".into();
        let err = import_error::<Graphics, NoPush>(&reflection);
        assert!(err.contains("contains a NUL byte"), "{err}");

        let mut compute: ComputeReflectionJson = serde_json::from_str(COMPUTE_REFLECTION).unwrap();
        compute.compute_entry_point.entry_point_name = "compute\0Main".into();
        let compute = serde_json::to_string(&compute).unwrap();
        let err = compute_import_error::<NoPush>(&compute);
        assert!(err.contains("contains a NUL byte"), "{err}");
    }

    #[test]
    fn malformed_reflection_json_is_rejected() {
        let module = spv_module();
        assert!(RuntimeShader::<Graphics>::new("{", &module, &module).is_err());
        assert!(RuntimeComputeShader::<NoPush>::new("{", &module).is_err());
    }

    #[test]
    fn a_graphics_import_of_a_vertex_id_shader_is_accepted() {
        import::<Graphics, NoPush>(&vertex_pulling()).unwrap();
    }

    #[test]
    fn a_graphics_indirect_import_of_a_draw_index_shader_is_accepted() {
        import::<GraphicsIndirect, NoPush>(&draw_index_reading()).unwrap();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_graphics_import_of_a_draw_index_shader_is_rejected() {
        let err = import_error::<Graphics, NoPush>(&draw_index_reading());
        assert!(err.contains("reads SV_DrawIndex"), "{err}");
        assert!(err.contains("mltrs shaders compile"), "{err}");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_graphics_indirect_import_of_a_vertex_id_shader_is_rejected() {
        let err = import_error::<GraphicsIndirect, NoPush>(&vertex_pulling());
        assert!(err.contains("does not read SV_DrawIndex"), "{err}");
        assert!(err.contains("mltrs shaders compile"), "{err}");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_vertex_struct_input_is_rejected_for_either_kind() {
        let err = import_error::<Graphics, NoPush>(&vertex_struct_input());
        assert!(err.contains("fragVertex"), "{err}");
        assert!(err.contains("SV_VertexID"), "{err}");
        assert!(err.contains("mltrs::ImmutableAddr<T>"), "{err}");

        let err = import_error::<GraphicsIndirect, DynamicPush>(&vertex_struct_input());
        assert!(err.contains("vertex input structs"), "{err}");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn no_push_rejects_a_push_constant_shader() {
        let err = import_error::<Graphics, NoPush>(&eight_byte_push());
        assert!(err.contains("expects no push constant block"), "{err}");
        assert!(
            err.contains("declares a push constant block of 8 bytes"),
            "{err}"
        );
    }

    #[test]
    fn push_block_accepts_its_exact_size() {
        import::<Graphics, PushBlock<EightBytePush>>(&eight_byte_push()).unwrap();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn push_block_rejects_a_shader_without_a_push_block() {
        let err = import_error::<Graphics, PushBlock<EightBytePush>>(&vertex_pulling());
        assert!(
            err.contains("expects a push constant block of 8 bytes"),
            "{err}"
        );
        assert!(err.contains("declares no push constant block"), "{err}");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn push_block_rejects_a_wrong_size() {
        let err = import_error::<Graphics, PushBlock<SixteenBytePush>>(&eight_byte_push());
        assert!(
            err.contains("expects a push constant block of 16 bytes"),
            "{err}"
        );
        assert!(
            err.contains("declares a push constant block of 8 bytes"),
            "{err}"
        );
    }

    /// release builds trust codegen and skip the interface checks
    #[cfg(not(debug_assertions))]
    #[test]
    fn release_builds_skip_the_interface_checks() {
        import::<Graphics, NoPush>(&draw_index_reading()).unwrap();
        import::<GraphicsIndirect, NoPush>(&vertex_pulling()).unwrap();
        import::<Graphics, NoPush>(&vertex_struct_input()).unwrap();
        import::<Graphics, PushBlock<SixteenBytePush>>(&eight_byte_push()).unwrap();

        let module = spv_module();
        RuntimeComputeShader::<PushBlock<SixteenBytePush>>::new(&compute_with_push(8), &module)
            .unwrap();
    }

    #[test]
    fn dynamic_push_accepts_either_push_interface() {
        import::<Graphics, DynamicPush>(&vertex_pulling()).unwrap();
        import::<Graphics, DynamicPush>(&eight_byte_push()).unwrap();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_second_push_constant_range_is_rejected_for_every_push_slot() {
        let mut reflection = eight_byte_push();
        reflection.pipeline_layout = with_push_range(reflection.pipeline_layout, 8);

        let err = import_error::<Graphics, DynamicPush>(&reflection);
        assert!(err.contains("declares 2 push constant ranges"), "{err}");
    }

    #[test]
    fn runtime_compute_shader_describes_the_reflected_entry_point() {
        let module = spv_module();
        let shader = RuntimeComputeShader::<NoPush>::new(COMPUTE_REFLECTION, &module).unwrap();
        let reflection: ComputeReflectionJson = serde_json::from_str(COMPUTE_REFLECTION).unwrap();
        let inner = shader.inner();

        assert_eq!(
            inner.reflection_json().workgroup_size,
            reflection.workgroup_size
        );
        assert_eq!(inner.source_file_name(), reflection.source_file_name);
        assert_eq!(
            inner.layout_bindings().len(),
            layout_bindings_from_pipeline_layout(&reflection.pipeline_layout).len()
        );
        let precompiled = inner.precompiled_compute_shader();
        assert_eq!(
            precompiled.entry_point_name.to_str().unwrap(),
            reflection.compute_entry_point.entry_point_name
        );
        assert_eq!(
            precompiled.spv_bytes,
            [0x0723_0203u32, 0x0001_0000, 0, 1, 0]
        );
    }

    #[test]
    fn runtime_compute_shader_rejects_misaligned_spirv() {
        let mut module = spv_module();
        module.push(0);
        let err = match RuntimeComputeShader::<NoPush>::new(COMPUTE_REFLECTION, &module) {
            Ok(_) => panic!("misaligned SPIR-V was accepted"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("compute SPIR-V"), "{err}");
    }

    /// graphics reflection lacks the compute entry point and workgroup size
    #[test]
    fn runtime_compute_shader_rejects_graphics_reflection() {
        assert!(RuntimeComputeShader::<NoPush>::new(REFLECTION, &spv_module()).is_err());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn runtime_compute_shader_checks_the_push_slot() {
        let err = compute_import_error::<NoPush>(&compute_with_push(8));
        assert!(err.contains("expects no push constant block"), "{err}");

        let err = compute_import_error::<PushBlock<EightBytePush>>(COMPUTE_REFLECTION);
        assert!(err.contains("declares no push constant block"), "{err}");

        let err = compute_import_error::<PushBlock<SixteenBytePush>>(&compute_with_push(8));
        assert!(
            err.contains("expects a push constant block of 16 bytes"),
            "{err}"
        );
    }

    #[test]
    fn runtime_compute_shader_accepts_a_matching_push_slot() {
        let module = spv_module();
        RuntimeComputeShader::<PushBlock<EightBytePush>>::new(&compute_with_push(8), &module)
            .unwrap();
        RuntimeComputeShader::<DynamicPush>::new(COMPUTE_REFLECTION, &module).unwrap();
        RuntimeComputeShader::<DynamicPush>::new(&compute_with_push(8), &module).unwrap();
    }
}
