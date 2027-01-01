use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use askama::Template;
use eros::{Context, IntoUnion, ReshapeUnion, context};
use heck::{ToSnakeCase, ToUpperCamelCase};

use mltrs_slang_reflection::json::*;
use mltrs_slang_reflection::{ReflectedComputeShader, ReflectedShader};
use mltrs_slang_reflection::{
    prepare_reflected_compute_shader_with_optimization, prepare_reflected_shader_with_optimization,
};

use crate::error::{IoResultExt, PathIoError, ShaderReflectionFailed};
use crate::util::relative_path;
pub use mltrs_slang_reflection::OptimizationLevel;

/// A generated render-graph split type (`<Params>Input` / `Bindings` / `Data`)
/// would shadow another type in the same module.
#[derive(Debug, thiserror::Error)]
#[error(
    "render-graph split of '{params_type}': generated type '{generated_name}' collides with another type"
)]
pub struct GraphSplitNameCollision {
    pub params_type: String,
    pub generated_name: String,
}

/// A params or push struct field holds resource fields through a nested struct
/// or array, which the render-graph split cannot bind.
#[derive(Debug, thiserror::Error)]
#[error(
    "render-graph split of '{params_type}': field '{field_name}' nests resource fields through \
     '{field_type}'; flatten them into the parameter block"
)]
pub struct NestedGraphResource {
    pub params_type: String,
    pub field_name: String,
    pub field_type: String,
}

/// Whether a generated type definition is a struct or an enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefinitionKind {
    Struct,
    Enum,
}

impl fmt::Display for DefinitionKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Struct => "a struct",
            Self::Enum => "an enum",
        })
    }
}

/// One generated type name has two definitions that a single module can see:
/// in two modules, or as both a struct and an enum.
#[derive(Debug, thiserror::Error)]
#[error(
    "generated type name '{type_name}' is defined as {first_kind} in module '{first_module}' \
    and as {second_kind} in module '{second_module}'"
)]
pub struct GeneratedTypeNameCollision {
    pub type_name: String,
    pub first_kind: DefinitionKind,
    pub first_module: String,
    pub second_kind: DefinitionKind,
    pub second_module: String,
}

/// A generated module references a type that no visible module defines.
#[derive(Debug, thiserror::Error)]
#[error(
    "module '{module_name}' references generated type '{type_name}', which is \
    not defined locally or in any shared module"
)]
pub struct UndefinedGeneratedType {
    pub module_name: String,
    pub type_name: String,
}

/// Failures generating the render-graph split of a params or push struct.
pub type GraphSplitErrors = (GraphSplitNameCollision, NestedGraphResource, askama::Error);

/// Failures resolving the shared-module imports of one shader's module.
type ShaderImportErrors = (GeneratedTypeNameCollision, UndefinedGeneratedType);

/// Failures rendering one shader's module: [`ShaderImportErrors`] and
/// [`GraphSplitErrors`].
type RenderShaderErrors = (
    GeneratedTypeNameCollision,
    UndefinedGeneratedType,
    GraphSplitNameCollision,
    NestedGraphResource,
    askama::Error,
);

/// Failures of [`write_precompiled_shaders`]: compiling and reflecting a
/// shader or the shared modules ([`ShaderReflectionFailed`], which wraps the
/// slang-reflection error), writing reflection JSON, filesystem access,
/// resolving imports between generated modules, and [`GraphSplitErrors`].
pub type WriteShadersErrors = (
    ShaderReflectionFailed,
    serde_json::Error,
    PathIoError,
    GeneratedTypeNameCollision,
    UndefinedGeneratedType,
    GraphSplitNameCollision,
    NestedGraphResource,
    askama::Error,
);

mod generated_type;

use generated_type::{GeneratedType, GlamType, TypeId};

#[derive(Debug, Clone)]
pub struct Config {
    /// whether to write rust code (or only shader spirv & json)
    pub generate_rust_source: bool,
    /// the directory to write the 'generated' module into
    pub rust_source_dir: PathBuf,
    /// the directory to read slang files from
    pub shaders_source_dir: PathBuf,
    /// the directory to write shader spriv & json to
    pub compiled_shaders_dir: PathBuf,
    /// the path prefix used by generated imports to resolve the engine crate:
    /// `"crate"` when the generated code lives in the engine itself (or in a
    /// stub crate like the check_crate fixture), `"mltrs"` for consumers
    pub import_root: String,
    /// the slang optimization level to compile shader bytecode at
    pub optimization: OptimizationLevel,
}

/// The canonical engine slang module, embedded so `cargo install mltrs-cli`
/// is self-contained. `shaders init` writes it into a consumer's source dir.
pub const VENDORED_MODULES: &[(&str, &str)] =
    &[("mltrs.slang", include_str!("../vendor/mltrs.slang"))];

const SHADER_FILE_SUFFIX: &str = ".shader.slang";
const COMPUTE_SHADER_FILE_SUFFIX: &str = ".compute.slang";

/// Collect the names of the `.slang` files in `dir` whose name ends with `suffix`.
///
/// The result is sorted: `read_dir` yields entries in filesystem order, which
/// differs between machines and between two states of the same directory, and
/// this order reaches the generated `shader_atlas.rs` (module list, `ShaderAtlas`
/// fields, `init()` body). Sorting keeps generated output a pure function of the
/// source tree so a snapshot diff always means a real change.
fn collect_slang_file_names(dir: &Path, suffix: &str) -> Result<Vec<String>, PathIoError> {
    let mut file_names: Vec<String> = std::fs::read_dir(dir)
        .at_path("read shader source directory", dir)?
        .filter_map(|entry_res| entry_res.ok())
        .map(|dir_entry| dir_entry.path())
        .filter_map(|path| {
            path.file_name()
                .and_then(|os_str| os_str.to_str())
                .map(|s| s.to_string())
        })
        .filter(|file_name| file_name.ends_with(suffix))
        .collect();
    file_names.sort();
    Ok(file_names)
}

#[context(
    "Compile shaders in {} into {}",
    config.shaders_source_dir.display(),
    config.compiled_shaders_dir.display()
)]
pub fn write_precompiled_shaders(config: &Config) -> eros::Result<(), WriteShadersErrors> {
    let slang_file_names =
        collect_slang_file_names(&config.shaders_source_dir, SHADER_FILE_SUFFIX).union()?;
    let compute_slang_file_names =
        collect_slang_file_names(&config.shaders_source_dir, COMPUTE_SHADER_FILE_SUFFIX).union()?;

    let type_to_module = reflect_slang_module_types(&config.shaders_source_dir).widen()?;

    let search_path = config.shaders_source_dir.to_str().unwrap();

    let mut graphics_data: Vec<GraphicsShaderData> = vec![];
    let mut compute_data: Vec<ComputeShaderData> = vec![];
    let mut compiled_files: Vec<(String, Vec<u8>)> = vec![];

    for slang_file_name in &slang_file_names {
        let ReflectedShader {
            vertex_shader,
            fragment_shader,
            reflection_json,
        } = prepare_reflected_shader_with_optimization(
            slang_file_name,
            search_path,
            config.optimization,
        )
        .classify(ShaderReflectionFailed::of(slang_file_name))?;

        let source_file_name = &reflection_json.source_file_name;

        let reflection_json_str = serde_json::to_string_pretty(&reflection_json).union()?;
        compiled_files.push((
            source_file_name.replace(SHADER_FILE_SUFFIX, ".json"),
            reflection_json_str.into_bytes(),
        ));
        compiled_files.push((
            source_file_name.replace(SHADER_FILE_SUFFIX, ".vert.spv"),
            vertex_shader.shader_bytecode.to_vec(),
        ));
        compiled_files.push((
            source_file_name.replace(SHADER_FILE_SUFFIX, ".frag.spv"),
            fragment_shader.shader_bytecode.to_vec(),
        ));

        if config.generate_rust_source {
            graphics_data.push(collect_graphics_shader_data(
                &reflection_json,
                &type_to_module,
            ));
        }
    }

    for slang_file_name in &compute_slang_file_names {
        let ReflectedComputeShader {
            compute_shader,
            reflection_json,
        } = prepare_reflected_compute_shader_with_optimization(
            slang_file_name,
            search_path,
            config.optimization,
        )
        .classify(ShaderReflectionFailed::of(slang_file_name))?;

        let source_file_name = &reflection_json.source_file_name;

        let reflection_json_str = serde_json::to_string_pretty(&reflection_json).union()?;
        compiled_files.push((
            source_file_name.replace(COMPUTE_SHADER_FILE_SUFFIX, ".comp.json"),
            reflection_json_str.into_bytes(),
        ));
        compiled_files.push((
            source_file_name.replace(COMPUTE_SHADER_FILE_SUFFIX, ".comp.spv"),
            compute_shader.shader_bytecode.to_vec(),
        ));

        if config.generate_rust_source {
            compute_data.push(collect_compute_shader_data(
                &reflection_json,
                &type_to_module,
            ));
        }
    }

    let compiled_dir = &config.compiled_shaders_dir;
    if compiled_dir.exists() {
        std::fs::remove_dir_all(compiled_dir)
            .at_path("clear compiled shader directory", compiled_dir)
            .union()?;
    }
    std::fs::create_dir_all(compiled_dir)
        .at_path("create compiled shader directory", compiled_dir)
        .union()?;
    for (file_name, bytes) in compiled_files {
        let path = compiled_dir.join(file_name);
        std::fs::write(&path, bytes)
            .at_path("write compiled shader file", &path)
            .union()?;
    }

    if config.generate_rust_source {
        let mut generated_source_files = vec![];

        let all_shader_defs: Vec<(String, GeneratedTypeDefs)> = graphics_data
            .iter()
            .map(|data| (data.shader_name.clone(), data.defs.clone()))
            .chain(
                compute_data
                    .iter()
                    .map(|data| (data.shader_name.clone(), data.defs.clone())),
            )
            .collect();

        let shared_modules = collect_shared_modules(&all_shader_defs);
        let shared_index = TypeOwnerIndex::shared(&shared_modules).union()?;

        let shader_contexts: Vec<_> = graphics_data
            .iter()
            .map(|data| {
                (
                    &data.defs,
                    &data.params_type_names,
                    data.source_file_name.as_str(),
                )
            })
            .chain(compute_data.iter().map(|data| {
                (
                    &data.defs,
                    &data.params_type_names,
                    data.source_file_name.as_str(),
                )
            }))
            .collect();

        for (module_name, module) in &shared_modules {
            let cross_imports = cross_module_imports(module_name, module, &shared_index)
                .union()
                .with_context(|| format!("{module_name}.slang"))?;
            let mut visible_names = graph_type_names(module);
            visible_names.extend(
                cross_imports
                    .iter()
                    .flat_map(|import| import.type_names.iter().cloned()),
            );
            let mut splits = vec![];
            for def in &module.struct_defs {
                let context = shader_contexts.iter().find(|(defs, params, _)| {
                    params.contains(&def.type_name)
                        && defs.struct_defs.iter().any(|candidate| {
                            candidate.type_name == def.type_name
                                && candidate.source_module.as_ref() == Some(module_name)
                        })
                });
                if let Some((defs, _, source)) = context {
                    let split = graph_split_defs(
                        std::slice::from_ref(def),
                        &BTreeSet::from([def.type_name.clone()]),
                        &resource_bearing_types(&defs.struct_defs),
                        &mut visible_names,
                    )
                    .with_context(|| format!("{module_name}.slang (used by {source})"))
                    .widen()?;
                    splits.extend(split);
                }
            }

            let template = SharedModuleTemplate {
                import_root: config.import_root.clone(),
                module_doc_lines: vec![format!(
                    "shared types from slang module: {module_name}.slang"
                )],
                cross_module_imports: cross_imports,
                enum_defs: module.enum_defs.clone(),
                struct_defs: module.struct_defs.clone(),
                graph_split_defs: splits,
            };

            let file_name = format!("{module_name}.rs");
            generated_source_files.push(GeneratedFile {
                relative_path: relative_path(["generated", "shader_atlas", &file_name]),
                content: template.render().unwrap(),
            });
        }

        for data in &graphics_data {
            let file =
                render_graphics_shader_file(data, &shared_index, &config.import_root).widen()?;
            generated_source_files.push(file);
        }

        for data in &compute_data {
            let file =
                render_compute_shader_file(data, &shared_index, &config.import_root).widen()?;
            generated_source_files.push(file);
        }

        let shared_module_names: Vec<String> = shared_modules.keys().cloned().collect();
        add_top_level_rust_modules(
            &slang_file_names,
            &compute_slang_file_names,
            &shared_module_names,
            &config.import_root,
            &mut generated_source_files,
        );

        let shader_atlas_dir = config
            .rust_source_dir
            .join(relative_path(["generated", "shader_atlas"]));
        if shader_atlas_dir.exists() {
            std::fs::remove_dir_all(&shader_atlas_dir)
                .at_path("clear generated Rust directory", &shader_atlas_dir)
                .union()?;
        }

        for source_file in &generated_source_files {
            write_generated_file(config, source_file).union()?;
        }
    }

    Ok(())
}

fn add_top_level_rust_modules(
    slang_file_names: &[String],
    compute_slang_file_names: &[String],
    shared_module_names: &[String],
    import_root: &str,
    generated_source_files: &mut Vec<GeneratedFile>,
) {
    let module_names: Vec<String> = slang_file_names
        .iter()
        .map(|file_name| file_name.replace(SHADER_FILE_SUFFIX, ""))
        .collect();
    let entries: Vec<ShaderAtlasField> = module_names
        .iter()
        .map(|module_name| ShaderAtlasField {
            field_name: module_name.clone(),
            type_prefix: format!("{module_name}::"),
        })
        .collect();

    let compute_module_names: Vec<String> = compute_slang_file_names
        .iter()
        .map(|file_name| compute_module_name(&file_name.replace(COMPUTE_SHADER_FILE_SUFFIX, "")))
        .collect();
    let compute_entries: Vec<ShaderAtlasField> = compute_module_names
        .iter()
        .map(|module_name| ShaderAtlasField {
            field_name: module_name.clone(),
            type_prefix: format!("{module_name}::"),
        })
        .collect();

    let engine_root = match import_root {
        "crate" | "self" | "super" => import_root.to_string(),
        // we need the leading :: because the local 'mltrs' module
        // from mtlrs.slang shadows the crate name
        external_crate => format!("::{external_crate}"),
    };

    let mut all_module_names: Vec<String> = shared_module_names
        .iter()
        .chain(&module_names)
        .chain(&compute_module_names)
        .cloned()
        .collect();
    all_module_names.sort();

    let shader_atlas_module = ShaderAtlasModule {
        engine_root,
        module_names: all_module_names,
        entries,
        compute_entries,
    };

    let shader_atlas_file = GeneratedFile {
        relative_path: relative_path(["generated", "shader_atlas.rs"]),
        content: shader_atlas_module.render().unwrap(),
    };
    generated_source_files.push(shader_atlas_file);

    let top_generated_module = GeneratedFile {
        relative_path: relative_path(["generated.rs"]),
        content: "#[allow(dead_code)]\npub mod shader_atlas;\n".to_string(),
    };
    generated_source_files.push(top_generated_module);
}

/// Intermediate data collected from a graphics shader before rendering
struct GraphicsShaderData {
    shader_name: String,
    defs: GeneratedTypeDefs,
    /// the `Resources<'a>` fields, in descriptor set layout order
    required_resources: Vec<RequiredResource>,
    shader_impl: GeneratedShaderImpl,
    source_file_name: String,
    /// uniform-block element types plus the push block: the types that get a
    /// render-graph split
    params_type_names: Vec<String>,
}

/// Collect struct definitions and template data from a graphics shader (without rendering)
fn collect_graphics_shader_data(
    reflection_json: &ReflectionJson,
    type_to_module: &HashMap<String, String>,
) -> GraphicsShaderData {
    let mut defs = GeneratedTypeDefs::default();
    let mut required_resources = vec![];

    // reflection rejects varying struct inputs on the vertex entry point, so
    // the only vertex-stage fact needed by codegen is whether it reads SV_DrawIndex
    let draw_kind = if reflection_json.vertex_entry_point.declares_draw_index() {
        GraphicsDrawKind::GraphicsIndirect
    } else {
        GraphicsDrawKind::Graphics
    };

    let mut push_constant_type_name = None;
    for global_parameter in &reflection_json.global_parameters {
        match global_parameter {
            GlobalParameter::ParameterBlock(parameter_block) => {
                collect_parameter_block(parameter_block, &mut defs, &mut required_resources);
            }

            GlobalParameter::PushConstant(push_constant) => {
                let type_name = collect_push_constant_block(
                    push_constant,
                    &mut defs,
                    &reflection_json.source_file_name,
                );
                push_constant_type_name = Some(TypeId::new(type_name));
            }
        }
    }

    defs.struct_defs.reverse();

    let shader_name = reflection_json
        .source_file_name
        .replace(SHADER_FILE_SUFFIX, "");

    // NOTE these must be in descriptor set layout order in the reflection json
    let mut resources_texture_fields: Vec<String> = vec![];
    let mut resources_uniform_buffer_fields: Vec<String> = vec![];
    let mut resources_storage_texture_fields: Vec<String> = vec![];
    let mut params_type_names: Vec<String> = vec![];
    for res in &required_resources {
        match &res.resource_type {
            RequiredResourceType::Texture => {
                resources_texture_fields.push(res.field_name.clone());
            }
            RequiredResourceType::UniformBuffer(element_type) => {
                resources_uniform_buffer_fields.push(res.field_name.clone());
                params_type_names.push(element_type.as_str().to_owned());
            }
            RequiredResourceType::StorageTexture2D => {
                resources_storage_texture_fields.push(res.field_name.clone());
            }
        }
    }
    params_type_names.extend(
        push_constant_type_name
            .as_ref()
            .map(|type_id| type_id.as_str().to_owned()),
    );

    let shader_impl = GeneratedShaderImpl {
        shader_name: shader_name.clone(),
        shader_type_name: "Shader".to_string(),
        draw_kind,
        push_constant_type_name,
        resources_texture_fields,
        resources_uniform_buffer_fields,
        resources_storage_texture_fields,
    };

    // Tag struct defs with source module info
    tag_source_modules(&mut defs, type_to_module, &shader_name);

    GraphicsShaderData {
        shader_name,
        defs,
        required_resources,
        shader_impl,
        source_file_name: reflection_json.source_file_name.clone(),
        params_type_names,
    }
}

/// Render a graphics shader file, filtering out shared types and adding imports
#[context("Render Rust bindings for {}", data.source_file_name)]
fn render_graphics_shader_file(
    data: &GraphicsShaderData,
    shared_index: &TypeOwnerIndex,
    import_root: &str,
) -> eros::Result<GeneratedFile, RenderShaderErrors> {
    let shared_module_imports = shared_imports_for_shader(
        &data.shader_name,
        &data.defs,
        &data.required_resources,
        data.shader_impl.push_constant_type_name.as_ref(),
        shared_index,
    )
    .widen()?;

    // Filter out shared types — they're in their own module files
    let local = local_type_defs(&data.defs);

    let module_doc_lines = vec![format!(
        "generated from slang shader: {}",
        data.source_file_name
    )];

    let graph_split_defs = graph_split_defs(
        &local.struct_defs,
        &data.params_type_names.iter().cloned().collect(),
        &resource_bearing_types(&data.defs.struct_defs),
        &mut graph_type_names(&data.defs),
    )
    .widen()?;

    let content = ShaderAtlasEntryModule {
        import_root: import_root.to_string(),
        module_doc_lines,
        shared_module_imports,
        enum_defs: local.enum_defs,
        struct_defs: local.struct_defs,
        resources: data.required_resources.clone(),
        graph_split_defs,
        shader_impl: data.shader_impl.clone(),
        push_constant_budget: MAX_PUSH_CONSTANT_BYTES,
    }
    .render()
    .unwrap();

    let file_name = data.source_file_name.replace(SHADER_FILE_SUFFIX, ".rs");

    Ok(GeneratedFile {
        relative_path: relative_path(["generated", "shader_atlas", &file_name]),
        content,
    })
}

#[derive(Template)]
#[template(path = "shader_atlas.rs.askama", escape = "none")]
struct ShaderAtlasModule {
    /// `import_root`, made absolute so a shared slang module cannot shadow it
    engine_root: String,
    /// every submodule, sorted — rustfmt sorts a `mod` list alphabetically
    module_names: Vec<String>,
    entries: Vec<ShaderAtlasField>,
    compute_entries: Vec<ShaderAtlasField>,
}

/// One `ShaderAtlas` field: its name and the module path where its `Shader` lives.
struct ShaderAtlasField {
    field_name: String,
    type_prefix: String,
}

impl ShaderAtlasField {
    /// The whole line, indented. rustfmt breaks a struct-literal field after the
    /// colon when the value does not fit, and the field name comes from the
    /// shader file name, so the width is only known here.
    fn init_line(&self) -> String {
        let Self {
            field_name,
            type_prefix,
        } = self;

        let one_line = format!("            {field_name}: {type_prefix}Shader::init(),");
        if one_line.len() <= RUSTFMT_MAX_WIDTH {
            one_line
        } else {
            format!("            {field_name}:\n                {type_prefix}Shader::init(),")
        }
    }
}

/// rustfmt's default `max_width`; the repo's rustfmt.toml sets only the edition
const RUSTFMT_MAX_WIDTH: usize = 100;

#[derive(Template)]
#[template(path = "shader_atlas_entry.rs.askama", escape = "none")]
struct ShaderAtlasEntryModule {
    import_root: String,
    module_doc_lines: Vec<String>,
    shared_module_imports: Vec<SharedModuleImport>,
    enum_defs: Vec<GeneratedEnumDefinition>,
    struct_defs: Vec<GeneratedStructDefinition>,
    resources: Vec<RequiredResource>,
    graph_split_defs: Vec<GraphSplitDef>,
    shader_impl: GeneratedShaderImpl,
    push_constant_budget: usize,
}

#[derive(Template)]
#[template(path = "shader_compute_entry.rs.askama", escape = "none")]
struct ShaderComputeEntryModule {
    import_root: String,
    module_doc_lines: Vec<String>,
    shared_module_imports: Vec<SharedModuleImport>,
    enum_defs: Vec<GeneratedEnumDefinition>,
    struct_defs: Vec<GeneratedStructDefinition>,
    resources: Vec<RequiredResource>,
    graph_split_defs: Vec<GraphSplitDef>,
    shader_impl: GeneratedComputeShaderImpl,
    push_constant_budget: usize,
}

/// The types emitted into a shader's own file — everything not hoisted into a
/// shared slang module's file.
fn local_type_defs(defs: &GeneratedTypeDefs) -> GeneratedTypeDefs {
    GeneratedTypeDefs {
        struct_defs: defs
            .struct_defs
            .iter()
            .filter(|d| d.source_module.is_none())
            .cloned()
            .collect(),
        enum_defs: defs
            .enum_defs
            .iter()
            .filter(|d| d.source_module.is_none())
            .cloned()
            .collect(),
    }
}

#[derive(Clone)]
struct GeneratedComputeShaderImpl {
    shader_name: String,
    shader_type_name: String,
    workgroup_size: [u32; 3],
    push_constant_type_name: Option<TypeId>,
    resources_texture_fields: Vec<String>,
    resources_uniform_buffer_fields: Vec<String>,
    resources_storage_texture_fields: Vec<String>,
}

impl GeneratedComputeShaderImpl {
    /// The `PushSlot` of the generated `RuntimeComputeShader` and its config.
    fn push_slot(&self) -> String {
        push_slot_type(self.push_constant_type_name.as_ref().map(TypeId::as_str))
    }

    /// The text of the type returned by `pipeline_config()`.
    /// Always includes an explicit PushBlock/NoPush slot,
    /// eg. `ComputePipelineConfig<'a, NoPush>`
    fn config_return_type(&self) -> String {
        format!("ComputePipelineConfig<'a, {}>", self.push_slot())
    }
}

/// The renderer `PushSlot` for a shader's push block: `PushBlock<Block>`, or
/// `NoPush` for a shader without one.
fn push_slot_type(push_constant_type_name: Option<&str>) -> String {
    match push_constant_type_name {
        Some(block) => format!("PushBlock<{block}>"),
        None => "NoPush".to_string(),
    }
}

/// Which draw calls a graphics pipeline accepts, decided by whether its vertex
/// entry point reads `SV_DrawIndex`.
#[derive(Clone, Copy)]
enum GraphicsDrawKind {
    /// direct vertex-count and indexed draws
    Graphics,
    /// indexed-indirect draws
    GraphicsIndirect,
}

#[derive(Clone)]
struct GeneratedShaderImpl {
    shader_name: String,
    shader_type_name: String,
    draw_kind: GraphicsDrawKind,
    push_constant_type_name: Option<TypeId>,
    resources_texture_fields: Vec<String>,
    resources_uniform_buffer_fields: Vec<String>,
    resources_storage_texture_fields: Vec<String>,
}

impl GeneratedShaderImpl {
    /// The draw-call kind of the generated `RuntimeShader` and its config.
    fn draw_marker(&self) -> &str {
        match self.draw_kind {
            GraphicsDrawKind::Graphics => "Graphics",
            GraphicsDrawKind::GraphicsIndirect => "GraphicsIndirect",
        }
    }

    /// The `PushSlot` of the generated `RuntimeShader` and its config.
    fn push_slot(&self) -> String {
        push_slot_type(self.push_constant_type_name.as_ref().map(TypeId::as_str))
    }

    /// The text of the type returned by `pipeline_config()`.
    /// Always includes an explicit PushBlock/NoPush slot,
    /// eg. `PipelineConfig<'a, Graphics, NoPush>`
    fn config_return_type(&self) -> String {
        format!(
            "PipelineConfig<'a, {}, {}>",
            self.draw_marker(),
            self.push_slot()
        )
    }
}

/// The emitted Rust module name for a compute shader, suffixed so
/// `<name>.compute.slang` does not collide with a shared `<name>.slang` module.
fn compute_module_name(shader_name: &str) -> String {
    format!("{shader_name}_compute")
}

/// Intermediate data collected from a compute shader before rendering
struct ComputeShaderData {
    shader_name: String,
    defs: GeneratedTypeDefs,
    /// the `Resources<'a>` fields, in descriptor set layout order
    required_resources: Vec<RequiredResource>,
    shader_impl: GeneratedComputeShaderImpl,
    source_file_name: String,
    /// uniform-block element types plus the push block: the types that get a
    /// render-graph split
    params_type_names: Vec<String>,
}

/// Collect struct definitions and template data from a compute shader (without rendering)
fn collect_compute_shader_data(
    reflection_json: &ComputeReflectionJson,
    type_to_module: &HashMap<String, String>,
) -> ComputeShaderData {
    let mut defs = GeneratedTypeDefs::default();
    let mut required_resources = vec![];
    let mut push_constant_type_name = None;

    for global_parameter in &reflection_json.global_parameters {
        match global_parameter {
            GlobalParameter::ParameterBlock(parameter_block) => {
                collect_parameter_block(parameter_block, &mut defs, &mut required_resources);
            }

            GlobalParameter::PushConstant(push_constant) => {
                let type_name = collect_push_constant_block(
                    push_constant,
                    &mut defs,
                    &reflection_json.source_file_name,
                );
                push_constant_type_name = Some(TypeId::new(type_name));
            }
        }
    }

    defs.struct_defs.reverse();

    let shader_name = reflection_json
        .source_file_name
        .replace(COMPUTE_SHADER_FILE_SUFFIX, "");

    // NOTE these must be in descriptor set layout order in the reflection json
    let mut resources_texture_fields: Vec<String> = vec![];
    let mut resources_uniform_buffer_fields: Vec<String> = vec![];
    let mut resources_storage_texture_fields: Vec<String> = vec![];
    let mut params_type_names: Vec<String> = vec![];
    for res in &required_resources {
        match &res.resource_type {
            RequiredResourceType::Texture => {
                resources_texture_fields.push(res.field_name.clone());
            }
            RequiredResourceType::UniformBuffer(element_type) => {
                resources_uniform_buffer_fields.push(res.field_name.clone());
                params_type_names.push(element_type.as_str().to_owned());
            }
            RequiredResourceType::StorageTexture2D => {
                resources_storage_texture_fields.push(res.field_name.clone());
            }
        }
    }
    params_type_names.extend(
        push_constant_type_name
            .as_ref()
            .map(|type_id| type_id.as_str().to_owned()),
    );

    let shader_impl = GeneratedComputeShaderImpl {
        shader_name: shader_name.clone(),
        shader_type_name: "Shader".to_string(),
        workgroup_size: reflection_json.workgroup_size,
        push_constant_type_name,
        resources_texture_fields,
        resources_uniform_buffer_fields,
        resources_storage_texture_fields,
    };

    // Tag struct defs with source module info
    tag_source_modules(
        &mut defs,
        type_to_module,
        &compute_module_name(&shader_name),
    );

    ComputeShaderData {
        shader_name,
        defs,
        required_resources,
        shader_impl,
        source_file_name: reflection_json.source_file_name.clone(),
        params_type_names,
    }
}

/// Render a compute shader file, filtering out shared types and adding imports
#[context("Render Rust bindings for {}", data.source_file_name)]
fn render_compute_shader_file(
    data: &ComputeShaderData,
    shared_index: &TypeOwnerIndex,
    import_root: &str,
) -> eros::Result<GeneratedFile, RenderShaderErrors> {
    let module_name = compute_module_name(&data.shader_name);
    let shared_module_imports = shared_imports_for_shader(
        &module_name,
        &data.defs,
        &data.required_resources,
        data.shader_impl.push_constant_type_name.as_ref(),
        shared_index,
    )
    .widen()?;

    let local = local_type_defs(&data.defs);

    let module_doc_lines = vec![format!(
        "generated from slang compute shader: {}",
        data.source_file_name
    )];

    let graph_split_defs = graph_split_defs(
        &local.struct_defs,
        &data.params_type_names.iter().cloned().collect(),
        &resource_bearing_types(&data.defs.struct_defs),
        &mut graph_type_names(&data.defs),
    )
    .widen()?;

    let content = ShaderComputeEntryModule {
        import_root: import_root.to_string(),
        module_doc_lines,
        shared_module_imports,
        enum_defs: local.enum_defs,
        struct_defs: local.struct_defs,
        resources: data.required_resources.clone(),
        graph_split_defs,
        shader_impl: data.shader_impl.clone(),
        push_constant_budget: MAX_PUSH_CONSTANT_BYTES,
    }
    .render()
    .unwrap();

    let file_name = format!("{module_name}.rs");

    Ok(GeneratedFile {
        relative_path: relative_path(["generated", "shader_atlas", &file_name]),
        content,
    })
}

/// Generates fields for a std430 storage buffer struct, inserting padding as needed.
/// Returns (fields, struct_alignment, expected_size).
fn generate_std430_struct_fields(
    source_fields: &[StructField],
    defs: &mut GeneratedTypeDefs,
) -> (Vec<GeneratedStructFieldDefinition>, usize, usize) {
    let mut generated_fields = Vec::new();
    let mut current_offset: usize = 0;
    let mut max_alignment: usize = 4; // minimum alignment
    let mut padding_index: usize = 0;

    for source_field in source_fields {
        // Get the generated field (and recurse for nested structs)
        let alignment_for_nested = Some(Alignment::Std430 {
            struct_alignment: 16,
        });
        let Some(mut gen_field) = gather_struct_defs(source_field, defs, alignment_for_nested)
        else {
            assert_no_occupied_bytes_dropped(source_field);
            continue;
        };

        // Get the expected offset from reflection
        let Some(OffsetSizeBinding {
            offset: expected_offset,
            size: field_size,
        }) = field_offset_size(source_field)
        else {
            // No offset info (e.g. semantic field), just add the field
            generated_fields.push(gen_field);
            continue;
        };

        check_rust_placeable(&gen_field, expected_offset);
        gen_field.offset = Some(expected_offset);
        gen_field.size = Some(field_size);

        // Track max alignment for struct alignment calculation
        let field_align = gen_field.field_type.gpu_alignment();
        max_alignment = max_alignment.max(field_align);

        // Insert padding if needed
        if expected_offset > current_offset {
            let padding_size = expected_offset - current_offset;
            generated_fields.push(GeneratedStructFieldDefinition::padding(
                padding_index,
                padding_size,
            ));
            padding_index += 1;
        }

        generated_fields.push(gen_field);
        current_offset = expected_offset + field_size;
    }

    // Calculate final struct size (round up to struct alignment for array stride)
    let expected_size = align_to(current_offset, max_alignment);

    // Add trailing padding if needed
    if expected_size > current_offset {
        let padding_size = expected_size - current_offset;
        generated_fields.push(GeneratedStructFieldDefinition::padding(
            padding_index,
            padding_size,
        ));
    }

    (generated_fields, max_alignment, expected_size)
}

/// Generates fields for a std140 uniform buffer struct, inserting padding as needed.
/// Returns (fields, struct_alignment, expected_size).
/// Key difference from std430: nested structs always have 16-byte alignment in std140.
fn generate_std140_struct_fields(
    source_fields: &[StructField],
    defs: &mut GeneratedTypeDefs,
) -> (Vec<GeneratedStructFieldDefinition>, usize, usize) {
    let mut generated_fields = Vec::new();
    let mut current_offset: usize = 0;
    let mut padding_index: usize = 0;

    for source_field in source_fields {
        // Skip resources - they don't have offset/size and don't contribute to layout
        if matches!(source_field, StructField::Resource(_)) {
            // Still need to gather struct definitions for StructuredBuffer element types
            let _ = gather_struct_defs(source_field, defs, Some(Alignment::Std140));
            assert_no_occupied_bytes_dropped(source_field);
            continue;
        }

        // Get the generated field (and recurse for nested structs)
        let Some(mut gen_field) = gather_struct_defs(source_field, defs, Some(Alignment::Std140))
        else {
            assert_no_occupied_bytes_dropped(source_field);
            continue;
        };

        let Some(OffsetSizeBinding {
            offset: expected_offset,
            size: field_size,
        }) = field_offset_size(source_field)
        else {
            // No offset info (e.g. semantic field), just add the field
            generated_fields.push(gen_field);
            continue;
        };

        check_rust_placeable(&gen_field, expected_offset);
        gen_field.offset = Some(expected_offset);
        gen_field.size = Some(field_size);

        // Insert padding if needed
        if expected_offset > current_offset {
            let padding_size = expected_offset - current_offset;
            generated_fields.push(GeneratedStructFieldDefinition::padding(
                padding_index,
                padding_size,
            ));
            padding_index += 1;
        }

        generated_fields.push(gen_field);
        current_offset = expected_offset + field_size;
    }

    // std140 always uses 16-byte struct alignment
    let struct_alignment = 16;

    // Calculate final struct size (round up to struct alignment)
    let expected_size = align_to(current_offset, struct_alignment);

    // Add trailing padding if needed
    if expected_size > current_offset {
        let padding_size = expected_size - current_offset;
        generated_fields.push(GeneratedStructFieldDefinition::padding(
            padding_index,
            padding_size,
        ));
    }

    (generated_fields, struct_alignment, expected_size)
}

fn gather_struct_defs(
    field: &StructField,
    defs: &mut GeneratedTypeDefs,
    alignment: Option<Alignment>,
) -> Option<GeneratedStructFieldDefinition> {
    match field {
        // textures are handled via resources; not a field of the uniform buffer struct
        StructField::Resource(_) => None,

        StructField::Scalar(scalar) => Some(GeneratedStructFieldDefinition::new(
            scalar.field_name.to_snake_case(),
            GeneratedType::Scalar(scalar.scalar_type.into()),
        )),

        StructField::Pointer(ptr) => {
            // The pointee struct is emitted like a StructuredBuffer element
            // (std430 per the reflected offsets); the pointer field itself is
            // 8 bytes of uniform data holding a buffer device address, written
            // per-frame via Gpu::device_address — no descriptor, no Resources
            // entry.
            let (fields, struct_alignment, expected_size) =
                generate_std430_struct_fields(&ptr.pointee_type.fields, defs);

            assert_eq!(
                expected_size, ptr.pointee_size,
                "computed std430 size of pointee '{}' disagrees with slang reflection",
                ptr.pointee_type.type_name,
            );

            try_add_struct_def(
                &mut defs.struct_defs,
                GeneratedStructDefinition::gpu_layout(
                    ptr.pointee_type.type_name.clone(),
                    fields,
                    Some(Alignment::Std430 { struct_alignment }),
                    Some(expected_size),
                ),
            );

            Some(GeneratedStructFieldDefinition::new(
                ptr.field_name.to_snake_case(),
                GeneratedType::Address {
                    access: ptr.access,
                    pointee: TypeId::new(ptr.pointee_type.type_name.clone()),
                },
            ))
        }

        StructField::Vector(VectorStructField::Semantic(_)) => None,
        StructField::Vector(VectorStructField::Bound(vector)) => {
            let VectorElementType::Scalar(element_type) = &vector.element_type;
            // Integer vectors are 4-component only: 2/3-component integer
            // vectors aren't needed and UVec3-style types have the same
            // vec3 padding trap as Vec3 without the existing precedent.
            let glam_type = match (element_type.scalar_type, vector.element_count) {
                (ScalarType::Float32, 4) => GlamType::Vec4,
                (ScalarType::Float32, 3) => GlamType::Vec3,
                (ScalarType::Float32, 2) => GlamType::Vec2,
                (ScalarType::Uint32, 4) => GlamType::UVec4,
                (ScalarType::Int32, 4) => GlamType::IVec4,
                (scalar_type, count) => {
                    panic!("vector not supported: type: {scalar_type:?}, count: {count}")
                }
            };

            Some(GeneratedStructFieldDefinition::new(
                vector.field_name.to_snake_case(),
                GeneratedType::Glam(glam_type),
            ))
        }

        StructField::Struct(struct_field) => {
            let type_name = struct_field.struct_type.type_name.to_string();

            // Use the same offset-based padding logic as top-level structs
            let (generated_sub_fields, nested_alignment, expected_size) = match alignment {
                Some(Alignment::Std140) => {
                    let (fields, _align, size) =
                        generate_std140_struct_fields(&struct_field.struct_type.fields, defs);
                    (fields, Some(Alignment::Std140), Some(size))
                }
                Some(Alignment::Std430 { .. }) => {
                    let (fields, align, size) =
                        generate_std430_struct_fields(&struct_field.struct_type.fields, defs);
                    (
                        fields,
                        Some(Alignment::Std430 {
                            struct_alignment: align,
                        }),
                        Some(size),
                    )
                }
                None => {
                    let mut fields = vec![];
                    for sub_field in &struct_field.struct_type.fields {
                        if let Some(field_def) = gather_struct_defs(sub_field, defs, alignment) {
                            fields.push(field_def);
                        };
                    }
                    (fields, None, None)
                }
            };

            let sub_struct_def = GeneratedStructDefinition::gpu_layout(
                type_name.clone(),
                generated_sub_fields,
                nested_alignment,
                expected_size,
            );
            try_add_struct_def(&mut defs.struct_defs, sub_struct_def);

            Some(GeneratedStructFieldDefinition::new(
                struct_field.field_name.to_snake_case(),
                GeneratedType::struct_type(type_name),
            ))
        }

        StructField::Matrix(matrix) => {
            let VectorElementType::Scalar(scalar) = &matrix.element_type;

            // Only 4x4 matrices are supported.
            //
            // Shaders read matrices row-major (MATRIX_LAYOUT in
            // mltrs-slang-reflection), so glam::Mat4's column-major bytes
            // reach the shader transposed; the mltrs.slang helpers multiply
            // in reversed order to compensate. glam has no integer matrix
            // types, so int4x4 and uint4x4 become arrays of their four rows.
            let field_type = match (scalar.scalar_type, matrix.row_count, matrix.column_count) {
                (ScalarType::Float32, 4, 4) => GeneratedType::Glam(GlamType::Mat4),
                (ScalarType::Int32, 4, 4) => {
                    GeneratedType::array(GeneratedType::Glam(GlamType::IVec4), 4)
                }
                (ScalarType::Uint32, 4, 4) => {
                    GeneratedType::array(GeneratedType::Glam(GlamType::UVec4), 4)
                }
                (scalar_type, rows, cols) => {
                    panic!(
                        "matrix field '{}' not supported in parameter blocks: \
                        scalar_type: {scalar_type:?}, rows: {rows}, cols: {cols}; \
                        use float4x4/int4x4/uint4x4, or padded rows",
                        matrix.field_name,
                    )
                }
            };

            Some(GeneratedStructFieldDefinition::new(
                matrix.field_name.to_snake_case(),
                field_type,
            ))
        }

        StructField::Array(array) => {
            let element_type = match array.element_scalar_type {
                ScalarType::Float32 => GlamType::Vec4,
                ScalarType::Int32 => GlamType::IVec4,
                ScalarType::Uint32 => GlamType::UVec4,
                ScalarType::Uint64 => unreachable!("rejected by the array reflection gate"),
            };

            Some(GeneratedStructFieldDefinition::new(
                array.field_name.to_snake_case(),
                GeneratedType::array(GeneratedType::Glam(element_type), array.element_count),
            ))
        }

        // a bindless texture handle
        StructField::DescriptorHandle(handle) => Some(GeneratedStructFieldDefinition::new(
            handle.field_name.to_snake_case(),
            GeneratedType::BindlessHandle(handle.shape),
        )),

        StructField::Enum(enum_field) => {
            try_add_enum_def(&mut defs.enum_defs, &enum_field.enum_type);

            Some(GeneratedStructFieldDefinition::new(
                enum_field.field_name.to_snake_case(),
                GeneratedType::enum_type(
                    enum_field.enum_type.type_name.clone(),
                    enum_field.enum_type.tag_type,
                ),
            ))
        }
    }
}

/// Collects a `ParameterBlock<T>` global: one std140 uniform buffer struct, plus
/// its descriptor-backed resources in descriptor set layout order.
fn collect_parameter_block(
    parameter_block: &ParameterBlockGlobalParameter,
    defs: &mut GeneratedTypeDefs,
    required_resources: &mut Vec<RequiredResource>,
) {
    let (param_block_fields, _struct_alignment, expected_size) =
        generate_std140_struct_fields(&parameter_block.element_type.fields, defs);

    let parameter_block_resources = parameter_block
        .element_type
        .fields
        .iter()
        .filter_map(required_resource);
    required_resources.extend(parameter_block_resources);

    let has_uniform_fields = !param_block_fields.is_empty();

    defs.struct_defs.push(GeneratedStructDefinition::gpu_layout(
        parameter_block.element_type.type_name.clone(),
        param_block_fields,
        Some(Alignment::Std140),
        Some(expected_size),
    ));

    if has_uniform_fields {
        let param_name = parameter_block.parameter_name.to_snake_case();
        required_resources.push(RequiredResource {
            field_name: format!("{param_name}_buffer"),
            resource_type: RequiredResourceType::UniformBuffer(TypeId::new(
                parameter_block.element_type.type_name.clone(),
            )),
        })
    }
}

/// Collects a `[[vk::push_constant]]` block, returning the emitted type's name.
fn collect_push_constant_block(
    push_constant: &PushConstantGlobalParameter,
    defs: &mut GeneratedTypeDefs,
    source_file_name: &str,
) -> String {
    let (fields, struct_alignment, expected_size) =
        generate_std430_struct_fields(&push_constant.element_type.fields, defs);

    let type_name = push_constant.element_type.type_name.clone();

    // if this assert fails, it indicates either a user annotating a struct
    // field with [[vk::offset]], or a bug in slang
    assert_eq!(
        expected_size, push_constant.element_size,
        "computed std430 size of push constant block '{type_name}' \
        disagrees with slang reflection",
    );

    assert_push_constant_size(&type_name, expected_size, source_file_name);

    defs.struct_defs.push(GeneratedStructDefinition::gpu_layout(
        type_name.clone(),
        fields,
        Some(Alignment::Std430 { struct_alignment }),
        Some(expected_size),
    ));

    type_name
}

/// The generated code asserts this too, but a failing const assert reports only
/// "evaluation of constant value failed", so we also check here
fn assert_push_constant_size(type_name: &str, size: usize, source_file_name: &str) {
    assert!(
        size <= MAX_PUSH_CONSTANT_BYTES,
        "push constant block '{type_name}' ({source_file_name}) is {size} bytes, over the \
        {MAX_PUSH_CONSTANT_BYTES}-byte guaranteed budget; move a field behind a BDA pointer \
        (mltrs::Addr<T>) or into the ParameterBlock",
    );
}

fn required_resource(field: &StructField) -> Option<RequiredResource> {
    match field {
        StructField::Resource(res) => match &res.resource_shape {
            ResourceShape::Texture2D => Some(RequiredResource {
                field_name: res.field_name.to_snake_case(),
                resource_type: RequiredResourceType::Texture,
            }),

            ResourceShape::RWTexture2D => Some(RequiredResource {
                field_name: res.field_name.to_snake_case(),
                resource_type: RequiredResourceType::StorageTexture2D,
            }),
        },

        _ => None,
    }
}

/// The generated type definitions gathered from one shader. Structs and enums
/// travel together because a slang module can contribute either, and the shared
/// module map is keyed by module name regardless of which kind it holds.
#[derive(Debug, Clone, Default)]
struct GeneratedTypeDefs {
    struct_defs: Vec<GeneratedStructDefinition>,
    enum_defs: Vec<GeneratedEnumDefinition>,
}

#[derive(Debug, Clone, PartialEq)]
struct GeneratedEnumDefinition {
    type_name: String,
    /// Which slang module this type originated from (None = local to the shader)
    source_module: Option<String>,
    tag_type: EnumTagType,
    cases: Vec<GeneratedEnumCase>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GeneratedEnumCase {
    variant_name: String,
    value: i64,
}

impl GeneratedEnumDefinition {
    fn trait_derive_line(&self) -> String {
        // Debug/Clone/Copy/Serialize match what generated structs derive;
        // PartialEq/Eq/Default/Facet are added because an enum is a value type
        // that callers compare, construct, and edit through the facet-driven UI.
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default, Facet)]".to_string()
    }

    fn repr(&self) -> String {
        self.tag_type.repr()
    }

    fn tag_rust_type(&self) -> &'static str {
        self.tag_type.rust_type_name()
    }

    fn expected_size(&self) -> usize {
        self.tag_type.size()
    }

    fn try_from_arms(&self) -> Vec<String> {
        self.cases
            .iter()
            .map(|case| format!("{} => Ok(Self::{}),", case.value, case.variant_name))
            .collect()
    }
}

#[derive(Debug, Clone)]
struct GeneratedStructDefinition {
    type_name: String,
    /// Which slang module this type originated from (None = local to the shader)
    source_module: Option<String>,
    fields: Vec<GeneratedStructFieldDefinition>,
    trait_derives: Vec<&'static str>,
    alignment: Option<Alignment>, // None = CPU only
    expected_size: Option<usize>, // For compile-time size assertion
    gpu_read: bool,
}

impl GeneratedStructDefinition {
    /// A struct mirroring a GPU memory layout.
    ///
    /// NOTE: `source_module` starts empty for every generated type;
    /// `tag_source_modules` fills it in later from the type→module map.
    fn gpu_layout(
        type_name: String,
        fields: Vec<GeneratedStructFieldDefinition>,
        alignment: Option<Alignment>,
        expected_size: Option<usize>,
    ) -> Self {
        Self {
            type_name,
            source_module: None,
            fields,
            // reflection only allows copyable types here
            trait_derives: vec!["Debug", "Clone", "Copy", "Serialize"],
            alignment,
            expected_size,
            gpu_read: false,
        }
    }

    fn read_fields(&self) -> Vec<String> {
        self.fields
            .iter()
            .map(|field| {
                let name = &field.field_name;
                if let GeneratedType::BytePadding(length) = field.field_type {
                    format!("{name}: [0; {length}],")
                } else {
                    let offset = field.offset.expect("readable field has reflected offset");
                    let end = offset + field.size.expect("readable field has reflected size");
                    let is_vec3 = field.field_type == GeneratedType::Glam(GlamType::Vec3);
                    if is_vec3 {
                        format!(
                            "{name}: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[{offset}..{end}])?),"
                        )
                    } else {
                        format!("{name}: GPURead::read_gpu(&bytes[{offset}..{end}])?,")
                    }
                }
            })
            .collect()
    }

    fn trait_derive_line(&self) -> Option<String> {
        if self.trait_derives.is_empty() {
            return None;
        }

        let trait_list = self.trait_derives.join(", ");

        Some(format!("#[derive({trait_list})]"))
    }

    fn gpu_write(&self) -> bool {
        self.alignment.is_some()
    }

    fn repr(&self) -> Option<String> {
        self.alignment.as_ref().map(Alignment::annotation)
    }

    fn expected_size(&self) -> Option<usize> {
        self.expected_size
    }

    /// Per-field layout assertion lines for the generated source.
    /// Offsets check field placement; sizes check field extent (interior
    /// stride padding always changes a type's total size, which offset
    /// asserts alone cannot see). Layout bugs reached through raw device
    /// addresses produce no validation errors, so mismatches must fail
    /// at cargo check instead.
    fn layout_assert_lines(&self) -> Vec<String> {
        let mut lines = vec![];

        for field in &self.fields {
            let Some(offset) = field.offset else {
                continue;
            };

            lines.push(format!(
                "const _: () = assert!(std::mem::offset_of!({}, {}) == {offset});",
                self.type_name, field.field_name,
            ));

            if let Some(size) = field.size {
                lines.push(format!(
                    "const _: () = assert!(std::mem::size_of::<{}>() == {size});",
                    field.field_type,
                ));
            }
        }

        lines
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GeneratedStructFieldDefinition {
    field_name: String,
    field_type: GeneratedType,
    /// reflected offset within the GPU struct; None for padding fields
    /// and fields outside GPU layout (vertex inputs, CPU-only structs)
    offset: Option<usize>,
    /// reflected size within the GPU struct; None when offset is None
    size: Option<usize>,
}

impl GeneratedStructFieldDefinition {
    fn new(field_name: String, field_type: GeneratedType) -> Self {
        Self {
            field_name,
            field_type,
            offset: None,
            size: None,
        }
    }

    fn padding(index: usize, size: usize) -> Self {
        Self {
            field_name: format!("_padding_{index}"),
            field_type: GeneratedType::BytePadding(size),
            offset: None,
            size: None,
        }
    }

    fn is_padding(&self) -> bool {
        matches!(self.field_type, GeneratedType::BytePadding(_))
    }
}

/// How one field of a params/push struct participates in the render-graph
/// split: GPU-layout padding, per-frame data, or a build-time resource binding.
#[derive(Clone, Copy)]
enum GraphFieldClass<'a> {
    Padding,
    Data,
    Binding(GraphBindingKind<'a>),
}

/// Resource semantics retained until the graph split template renders Rust.
#[derive(Clone, Copy)]
enum GraphBindingKind<'a> {
    SampledTex,
    StorageTex,
    Buffer { pointee: &'a TypeId },
    ReadBuffer { pointee: &'a TypeId },
    ImmutableBuffer { pointee: &'a TypeId },
}

fn classify_graph_field(field: &GeneratedStructFieldDefinition) -> GraphFieldClass<'_> {
    let kind = match &field.field_type {
        GeneratedType::BytePadding(_) => return GraphFieldClass::Padding,
        GeneratedType::BindlessHandle(DescriptorHandleShape::Sampler2D) => {
            GraphBindingKind::SampledTex
        }
        GeneratedType::BindlessHandle(DescriptorHandleShape::RwTexture2D) => {
            GraphBindingKind::StorageTex
        }
        GeneratedType::Address { access, pointee } => match access {
            PointerAccess::ReadWrite => GraphBindingKind::Buffer { pointee },
            PointerAccess::Read => GraphBindingKind::ReadBuffer { pointee },
            PointerAccess::Immutable => GraphBindingKind::ImmutableBuffer { pointee },
        },
        GeneratedType::Scalar(_)
        | GeneratedType::Glam(_)
        | GeneratedType::Struct(_)
        | GeneratedType::Enum { .. }
        | GeneratedType::Array { .. } => return GraphFieldClass::Data,
    };

    GraphFieldClass::Binding(kind)
}

/// Finished Rust source for the render-graph split of one params or push struct.
struct GraphSplitDef {
    source: String,
}

impl GraphSplitDef {
    fn block(&self) -> &str {
        &self.source
    }
}

#[derive(Template)]
#[template(path = "graph_split.rs.askama", escape = "none")]
struct GraphSplitTemplate<'a> {
    params_type: &'a str,
    data_fields: Vec<&'a GeneratedStructFieldDefinition>,
    binding_fields: Vec<(&'a GeneratedStructFieldDefinition, GraphBindingKind<'a>)>,
    assemble_fields: Vec<(&'a GeneratedStructFieldDefinition, GraphFieldClass<'a>)>,
}

impl GraphSplitTemplate<'_> {
    // rustfmt's default struct_lit_width is 18. These single-field expressions
    // use `data.field` or `input.field` (equal width), and `bindings.field`.
    fn compact_data_field(&self) -> bool {
        self.data_fields
            .first()
            .is_some_and(|field| 2 * field.field_name.len() + 8 <= 18)
    }

    fn compact_binding_field(&self) -> bool {
        self.binding_fields
            .first()
            .is_some_and(|(field, _)| 2 * field.field_name.len() + 12 <= 18)
    }
}

fn graph_split_def(
    def: &GeneratedStructDefinition,
    resource_bearing: &BTreeSet<String>,
    names: &mut BTreeSet<String>,
) -> eros::Result<GraphSplitDef, GraphSplitErrors> {
    let params_type = &def.type_name;

    let mut data_fields: Vec<&GeneratedStructFieldDefinition> = vec![];
    let mut binding_fields = vec![];
    let mut assemble_fields = vec![];

    for field in &def.fields {
        let class = classify_graph_field(field);
        assemble_fields.push((field, class));
        match class {
            GraphFieldClass::Padding => {}
            GraphFieldClass::Data => {
                data_fields.push(field);
            }
            GraphFieldClass::Binding(kind) => {
                binding_fields.push((field, kind));
            }
        }
    }

    for suffix in ["Input", "Bindings", "Data"] {
        let omit_non_input = binding_fields.is_empty() && suffix != "Input";
        if omit_non_input {
            continue;
        }

        let omit_data = suffix == "Data" && data_fields.is_empty();
        if omit_data {
            continue;
        }

        let name = format!("{params_type}{suffix}");
        if !names.insert(name.clone()) {
            eros::bail!(GraphSplitNameCollision {
                params_type: params_type.clone(),
                generated_name: name,
            });
        }
    }

    for field in &data_fields {
        if nests_graph_resource(&field.field_type, resource_bearing) {
            eros::bail!(NestedGraphResource {
                params_type: params_type.clone(),
                field_name: field.field_name.clone(),
                field_type: field.field_type.to_string(),
            });
        }
    }

    let source = GraphSplitTemplate {
        params_type,
        data_fields,
        binding_fields,
        assemble_fields,
    }
    .render()
    .union()?;

    Ok(GraphSplitDef { source })
}

/// Split defs for the params/push types among `struct_defs`, in definition order.
fn graph_split_defs(
    struct_defs: &[GeneratedStructDefinition],
    params_types: &BTreeSet<String>,
    resource_bearing: &BTreeSet<String>,
    names: &mut BTreeSet<String>,
) -> eros::Result<Vec<GraphSplitDef>, GraphSplitErrors> {
    let mut splits = vec![];
    for def in struct_defs
        .iter()
        .filter(|def| params_types.contains(&def.type_name))
    {
        splits.push(graph_split_def(def, resource_bearing, names)?);
    }

    Ok(splits)
}

fn graph_type_names(defs: &GeneratedTypeDefs) -> BTreeSet<String> {
    defs.struct_defs
        .iter()
        .map(|def| def.type_name.clone())
        .chain(defs.enum_defs.iter().map(|def| def.type_name.clone()))
        .collect()
}

/// Whether a field of `field_type` holds a graph resource, directly or through
/// arrays and the `resource_bearing` structs.
fn nests_graph_resource(field_type: &GeneratedType, resource_bearing: &BTreeSet<String>) -> bool {
    let element = field_type.innermost_element();
    if element.is_graph_resource() {
        return true;
    }

    match element {
        GeneratedType::Struct(id) => resource_bearing.contains(id.as_str()),
        _ => false,
    }
}

/// Includes nested structs and arrays of resource-bearing structs.
fn resource_bearing_types(defs: &[GeneratedStructDefinition]) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    loop {
        let before = result.len();
        for def in defs {
            let bears_resource = def
                .fields
                .iter()
                .any(|field| nests_graph_resource(&field.field_type, &result));
            if bears_resource {
                result.insert(def.type_name.clone());
            }
        }

        let unchanged = result.len() == before;
        if unchanged {
            return result;
        }
    }
}

struct GeneratedFile {
    /// the path relative to the rust 'src' dir
    relative_path: PathBuf,
    content: String,
}

fn write_generated_file(config: &Config, source_file: &GeneratedFile) -> Result<(), PathIoError> {
    let absolute_path = config.rust_source_dir.join(&source_file.relative_path);

    let parent = absolute_path.parent().unwrap();
    std::fs::create_dir_all(parent).at_path("create generated Rust directory", parent)?;
    std::fs::write(&absolute_path, &source_file.content)
        .at_path("write generated Rust file", &absolute_path)?;

    Ok(())
}

/// One field of a shader's `Resources<'a>`: a borrowed CPU-side handle to a
/// descriptor-backed resource, with no GPU layout of its own.
#[derive(Clone)]
struct RequiredResource {
    field_name: String,
    resource_type: RequiredResourceType,
}

impl RequiredResource {
    fn rust_type(&self) -> String {
        match &self.resource_type {
            RequiredResourceType::Texture => "&'a TextureHandle".to_string(),
            RequiredResourceType::UniformBuffer(element_type) => {
                format!("&'a UniformBufferHandle<{element_type}>")
            }
            RequiredResourceType::StorageTexture2D => "&'a StorageTextureHandle".to_string(),
        }
    }
}

#[derive(Clone)]
enum RequiredResourceType {
    Texture,
    StorageTexture2D,
    UniformBuffer(TypeId),
}

/// Extracts offset and size from a StructField's binding. Only a binding that
/// occupies bytes — a uniform block or push block field — maps to the GPU
/// struct; the layout generators do not care which of the two it is.
fn field_offset_size(field: &StructField) -> Option<OffsetSizeBinding> {
    field.binding()?.occupied_bytes().cloned()
}

/// A field that occupies bytes (uniform or push constant) maps to the GPU struct.
/// Dropping it from the generated struct emits no size assert for it.
fn assert_no_occupied_bytes_dropped(source_field: &StructField) {
    assert!(
        field_offset_size(source_field).is_none(),
        "field '{}' occupies bytes in the GPU struct but was dropped from the \
        generated struct",
        source_field.field_name(),
    );
}

/// Rounds up to the next multiple of alignment
fn align_to(offset: usize, alignment: usize) -> usize {
    offset.div_ceil(alignment) * alignment
}

/// A reflected offset that isn't a multiple of the emitted Rust type's alignment
/// cannot be reproduced with a #[repr(C)] field of that type — unreachable under
/// std140/std430, so it means a non-std GPU layout leaked into codegen.
fn check_rust_placeable(gen_field: &GeneratedStructFieldDefinition, expected_offset: usize) {
    if let Some(align) = gen_field.field_type.rust_alignment()
        && !expected_offset.is_multiple_of(align)
    {
        panic!(
            "field '{}' has reflected offset {expected_offset}, which is not a multiple of \
            {}'s Rust alignment ({align}); non-std GPU layout detected",
            gen_field.field_name, gen_field.field_type,
        );
    }
}

/// Two generated definitions of the same type must agree exactly — field names,
/// Rust types, and reflected offsets/sizes. A same-size mismatch here means two
/// shaders see the same struct with different GPU layouts.
fn struct_defs_compatible(a: &GeneratedStructDefinition, b: &GeneratedStructDefinition) -> bool {
    a.fields == b.fields
}

/// The tag is part of the ABI, so it's compared alongside the cases.
fn enum_defs_compatible(a: &GeneratedEnumDefinition, b: &GeneratedEnumDefinition) -> bool {
    a.tag_type == b.tag_type && a.cases == b.cases
}

/// Adds an enum definition if it doesn't already exist. Like try_add_struct_def
/// this only dedups *within one shader* — enum_defs is allocated per shader, and
/// cross-shader agreement is enforced for hoisted types in collect_shared_modules.
fn try_add_enum_def(enum_defs: &mut Vec<GeneratedEnumDefinition>, enum_type: &EnumFieldType) {
    let mut cases: Vec<GeneratedEnumCase> = vec![];
    for case in &enum_type.cases {
        let variant_name = case.name.to_upper_camel_case();

        // rustc's duplicate-variant error doesn't mention the slang spellings
        // that the two cases came from, which is the only actionable part
        if let Some(clash) = cases.iter().find(|c| c.variant_name == variant_name) {
            panic!(
                "enum '{}' cases '{}' and '{}' both generate the Rust variant \
                '{variant_name}'; rename one in the shader",
                enum_type.type_name, clash.variant_name, case.name,
            );
        }

        cases.push(GeneratedEnumCase {
            variant_name,
            value: case.value,
        });
    }

    let new_def = GeneratedEnumDefinition {
        type_name: enum_type.type_name.clone(),
        source_module: None,
        tag_type: enum_type.tag_type,
        cases,
    };

    if let Some(existing) = enum_defs.iter().find(|d| d.type_name == new_def.type_name) {
        if !enum_defs_compatible(existing, &new_def) {
            panic!(
                "Incompatible enum definitions for '{}': cases or tag type differ",
                new_def.type_name
            );
        }
    } else {
        enum_defs.push(new_def);
    }
}

/// Adds a struct definition if it doesn't already exist.
/// Panics if a struct with the same name exists but has incompatible fields.
fn try_add_struct_def(
    struct_defs: &mut Vec<GeneratedStructDefinition>,
    new_def: GeneratedStructDefinition,
) {
    if let Some(existing) = struct_defs
        .iter()
        .find(|d| d.type_name == new_def.type_name)
    {
        if !struct_defs_compatible(existing, &new_def) {
            panic!(
                "Incompatible struct definitions for '{}': fields differ",
                new_def.type_name
            );
        }
        // Already exists with matching fields, skip
    } else {
        struct_defs.push(new_def);
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Alignment {
    /// #[repr(C, align(16))] - used for uniform buffers
    Std140,
    /// #[repr(C, align(N))] - used for storage buffers with calculated alignment
    Std430 { struct_alignment: usize },
}

impl Alignment {
    fn annotation(&self) -> String {
        match self {
            Self::Std140 => "#[repr(C, align(16))]".to_string(),
            Self::Std430 { struct_alignment } => {
                format!("#[repr(C, align({struct_alignment}))]")
            }
        }
    }
}

/// Reflects all `.slang` files in the source directory that are NOT shader files
/// (i.e., shared/utility modules), extracting `struct` declarations via the Slang reflection API.
/// Returns a map of `type_name → module_name`.
fn reflect_slang_module_types(
    shaders_source_dir: &Path,
) -> eros::Result<HashMap<String, String>, (PathIoError, ShaderReflectionFailed)> {
    // (slang load name, rust module name); these differ for modules in a
    // subdirectory, whose types all collapse into one rust module named
    // after the directory (eg. util/math.slang → "util/math" / "util").
    let mut modules: Vec<(String, String)> = Vec::new();
    let mut subdirs = Vec::new();

    let entries = std::fs::read_dir(shaders_source_dir)
        .and_then(Iterator::collect::<std::io::Result<Vec<_>>>)
        .at_path("read shader source directory", shaders_source_dir)
        .union()?;
    for entry in entries {
        let path = entry.path();
        let file_name = path.file_name().unwrap().to_str().unwrap();

        if path.is_dir() {
            subdirs.push(file_name.to_string());
            continue;
        }
        if file_name.ends_with(SHADER_FILE_SUFFIX)
            || file_name.ends_with(COMPUTE_SHADER_FILE_SUFFIX)
        {
            continue;
        }
        if !file_name.ends_with(".slang") {
            continue;
        }

        let module_name = file_name.strip_suffix(".slang").unwrap().to_string();
        modules.push((module_name.clone(), module_name));
    }

    // A top-level module sharing a subdirectory's name (eg. util.slang next
    // to util/) is reflected like any other; its types collapse into the
    // same rust module as the subdirectory's.
    for subdir in &subdirs {
        let subdir_path = shaders_source_dir.join(subdir);
        let entries = std::fs::read_dir(&subdir_path)
            .and_then(Iterator::collect::<std::io::Result<Vec<_>>>)
            .at_path("read shader module directory", &subdir_path)
            .union()?;
        for entry in entries {
            let path = entry.path();
            let file_name = path.file_name().unwrap().to_str().unwrap();

            if !path.is_file() || !file_name.ends_with(".slang") {
                continue;
            }

            let stem = file_name.strip_suffix(".slang").unwrap();
            modules.push((format!("{subdir}/{stem}"), subdir.clone()));
        }
    }

    modules.sort();

    let search_path = shaders_source_dir.to_str().unwrap();
    let module_refs: Vec<(&str, &str)> = modules
        .iter()
        .map(|(load, rust)| (load.as_str(), rust.as_str()))
        .collect();
    mltrs_slang_reflection::reflect_shared_module_types(&module_refs, search_path)
        .classify(ShaderReflectionFailed::of("shared slang modules"))
}

/// Only types with a supported, wholly data-only representation get a decoder.
/// Resolve nested types before splitting definitions into shared modules.
fn mark_readable_structs(defs: &mut GeneratedTypeDefs) {
    // Match the runtime GPURead codecs. A packed Vec3 field is decoded
    // from exactly 12 bytes; Vec3 arrays remain excluded because their std430
    // element stride is 16 bytes.
    let mut readable_structs: HashSet<String> = HashSet::new();
    loop {
        let mut changed = false;
        for def in &mut defs.struct_defs {
            if def.gpu_read || def.alignment.is_none() {
                continue;
            }

            let Some(size) = def.expected_size else {
                continue;
            };

            let all_fields_readable = def
                .fields
                .iter()
                .all(|field| field_is_readable(field, size, &readable_structs));
            if all_fields_readable {
                def.gpu_read = true;
                readable_structs.insert(def.type_name.clone());
                changed = true;
            }
        }

        if !changed {
            break;
        }
    }
}

/// Whether `field` of a struct of `struct_size` bytes can be decoded from its
/// reflected byte range. Padding is zero-initialized rather than decoded.
fn field_is_readable(
    field: &GeneratedStructFieldDefinition,
    struct_size: usize,
    readable_structs: &HashSet<String>,
) -> bool {
    if field.is_padding() {
        return true;
    }

    let in_bounds = field
        .offset
        .zip(field.size)
        .is_some_and(|(offset, length)| {
            offset
                .checked_add(length)
                .is_some_and(|end| end <= struct_size)
        });
    if !in_bounds {
        return false;
    }

    let packed_vec3 =
        field.field_type == GeneratedType::Glam(GlamType::Vec3) && field.size == Some(12);
    if packed_vec3 {
        return true;
    }

    match field.field_type.innermost_element() {
        GeneratedType::Scalar(_) | GeneratedType::Enum { .. } => true,
        GeneratedType::Glam(glam_type) => match glam_type {
            GlamType::Vec2
            | GlamType::Vec4
            | GlamType::IVec4
            | GlamType::UVec4
            | GlamType::Mat4 => true,
            GlamType::Vec3 => false,
        },
        GeneratedType::Struct(id) => readable_structs.contains(id.as_str()),
        GeneratedType::Address { .. }
        | GeneratedType::BindlessHandle(_)
        | GeneratedType::BytePadding(_) => false,
        GeneratedType::Array { .. } => unreachable!("innermost_element removes every array layer"),
    }
}

/// Tag type definitions with their source module based on the type→module map.
/// The flat lists already contain nested types, so no recursion is needed.
fn tag_source_modules(
    defs: &mut GeneratedTypeDefs,
    type_to_module: &HashMap<String, String>,
    current_shader_module: &str,
) {
    mark_readable_structs(defs);
    for def in defs.struct_defs.iter_mut() {
        if let Some(module) = type_to_module.get(&def.type_name)
            && module != current_shader_module
        {
            def.source_module = Some(module.clone());
        }
    }
    for def in defs.enum_defs.iter_mut() {
        if let Some(module) = type_to_module.get(&def.type_name)
            && module != current_shader_module
        {
            def.source_module = Some(module.clone());
        }
    }
}

#[derive(Debug)]
struct SharedModuleImport {
    module_name: String,
    type_names: Vec<String>,
}

impl SharedModuleImport {
    /// rustfmt strips the braces around a single-name import list
    fn use_path(&self) -> String {
        let module_name = &self.module_name;
        match self.type_names.as_slice() {
            [type_name] => format!("super::{module_name}::{type_name}"),
            type_names => format!("super::{module_name}::{{{}}}", type_names.join(", ")),
        }
    }
}

/// Collect shared type definitions from all shaders into per-module groups.
/// Returns (module_name → definitions) for types declared in a shared slang module.
fn collect_shared_modules(
    all_shader_defs: &[(String, GeneratedTypeDefs)],
) -> BTreeMap<String, GeneratedTypeDefs> {
    let mut modules: BTreeMap<String, GeneratedTypeDefs> = BTreeMap::new();

    for (shader_name, defs) in all_shader_defs {
        for def in &defs.struct_defs {
            if let Some(ref module_name) = def.source_module {
                let module = modules.entry(module_name.clone()).or_default();
                match module
                    .struct_defs
                    .iter()
                    .find(|d| d.type_name == def.type_name)
                {
                    Some(existing) => {
                        // a shared type must have the same layout in every shader
                        // that uses it; first-definition-wins would silently drop
                        // one of two diverging layouts
                        if !struct_defs_compatible(existing, def) {
                            panic!(
                                "shared type '{}' (module '{module_name}') has an \
                                incompatible layout in shader '{shader_name}'",
                                def.type_name,
                            );
                        }
                    }
                    None => module.struct_defs.push(def.clone()),
                }
            }
        }

        for def in &defs.enum_defs {
            if let Some(ref module_name) = def.source_module {
                let module = modules.entry(module_name.clone()).or_default();
                match module
                    .enum_defs
                    .iter()
                    .find(|d| d.type_name == def.type_name)
                {
                    Some(existing) => {
                        if !enum_defs_compatible(existing, def) {
                            panic!(
                                "shared enum '{}' (module '{module_name}') has \
                                incompatible cases or tag type in shader '{shader_name}'",
                                def.type_name,
                            );
                        }
                    }
                    None => module.enum_defs.push(def.clone()),
                }
            }
        }
    }

    modules
}

/// Maps each generated type visible to an emitted module back to the module
/// that defines it. Contains all shared-module definitions plus at most one
/// shader's local definitions: local types are never pooled across shaders,
/// because unrelated shaders can define different types with the same name.
#[derive(Debug, Clone, Default)]
struct TypeOwnerIndex {
    owners: BTreeMap<TypeId, TypeOwner>,
}

#[derive(Debug, Clone)]
struct TypeOwner {
    module_name: String,
    kind: DefinitionKind,
}

impl TypeOwnerIndex {
    /// Indexes definitions hoisted into shared modules. Rejects a type name
    /// owned by two shared modules or used for both a struct and an enum.
    /// (`reflect_slang_module_types` keys its `type_name -> module_name` map by
    /// bare name, so duplicate shared declarations that already collided there
    /// cannot be detected here.)
    fn shared(
        shared_modules: &BTreeMap<String, GeneratedTypeDefs>,
    ) -> Result<Self, GeneratedTypeNameCollision> {
        let mut index = Self::default();
        for (module_name, module) in shared_modules {
            index.insert_defs(module_name, module)?;
        }

        Ok(index)
    }

    /// Returns a copy of this index extended with `defs`'s local definitions
    /// (those not hoisted into shared modules), owned by `module_name`.
    /// Rejects any name that collides with a shared definition.
    fn with_local_defs(
        &self,
        module_name: &str,
        defs: &GeneratedTypeDefs,
    ) -> Result<Self, GeneratedTypeNameCollision> {
        let mut index = self.clone();
        index.insert_defs(module_name, &local_type_defs(defs))?;

        Ok(index)
    }

    fn insert_defs(
        &mut self,
        module_name: &str,
        defs: &GeneratedTypeDefs,
    ) -> Result<(), GeneratedTypeNameCollision> {
        let struct_names = defs
            .struct_defs
            .iter()
            .map(|def| (&def.type_name, DefinitionKind::Struct));
        let enum_names = defs
            .enum_defs
            .iter()
            .map(|def| (&def.type_name, DefinitionKind::Enum));
        for (type_name, kind) in struct_names.chain(enum_names) {
            let owner = TypeOwner {
                module_name: module_name.to_owned(),
                kind,
            };
            if let Some(existing) = self.owners.insert(TypeId::new(type_name.clone()), owner) {
                return Err(GeneratedTypeNameCollision {
                    type_name: type_name.clone(),
                    first_kind: existing.kind,
                    first_module: existing.module_name,
                    second_kind: kind,
                    second_module: module_name.to_owned(),
                });
            }
        }

        Ok(())
    }

    /// The imports needed by `module_name` for `roots`, grouped and sorted by
    /// owning module. Roots owned by `module_name` itself need no import.
    fn imports_for<'a>(
        &self,
        module_name: &str,
        roots: impl IntoIterator<Item = &'a TypeId>,
    ) -> Result<Vec<SharedModuleImport>, UndefinedGeneratedType> {
        let mut imports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for root in roots {
            let Some(owner) = self.owners.get(root) else {
                return Err(UndefinedGeneratedType {
                    module_name: module_name.to_owned(),
                    type_name: root.to_string(),
                });
            };

            let same_module = owner.module_name == module_name;
            if same_module {
                continue;
            }

            imports
                .entry(owner.module_name.clone())
                .or_default()
                .insert(root.as_str().to_owned());
        }

        let imports = imports
            .into_iter()
            .map(|(module_name, type_names)| SharedModuleImport {
                module_name,
                type_names: type_names.into_iter().collect(),
            })
            .collect();

        Ok(imports)
    }
}

/// Generated types referenced by the fields of `struct_defs`, without
/// traversing into those types' own fields.
fn field_dependencies(struct_defs: &[GeneratedStructDefinition]) -> impl Iterator<Item = &TypeId> {
    struct_defs
        .iter()
        .flat_map(|def| &def.fields)
        .filter_map(|field| field.field_type.dependency())
}

/// Shared-module imports needed by one shader's emitted module. In addition to
/// types referenced by local struct fields, `Resources<'a>` uniform-buffer
/// handles and the push-constant block can reference shared types directly even
/// when no local struct field uses them.
fn shared_imports_for_shader(
    module_name: &str,
    defs: &GeneratedTypeDefs,
    required_resources: &[RequiredResource],
    push_constant_type: Option<&TypeId>,
    shared_index: &TypeOwnerIndex,
) -> eros::Result<Vec<SharedModuleImport>, ShaderImportErrors> {
    let local_index = shared_index.with_local_defs(module_name, defs).union()?;
    let local = local_type_defs(defs);
    let uniform_buffer_elements = required_resources
        .iter()
        .filter_map(|resource| match &resource.resource_type {
            RequiredResourceType::UniformBuffer(element_type) => Some(element_type),
            RequiredResourceType::Texture | RequiredResourceType::StorageTexture2D => None,
        });
    let roots = field_dependencies(&local.struct_defs)
        .chain(uniform_buffer_elements)
        .chain(push_constant_type);

    local_index.imports_for(module_name, roots).union()
}

/// Determine cross-module imports for a shared module.
/// For example, ray_march_cameras.rs needs to import Projection from projection.rs.
/// A shared module can only depend on other shared modules.
fn cross_module_imports(
    module_name: &str,
    module: &GeneratedTypeDefs,
    shared_index: &TypeOwnerIndex,
) -> Result<Vec<SharedModuleImport>, UndefinedGeneratedType> {
    shared_index.imports_for(module_name, field_dependencies(&module.struct_defs))
}

#[derive(Template)]
#[template(path = "shader_shared_module.rs.askama", escape = "none")]
struct SharedModuleTemplate {
    import_root: String,
    module_doc_lines: Vec<String>,
    cross_module_imports: Vec<SharedModuleImport>,
    enum_defs: Vec<GeneratedEnumDefinition>,
    struct_defs: Vec<GeneratedStructDefinition>,
    graph_split_defs: Vec<GraphSplitDef>,
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::util::manifest_path;
    use mltrs_slang_reflection::{prepare_reflected_compute_shader, prepare_reflected_shader};

    /// Shader discovery must be sorted, not in `read_dir` order: that order reaches
    /// the generated `shader_atlas.rs` and its snapshots, so an unsorted walk makes
    /// them fail spuriously on a pristine tree.
    #[test]
    fn slang_file_names_are_sorted() {
        let source_dir = manifest_path(["fixtures", "shaders"]);

        for suffix in [SHADER_FILE_SUFFIX, COMPUTE_SHADER_FILE_SUFFIX] {
            let file_names = collect_slang_file_names(&source_dir, suffix).unwrap();

            assert!(
                !file_names.is_empty(),
                "no '{suffix}' files found in {source_dir:?} — the sort assertion \
                 below would pass vacuously",
            );
            assert!(
                file_names.is_sorted(),
                "'{suffix}' files came back unsorted: {file_names:?}",
            );
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn generated_files() {
        let tmp_prefix = format!("shader-test-{}", uuid::Uuid::new_v4());
        let tmp_dir_path = std::env::temp_dir().join(tmp_prefix);

        let config = Config {
            generate_rust_source: true,
            rust_source_dir: tmp_dir_path.join("src"),
            shaders_source_dir: manifest_path(["fixtures", "shaders"]),
            compiled_shaders_dir: tmp_dir_path.join(relative_path(["shaders", "compiled"])),
            import_root: "crate".to_string(),
            optimization: OptimizationLevel::High,
        };

        write_precompiled_shaders(&config).unwrap();

        insta::glob!(&tmp_dir_path, "**/*.{rs,json}", |tmp_path| {
            let relative_path = tmp_path.strip_prefix(&tmp_dir_path).unwrap();

            let info = serde_json::json!({
                "relative_path": &relative_path
            });

            let content = std::fs::read_to_string(tmp_path).unwrap();

            insta::with_settings!({ info => &info, omit_expression => true }, {
                insta::assert_snapshot!(content);
            });
        });
    }

    fn struct_type(name: &str) -> GeneratedType {
        GeneratedType::struct_type(name)
    }

    fn enum_type(name: &str) -> GeneratedType {
        GeneratedType::enum_type(name, EnumTagType::Uint32)
    }

    fn address(access: PointerAccess, pointee: &str) -> GeneratedType {
        GeneratedType::Address {
            access,
            pointee: TypeId::new(pointee),
        }
    }

    fn sampled_handle() -> GeneratedType {
        GeneratedType::BindlessHandle(DescriptorHandleShape::Sampler2D)
    }

    fn f32_type() -> GeneratedType {
        GeneratedType::Scalar(generated_type::Scalar::F32)
    }

    fn graph_test_def(name: &str, fields: &[(&str, GeneratedType)]) -> GeneratedStructDefinition {
        GeneratedStructDefinition::gpu_layout(
            name.into(),
            fields
                .iter()
                .map(|(name, ty)| GeneratedStructFieldDefinition::new((*name).into(), ty.clone()))
                .collect(),
            None,
            None,
        )
    }

    fn test_enum_def(name: &str) -> GeneratedEnumDefinition {
        GeneratedEnumDefinition {
            type_name: name.into(),
            source_module: None,
            tag_type: EnumTagType::Uint32,
            cases: vec![GeneratedEnumCase {
                variant_name: "Only".into(),
                value: 0,
            }],
        }
    }

    fn shared_test_index(modules: &[(&str, GeneratedTypeDefs)]) -> TypeOwnerIndex {
        let modules = modules
            .iter()
            .map(|(name, defs)| (name.to_string(), defs.clone()))
            .collect();

        TypeOwnerIndex::shared(&modules).unwrap()
    }

    fn import_paths(imports: &[SharedModuleImport]) -> Vec<String> {
        imports.iter().map(SharedModuleImport::use_path).collect()
    }

    /// The import paths of a shader module whose only definitions are `local`.
    fn local_shader_imports(
        module_name: &str,
        local: Vec<GeneratedStructDefinition>,
        shared_index: &TypeOwnerIndex,
    ) -> eros::Result<Vec<String>, ShaderImportErrors> {
        let defs = GeneratedTypeDefs {
            struct_defs: local,
            enum_defs: vec![],
        };
        let imports = shared_imports_for_shader(module_name, &defs, &[], None, shared_index)?;

        Ok(import_paths(&imports))
    }

    #[test]
    fn cross_module_imports_follow_pointer_and_array_fields() {
        let module = GeneratedTypeDefs {
            struct_defs: vec![graph_test_def(
                "Scene",
                &[
                    ("camera", address(PointerAccess::Immutable, "Camera")),
                    ("lights", GeneratedType::array(struct_type("Light"), 4)),
                    ("skins", address(PointerAccess::Immutable, "LightSkin")),
                ],
            )],
            enum_defs: vec![],
        };
        let other = GeneratedTypeDefs {
            struct_defs: vec![
                graph_test_def("Camera", &[]),
                graph_test_def("Light", &[]),
                graph_test_def("LightSkin", &[]),
                graph_test_def("Unused", &[]),
            ],
            enum_defs: vec![],
        };
        let shared_index = shared_test_index(&[("scene", module.clone()), ("view", other)]);

        let imports = cross_module_imports("scene", &module, &shared_index).unwrap();

        assert_eq!(
            import_paths(&imports),
            ["super::view::{Camera, Light, LightSkin}"]
        );
    }

    #[test]
    fn cross_module_imports_reject_a_dependency_no_shared_module_defines() {
        let module = GeneratedTypeDefs {
            struct_defs: vec![graph_test_def(
                "Scene",
                &[("skins", address(PointerAccess::Immutable, "LightSkin"))],
            )],
            enum_defs: vec![],
        };
        let shared_index = shared_test_index(&[("scene", module.clone())]);

        let error = cross_module_imports("scene", &module, &shared_index).unwrap_err();

        let message = format!("{error:#}");
        assert!(
            message.contains("'scene'") && message.contains("'LightSkin'"),
            "{message}"
        );
    }

    /// A name-substring or identifier-splitting match would also import
    /// `Vertex` for these fields.
    #[test]
    fn shader_imports_vertex_skinning_without_its_vertex_neighbor() {
        let mesh = GeneratedTypeDefs {
            struct_defs: vec![
                graph_test_def("Vertex", &[]),
                graph_test_def("VertexSkinning", &[]),
            ],
            enum_defs: vec![],
        };
        let shared_index = shared_test_index(&[("mesh", mesh)]);

        for field_type in [
            address(PointerAccess::Immutable, "VertexSkinning"),
            GeneratedType::array(struct_type("VertexSkinning"), 2),
        ] {
            let local = vec![graph_test_def("Params", &[("skins", field_type.clone())])];
            let imports = local_shader_imports("skinned", local, &shared_index).unwrap();
            assert_eq!(imports, ["super::mesh::VertexSkinning"], "{field_type}");
        }
    }

    #[test]
    fn shader_imports_enums_and_structs_by_exact_name() {
        let view = GeneratedTypeDefs {
            struct_defs: vec![graph_test_def("Camera", &[])],
            enum_defs: vec![test_enum_def("View"), test_enum_def("DebugView")],
        };
        let shared_index = shared_test_index(&[("view", view)]);
        let local = vec![graph_test_def(
            "Params",
            &[
                ("mode", enum_type("DebugView")),
                ("camera", struct_type("Camera")),
            ],
        )];

        let imports = local_shader_imports("debug", local, &shared_index).unwrap();

        assert_eq!(imports, ["super::view::{Camera, DebugView}"]);
    }

    #[test]
    fn shader_local_definitions_with_the_same_name_stay_independent() {
        let common = GeneratedTypeDefs {
            struct_defs: vec![graph_test_def("Common", &[])],
            enum_defs: vec![],
        };
        let shared_index = shared_test_index(&[("common", common)]);
        let shader_a = vec![
            graph_test_def("Params", &[("inner", struct_type("Inner"))]),
            graph_test_def("Inner", &[("value", f32_type())]),
        ];
        let shader_b = vec![
            graph_test_def(
                "Params",
                &[
                    ("inner", struct_type("Inner")),
                    ("common", struct_type("Common")),
                ],
            ),
            graph_test_def("Inner", &[("image", sampled_handle())]),
        ];

        let imports_a = local_shader_imports("shader_a", shader_a, &shared_index).unwrap();
        let imports_b = local_shader_imports("shader_b", shader_b, &shared_index).unwrap();

        assert!(imports_a.is_empty(), "{imports_a:?}");
        assert_eq!(imports_b, ["super::common::Common"]);
    }

    #[test]
    fn shader_imports_reject_a_definition_no_visible_module_defines() {
        let shared_index = shared_test_index(&[]);
        let local = vec![graph_test_def("Params", &[("inner", struct_type("Inner"))])];

        let error = local_shader_imports("lonely", local, &shared_index).unwrap_err();

        let message = format!("{error:#}");
        assert!(
            message.contains("'lonely'") && message.contains("'Inner'"),
            "{message}"
        );
    }

    #[test]
    fn shared_type_names_have_one_owner() {
        let modules = BTreeMap::from([
            (
                "first".to_string(),
                GeneratedTypeDefs {
                    struct_defs: vec![graph_test_def("Shared", &[])],
                    enum_defs: vec![],
                },
            ),
            (
                "second".to_string(),
                GeneratedTypeDefs {
                    struct_defs: vec![],
                    enum_defs: vec![test_enum_def("Shared")],
                },
            ),
        ]);

        let error = TypeOwnerIndex::shared(&modules).unwrap_err();
        assert_eq!(error.first_kind, DefinitionKind::Struct);
        assert_eq!(error.second_kind, DefinitionKind::Enum);

        let message = error.to_string();
        assert!(
            message.contains("'Shared'")
                && message.contains("'first'")
                && message.contains("'second'"),
            "{message}"
        );
    }

    #[test]
    fn local_definitions_cannot_shadow_shared_ones() {
        let common = GeneratedTypeDefs {
            struct_defs: vec![graph_test_def("Common", &[])],
            enum_defs: vec![],
        };
        let shared_index = shared_test_index(&[("common", common)]);
        let local = vec![graph_test_def("Common", &[("value", f32_type())])];

        let error = local_shader_imports("shadowing", local, &shared_index).unwrap_err();
        assert!(
            error
                .downcast_inner_ref::<GeneratedTypeNameCollision>()
                .is_some(),
            "{error:#?}"
        );

        let message = format!("{error:#}");
        assert!(
            message.contains("'Common'") && message.contains("'shadowing'"),
            "{message}"
        );
    }

    /// A hoisted `ParameterBlock<SharedParams>` or push-constant struct may
    /// appear in the shader module solely through `Resources<'a>` or the
    /// push-block impls, with no local struct field referencing it.
    #[test]
    fn uniform_buffer_and_push_block_types_are_import_roots() {
        let shared = GeneratedTypeDefs {
            struct_defs: vec![
                graph_test_def("SharedParams", &[]),
                graph_test_def("SharedPush", &[]),
            ],
            enum_defs: vec![],
        };
        let shared_index = shared_test_index(&[("shared", shared)]);
        let resources = [RequiredResource {
            field_name: "params_buffer".into(),
            resource_type: RequiredResourceType::UniformBuffer(TypeId::new("SharedParams")),
        }];

        let defs = GeneratedTypeDefs::default();
        let uniform_only =
            shared_imports_for_shader("render", &defs, &resources, None, &shared_index).unwrap();
        let push_type = TypeId::new("SharedPush");
        let push_only =
            shared_imports_for_shader("render", &defs, &[], Some(&push_type), &shared_index)
                .unwrap();

        assert_eq!(import_paths(&uniform_only), ["super::shared::SharedParams"]);
        assert_eq!(import_paths(&push_only), ["super::shared::SharedPush"]);
    }

    /// `foo.compute.slang` emits `foo_compute.rs`, so the types of a shared
    /// `foo.slang` are hoisted into `foo.rs` and imported from there.
    #[test]
    fn compute_module_is_not_the_shared_module_of_the_same_base_name() {
        let type_to_module = HashMap::from([("Shared".to_string(), "foo".to_string())]);
        let mut defs = GeneratedTypeDefs {
            struct_defs: vec![
                graph_test_def("Params", &[("shared", struct_type("Shared"))]),
                graph_test_def("Shared", &[("value", f32_type())]),
            ],
            enum_defs: vec![],
        };

        let module_name = compute_module_name("foo");
        tag_source_modules(&mut defs, &type_to_module, &module_name);
        let shared_modules = collect_shared_modules(&[("foo".into(), defs.clone())]);
        let shared_index = TypeOwnerIndex::shared(&shared_modules).unwrap();
        let imports =
            shared_imports_for_shader(&module_name, &defs, &[], None, &shared_index).unwrap();

        assert_eq!(module_name, "foo_compute");
        assert_eq!(defs.struct_defs[1].source_module.as_deref(), Some("foo"));
        assert_eq!(import_paths(&imports), ["super::foo::Shared"]);
    }

    fn graph_test_split(
        defs: &[GeneratedStructDefinition],
        params: &[&str],
    ) -> eros::Result<Vec<GraphSplitDef>, GraphSplitErrors> {
        graph_split_defs(
            defs,
            &params.iter().map(|name| (*name).into()).collect(),
            &resource_bearing_types(defs),
            &mut defs.iter().map(|def| def.type_name.clone()).collect(),
        )
    }

    #[test]
    fn graph_analysis_keeps_shader_local_names_separate() {
        let shader_a = [
            graph_test_def("Params", &[("nested", struct_type("Local"))]),
            graph_test_def("Local", &[("value", f32_type())]),
        ];
        let shader_b = [
            graph_test_def("Params", &[("nested", struct_type("Local"))]),
            graph_test_def("Local", &[("image", sampled_handle())]),
        ];
        assert_eq!(graph_test_split(&shader_a, &["Params"]).unwrap().len(), 1);
        assert!(graph_test_split(&shader_b, &[]).unwrap().is_empty());
        assert!(graph_test_split(&shader_b, &["Params"]).is_err());
    }

    #[test]
    fn graph_nested_resources_are_transitive_and_order_independent() {
        let mut defs = vec![
            graph_test_def("Params", &[("outer", struct_type("Outer"))]),
            graph_test_def("Outer", &[("inner", struct_type("Inner"))]),
            graph_test_def("Inner", &[("image", sampled_handle())]),
        ];
        for _ in 0..2 {
            let error = graph_test_split(&defs, &["Params"])
                .err()
                .unwrap()
                .to_string();
            assert!(error.contains("field 'outer' nests resource"), "{error}");
            defs.reverse();
        }
    }

    #[test]
    fn graph_resource_arrays_cannot_escape_into_frame_data() {
        for ty in [
            GeneratedType::array(GeneratedType::array(struct_type("Inner"), 2), 3),
            GeneratedType::array(sampled_handle(), 2),
            GeneratedType::array(address(PointerAccess::ReadWrite, "Plain"), 2),
        ] {
            let defs = [
                graph_test_def("Params", &[("nested", ty.clone())]),
                graph_test_def("Inner", &[("image", sampled_handle())]),
                graph_test_def("Plain", &[("value", f32_type())]),
            ];
            assert!(graph_test_split(&defs, &["Params"]).is_err(), "{ty}");
        }
    }

    #[test]
    fn graph_generated_names_reject_collisions() {
        for name in ["ParamsData", "ParamsBindings", "ParamsInput"] {
            let defs = [
                graph_test_def(
                    "Params",
                    &[("value", f32_type()), ("image", sampled_handle())],
                ),
                graph_test_def(name, &[]),
            ];
            let error = graph_test_split(&defs, &["Params"])
                .err()
                .unwrap()
                .to_string();
            assert!(
                error.contains(name) && error.contains("collides"),
                "{error}"
            );
        }
    }

    #[test]
    fn graph_split_reports_collision_before_nested_resources() {
        let mut defs = vec![
            graph_test_def(
                "Params",
                &[
                    ("nested", struct_type("Inner")),
                    ("image", sampled_handle()),
                ],
            ),
            graph_test_def("Inner", &[("image", sampled_handle())]),
            graph_test_def("ParamsBindings", &[]),
        ];
        let error = graph_test_split(&defs, &["Params"])
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("ParamsBindings") && error.contains("collides"),
            "{error}"
        );

        defs.pop();
        let error = graph_test_split(&defs, &["Params"])
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("field 'nested' nests resource"), "{error}");
    }

    #[test]
    fn graph_user_padding_prefix_is_data_and_synthetic_padding_is_zeroed() {
        let mut def = graph_test_def(
            "Params",
            &[
                (
                    "_padding_hint",
                    GeneratedType::Scalar(generated_type::Scalar::U32),
                ),
                ("image", sampled_handle()),
            ],
        );
        def.fields
            .push(GeneratedStructFieldDefinition::padding(0, 4));
        let splits = graph_test_split(&[def], &["Params"]).unwrap();
        let block = splits[0].block();
        assert!(block.contains("pub _padding_hint: u32"));
        assert!(block.contains("_padding_hint: data._padding_hint"));
        assert!(block.contains("_padding_0: Default::default()"));
        assert!(!block.contains("pub _padding_0"));
    }

    #[test]
    fn graph_nested_resource_returns_a_source_qualified_error() {
        let defs = vec![
            graph_test_def("Params", &[("nested", struct_type("Inner"))]),
            graph_test_def("Inner", &[("image", sampled_handle())]),
        ];
        let data = ComputeShaderData {
            shader_name: "nested".into(),
            source_file_name: "nested.compute.slang".into(),
            defs: GeneratedTypeDefs {
                struct_defs: defs,
                ..Default::default()
            },
            required_resources: vec![],
            params_type_names: vec!["Params".into()],
            shader_impl: GeneratedComputeShaderImpl {
                shader_name: "nested".into(),
                shader_type_name: "Shader".into(),
                workgroup_size: [1; 3],
                push_constant_type_name: None,
                resources_texture_fields: vec![],
                resources_uniform_buffer_fields: vec![],
                resources_storage_texture_fields: vec![],
            },
        };
        let result = render_compute_shader_file(&data, &TypeOwnerIndex::default(), "crate");
        // the source file is context, which only the Debug format prints
        let error = format!("{:#?}", result.err().unwrap());
        assert!(
            error.contains("nested.compute.slang")
                && error.contains("field 'nested' nests resource"),
            "{error}"
        );
    }

    /// No fixture has a shader name long enough to reach the wrapped branch, so
    /// the width rule is pinned here instead.
    #[test]
    fn atlas_init_line_wraps_only_past_the_rustfmt_width() {
        let short = ShaderAtlasField {
            field_name: "sdf_2d".to_string(),
            type_prefix: "sdf_2d::".to_string(),
        };
        assert_eq!(
            short.init_line(),
            "            sdf_2d: sdf_2d::Shader::init(),",
        );

        let name = "wc_advect_and_transfer_pigment_compute";
        let long = ShaderAtlasField {
            field_name: name.to_string(),
            type_prefix: format!("{name}::"),
        };
        assert_eq!(
            long.init_line(),
            format!("            {name}:\n                {name}::Shader::init(),"),
        );

        for line in long.init_line().lines() {
            assert!(line.len() <= RUSTFMT_MAX_WIDTH, "too wide: {line}");
        }
    }

    /// The templates must emit rustfmt-clean rust. The snapshots record template
    /// output verbatim, so any drift here makes them disagree with the formatted
    /// files committed by an example crate.
    #[cfg(not(windows))]
    #[test]
    fn generated_rust_source_is_rustfmt_clean() {
        // rustfmt walks into each `mod` declaration on its own, so passing the
        // crate roots covers every generated file exactly once
        fn collect_module_roots(dir: &Path) -> Vec<PathBuf> {
            let mut roots: Vec<PathBuf> = std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension() == Some(std::ffi::OsStr::new("rs")))
                .collect();
            roots.sort();
            roots
        }

        for fixture in ["shaders", "alignment"] {
            let tmp_dir_path =
                std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));

            let config = Config {
                generate_rust_source: true,
                rust_source_dir: tmp_dir_path.join("src"),
                shaders_source_dir: manifest_path(["fixtures", fixture]),
                compiled_shaders_dir: tmp_dir_path.join(relative_path(["shaders", "compiled"])),
                import_root: "crate".to_string(),
                optimization: OptimizationLevel::High,
            };

            write_precompiled_shaders(&config).unwrap();

            let rust_files = collect_module_roots(&tmp_dir_path.join("src"));
            assert!(
                !rust_files.is_empty(),
                "fixtures/{fixture} generated no rust — the check below would pass \
                 vacuously",
            );

            // The temp dir is outside the repo, so rustfmt does not find the root
            // rustfmt.toml. That file sets the edition and nothing else.
            let output = std::process::Command::new("rustfmt")
                .args(["--check", "--edition", "2024"])
                .args(&rust_files)
                .output()
                .expect("failed to run rustfmt");

            std::fs::remove_dir_all(&tmp_dir_path).unwrap();

            assert!(
                output.status.success(),
                "fixtures/{fixture} generated rust that rustfmt would reformat:\n{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn compiled_dir_is_regenerated_only_after_every_compile_succeeds() {
        fn copy_dir(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let dest = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy_dir(&entry.path(), &dest);
                } else {
                    std::fs::copy(entry.path(), dest).unwrap();
                }
            }
        }

        // name -> content hash, for catching a half-replaced directory
        fn contents(dir: &Path) -> BTreeMap<String, u64> {
            use std::hash::{DefaultHasher, Hash, Hasher};

            let Ok(entries) = std::fs::read_dir(dir) else {
                return BTreeMap::new();
            };
            entries
                .map(|entry| {
                    let entry = entry.unwrap();
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let mut hasher = DefaultHasher::new();
                    std::fs::read(entry.path()).unwrap().hash(&mut hasher);
                    (name, hasher.finish())
                })
                .collect()
        }

        let tmp_dir_path =
            std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        let source_dir = tmp_dir_path.join("source");
        copy_dir(&manifest_path(["fixtures", "shaders"]), &source_dir);

        let compiled_dir = tmp_dir_path.join(relative_path(["shaders", "compiled"]));
        let config = Config {
            generate_rust_source: false,
            rust_source_dir: tmp_dir_path.join("src"),
            shaders_source_dir: source_dir.clone(),
            compiled_shaders_dir: compiled_dir.clone(),
            import_root: "crate".to_string(),
            optimization: OptimizationLevel::High,
        };

        write_precompiled_shaders(&config).unwrap();
        let baseline = contents(&compiled_dir);
        assert!(
            !baseline.is_empty(),
            "the fixture produced no compiled output — the asserts below would \
             pass vacuously",
        );

        // An output whose shader is gone does not survive a clean run.
        let orphan = compiled_dir.join("removed_shader.vert.spv");
        std::fs::write(&orphan, b"stale").unwrap();
        write_precompiled_shaders(&config).unwrap();
        assert!(!orphan.exists(), "orphaned output survived a clean run");
        assert_eq!(contents(&compiled_dir), baseline);

        // A shader that cannot compile aborts before anything is deleted.
        let broken = source_dir.join("broken.shader.slang");
        std::fs::write(&broken, "this is not valid slang").unwrap();
        let error = write_precompiled_shaders(&config)
            .expect_err("a shader that cannot compile must fail the run");
        let debug = format!("{error:#?}");
        assert!(debug.contains("Compile shaders in"), "{debug}");
        let Ok(failed) = error.narrow::<ShaderReflectionFailed, _>() else {
            panic!("a slang failure must classify as ShaderReflectionFailed: {debug}");
        };
        assert_eq!(failed.shader, "broken.shader.slang");
        assert!(
            failed
                .downcast_ref::<mltrs_slang_reflection::SlangError>()
                .is_some(),
            "{failed:?}"
        );
        assert_eq!(
            contents(&compiled_dir),
            baseline,
            "a failed compile must leave the previous outputs untouched",
        );

        std::fs::remove_dir_all(&tmp_dir_path).unwrap();
    }

    #[test]
    fn readback_excludes_resource_types_transitively() {
        let mut defs = GeneratedTypeDefs::default();
        for (name, ty) in [
            ("Outer", struct_type("Nested")),
            ("Nested", address(PointerAccess::ReadWrite, "Data")),
            ("Handle", sampled_handle()),
            ("Unknown", struct_type("Unsupported")),
            ("Data", GeneratedType::Scalar(generated_type::Scalar::U32)),
            ("DataOuter", struct_type("Data")),
            ("EnumOuter", enum_type("Mode")),
        ] {
            let mut field = GeneratedStructFieldDefinition::new("value".into(), ty);
            field.offset = Some(0);
            field.size = Some(4);
            defs.struct_defs.push(GeneratedStructDefinition::gpu_layout(
                name.into(),
                vec![field],
                Some(Alignment::Std430 {
                    struct_alignment: 4,
                }),
                Some(4),
            ));
        }
        mark_readable_structs(&mut defs);
        let readable: Vec<_> = defs
            .struct_defs
            .iter()
            .filter(|def| def.gpu_read)
            .map(|def| def.type_name.as_str())
            .collect();
        assert_eq!(readable, ["Data", "DataOuter", "EnumOuter"]);
    }

    #[test]
    fn readback_accepts_packed_vec3_fields_but_excludes_vec3_arrays() {
        let mut defs = GeneratedTypeDefs::default();
        let vec3 = || GeneratedType::Glam(GlamType::Vec3);
        for (name, ty, field_size, size) in [
            ("Outer", struct_type("Float3"), 16, 16),
            ("Array", GeneratedType::array(vec3(), 2), 32, 32),
            ("Float3", vec3(), 12, 16),
            // a Vec3 field whose reflected extent includes its trailing pad
            ("PaddedFloat3", vec3(), 16, 16),
            ("Float4", GeneratedType::Glam(GlamType::Vec4), 16, 16),
        ] {
            let mut field = GeneratedStructFieldDefinition::new("value".into(), ty);
            field.offset = Some(0);
            field.size = Some(field_size);
            defs.struct_defs.push(GeneratedStructDefinition::gpu_layout(
                name.into(),
                vec![field],
                Some(Alignment::Std430 {
                    struct_alignment: 16,
                }),
                Some(size),
            ));
        }
        mark_readable_structs(&mut defs);
        let readable: Vec<_> = defs
            .struct_defs
            .iter()
            .filter(|def| def.gpu_read)
            .map(|def| def.type_name.as_str())
            .collect();
        assert_eq!(readable, ["Outer", "Float3", "Float4"]);
    }

    #[test]
    fn readback_decodes_packed_vec3_and_zeroes_padding() {
        let mut position = GeneratedStructFieldDefinition::new(
            "position".into(),
            GeneratedType::Glam(GlamType::Vec3),
        );
        position.offset = Some(0);
        position.size = Some(12);
        let mut id = GeneratedStructFieldDefinition::new(
            "id".into(),
            GeneratedType::Scalar(generated_type::Scalar::U32),
        );
        id.offset = Some(16);
        id.size = Some(4);
        let def = GeneratedStructDefinition::gpu_layout(
            "Point".into(),
            vec![
                position,
                GeneratedStructFieldDefinition::padding(0, 4),
                id,
                GeneratedStructFieldDefinition::padding(1, 12),
            ],
            Some(Alignment::Std430 {
                struct_alignment: 16,
            }),
            Some(32),
        );

        assert_eq!(
            def.read_fields(),
            [
                "position: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[0..12])?),",
                "_padding_0: [0; 4],",
                "id: GPURead::read_gpu(&bytes[16..20])?,",
                "_padding_1: [0; 12],",
            ],
        );
    }

    #[test]
    #[should_panic(expected = "field 'mode' has reflected offset 6")]
    fn rust_placement_checks_enum_tag_alignment() {
        let enum_field = GeneratedStructFieldDefinition::new("mode".into(), enum_type("Mode"));

        check_rust_placeable(&enum_field, 6);
    }

    #[test]
    #[should_panic(expected = "field 'uv' has reflected offset 2")]
    fn rust_placement_rejects_offsets_misaligned_for_the_glam_type() {
        let vec2 =
            GeneratedStructFieldDefinition::new("uv".into(), GeneratedType::Glam(GlamType::Vec2));

        check_rust_placeable(&vec2, 2);
    }

    /// Vec2's GPU alignment is 8, but glam::Vec2 aligns to 4, so an offset that
    /// is only a multiple of 4 is still placeable in Rust.
    #[test]
    fn rust_placement_uses_the_emitted_glam_alignment() {
        let vec2 =
            GeneratedStructFieldDefinition::new("uv".into(), GeneratedType::Glam(GlamType::Vec2));

        check_rust_placeable(&vec2, 4);
    }

    // Tests for std140 and std430 alignment edge cases
    #[cfg(not(windows))]
    #[test]
    fn alignment_tests() {
        let tmp_prefix = format!("shader-test-{}", uuid::Uuid::new_v4());
        let tmp_dir_path = std::env::temp_dir().join(tmp_prefix);

        let config = Config {
            generate_rust_source: true,
            rust_source_dir: tmp_dir_path.join("src"),
            shaders_source_dir: manifest_path(["fixtures", "alignment"]),
            compiled_shaders_dir: tmp_dir_path.join(relative_path(["shaders", "compiled"])),
            import_root: "crate".to_string(),
            optimization: OptimizationLevel::High,
        };

        write_precompiled_shaders(&config).unwrap();

        // Run cargo check on the generated code to verify it compiles
        // this is primarily to test the generated const layout assertions
        {
            use std::fmt::Write;

            let check_crate = manifest_path(["fixtures", "check_crate"]);
            let check_crate_src = check_crate.join("src/generated");
            let check_crate_shaders = check_crate.join("shaders/compiled");

            std::fs::create_dir_all(&check_crate_src).unwrap();
            std::fs::create_dir_all(&check_crate_shaders).unwrap();

            // Copy .rs files and build mod.rs
            let mut mod_contents = String::new();
            let shader_atlas_dir = tmp_dir_path.join("src/generated/shader_atlas");
            let mut atlas_entries: Vec<_> = std::fs::read_dir(&shader_atlas_dir)
                .unwrap()
                .map(|entry| entry.unwrap())
                .collect();
            atlas_entries.sort_by_key(|entry| entry.file_name());
            for entry in atlas_entries {
                if entry.path().extension() == Some(std::ffi::OsStr::new("rs")) {
                    let filename = entry.file_name();
                    std::fs::copy(entry.path(), check_crate_src.join(&filename)).unwrap();
                    let mod_name = filename.to_str().unwrap().strip_suffix(".rs").unwrap();
                    writeln!(mod_contents, "pub mod {};", mod_name).unwrap();
                }
            }
            std::fs::write(check_crate_src.join("mod.rs"), mod_contents).unwrap();

            // Copy compiled shader files (.json and .spv)
            let compiled_dir = tmp_dir_path.join("shaders/compiled");
            for entry in std::fs::read_dir(&compiled_dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "json" || e == "spv") {
                    std::fs::copy(&path, check_crate_shaders.join(entry.file_name())).unwrap();
                }
            }

            // Compile layout assertions and execute generated readback regressions.
            let output = std::process::Command::new("cargo")
                .args(["test", "--lib", "readback_tests::"])
                .current_dir(&check_crate)
                .output()
                .expect("failed to run fixture cargo test");

            // Cleanup before asserting (so we don't leave files on failure)
            std::fs::remove_dir_all(&check_crate_src).unwrap();
            std::fs::remove_dir_all(&check_crate_shaders).unwrap();

            assert!(
                output.status.success(),
                "generated code fixture failed:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }

        insta::glob!(&tmp_dir_path, "**/*.{rs,json}", |tmp_path| {
            let relative_path = tmp_path.strip_prefix(&tmp_dir_path).unwrap();

            let info = serde_json::json!({
                "relative_path": &relative_path
            });

            let content = std::fs::read_to_string(tmp_path).unwrap();

            insta::with_settings!({ info => &info, omit_expression => true }, {
                insta::assert_snapshot!(content);
            });
        });
    }

    // glam::Mat3/Mat2 have no interior column-stride padding, so they can never
    // match the GPU layout of a float3x3/float2x2 in a parameter block; the codegen
    // must reject them rather than emit silently wrong data.
    #[test]
    #[should_panic(expected = "matrix field 'bad' not supported in parameter blocks")]
    fn small_matrix_fields_are_rejected() {
        let field = StructField::Matrix(MatrixStructField {
            field_name: "bad".to_string(),
            binding: Binding::Uniform(OffsetSizeBinding {
                offset: 0,
                size: 48,
            }),
            row_count: 3,
            column_count: 3,
            element_type: VectorElementType::Scalar(ScalarVectorElementType {
                scalar_type: ScalarType::Float32,
            }),
        });

        gather_struct_defs(&field, &mut GeneratedTypeDefs::default(), None);
    }

    // an example of incorrect generated code that we should catch
    fn dropped_field_occupying_bytes() -> StructField {
        StructField::Resource(ResourceStructField {
            field_name: "dropped".to_string(),
            binding: Binding::Uniform(OffsetSizeBinding { offset: 0, size: 8 }),
            resource_shape: ResourceShape::Texture2D,
            result_type: ResourceResultType::Scalar(ScalarResultType {
                scalar_type: ScalarType::Float32,
            }),
        })
    }

    #[test]
    #[should_panic(expected = "field 'dropped' occupies bytes in the GPU struct")]
    fn std140_rejects_dropping_a_field_that_occupies_bytes() {
        let field = dropped_field_occupying_bytes();
        generate_std140_struct_fields(&[field], &mut GeneratedTypeDefs::default());
    }

    #[test]
    #[should_panic(expected = "field 'dropped' occupies bytes in the GPU struct")]
    fn std430_rejects_dropping_a_field_that_occupies_bytes() {
        let field = dropped_field_occupying_bytes();
        generate_std430_struct_fields(&[field], &mut GeneratedTypeDefs::default());
    }

    /// The `(member index, byte offset)` pairs that SPIR-V decorates a struct type
    /// with, sorted by member. This is the *emitted* layout, as opposed to the
    /// reflected layout pinned by the generated `offset_of!` asserts.
    #[cfg(not(windows))]
    fn member_offsets(module: &rspirv::dr::Module, struct_id: u32) -> Vec<(u32, u32)> {
        use rspirv::dr::Operand;
        use rspirv::spirv::{Decoration, Op};

        let mut offsets: Vec<(u32, u32)> = module
            .annotations
            .iter()
            .filter(|inst| inst.class.opcode == Op::MemberDecorate)
            .filter_map(|inst| match inst.operands.as_slice() {
                [
                    Operand::IdRef(target),
                    Operand::LiteralBit32(member),
                    Operand::Decoration(Decoration::Offset),
                    Operand::LiteralBit32(offset),
                ] if *target == struct_id => Some((*member, *offset)),
                _ => None,
            })
            .collect();
        offsets.sort_unstable();
        offsets
    }

    /// The type ids of a struct type's members, in declaration order.
    #[cfg(not(windows))]
    fn member_type_ids(module: &rspirv::dr::Module, struct_id: u32) -> Vec<u32> {
        use rspirv::dr::Operand;
        use rspirv::spirv::Op;

        module
            .types_global_values
            .iter()
            .find(|inst| inst.class.opcode == Op::TypeStruct && inst.result_id == Some(struct_id))
            .expect("struct type not found")
            .operands
            .iter()
            .map(|operand| match operand {
                Operand::IdRef(id) => *id,
                _ => unreachable!("struct member operands are type ids"),
            })
            .collect()
    }

    /// Pins the SPIR-V layout of Std430DataLayout pointer pointees. The generated
    /// Rust structs assert the *reflected* offsets; this test asserts the *emitted*
    /// offsets match them, closing the loop that reflection alone cannot close (the
    /// pointer's own element_type_layout() misreports layout-annotated pointees).
    /// This is the regression guard for slang upgrades changing pointer layout.
    #[cfg(not(windows))]
    #[test]
    fn pointer_pointee_spirv_layout() {
        use rspirv::dr::Operand;
        use rspirv::spirv::{Decoration, Op, StorageClass};

        let search_path = manifest_path(["fixtures", "alignment"]);
        let reflected = prepare_reflected_shader(
            "pointer_pointee_layout.shader.slang",
            search_path.to_str().unwrap(),
        )
        .unwrap();

        let module = rspirv::dr::load_bytes(&reflected.vertex_shader.shader_bytecode)
            .expect("failed to parse SPIR-V");

        // the PhysicalStorageBuffer pointer type identifies the pointee struct
        let (ptr_type_id, pointee_struct_id) = module
            .types_global_values
            .iter()
            .find_map(|inst| {
                if inst.class.opcode != Op::TypePointer {
                    return None;
                }
                match inst.operands.as_slice() {
                    [
                        Operand::StorageClass(StorageClass::PhysicalStorageBuffer),
                        Operand::IdRef(pointee),
                    ] => Some((inst.result_id.unwrap(), *pointee)),
                    _ => None,
                }
            })
            .expect("no PhysicalStorageBuffer pointer type in SPIR-V");

        let member_offsets = |struct_id: u32| member_offsets(&module, struct_id);

        // HostileData under std430 (see pointer_pointee_layout.shader.slang)
        assert_eq!(
            member_offsets(pointee_struct_id),
            vec![
                (0, 0),
                (1, 12),
                (2, 16),
                (3, 32),
                (4, 48),
                (5, 80),
                (6, 88),
                (7, 104)
            ],
        );

        // pointer indexing stride == std430 struct size
        let array_stride = module
            .annotations
            .iter()
            .filter(|inst| inst.class.opcode == Op::Decorate)
            .find_map(|inst| match inst.operands.as_slice() {
                [
                    Operand::IdRef(target),
                    Operand::Decoration(Decoration::ArrayStride),
                    Operand::LiteralBit32(stride),
                ] if *target == ptr_type_id => Some(*stride),
                _ => None,
            })
            .expect("no ArrayStride on the PhysicalStorageBuffer pointer type");
        assert_eq!(array_stride, 112);

        // nested pointee structs: InnerA (member 4), InnerB (member 6)
        let member_types = member_type_ids(&module, pointee_struct_id);
        // natural layout would put InnerA.v at 4
        assert_eq!(member_offsets(member_types[4]), vec![(0, 0), (1, 16)]);
        assert_eq!(member_offsets(member_types[6]), vec![(0, 0), (1, 8)]);
    }

    /// Vertex pulling reads `float3`-bearing vertex structs through
    /// `ImmutableAddr<T>`. Pins the emitted std430 offsets and pointer strides
    /// of the three tricky shapes in vertex_pulling_float3.shader.slang; the
    /// generated `offset_of!` / `size_of` asserts pin the Rust side of the same
    /// numbers when `alignment_tests` compiles the check crate.
    #[cfg(not(windows))]
    #[test]
    fn vertex_pulling_float3_spirv_layout() {
        use rspirv::dr::Operand;
        use rspirv::spirv::{Decoration, Op, StorageClass};

        let search_path = manifest_path(["fixtures", "alignment"]);
        let reflected = prepare_reflected_shader(
            "vertex_pulling_float3.shader.slang",
            search_path.to_str().unwrap(),
        )
        .unwrap();
        assert!(
            reflected
                .reflection_json
                .vertex_entry_point
                .declares_draw_index()
        );

        let module = rspirv::dr::load_bytes(&reflected.vertex_shader.shader_bytecode)
            .expect("failed to parse SPIR-V");

        let struct_ids: Vec<u32> = module
            .types_global_values
            .iter()
            .filter(|inst| inst.class.opcode == Op::TypeStruct)
            .map(|inst| inst.result_id.unwrap())
            .collect();
        let array_stride = |target_id: u32| {
            module
                .annotations
                .iter()
                .filter(|inst| inst.class.opcode == Op::Decorate)
                .find_map(|inst| match inst.operands.as_slice() {
                    [
                        Operand::IdRef(target),
                        Operand::Decoration(Decoration::ArrayStride),
                        Operand::LiteralBit32(stride),
                    ] if *target == target_id => Some(*stride),
                    _ => None,
                })
                .expect("no ArrayStride on a PhysicalStorageBuffer pointer type")
        };

        // (member offsets, pointer stride) of every struct-pointee BDA pointer
        let mut pointee_layouts: Vec<(Vec<(u32, u32)>, u32)> = module
            .types_global_values
            .iter()
            .filter(|inst| inst.class.opcode == Op::TypePointer)
            .filter_map(|inst| match inst.operands.as_slice() {
                [
                    Operand::StorageClass(StorageClass::PhysicalStorageBuffer),
                    Operand::IdRef(pointee),
                ] if struct_ids.contains(pointee) => Some((
                    member_offsets(&module, *pointee),
                    array_stride(inst.result_id.unwrap()),
                )),
                _ => None,
            })
            .collect();
        pointee_layouts.sort();

        assert_eq!(
            pointee_layouts,
            vec![
                // TailVertex: the float tail-packs into the float3's pad
                (vec![(0, 0), (1, 12)], 16),
                // PairVertex and WideVertex: the second member aligns to 16
                (vec![(0, 0), (1, 16)], 32),
                (vec![(0, 0), (1, 16)], 32),
            ],
        );
    }

    /// The pointer-chain twin of `pointer_pointee_spirv_layout`: a pointer
    /// member *inside* a Std430DataLayout pointee must get a correct 8-byte
    /// Offset, and both pointer types must carry their pointee's std430 size
    /// as ArrayStride.
    #[cfg(not(windows))]
    #[test]
    fn nested_pointer_spirv_layout() {
        use rspirv::dr::Operand;
        use rspirv::spirv::{Decoration, Op, StorageClass};

        let search_path = manifest_path(["fixtures", "alignment"]);
        let reflected =
            prepare_reflected_shader("nested_pointer.shader.slang", search_path.to_str().unwrap())
                .unwrap();

        let module = rspirv::dr::load_bytes(&reflected.vertex_shader.shader_bytecode)
            .expect("failed to parse SPIR-V");

        // the struct-pointee PhysicalStorageBuffer pointer types: →NestedSlot
        // and →NestedInner (access chains also emit member-typed BDA pointers)
        let struct_ids: Vec<u32> = module
            .types_global_values
            .iter()
            .filter(|inst| inst.class.opcode == Op::TypeStruct)
            .map(|inst| inst.result_id.unwrap())
            .collect();
        let psb_pointers: Vec<(u32, u32)> = module
            .types_global_values
            .iter()
            .filter(|inst| inst.class.opcode == Op::TypePointer)
            .filter_map(|inst| match inst.operands.as_slice() {
                [
                    Operand::StorageClass(StorageClass::PhysicalStorageBuffer),
                    Operand::IdRef(pointee),
                ] if struct_ids.contains(pointee) => Some((inst.result_id.unwrap(), *pointee)),
                _ => None,
            })
            .collect();
        assert_eq!(
            psb_pointers.len(),
            2,
            "expected two struct BDA pointer types"
        );

        // NestedSlot is the pointee whose first member is itself a BDA pointer
        let ptr_type_ids: Vec<u32> = psb_pointers.iter().map(|(id, _)| *id).collect();
        let (slot, inner) = {
            let is_outer = |&(_, pointee): &&(u32, u32)| {
                ptr_type_ids.contains(&member_type_ids(&module, *pointee)[0])
            };
            let outer = psb_pointers
                .iter()
                .find(is_outer)
                .expect("no outer pointee");
            let inner = psb_pointers.iter().find(|p| p != &outer).unwrap();
            (*outer, *inner)
        };

        // NestedSlot: item at 0 (the load-bearing 8-byte pointer member), tag at 8
        assert_eq!(member_offsets(&module, slot.1), vec![(0, 0), (1, 8)]);
        // NestedInner: v at 0, w at 12
        assert_eq!(member_offsets(&module, inner.1), vec![(0, 0), (1, 12)]);

        // pointer indexing stride == std430 struct size, at both levels
        let array_stride = |target_id: u32| {
            module
                .annotations
                .iter()
                .filter(|inst| inst.class.opcode == Op::Decorate)
                .find_map(|inst| match inst.operands.as_slice() {
                    [
                        Operand::IdRef(target),
                        Operand::Decoration(Decoration::ArrayStride),
                        Operand::LiteralBit32(stride),
                    ] if *target == target_id => Some(*stride),
                    _ => None,
                })
                .expect("no ArrayStride on a PhysicalStorageBuffer pointer type")
        };
        assert_eq!(array_stride(slot.0), 16);
        assert_eq!(array_stride(inner.0), 16);
    }

    /// The id of the struct type behind a module's `PushConstant` variable.
    #[cfg(not(windows))]
    fn push_constant_block_struct_id(module: &rspirv::dr::Module) -> rspirv::spirv::Word {
        use rspirv::dr::Operand;
        use rspirv::spirv::{Op, StorageClass};

        let push_constant_ptr_type = module
            .types_global_values
            .iter()
            .find_map(|inst| match (inst.class.opcode, inst.operands.first()) {
                (Op::Variable, Some(Operand::StorageClass(StorageClass::PushConstant))) => {
                    inst.result_type
                }
                _ => None,
            })
            .expect("no PushConstant variable in SPIR-V");

        module
            .types_global_values
            .iter()
            .find(|inst| {
                inst.class.opcode == Op::TypePointer
                    && inst.result_id == Some(push_constant_ptr_type)
            })
            .and_then(|inst| match inst.operands.as_slice() {
                [
                    Operand::StorageClass(StorageClass::PushConstant),
                    Operand::IdRef(pointee),
                ] => Some(*pointee),
                _ => None,
            })
            .expect("the PushConstant variable's type is not a pointer to a block")
    }

    /// The push-block twin of `pointer_pointee_spirv_layout`. Reflection reporting
    /// std430 and slang *emitting* std430 are two different claims: the generated
    /// `offset_of!` asserts only pin the first, since they are generated from the
    /// same reflection that they would agree with. A std140-shaped emission would
    /// round `DrawInner` up to 16 and shift every member after it.
    #[cfg(not(windows))]
    #[test]
    fn push_constant_spirv_layout() {
        let search_path = manifest_path(["fixtures", "alignment"]);
        let reflected =
            prepare_reflected_shader("push_constants.shader.slang", search_path.to_str().unwrap())
                .unwrap();

        // the fragment stage is the one that reads every member of the block
        let module = rspirv::dr::load_bytes(&reflected.fragment_shader.shader_bytecode)
            .expect("failed to parse SPIR-V");

        let block_struct_id = push_constant_block_struct_id(&module);

        // DrawConstants under std430 (see push_constants.shader.slang)
        assert_eq!(
            member_offsets(&module, block_struct_id),
            vec![(0, 0), (1, 8), (2, 16), (3, 24), (4, 32)],
        );

        // the nested struct is the std430/std140 discriminator: std140 would give
        // it size 16 and push `tail` from 24 to 32
        let member_types = member_type_ids(&module, block_struct_id);
        assert_eq!(member_offsets(&module, member_types[2]), vec![(0, 0)]);
    }

    /// The compute twin of `push_constant_spirv_layout`. The graphics test cannot
    /// pin the compute compilation path's std430 lowering: the two stages are
    /// separate slang compilations.
    #[cfg(not(windows))]
    #[test]
    fn push_constant_compute_spirv_layout() {
        let search_path = manifest_path(["fixtures", "alignment"]);
        let reflected = prepare_reflected_compute_shader(
            "push_constants.compute.slang",
            search_path.to_str().unwrap(),
        )
        .unwrap();

        let module = rspirv::dr::load_bytes(&reflected.compute_shader.shader_bytecode)
            .expect("failed to parse SPIR-V");

        let block_struct_id = push_constant_block_struct_id(&module);

        // DispatchConstants under std430 (see push_constants.compute.slang)
        assert_eq!(
            member_offsets(&module, block_struct_id),
            vec![(0, 0), (1, 8), (2, 16), (3, 24), (4, 32), (5, 48)],
        );

        // the nested struct is the std430/std140 discriminator: std140 would give
        // it size 16 and push `tail` from 32 to 48
        let member_types = member_type_ids(&module, block_struct_id);
        assert_eq!(member_offsets(&module, member_types[3]), vec![(0, 0)]);
    }

    // A bare `T*` pointee uses slang's natural layout, which codegen would
    // silently mis-generate as std430; the reflection hard error is the only
    // guard, so it gets its own pin. The fixture lives in a temp dir because
    // every shader in shaders/test must compile.
    #[cfg(not(windows))]
    #[test]
    fn default_layout_pointer_is_rejected() {
        let tmp_dir = std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let source = r#"#language slang 2026

module default_layout_pointer;

struct Item {
    float4 value;
}

struct Params {
    Item* items;
}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return params.items[id].value;
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        std::fs::write(tmp_dir.join("default_layout_pointer.shader.slang"), source).unwrap();

        let result = prepare_reflected_shader(
            "default_layout_pointer.shader.slang",
            tmp_dir.to_str().unwrap(),
        );

        std::fs::remove_dir_all(&tmp_dir).ok();

        let err = match result {
            Ok(_) => panic!("a default-layout pointer field must be rejected"),
            Err(err) => err,
        };
        let message = format!("{err:#}");
        assert!(
            message.contains("Std430DataLayout") && message.contains("Addr<"),
            "unexpected error message: {message}"
        );
    }

    // Pointee fields embed inline in the reflection JSON, so a pointer cycle
    // cannot be represented; reflection must reject it rather than recurse
    // forever.
    #[cfg(not(windows))]
    #[test]
    fn pointer_cycle_is_rejected() {
        let tmp_dir = std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let source = r#"#language slang 2026

module pointer_cycle;

struct Node {
    LayoutPtr<Node, Std430DataLayout> next;
    float value;
}

struct Params {
    LayoutPtr<Node, Std430DataLayout> head;
}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(params.head[0].next[0].value);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        std::fs::write(tmp_dir.join("pointer_cycle.shader.slang"), source).unwrap();

        let result =
            prepare_reflected_shader("pointer_cycle.shader.slang", tmp_dir.to_str().unwrap());

        std::fs::remove_dir_all(&tmp_dir).ok();

        let err = match result {
            Ok(_) => panic!("a pointer cycle must be rejected"),
            Err(err) => err,
        };
        let message = format!("{err:#}");
        assert!(
            message.contains("pointee chain"),
            "unexpected error message: {message}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn structured_buffer_is_rejected() {
        let tmp_dir = std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let source = r#"#language slang 2026

module structured_buffer;

struct Item {
    float4 value;
}

struct Params {
    StructuredBuffer<Item> items;
}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return params.items[id].value;
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        std::fs::write(tmp_dir.join("structured_buffer.shader.slang"), source).unwrap();

        let result =
            prepare_reflected_shader("structured_buffer.shader.slang", tmp_dir.to_str().unwrap());

        std::fs::remove_dir_all(&tmp_dir).ok();

        let err = match result {
            Ok(_) => panic!("a StructuredBuffer field must be rejected"),
            Err(err) => err,
        };
        let message = format!("{err:#}");
        assert!(
            message.contains("StructuredBuffer") && message.contains("BDA pointer"),
            "unexpected error message: {message}"
        );
    }

    // Access.Immutable is only sound with the ImmutableBufferHandle allocation
    // kind, so reflection must map it to its own PointerAccess variant rather
    // than falling through to ReadWrite (which would happen silently if slang's
    // full_name() stopped printing the Access generic arg as `Access.Immutable`).
    #[cfg(not(windows))]
    #[test]
    fn immutable_pointer_is_reflected() {
        let tmp_dir = std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let source = r#"#language slang 2026

module immutable_pointer;

struct Item {
    float4 value;
}

struct Params {
    Ptr<Item, Access.Immutable, AddressSpace.Device, Std430DataLayout> items;
}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return params.items[id].value;
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        std::fs::write(tmp_dir.join("immutable_pointer.shader.slang"), source).unwrap();

        let result =
            prepare_reflected_shader("immutable_pointer.shader.slang", tmp_dir.to_str().unwrap());

        std::fs::remove_dir_all(&tmp_dir).ok();

        let reflected = result.expect("an Access.Immutable pointer field must be accepted");
        let block = only_parameter_block(&reflected);
        let access = block
            .element_type
            .fields
            .iter()
            .find_map(|field| match field {
                StructField::Pointer(ptr) if ptr.field_name == "items" => Some(ptr.access),
                _ => None,
            })
            .expect("pointer field 'items' not reflected");
        assert_eq!(access, PointerAccess::Immutable);
    }

    // Slang lays an enum out as its tag type, so an enum field's *layout* kind is
    // Scalar and reflection would silently degrade it to a bare uint. This pins
    // the declared-type lookup that recovers the enum, including a non-contiguous
    // case list (which is what makes the values worth carrying at all).
    #[cfg(not(windows))]
    #[test]
    fn enum_field_is_reflected() {
        let tmp_dir = std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let source = r#"#language slang 2026

module enum_field;

enum Mode : uint {
    First = 0,
    Skipped = 7,
}

struct Params {
    float scale;
    Mode mode;
}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(params.scale, 0.0, 0.0, 1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    if (params.mode == Mode.Skipped) {
        return float4(0.0);
    }
    return float4(1.0);
}
"#;
        std::fs::write(tmp_dir.join("enum_field.shader.slang"), source).unwrap();

        let result = prepare_reflected_shader("enum_field.shader.slang", tmp_dir.to_str().unwrap());

        std::fs::remove_dir_all(&tmp_dir).ok();

        let reflected = result.expect("an enum field must be accepted");
        let block = only_parameter_block(&reflected);
        let enum_field = block
            .element_type
            .fields
            .iter()
            .find_map(|field| match field {
                StructField::Enum(e) if e.field_name == "mode" => Some(e),
                _ => None,
            })
            .expect("enum field 'mode' not reflected");

        assert_eq!(enum_field.enum_type.type_name, "Mode");
        assert_eq!(enum_field.enum_type.tag_type, EnumTagType::Uint32);
        assert_eq!(
            enum_field.enum_type.cases,
            vec![
                EnumCase {
                    name: "First".to_string(),
                    value: 0
                },
                EnumCase {
                    name: "Skipped".to_string(),
                    value: 7
                },
            ]
        );
        // the enum still occupies exactly its tag type's 4 bytes, right after the float
        let Binding::Uniform(binding) = &enum_field.binding else {
            panic!("enum field must have a uniform binding");
        };
        assert_eq!((binding.offset, binding.size), (4, 4));
    }

    // An array field's declared type is an Array whose *element* is the enum, so
    // the enum guard doesn't fire and it falls through to the array path. The
    // element's layout is its tag's (a scalar), which the vec4-only array gate
    // rejects. Pinned because the failure mode if it ever changes is a silent
    // degrade to [u32; N], not a panic.
    #[cfg(not(windows))]
    #[test]
    fn enum_arrays_are_rejected() {
        let tmp_dir = std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let source = r#"#language slang 2026

module enum_array;

enum Mode : uint {
    First = 0,
    Second = 1,
}

struct Params {
    Mode modes[4];
}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(float(uint(params.modes[0])), 0.0, 0.0, 1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        std::fs::write(tmp_dir.join("enum_array.shader.slang"), source).unwrap();

        let result = prepare_reflected_shader("enum_array.shader.slang", tmp_dir.to_str().unwrap());

        std::fs::remove_dir_all(&tmp_dir).ok();

        let err = match result {
            Ok(_) => panic!("an array of enums must be rejected"),
            Err(err) => err,
        };
        let message = format!("{err:#}");
        assert!(
            message.contains("array field 'modes'")
                && message.contains("only float4/int4/uint4 element arrays are supported"),
            "unexpected error message: {message}"
        );
    }

    /// The first global parameter of a reflected shader, which every caller here
    /// declares as a `ParameterBlock`.
    #[cfg(not(windows))]
    fn only_parameter_block(reflected: &ReflectedShader) -> &ParameterBlockGlobalParameter {
        match &reflected.reflection_json.global_parameters[0] {
            GlobalParameter::ParameterBlock(block) => block,
            GlobalParameter::PushConstant(push) => {
                panic!(
                    "expected a ParameterBlock global, got push block '{}'",
                    push.parameter_name
                )
            }
        }
    }

    /// Compiles an inline shader that is expected to be rejected, and returns the
    /// rendered error. The fixture lives in a temp dir because every shader in
    /// shaders/test must compile.
    #[cfg(not(windows))]
    fn reflect_rejected_shader(module_name: &str, source: &str) -> String {
        let tmp_dir = std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let file_name = format!("{module_name}.shader.slang");
        std::fs::write(tmp_dir.join(&file_name), source).unwrap();

        let result = prepare_reflected_shader(&file_name, tmp_dir.to_str().unwrap());

        std::fs::remove_dir_all(&tmp_dir).ok();

        match result {
            Ok(_) => panic!("'{module_name}' must be rejected"),
            Err(err) => format!("{err:#}"),
        }
    }

    /// The compute twin of [`reflect_rejected_shader`].
    #[cfg(not(windows))]
    fn reflect_rejected_compute_shader(module_name: &str, source: &str) -> String {
        let tmp_dir = std::env::temp_dir().join(format!("shader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let file_name = format!("{module_name}.compute.slang");
        std::fs::write(tmp_dir.join(&file_name), source).unwrap();

        let result = prepare_reflected_compute_shader(&file_name, tmp_dir.to_str().unwrap());

        std::fs::remove_dir_all(&tmp_dir).ok();

        match result {
            Ok(_) => panic!("'{module_name}' must be rejected"),
            Err(err) => format!("{err:#}"),
        }
    }

    /// Wraps an enum declaration in the minimal shader that uses it as a
    /// ParameterBlock field, so reflection actually reaches the enum.
    #[cfg(not(windows))]
    fn enum_fixture_source(module_name: &str, enum_decl: &str) -> String {
        format!(
            r#"#language slang 2026

module {module_name};

{enum_decl}

struct Params {{
    Bad bad;
}}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {{
    return float4(1.0);
}}

[shader("fragment")]
float4 fragMain() : SV_Target {{
    return float4(1.0);
}}
"#
        )
    }

    #[cfg(not(windows))]
    #[test]
    fn duplicate_enum_values_are_rejected() {
        let message = reflect_rejected_shader(
            "duplicate_enum_values",
            &enum_fixture_source(
                "duplicate_enum_values",
                "enum Bad : uint {\n    First = 3,\n    Second = 3,\n}",
            ),
        );
        assert!(
            message.contains("enum 'Bad'")
                && message.contains("share the value 3")
                && message.contains("duplicate discriminants"),
            "unexpected error message: {message}"
        );
    }

    // slang accepts `enum Bad : uint {}`, but Default and TryFrom both need a
    // first case, so codegen would emit an uninhabited enum in a GPU struct.
    #[cfg(not(windows))]
    #[test]
    fn empty_enums_are_rejected() {
        let message = reflect_rejected_shader(
            "empty_enum",
            &enum_fixture_source("empty_enum", "enum Bad : uint {\n}"),
        );
        assert!(
            message.contains("enum 'Bad'") && message.contains("has no cases"),
            "unexpected error message: {message}"
        );
    }

    // slang accepts an anonymous enum and synthesizes `SLANG_anonymous_N` for it,
    // which would generate a Rust type name that clippy's non_camel_case_types
    // rejects — and that no caller could meaningfully name anyway.
    #[cfg(not(windows))]
    #[test]
    fn anonymous_enums_are_rejected() {
        let source = r#"#language slang 2026

module anon_enum;

struct Params {
    enum { A = 0 } bad;
}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        let message = reflect_rejected_shader("anon_enum", source);
        assert!(
            message.contains("enum field 'bad'") && message.contains("anonymous enum type"),
            "unexpected error message: {message}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn unsupported_enum_tag_is_rejected() {
        let message = reflect_rejected_shader(
            "unsupported_enum_tag",
            &enum_fixture_source(
                "unsupported_enum_tag",
                "enum Bad : uint64_t {\n    Only = 0,\n}",
            ),
        );
        assert!(
            message.contains("enum 'Bad'") && message.contains("unsupported tag type"),
            "unexpected error message: {message}"
        );
    }

    // A narrow tag lays out fine, but reading one makes slang emit Int8/Int16 and
    // UniformAndStorageBuffer{8,16}BitAccess — optional Vulkan feature bits that
    // create_logical_device deliberately does not request. Rejecting at reflection
    // keeps that a compile-time error instead of a device-creation failure.
    #[cfg(not(windows))]
    #[test]
    fn sub_32_bit_enum_tags_are_rejected() {
        for tag in ["uint8_t", "uint16_t"] {
            let message = reflect_rejected_shader(
                "narrow_enum_tag",
                &enum_fixture_source(
                    "narrow_enum_tag",
                    &format!("enum Bad : {tag} {{\n    Only = 0,\n}}"),
                ),
            );
            assert!(
                message.contains("enum 'Bad'")
                    && message.contains("sub-32-bit tag type")
                    && message.contains("8/16-bit storage device features"),
                "unexpected error message for {tag}: {message}"
            );
        }
    }

    // The guard that recovers the enum sits before the layout-kind match, so it
    // also intercepts varying inputs, where there is no uniform binding to carry.
    #[cfg(not(windows))]
    #[test]
    fn enum_varying_inputs_are_rejected() {
        let source = r#"#language slang 2026

module enum_varying_input;

enum Bad : uint {
    Only = 0,
}

struct Varying {
    float3 color;
    Bad bad;
}

[shader("vertex")]
float4 vertMain(uint vertexId : SV_VertexID) : SV_Position {
    return float4(1.0);
}

[shader("fragment")]
float4 fragMain(Varying varying) : SV_Target {
    return float4(varying.color, 1.0);
}
"#;
        let message = reflect_rejected_shader("enum_varying_input", source);
        assert!(
            message.contains("enum field 'bad'") && message.contains("not varying inputs"),
            "unexpected error message: {message}"
        );
    }

    // Vertex data is pulled through buffer device addresses; a varying struct
    // on the vertex entry point would need fixed-function vertex input, which
    // the renderer no longer has. The diagnostic names the replacement.
    #[cfg(not(windows))]
    #[test]
    fn vertex_struct_inputs_are_rejected() {
        let source = r#"#language slang 2026

module vertex_struct_input;

struct Vertex {
    float3 position;
}

[shader("vertex")]
float4 vertMain(Vertex vertex) : SV_Position {
    return float4(vertex.position, 1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        let message = reflect_rejected_shader("vertex_struct_input", source);
        assert!(
            message.contains("vertex entry point 'vertMain'")
                && message.contains("'vertex' (Vertex)")
                && message.contains("uint vertexId : SV_VertexID")
                && message.contains("mltrs::ImmutableAddr<Vertex>")
                && message.contains("mltrs::ReadAddr<Vertex>")
                && message.contains("mltrs::Addr<Vertex>"),
            "unexpected error message: {message}"
        );
    }

    // The accepted path is covered by the handle_* alignment fixtures; what
    // stays here are the shapes that the bindless heap cannot serve.
    //
    // A separate Texture2D.Handle or SamplerState.Handle lights up slang's heap
    // bindings 2 and 0, and DescriptorHeap creates bindings 1 (combined image
    // sampler) and 3 (storage image). Accepting one would produce a shader
    // reading a descriptor array that was never declared, with no reflection or
    // validation signal.
    #[cfg(not(windows))]
    #[test]
    fn unsupported_handle_shapes_are_rejected() {
        for (module, decl) in [
            ("texture_handle", "Texture2D.Handle tex;"),
            ("sampler_handle", "SamplerState.Handle samp;"),
        ] {
            let source = format!(
                r#"#language slang 2026

module {module};

struct Params {{
    {decl}
    float4 tint;
}}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {{
    return float4(1.0);
}}

[shader("fragment")]
float4 fragMain() : SV_Target {{
    return params.tint;
}}
"#
            );
            let message = reflect_rejected_shader(module, &source);
            assert!(
                message.contains("DescriptorHandle<")
                    && message.contains(
                        "only Sampler2D.Handle and RWTexture2D.Handle texture handles \
                         are supported"
                    ),
                "unexpected error message for {module}: {message}"
            );
        }
    }

    // An array's declared full_name() is the element's with `[N]` appended, so
    // the prefix guard fires on an array of handles too — which is why the
    // accept path has to split that suffix off before trusting the prefix.
    // Worth pinning: the TypeKind::Array arm never recurses into
    // reflect_struct_fields, so if that suffix form ever changes the only
    // remaining gate is the generic vec4-only array check — a much vaguer error
    // for the same mistake.
    #[cfg(not(windows))]
    #[test]
    fn handle_arrays_are_rejected() {
        let source = r#"#language slang 2026

module handle_array;

struct Params {
    Sampler2D.Handle textures[4];
}

ParameterBlock<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(1.0);
}

[shader("fragment")]
float4 fragMain(float2 uv) : SV_Target {
    return params.textures[0].Sample(uv);
}
"#;
        let message = reflect_rejected_shader("handle_array", source);
        assert!(
            message.contains("field 'textures'")
                && message.contains("DescriptorHandle<Sampler2D<vector<float,4>>>[4]")
                && message.contains("arrays of texture handles are not supported"),
            "unexpected error message: {message}"
        );
        assert!(
            message.contains("16 under std140 but 8 under std430"),
            "the message must name the stride reason, not just refuse: {message}"
        );
    }

    // The handle guard sits before the layout-kind match and is deliberately not
    // gated on the binding, so it also intercepts varying inputs — where there is
    // no uniform binding and the Vector arm would have accepted the uint2.
    #[cfg(not(windows))]
    #[test]
    fn handle_varying_inputs_are_rejected() {
        let source = r#"#language slang 2026

module handle_varying_input;

struct Varying {
    float3 color;
    Sampler2D.Handle tex;
}

[shader("vertex")]
float4 vertMain(uint vertexId : SV_VertexID) : SV_Position {
    return float4(1.0);
}

[shader("fragment")]
float4 fragMain(Varying varying) : SV_Target {
    return float4(varying.color, 1.0);
}
"#;
        let message = reflect_rejected_shader("handle_varying_input", source);
        assert!(
            message.contains("handle field 'tex'") && message.contains("not varying inputs"),
            "unexpected error message: {message}"
        );
    }

    // The push-constant gate keys on the parameter's *category*, not just its type
    // kind: a plain `ConstantBuffer<T>` global has the same TypeKind::ConstantBuffer
    // but is a descriptor-backed UBO with no push-constant range, which codegen
    // would emit as a std430 struct that nothing ever writes.
    #[cfg(not(windows))]
    #[test]
    fn a_plain_constant_buffer_global_is_rejected() {
        let source = r#"#language slang 2026

module plain_constant_buffer;

struct Params {
    float4 tint;
}

ConstantBuffer<Params> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return params.tint;
}
"#;
        let message = reflect_rejected_shader("plain_constant_buffer", source);
        assert!(
            message.contains("non-ParameterBlock global: params"),
            "unexpected error message: {message}"
        );
    }

    // add_push_constatant_range_for_constant_buffer hard-codes offset 0 on the
    // assumption slang emits one range per shader, so a second block would overlap
    // the first rather than follow it.
    #[cfg(not(windows))]
    #[test]
    fn a_second_push_constant_block_is_rejected() {
        let source = r#"#language slang 2026

module two_push_blocks;

struct First {
    float a;
}

struct Second {
    float b;
}

[[vk::push_constant]] ConstantBuffer<First> one;
[[vk::push_constant]] ConstantBuffer<Second> two;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(one.a, 0.0, 0.0, 1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(two.b, 0.0, 0.0, 1.0);
}
"#;
        let message = reflect_rejected_shader("two_push_blocks", source);
        assert!(
            message.contains("push constant block 'two'")
                && message.contains("'one' is already declared")
                && message.contains("only one push constant block per shader"),
            "unexpected error message: {message}"
        );
    }

    // A descriptor in a push block reflects with a DescriptorTableSlot binding, so
    // assert_no_occupied_bytes_dropped does not fire and the reflected block size —
    // uniform bytes only — still matches the generated struct. Without this gate
    // the field would simply disappear, with nothing downstream saying so.
    #[cfg(not(windows))]
    #[test]
    fn a_descriptor_in_a_push_block_is_rejected() {
        let source = r#"#language slang 2026

module push_block_descriptor;

struct DrawConstants {
    float scale;
    Texture2D<float4> albedo;
}

[[vk::push_constant]] ConstantBuffer<DrawConstants> draw;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(draw.scale);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return draw.albedo.Load(int3(0, 0, 0));
}
"#;
        let message = reflect_rejected_shader("push_block_descriptor", source);
        assert!(
            message.contains("push constant block 'draw'")
                && message.contains("field 'albedo'")
                && message.contains("cannot live in a push block"),
            "unexpected error message: {message}"
        );
        assert!(
            message.contains("Sampler2D.Handle") && message.contains("Addr<T>"),
            "the message must point at the alternatives: {message}"
        );
    }

    // The compute twin of a_descriptor_in_a_push_block_is_rejected. Both stages
    // reach reject_descriptor_fields through one shared reflect_global_parameters,
    // and this pins that routing.
    #[cfg(not(windows))]
    #[test]
    fn a_descriptor_in_a_compute_push_block_is_rejected() {
        let source = r#"#language slang 2026

module compute_push_block_descriptor;

struct DispatchConstants {
    float scale;
    Texture2D<float4> albedo;
}

struct Params {
    RWTexture2D<float4> outTex;
}

ParameterBlock<Params> params;
[[vk::push_constant]] ConstantBuffer<DispatchConstants> dispatchConstants;

[numthreads(64, 1, 1)]
[shader("compute")]
void computeMain(uint3 dispatchThreadID : SV_DispatchThreadID) {
    let texel = dispatchConstants.albedo.Load(int3(0, 0, 0));
    params.outTex[int2(dispatchThreadID.xy)] = texel * dispatchConstants.scale;
}
"#;
        let message = reflect_rejected_compute_shader("compute_push_block_descriptor", source);
        assert!(
            message.contains("push constant block 'dispatchConstants'")
                && message.contains("field 'albedo'")
                && message.contains("cannot live in a push block"),
            "unexpected error message: {message}"
        );
    }

    // Slang promotes a `uniform` entry point parameter to a push constant range
    // (a2-01-spirv-target-specific.md), and it never reaches globalParameters — so
    // every guard around [[vk::push_constant]] globals is blind to it. Codegen reads
    // only the *vertex* entry point's parameters, so this range gets no generated
    // type, no PushConstants alias and no Resources entry, while a real
    // vk::PushConstantRange still reaches the pipeline layout.
    #[cfg(not(windows))]
    #[test]
    fn a_fragment_entry_point_uniform_is_rejected() {
        let source = r#"#language slang 2026

module frag_uniform;

struct Tint {
    float scale;
}

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(1.0);
}

[shader("fragment")]
float4 fragMain(uniform Tint tint) : SV_Target {
    return float4(tint.scale);
}
"#;
        let message = reflect_rejected_shader("frag_uniform", source);
        assert!(
            message.contains("entry point parameter 'tint' on 'fragMain'")
                && message.contains("implicit push constant ignored"),
            "unexpected error message: {message}"
        );
        assert!(
            message.contains("[[vk::push_constant]] ConstantBuffer<T>"),
            "the message must point at the alternative: {message}"
        );
    }

    // Two entry point uniforms reflect as two ranges — {vertex, 0, N} and
    // {fragment, 0, N} — with no global block involved at all. Phase 8's
    // "at most one push constant range" assert rests on this being rejected;
    // the ranges are legal Vulkan (distinct stages may overlap), just invisible.
    #[cfg(not(windows))]
    #[test]
    fn entry_point_uniforms_on_both_stages_are_rejected() {
        let source = r#"#language slang 2026

module both_stage_uniforms;

struct VertConstants {
    float scale;
}

struct FragConstants {
    float tint;
}

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID, uniform VertConstants vc) : SV_Position {
    return float4(vc.scale);
}

[shader("fragment")]
float4 fragMain(uniform FragConstants fc) : SV_Target {
    return float4(fc.tint);
}
"#;
        let message = reflect_rejected_shader("both_stage_uniforms", source);
        assert!(
            message.contains("entry point parameter 'vc' on 'vertMain'"),
            "unexpected error message: {message}"
        );
    }

    // The invalid case: the global block reflects as one `all`-stage range at
    // offset 0 and the entry point uniform as a `fragment` range at offset 0.
    // `all` includes FRAGMENT, so two ranges cover the same stage —
    // VUID-VkPipelineLayoutCreateInfo-pPushConstantRanges-00292, a
    // vkCreatePipelineLayout failure with nothing upstream explaining it.
    #[cfg(not(windows))]
    #[test]
    fn an_entry_point_uniform_beside_a_push_block_is_rejected() {
        let source = r#"#language slang 2026

module block_plus_uniform;

struct DrawConstants {
    float scale;
}

struct Tint {
    float tint;
}

[[vk::push_constant]] ConstantBuffer<DrawConstants> draw;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(draw.scale);
}

[shader("fragment")]
float4 fragMain(uniform Tint t) : SV_Target {
    return float4(t.tint);
}
"#;
        let message = reflect_rejected_shader("block_plus_uniform", source);
        assert!(
            message.contains("entry point parameter 't' on 'fragMain'"),
            "the entry point guard must fire, not the global one: {message}"
        );
    }

    // A `uniform` struct on the vertex entry point must be rejected by its
    // binding category, which names the implicit push constant range, rather
    // than by the vertex struct input rule.
    #[cfg(not(windows))]
    #[test]
    fn a_vertex_entry_point_uniform_is_rejected() {
        let source = r#"#language slang 2026

module vert_uniform;

struct Small {
    float3 offset;
    float2 uv_scale;
    uint flags;
}

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID, uniform Small s) : SV_Position {
    return float4(s.offset, 1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        let message = reflect_rejected_shader("vert_uniform", source);
        assert!(
            message.contains("entry point parameter 's' on 'vertMain'")
                && message.contains("implicit push constant ignored"),
            "unexpected error message: {message}"
        );
    }

    // The compute twin. reflect_compute_entry_point discards entry point parameters
    // entirely — the promotion applies there too, and the dispatch path has no
    // cmd_push_constants to write the range with.
    #[cfg(not(windows))]
    #[test]
    fn a_compute_entry_point_uniform_is_rejected() {
        let source = r#"#language slang 2026

module compute_uniform;

struct DrawConstants {
    uint count;
}

struct Params {
    LayoutPtr<DrawConstants, Std430DataLayout> data;
}

ParameterBlock<Params> params;

[numthreads(64, 1, 1)]
[shader("compute")]
void computeMain(uint3 dispatchThreadID : SV_DispatchThreadID, uniform DrawConstants draw) {
    params.data[dispatchThreadID.x].count = draw.count;
}
"#;
        let message = reflect_rejected_compute_shader("compute_uniform", source);
        assert!(
            message.contains("entry point parameter 'draw' on 'computeMain'")
                && message.contains("implicit push constant ignored"),
            "unexpected error message: {message}"
        );
    }

    // The descriptor half of the same hole, and the reason the guard is an
    // allow-list: a uniform parameter holding a *resource* carries no uniform
    // bytes, so no push constant range is created and a check for uniform bytes
    // does not fire. Slang gives it a descriptor set instead. Measured before the
    // allow-list landed: this reflected as `{binding 0, texture, compute}` in set
    // 0, with the ParameterBlock displaced to set 1 — so it corrupts the set
    // indices that codegen does know about, on top of declaring one that it
    // cannot fill.
    #[cfg(not(windows))]
    #[test]
    fn a_compute_entry_point_descriptor_is_rejected() {
        let source = r#"#language slang 2026

module compute_descriptor;

struct Cell {
    uint value;
}

struct Params {
    LayoutPtr<Cell, Std430DataLayout> data;
}

ParameterBlock<Params> params;

[numthreads(64, 1, 1)]
[shader("compute")]
void computeMain(uint3 tid : SV_DispatchThreadID, uniform Texture2D<float4> tex) {
    params.data[tid.x].value = uint(tex.Load(int3(0, 0, 0)).x);
}
"#;
        let message = reflect_rejected_compute_shader("compute_descriptor", source);
        assert!(
            message.contains("entry point parameter 'tex' on 'computeMain'")
                && message.contains("is left unbound"),
            "unexpected error message: {message}"
        );
    }

    // A struct wrapping the descriptor is the same hole with a different shape:
    // its only category is the descriptor's, so nothing about the parameter says
    // "uniform". The descriptor category, not the vertex struct input rule, must
    // be what rejects it.
    #[cfg(not(windows))]
    #[test]
    fn a_vertex_entry_point_descriptor_struct_is_rejected() {
        let source = r#"#language slang 2026

module vert_descriptor;

struct TexHolder {
    Texture2D<float4> tex;
}

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID, uniform TexHolder th) : SV_Position {
    return th.tex.Load(int3(0, 0, 0));
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        let message = reflect_rejected_shader("vert_descriptor", source);
        assert!(
            message.contains("entry point parameter 'th' on 'vertMain'")
                && message.contains("is left unbound"),
            "unexpected error message: {message}"
        );
        assert!(
            message.contains("global ParameterBlock<T>"),
            "the message must point at the alternative: {message}"
        );
    }

    // With no ParameterBlock the pipeline has no descriptor set layout, so
    // descriptor pool creation would get maxSets == 0 and poolSizeCount == 0.
    #[cfg(not(windows))]
    #[test]
    fn a_shader_without_a_parameter_block_is_rejected() {
        let source = r#"#language slang 2026

module no_parameter_block;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        let message = reflect_rejected_shader("no_parameter_block", source);
        assert!(
            message.contains("declares 0 ParameterBlock globals")
                && message.contains("exactly one non-empty ParameterBlock<T>"),
            "unexpected error message: {message}"
        );
    }

    // The compute twin: reflect_compute_entry_point runs the same count check.
    #[cfg(not(windows))]
    #[test]
    fn a_compute_shader_without_a_parameter_block_is_rejected() {
        let source = r#"#language slang 2026

module compute_no_parameter_block;

struct DispatchConstants {
    uint count;
}

[[vk::push_constant]] ConstantBuffer<DispatchConstants> dispatchConstants;

[numthreads(64, 1, 1)]
[shader("compute")]
void computeMain(uint3 dispatchThreadID : SV_DispatchThreadID) {
    let unused = dispatchConstants.count;
}
"#;
        let message = reflect_rejected_compute_shader("compute_no_parameter_block", source);
        assert!(
            message.contains("declares 0 ParameterBlock globals"),
            "unexpected error message: {message}"
        );
    }

    // The render graph stages one uniform slot per pipeline, so a second block
    // would be bound but never written.
    #[cfg(not(windows))]
    #[test]
    fn two_parameter_blocks_are_rejected() {
        let source = r#"#language slang 2026

module two_parameter_blocks;

struct First {
    float4 tint;
}

struct Second {
    float4 scale;
}

ParameterBlock<First> first;
ParameterBlock<Second> second;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return second.scale;
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return first.tint;
}
"#;
        let message = reflect_rejected_shader("two_parameter_blocks", source);
        assert!(
            message.contains("declares 2 ParameterBlock globals"),
            "unexpected error message: {message}"
        );
    }

    // An empty block still counts as one, so the empty-block check names it.
    #[cfg(not(windows))]
    #[test]
    fn an_empty_parameter_block_is_rejected() {
        let source = r#"#language slang 2026

module empty_parameter_block;

struct Empty {}

ParameterBlock<Empty> params;

[shader("vertex")]
float4 vertMain(uint id: SV_VertexID) : SV_Position {
    return float4(1.0);
}

[shader("fragment")]
float4 fragMain() : SV_Target {
    return float4(1.0);
}
"#;
        let message = reflect_rejected_shader("empty_parameter_block", source);
        assert!(
            message.contains("ParameterBlock 'params' (Empty) has no fields"),
            "unexpected error message: {message}"
        );
    }

    // 128 bytes is the vulkan-guaranteed maxPushConstantsSize. The generated code
    // asserts this too, but a failing const assert reports only "evaluation of
    // constant value failed" — no shader, no block, no size.
    #[test]
    #[should_panic(expected = "push constant block 'TooBig' (huge.shader.slang) is 144 bytes")]
    fn an_oversized_push_constant_block_is_rejected() {
        assert_push_constant_size("TooBig", 144, "huge.shader.slang");
    }

    #[test]
    fn a_push_constant_block_at_the_budget_is_accepted() {
        assert_push_constant_size("Exact", MAX_PUSH_CONSTANT_BYTES, "exact.shader.slang");
    }

    // heck folds SCREAMING_CASE and UpperCamel onto the same variant name;
    // rustc's own duplicate-variant error names neither slang case.
    #[test]
    #[should_panic(expected = "both generate the Rust variant 'WetAreaMask'")]
    fn colliding_enum_variant_names_are_rejected() {
        try_add_enum_def(
            &mut Vec::new(),
            &EnumFieldType {
                type_name: "Bad".to_string(),
                tag_type: EnumTagType::Uint32,
                cases: vec![
                    EnumCase {
                        name: "WET_AREA_MASK".to_string(),
                        value: 0,
                    },
                    EnumCase {
                        name: "WetAreaMask".to_string(),
                        value: 1,
                    },
                ],
            },
        );
    }

    fn count_branch_instructions(spv_bytes: &[u8]) -> usize {
        let module = rspirv::dr::load_bytes(spv_bytes).expect("Failed to parse SPIR-V module");
        module
            .all_inst_iter()
            .filter(|inst| {
                matches!(
                    inst.class.opcode,
                    rspirv::spirv::Op::BranchConditional | rspirv::spirv::Op::Switch
                )
            })
            .count()
    }

    #[cfg(not(windows))]
    #[test]
    fn shader_branching_snapshots() {
        let tmp_prefix = format!("shader-test-{}", uuid::Uuid::new_v4());
        let tmp_dir_path = std::env::temp_dir().join(tmp_prefix);

        let config = Config {
            generate_rust_source: false,
            rust_source_dir: tmp_dir_path.join("src"),
            shaders_source_dir: manifest_path(["fixtures", "shaders"]),
            compiled_shaders_dir: tmp_dir_path.join(relative_path(["shaders", "compiled"])),
            import_root: "crate".to_string(),
            // This test uses -O0 on purpose.
            // The goal is to catch unintentionally added branches,
            // but the optimizer can obscure this via inlining decisions.
            optimization: OptimizationLevel::None,
        };
        let compiled_dir = config.compiled_shaders_dir.clone();

        write_precompiled_shaders(&config).unwrap();

        let mut entries: Vec<_> = std::fs::read_dir(&compiled_dir)
            .expect("Failed to read compiled shaders directory")
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "spv"))
            .collect();
        entries.sort_by_key(|e| e.file_name());

        let mut summary = String::new();
        for entry in &entries {
            let bytes = std::fs::read(entry.path()).expect("Failed to read .spv file");
            let count = count_branch_instructions(&bytes);
            let name = entry.file_name();
            summary.push_str(&format!("{}: {}\n", name.to_string_lossy(), count));
        }

        insta::assert_snapshot!(summary);
    }
}
