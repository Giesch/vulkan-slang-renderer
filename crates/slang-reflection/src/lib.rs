use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;

use eros::{IntoUnion, ReshapeUnion, context};
use shader_slang as slang;

pub mod error;
pub mod json;
mod reflection;

pub use error::*;
use json::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OptimizationLevel {
    None,
    Default,
    #[default]
    High,
    Maximal,
}

impl OptimizationLevel {
    fn to_slang(self) -> slang::OptimizationLevel {
        match self {
            Self::None => slang::OptimizationLevel::None,
            Self::Default => slang::OptimizationLevel::Default,
            Self::High => slang::OptimizationLevel::High,
            Self::Maximal => slang::OptimizationLevel::Maximal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderStage {
    Vertex,
    Fragment,
    Compute,
}

impl ShaderStage {
    fn from_slang(stage: slang::Stage) -> Option<Self> {
        match stage {
            slang::Stage::Vertex => Some(Self::Vertex),
            slang::Stage::Fragment => Some(Self::Fragment),
            slang::Stage::Compute => Some(Self::Compute),

            _ => None,
        }
    }

    /// The stage part of compiled file names, e.g. `vert` in `sky.vert.spv`.
    pub fn file_extension(self) -> &'static str {
        match self {
            Self::Vertex => "vert",
            Self::Fragment => "frag",
            Self::Compute => "comp",
        }
    }
}

impl std::fmt::Display for ShaderStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Vertex => "vertex",
            Self::Fragment => "fragment",
            Self::Compute => "compute",
        })
    }
}

/// whether to use column-major or row-major matricies with slang
/// https://docs.shader-slang.org/en/latest/external/slang/docs/user-guide/a1-01-matrix-layout.html
const MATRIX_LAYOUT: MatrixLayout = MatrixLayout::RowMajor;

#[derive(Debug, PartialEq, Eq)]
enum MatrixLayout {
    ColumnMajor,
    #[allow(dead_code)]
    RowMajor,
}

/// Pins the Slang bindless preset to `None` and decorates every heap access
/// `NonUniform`; `docs/bindless.md` explains the preset and its heap binding
/// layout.
///
/// No shader imports this module. Slang matches the `export` here to an
/// `extern` hook in its core module by name alone, so the override applies
/// to every shader compiled with this module. Compilation must include it.
/// A shader built without it uses `VkMutable`, which reads textures from a
/// `VK_DESCRIPTOR_TYPE_MUTABLE_EXT` binding that this renderer does not create.
/// The compiler gives no diagnostic, so the mismatch appears only at run time.
///
/// The `NonUniform` decoration requires the
/// `shaderSampledImageArrayNonUniformIndexing` and
/// `shaderStorageImageArrayNonUniformIndexing` device features.
fn load_bindless_options_module(session: &slang::Session) -> Result<slang::Module, SlangError> {
    let slang_src = include_str!("bindless_options.slang");

    session
        .load_module_from_source_string("bindless_options", "bindless_options.slang", slang_src)
        .slang_load("bindless_options")
}

fn load_cpu_constants_module(session: &slang::Session) -> Result<slang::Module, SlangError> {
    let column_major = MATRIX_LAYOUT == MatrixLayout::ColumnMajor;
    let slang_src = format!(
        r#"
        #language slang 2026
        module cpu_constants;

        namespace mltrs {{
            export static const bool columnMajor = {column_major};
        }}
        "#,
    );

    session
        .load_module_from_source_string("cpu_constants", "cpu_constants.slang", &slang_src)
        .slang_load("cpu_constants")
}

pub struct ReflectedShader {
    pub vertex_shader: CompiledShader,
    pub fragment_shader: CompiledShader,
    pub reflection_json: ReflectionJson,
}

pub struct ReflectedComputeShader {
    pub compute_shader: CompiledShader,
    pub reflection_json: ComputeReflectionJson,
}

pub fn prepare_reflected_shader(
    source_file_name: &str,
    search_path: &str,
) -> eros::Result<ReflectedShader, PrepareShaderErrors> {
    prepare_reflected_shader_with_optimization(
        source_file_name,
        search_path,
        OptimizationLevel::High,
    )
}

#[context(
    "Compile and reflect shader {source_file_name} (search path {search_path}, optimization {optimization:?})"
)]
pub fn prepare_reflected_shader_with_optimization(
    source_file_name: &str,
    search_path: &str,
    optimization: OptimizationLevel,
) -> eros::Result<ReflectedShader, PrepareShaderErrors> {
    let global_session = slang::GlobalSession::new().unwrap();
    let search_path = CString::new(search_path).unwrap();

    let session_options = slang::CompilerOptions::default()
        .vulkan_use_entry_point_name(true)
        .language(slang::SourceLanguage::Slang)
        .optimization(optimization.to_slang())
        .emit_spirv_directly(true);
    let session_options = match MATRIX_LAYOUT {
        MatrixLayout::ColumnMajor => session_options.matrix_layout_column(true),
        MatrixLayout::RowMajor => session_options.matrix_layout_row(true),
    };

    let target_desc = slang::TargetDesc::default()
        .format(slang::CompileTarget::Spirv)
        .profile(global_session.find_profile("glsl_450+spirv_1_6"));

    let targets = [target_desc];
    let search_paths = [search_path.as_ptr()];
    let session_desc = slang::SessionDesc::default()
        .targets(&targets)
        .search_paths(&search_paths)
        .options(&session_options);

    let session = global_session.create_session(&session_desc).unwrap();

    let shader_module = session
        .load_module(source_file_name)
        .slang_load(source_file_name)
        .union()?;
    let cpu_constants_module = load_cpu_constants_module(&session).union()?;
    let bindless_options_module = load_bindless_options_module(&session).union()?;

    // the examples have 1 vert and 1 frag shader
    debug_assert!(shader_module.entry_points().len() == 2);

    let mut components = vec![shader_module.clone().into()];
    let mut vertex_shader: Option<CompiledShader> = None;
    let mut fragment_shader: Option<CompiledShader> = None;
    for entry_point in shader_module.entry_points() {
        let compiled_shader = compile_shader(
            &entry_point,
            &session,
            &shader_module,
            &cpu_constants_module,
            &bindless_options_module,
            source_file_name,
        )
        .widen()?;

        if compiled_shader.stage == ShaderStage::Vertex {
            vertex_shader = Some(compiled_shader)
        } else if compiled_shader.stage == ShaderStage::Fragment {
            fragment_shader = Some(compiled_shader)
        }

        components.push(entry_point.clone().into());
    }

    let Some(vertex_shader) = vertex_shader else {
        eros::bail!(MissingEntryPoint {
            stage: ShaderStage::Vertex,
            source_file_name: source_file_name.to_string(),
        });
    };
    let Some(fragment_shader) = fragment_shader else {
        eros::bail!(MissingEntryPoint {
            stage: ShaderStage::Fragment,
            source_file_name: source_file_name.to_string(),
        });
    };

    let linked_program = link_program(&session, &components).union()?;
    let program_layout = linked_program
        .layout(0)
        .slang(SlangOperation::Layout)
        .union()?;

    let reflection_json = reflection::reflection_json(source_file_name, program_layout).widen()?;

    let reflected_shader = ReflectedShader {
        vertex_shader,
        fragment_shader,
        reflection_json,
    };

    Ok(reflected_shader)
}

pub fn dev_compile_slang_shaders(
    source_file_name: &str,
    search_path: &Path,
) -> eros::Result<ReflectedShader, PrepareShaderErrors> {
    let search_path = utf8_search_path(search_path).union()?;

    prepare_reflected_shader(source_file_name, search_path)
}

pub fn prepare_reflected_compute_shader(
    source_file_name: &str,
    search_path: &str,
) -> eros::Result<ReflectedComputeShader, PrepareShaderErrors> {
    prepare_reflected_compute_shader_with_optimization(
        source_file_name,
        search_path,
        OptimizationLevel::High,
    )
}

#[context(
    "Compile and reflect compute shader {source_file_name} (search path {search_path}, optimization {optimization:?})"
)]
pub fn prepare_reflected_compute_shader_with_optimization(
    source_file_name: &str,
    search_path: &str,
    optimization: OptimizationLevel,
) -> eros::Result<ReflectedComputeShader, PrepareShaderErrors> {
    let global_session = slang::GlobalSession::new().unwrap();
    let search_path = CString::new(search_path).unwrap();

    let session_options = slang::CompilerOptions::default()
        .vulkan_use_entry_point_name(true)
        .language(slang::SourceLanguage::Slang)
        .optimization(optimization.to_slang())
        .emit_spirv_directly(true);
    let session_options = match MATRIX_LAYOUT {
        MatrixLayout::ColumnMajor => session_options.matrix_layout_column(true),
        MatrixLayout::RowMajor => session_options.matrix_layout_row(true),
    };

    let target_desc = slang::TargetDesc::default()
        .format(slang::CompileTarget::Spirv)
        .profile(global_session.find_profile("glsl_450+spirv_1_6"));

    let targets = [target_desc];
    let search_paths = [search_path.as_ptr()];
    let session_desc = slang::SessionDesc::default()
        .targets(&targets)
        .search_paths(&search_paths)
        .options(&session_options);

    let session = global_session.create_session(&session_desc).unwrap();

    let shader_module = session
        .load_module(source_file_name)
        .slang_load(source_file_name)
        .union()?;
    let cpu_constants_module = load_cpu_constants_module(&session).union()?;
    let bindless_options_module = load_bindless_options_module(&session).union()?;

    // compute shaders have exactly 1 entry point
    debug_assert!(shader_module.entry_points().len() == 1);

    let mut components = vec![shader_module.clone().into()];
    let mut compute_shader: Option<CompiledShader> = None;
    for entry_point in shader_module.entry_points() {
        let compiled_shader = compile_shader(
            &entry_point,
            &session,
            &shader_module,
            &cpu_constants_module,
            &bindless_options_module,
            source_file_name,
        )
        .widen()?;

        eros::ensure!(
            compiled_shader.stage == ShaderStage::Compute,
            UnexpectedEntryPointStage {
                expected: ShaderStage::Compute,
                found: format!("{:?}", compiled_shader.stage),
                source_file_name: source_file_name.to_string(),
            }
        );
        compute_shader = Some(compiled_shader);

        components.push(entry_point.clone().into());
    }

    let Some(compute_shader) = compute_shader else {
        eros::bail!(MissingEntryPoint {
            stage: ShaderStage::Compute,
            source_file_name: source_file_name.to_string(),
        });
    };

    let linked_program = link_program(&session, &components).union()?;
    let program_layout = linked_program
        .layout(0)
        .slang(SlangOperation::Layout)
        .union()?;

    let reflection_json =
        reflection::compute_reflection_json(source_file_name, program_layout).widen()?;

    Ok(ReflectedComputeShader {
        compute_shader,
        reflection_json,
    })
}

pub fn dev_compile_slang_compute_shaders(
    source_file_name: &str,
    search_path: &Path,
) -> eros::Result<ReflectedComputeShader, PrepareShaderErrors> {
    let search_path = utf8_search_path(search_path).union()?;

    prepare_reflected_compute_shader(source_file_name, search_path)
}

/// Validates that `search_path` is UTF-8 before opening a Slang session, since
/// the compiler entry points accept `&str`.
fn utf8_search_path(search_path: &Path) -> Result<&str, NonUtf8ShaderSearchPath> {
    search_path.to_str().ok_or_else(|| NonUtf8ShaderSearchPath {
        path: search_path.to_path_buf(),
    })
}

#[context("Reflect shared module types (search path {search_path})")]
pub fn reflect_shared_module_types(
    // slang load name to rust module name
    modules: &[(&str, &str)],
    search_path: &str,
) -> eros::Result<HashMap<String, String>, (SlangError,)> {
    let global_session = slang::GlobalSession::new().unwrap();
    let search_path = CString::new(search_path).unwrap();

    let session_options = slang::CompilerOptions::default()
        .language(slang::SourceLanguage::Slang)
        .no_code_gen(true);
    let session_options = match MATRIX_LAYOUT {
        MatrixLayout::ColumnMajor => session_options.matrix_layout_column(true),
        MatrixLayout::RowMajor => session_options.matrix_layout_row(true),
    };

    let target_desc = slang::TargetDesc::default()
        .format(slang::CompileTarget::Spirv)
        .profile(global_session.find_profile("glsl_450+spirv_1_6"));

    let targets = [target_desc];
    let search_paths = [search_path.as_ptr()];
    let session_desc = slang::SessionDesc::default()
        .targets(&targets)
        .search_paths(&search_paths)
        .options(&session_options);

    let session = global_session.create_session(&session_desc).unwrap();

    let _cpu_constants_module = load_cpu_constants_module(&session).union()?;

    let mut type_to_module: HashMap<String, String> = HashMap::new();

    for &(load_name, rust_module_name) in modules {
        let module = session
            .load_module(load_name)
            .slang_load(load_name)
            .union()?;
        let module_decl = module.module_reflection();

        collect_struct_and_enum_declarations(module_decl, rust_module_name, &mut type_to_module);
    }

    Ok(type_to_module)
}

/// records every struct/enum declared in `decl`'s subtree,
/// looking through namespace declarations (eg. `namespace mltrs { ... }`)
fn collect_struct_and_enum_declarations(
    decl: &slang::reflection::Decl,
    rust_module_name: &str,
    type_to_module: &mut HashMap<String, String>,
) {
    for child in decl.children() {
        match child.kind() {
            // enums hoist into a shared module file exactly like structs
            slang::DeclKind::Struct | slang::DeclKind::Enum => {
                if let Some(name) = child.name() {
                    type_to_module.insert(name.to_string(), rust_module_name.to_string());
                }
            }
            slang::DeclKind::Namespace => {
                collect_struct_and_enum_declarations(child, rust_module_name, type_to_module);
            }
            _ => {}
        }
    }
}

pub struct CompiledShader {
    pub entry_point_name: CString,
    pub stage: ShaderStage,
    pub shader_bytecode: Vec<u8>,
}

impl std::fmt::Debug for CompiledShader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledShader")
            .field("entry_point_name", &self.entry_point_name)
            .field("stage", &self.stage)
            .finish()
    }
}

/// Composes `components` into one program and links it.
fn link_program(
    session: &slang::Session,
    components: &[slang::ComponentType],
) -> Result<slang::ComponentType, SlangError> {
    let program = session
        .create_composite_component_type(components)
        .slang(SlangOperation::CreateCompositeComponentType)?;

    program.link().slang(SlangOperation::Link)
}

#[context("Compile entry point of {source_file_name}")]
fn compile_shader(
    entry_point: &slang::EntryPoint,
    session: &slang::Session,
    shader_module: &slang::Module,
    cpu_constants_module: &slang::Module,
    bindless_options_module: &slang::Module,
    source_file_name: &str,
) -> eros::Result<CompiledShader, CompileShaderErrors> {
    let linked_program = link_program(
        session,
        &[
            shader_module.clone().into(),
            entry_point.clone().into(),
            cpu_constants_module.clone().into(),
            bindless_options_module.clone().into(),
        ],
    )
    .union()?;

    let program_layout = linked_program
        .layout(0)
        .slang(SlangOperation::Layout)
        .union()?;

    let mut refl_entry_points = program_layout.entry_points();
    assert!(refl_entry_points.len() == 1);
    let reflection_entry_point = refl_entry_points.next().unwrap();

    let slang_stage = reflection_entry_point.stage();
    let entry_point_name = CString::new(reflection_entry_point.name().unwrap()).union()?;

    let Some(stage) = ShaderStage::from_slang(slang_stage) else {
        eros::bail!(UnsupportedShaderStage {
            stage: format!("{slang_stage:?}"),
            entry_point_name: entry_point_name.to_string_lossy().into_owned(),
            source_file_name: source_file_name.to_string(),
        });
    };

    let shader_bytecode: slang::Blob = linked_program
        .entry_point_code(0, 0)
        .slang(SlangOperation::EntryPointCode)
        .union()?;
    let shader_bytecode = shader_bytecode.as_slice().to_vec();

    Ok(CompiledShader {
        entry_point_name,
        stage,
        shader_bytecode,
    })
}

#[cfg(all(test, unix))]
mod dev_compile_search_path_tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    fn non_utf8_search_path() -> &'static Path {
        Path::new(OsStr::from_bytes(b"shaders/\xFFsource"))
    }

    /// Checks that the error formats as a UTF-8 diagnostic mentioning the path
    /// and narrows to `NonUtf8ShaderSearchPath` with the original bytes intact.
    fn assert_non_utf8_error(error: eros::ErrorUnion<PrepareShaderErrors>, expected_path: &Path) {
        let report = format!("{error:#?}");
        let displayed_path = expected_path.display().to_string();
        assert!(
            report.contains("UTF-8") && report.contains(&displayed_path),
            "{report}"
        );

        let typed = error
            .narrow::<NonUtf8ShaderSearchPath, _>()
            .expect("non-UTF-8 search path must return NonUtf8ShaderSearchPath");
        assert_eq!(typed.path, expected_path);
    }

    #[test]
    fn dev_compile_slang_shaders_rejects_non_utf8_search_path() {
        let search_path = non_utf8_search_path();
        let Err(error) = dev_compile_slang_shaders("missing.shader.slang", search_path) else {
            panic!("non-UTF-8 search path must fail before loading shaders");
        };

        assert_non_utf8_error(error, search_path);
    }

    #[test]
    fn dev_compile_slang_compute_shaders_rejects_non_utf8_search_path() {
        let search_path = non_utf8_search_path();
        let Err(error) = dev_compile_slang_compute_shaders("missing.shader.slang", search_path)
        else {
            panic!("non-UTF-8 search path must fail before loading compute shaders");
        };

        assert_non_utf8_error(error, search_path);
    }
}

#[cfg(test)]
mod bindless_preset_tests {
    use super::*;

    /// A storage-image handle. The shader imports nothing, so it also proves
    /// the preset override reaches a shader that never imports `mltrs`.
    const STORAGE_HANDLE_SHADER: &str = r#"
        #language slang 2026
        module preset_probe;

        struct Params {
            RWTexture2D<float>.Handle writeTex;
            float2 gridSize;
        }
        ParameterBlock<Params> params;

        [numthreads(16, 16, 1)]
        [shader("compute")]
        void computeMain(uint3 tid : SV_DispatchThreadID) {
            int2 p = int2(tid.xy);
            params.writeTex[p] = params.writeTex[p] + params.gridSize.x;
        }
    "#;

    const OP_NAME: u32 = 5;
    const OP_CAPABILITY: u32 = 17;
    const OP_DECORATE: u32 = 71;
    const DECORATION_BINDING: u32 = 33;
    const DECORATION_DESCRIPTOR_SET: u32 = 34;
    const DECORATION_NON_UNIFORM: u32 = 5300;
    const CAPABILITY_SHADER_NON_UNIFORM: u32 = 5301;
    const CAPABILITY_SAMPLED_IMAGE_ARRAY_NON_UNIFORM_INDEXING: u32 = 5307;
    const CAPABILITY_STORAGE_IMAGE_ARRAY_NON_UNIFORM_INDEXING: u32 = 5309;

    /// Splits a SPIR-V module into instructions. Each item is one instruction,
    /// starting with its opcode word.
    fn instructions(spv: &[u8]) -> Vec<Vec<u32>> {
        let words: Vec<u32> = spv
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();

        let mut out = Vec::new();
        let mut i = 5; // skip the 5-word module header
        while i < words.len() {
            let len = (words[i] >> 16) as usize;
            if len == 0 || i + len > words.len() {
                break;
            }
            out.push(words[i..i + len].to_vec());
            i += len;
        }
        out
    }

    /// Returns the `Binding` and `DescriptorSet` decorations on every
    /// `__slang_resource_heap*` variable, as (binding, set) pairs.
    fn heap_decorations(spv: &[u8]) -> Vec<(u32, u32)> {
        let mut heap_ids = std::collections::HashSet::new();
        let mut bindings = std::collections::HashMap::new();
        let mut sets = std::collections::HashMap::new();

        for inst in instructions(spv) {
            match inst[0] & 0xFFFF {
                OP_NAME if inst.len() >= 3 => {
                    let name: Vec<u8> = inst[2..]
                        .iter()
                        .flat_map(|w| w.to_le_bytes())
                        .take_while(|b| *b != 0)
                        .collect();
                    if String::from_utf8_lossy(&name).starts_with("__slang_resource_heap") {
                        heap_ids.insert(inst[1]);
                    }
                }
                OP_DECORATE if inst.len() >= 4 => match inst[2] {
                    DECORATION_BINDING => {
                        bindings.insert(inst[1], inst[3]);
                    }
                    DECORATION_DESCRIPTOR_SET => {
                        sets.insert(inst[1], inst[3]);
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        let mut out: Vec<(u32, u32)> = heap_ids
            .iter()
            .filter_map(|id| Some((*bindings.get(id)?, *sets.get(id)?)))
            .collect();
        out.sort_unstable();
        out
    }

    /// Returns the ids carrying a `NonUniform` decoration.
    fn non_uniform_ids(spv: &[u8]) -> std::collections::HashSet<u32> {
        instructions(spv)
            .into_iter()
            .filter(|inst| inst[0] & 0xFFFF == OP_DECORATE && inst.len() >= 3)
            .filter(|inst| inst[2] == DECORATION_NON_UNIFORM)
            .map(|inst| inst[1])
            .collect()
    }

    fn capabilities(spv: &[u8]) -> std::collections::HashSet<u32> {
        instructions(spv)
            .into_iter()
            .filter(|inst| inst[0] & 0xFFFF == OP_CAPABILITY && inst.len() >= 2)
            .map(|inst| inst[1])
            .collect()
    }

    fn compile_probe(module_name: &str, source: &str) -> Vec<u8> {
        let global_session = slang::GlobalSession::new().unwrap();
        let session_options = slang::CompilerOptions::default()
            .vulkan_use_entry_point_name(true)
            .language(slang::SourceLanguage::Slang)
            .optimization(OptimizationLevel::High.to_slang())
            .emit_spirv_directly(true);
        let session_options = match MATRIX_LAYOUT {
            MatrixLayout::ColumnMajor => session_options.matrix_layout_column(true),
            MatrixLayout::RowMajor => session_options.matrix_layout_row(true),
        };
        let target_desc = slang::TargetDesc::default()
            .format(slang::CompileTarget::Spirv)
            .profile(global_session.find_profile("glsl_450+spirv_1_6"));
        let targets = [target_desc];
        let session_desc = slang::SessionDesc::default()
            .targets(&targets)
            .options(&session_options);
        let session = global_session.create_session(&session_desc).unwrap();

        let shader_module = session
            .load_module_from_source_string(module_name, &format!("{module_name}.slang"), source)
            .unwrap();
        let cpu_constants_module = load_cpu_constants_module(&session).unwrap();
        let bindless_options_module = load_bindless_options_module(&session).unwrap();

        let entry_point = shader_module.entry_points().next().unwrap();
        compile_shader(
            &entry_point,
            &session,
            &shader_module,
            &cpu_constants_module,
            &bindless_options_module,
            module_name,
        )
        .unwrap()
        .shader_bytecode
    }

    /// A sampled handle selected per invocation. The select is the case the
    /// decoration exists for, and it is also the case a constant-folding pass
    /// could remove, so the probe pins both.
    const DIVERGENT_SAMPLED_SHADER: &str = r#"
        #language slang 2026
        module divergent_probe;

        struct Params {
            Sampler2D.Handle a;
            Sampler2D.Handle b;
        }
        ParameterBlock<Params> params;

        [shader("fragment")]
        float4 fragMain(float4 pos : SV_Position) : SV_Target {
            Sampler2D tex = (pos.x > 100.0) ? params.a : params.b;
            return tex.Sample(float2(0.5));
        }
    "#;

    /// The bindless preset is `None`, so a storage image gets its own binding.
    #[test]
    fn storage_image_handles_land_on_their_own_heap_binding() {
        let spv = compile_probe("preset_probe", STORAGE_HANDLE_SHADER);
        assert_eq!(
            heap_decorations(&spv),
            vec![(3, 1)],
            "the storage-image heap array must be at binding 3 of set 1. \
             Binding 2 means the compile lost the `None` preset and used \
             `VkMutable`. `VkMutable` puts every non-sampler type on one binding"
        );
    }

    /// The override wraps the handle in `nonuniform()`, so a handle that
    /// varies within a draw is legal.
    #[test]
    fn sampled_handle_access_is_decorated_non_uniform() {
        let spv = compile_probe("divergent_probe", DIVERGENT_SAMPLED_SHADER);
        assert!(
            !non_uniform_ids(&spv).is_empty(),
            "the divergent handle access must carry a `NonUniform` decoration. \
             An empty set means the compile lost `nonuniform()` from the \
             `getDescriptorFromHandle` override, or slang stopped propagating \
             the decoration through the `[ForceInline]` default. Either way \
             every heap access reverts to the unenforced uniformity rule, and \
             a divergent handle renders the wrong texture on wave-scalarizing \
             hardware"
        );
        let capabilities = capabilities(&spv);
        assert!(
            capabilities.contains(&CAPABILITY_SHADER_NON_UNIFORM)
                && capabilities.contains(&CAPABILITY_SAMPLED_IMAGE_ARRAY_NON_UNIFORM_INDEXING),
            "a decorated sampled-image access needs the `ShaderNonUniform` and \
             `SampledImageArrayNonUniformIndexing` capabilities. The renderer \
             enables the matching device features; a missing capability here \
             means the two lists have drifted apart"
        );
    }

    /// Storage handles take the same path and need the storage capability.
    #[test]
    fn storage_handle_access_is_decorated_non_uniform() {
        let spv = compile_probe("preset_probe", STORAGE_HANDLE_SHADER);
        assert!(
            !non_uniform_ids(&spv).is_empty(),
            "the storage-image handle access must carry a `NonUniform` \
             decoration; see `sampled_handle_access_is_decorated_non_uniform`"
        );
        assert!(
            capabilities(&spv).contains(&CAPABILITY_STORAGE_IMAGE_ARRAY_NON_UNIFORM_INDEXING),
            "a decorated storage-image access needs the \
             `StorageImageArrayNonUniformIndexing` capability, which the \
             renderer enables as `shaderStorageImageArrayNonUniformIndexing`"
        );
    }
}

#[cfg(test)]
mod error_tests {
    use super::*;

    /// A module slang cannot find surfaces as a typed `SlangError` naming the
    /// module, with the calling function's context attached.
    #[test]
    fn a_missing_module_is_a_typed_slang_error() {
        let search_path = std::env::temp_dir();
        let Err(error) = prepare_reflected_shader(
            "mltrs_no_such_module.shader.slang",
            search_path.to_str().unwrap(),
        ) else {
            panic!("a missing module must fail to load");
        };

        let report = format!("{error:#?}");
        assert!(
            report.contains("Compile and reflect shader mltrs_no_such_module.shader.slang"),
            "{report}"
        );

        let error = error
            .narrow::<SlangError, _>()
            .expect("a missing module must be a SlangError");
        assert_eq!(
            error.operation,
            SlangOperation::LoadModule {
                module_name: "mltrs_no_such_module.shader.slang".to_string()
            }
        );
        assert!(!error.diagnostics.is_empty());
    }

    /// `slang_load` keeps the module name and slang's compiler diagnostics when
    /// compilation fails.
    #[test]
    fn slang_load_keeps_the_module_name_and_source_diagnostics() {
        let global_session = slang::GlobalSession::new().unwrap();
        let session = global_session
            .create_session(&slang::SessionDesc::default())
            .unwrap();

        let slang_src = "static const int broken = undeclared_name;";
        let Err(error) = session
            .load_module_from_source_string("broken_module", "broken_file.slang", slang_src)
            .slang_load("broken_module")
        else {
            panic!("a module using an undeclared name must fail to load");
        };

        assert_eq!(
            error.operation,
            SlangOperation::LoadModule {
                module_name: "broken_module".to_string()
            }
        );
        assert!(error.diagnostics.contains("broken_file.slang"), "{error}");
        assert!(error.diagnostics.contains("undeclared_name"), "{error}");
    }
}
