# Typed shader interfaces, single-uniform Roc pipelines, and Rust import-boundary validation

Date: 2026-11-29. Status: design choices settled; proposed implementation plan; implementation not authorized or started.

## Context and relationship to prior plans

This plan builds on the landed architecture of
[`vertex_pulling_and_index_buffers.md`](vertex_pulling_and_index_buffers.md)
(which superseded the older fixed-function mesh/pipeline design in
[`vertex_input_and_mesh_binding.md`](vertex_input_and_mesh_binding.md)):

- Fixed-function Vulkan vertex input is gone across Rust and Roc. Vertex entry
  points accept only scalar system values (`SV_VertexID`, plus `SV_DrawIndex`
  for `GraphicsIndirect`) and pull vertices via `mltrs::ImmutableAddr<T>`,
  `ReadAddr<T>`, or `Addr<T>`.
- Slang reflection (`crates/slang-reflection`), Rust codegen (`crates/cli`),
  Roc codegen (`crates/cli/src/roc_codegen.rs`), and the pure-Roc render graph
  (`roc-platform/platform/`) are all live on `HEAD` (`a981902`).
- Bindless `Sampler2D.Handle` and `RWTexture2D.Handle` fields are already the
  universal texture representation across all 17 Rust examples (`docs/bindless.md`)
  and the sole supported texture representation in Roc (`docs/roc_shader_codegen.md`).

With that foundation in place, this plan addresses the remaining static shader,
uniform-block, and pipeline-configuration gaps across Slang reflection, Roc
codegen, the Roc render-graph API, the Roc→Rust `HostGraph` boundary, and the
Rust `RuntimeShader` / `PipelineConfig` pipeline creation path—enforcing the
single non-empty `ParameterBlock<T>` rule up front when generating reflection
JSON, typing Roc pipeline keys and Rust shader/push markers so mismatched usages
fail at compile or shader-import time, removing broken Roc API stubs, and
retaining runtime checks where dynamic, device, or setup-wiring invariants
genuinely require them.

---

## 1. Problem statement and verified codebase evidence

### 1.1 Slang reflection allows zero/empty/multi-block shaders, and Roc pipeline keys erase uniform types

1. **Zero-block, empty-block, and multi-block shaders succeed in Slang reflection and fail late (or produce empty descriptor layouts):**
   - Every render-graph command stages exactly one `ParameterBlock<T>` uniform
     (`PipelineDecl::params` in
     [`crates/render-graph/src/runtime/desc.rs`](../crates/render-graph/src/runtime/desc.rs)),
     and every one of the 31 entry-point `.shader.slang` and `.compute.slang`
     files across all 17 Rust examples declares a single non-empty
     `ParameterBlock<T>`.
   - However, [`crates/slang-reflection/src/reflection/parameters.rs`](../crates/slang-reflection/src/reflection/parameters.rs#L157)
     currently accepts `0`, empty (`struct Empty {}`), or `2+` `ParameterBlock<T>`
     globals:
     - On the Rust side, a 0-block or empty-block shader produces
       `descriptor_set_layouts: []`, which violates Vulkan's `maxSets > 0` /
       `poolSizeCount > 0` rules in `create_descriptor_pool` and panics on
       `.chunks(0)` in `descriptor_sets_for_frame`.
     - On the Roc side, [`crates/cli/src/roc_codegen.rs`](../crates/cli/src/roc_codegen.rs#L766)
       and [`crates/cli/templates/shader_module.roc.askama`](../crates/cli/templates/shader_module.roc.askama#L56)
       emit `GraphicsShader(uniforms, push)` / `GraphicsIndirectShader` /
       `ComputeShader` over a closed record of 0, 1, or many `UniformSlot`
       fields, so [`ResourcePlanner.graphics_pipeline`](../roc-platform/platform/ResourcePlanner.roc#L435)
       accepts 0-block (`RocNoBlocks.shader`) and 2-block (`RocBlocks.shader`)
       shaders at typecheck time and defers rejection to `PipelineUniformCount`
       in [`RenderGraphValidate.roc`](../roc-platform/platform/RenderGraphValidate.roc#L1631).
2. **`*PipelineKey(push)` drops the pipeline's uniform `(data, bindings)` types:**
   - [`ResourcePlanner.graphics_pipeline`](../roc-platform/platform/ResourcePlanner.roc#L435),
     [`graphics_indirect_pipeline`](../roc-platform/platform/ResourcePlanner.roc#L459),
     and [`compute_pipeline`](../roc-platform/platform/ResourcePlanner.roc#L482)
     consume `uniforms`, record `uniform_slots : List(U32)`, and return
     `GraphicsPipelineKey(push)` / `GraphicsIndirectPipelineKey(push)` /
     `ComputePipelineKey(push)`
     ([`ResourcePlanner.roc:289-313`](../roc-platform/platform/ResourcePlanner.roc#L289)),
     erasing `data` and `bindings`.
   - Consequently, [`RenderGraph.draw_*` and `RenderGraph.dispatch*`](../roc-platform/platform/RenderGraph.roc#L47)
     accept *any* `UniformSlot(data, bindings)` regardless of what shader built
     the pipeline—requiring `CommandUniformNotInPipeline`
     ([`RenderGraphLower.roc:492`](../roc-platform/platform/RenderGraphLower.roc#L492))
     and uniform `CommandBlockSize`
     ([`RenderGraphValidate.roc:1351`](../roc-platform/platform/RenderGraphValidate.roc#L1351))
     even when a completely different shader's `UniformSlot` is passed.
3. **Dormant vertex-struct arm in Roc codegen:**
   - Slang reflection rejects vertex-stage varying struct parameters upstream at
     [`crates/slang-reflection/src/reflection/parameters.rs:44-51`](../crates/slang-reflection/src/reflection/parameters.rs#L44),
     but [`Logical::graphics` / `Logical::entry`](../crates/cli/src/roc_codegen.rs#L1344)
     still has a `EntryPointParameter::Struct` branch (`lines 1422-1430`) that
     does not bail if fed synthetic `ReflectionJson` in unit tests.

### 1.2 Rust shader interface checks repeat per pipeline, while public builder and descriptor boundaries have gaps

1. **`PipelineConfig::validate_shader_interface` runs per pipeline instead of once at shader import:**
   - [`PipelineConfig::validate_shader_interface`](../crates/renderer/src/renderer/pipeline.rs#L361)
     checks two static reflection properties—absence of vertex struct parameters
     (`lines 365-373`) and `declares_draw_index() == K::DECLARES_DRAW_INDEX`
     (`lines 375-393`)—on every call to
     [`Renderer::init_pipeline`](../crates/renderer/src/renderer.rs#L1691) and
     [`Renderer::create_picking_pipeline`](../crates/renderer/src/renderer.rs#L1525).
   - Meanwhile, [`RuntimeShader::new`](../crates/renderer/src/shaders/runtime.rs#L26)
     deserializes `ReflectionJson` and word-aligns SPIR-V (`read_spv`), but
     returns an untyped `RuntimeShader` without checking either vertex-stage
     invariant.
2. **Why `validate_shader_interface` cannot simply be deleted without sealing `PipelineConfigBuilder`, `ComputePipelineConfigBuilder`, `PushSlot`, and `ShaderAtlasEntry`:**
   - [`PipelineConfigBuilder`](../crates/renderer/src/renderer/pipeline.rs#L413)
     exposes `pub shader: Box<dyn ShaderAtlasEntry>` (where
     [`ShaderAtlasEntry`](../crates/renderer/src/shaders/atlas.rs#L36) is an
     unsealed public trait implemented by generated `Shader` structs in
     downstream crates,
     [`shader_atlas_entry.rs.askama:200`](../crates/cli/templates/shader_atlas_entry.rs.askama#L200))
     and provides infallible `.build_graphics<P>()` and
     `.build_graphics_indirect<P>()` terminal methods with an unconstrained push
     type parameter `P` (likewise `ComputePipelineConfigBuilder::build<P>()` on
     `pub shader: Box<dyn ComputeShaderAtlasEntry>`).
   - Moving interface checks into `RuntimeShader` alone would leave
     `PipelineConfigBuilder` / `ComputePipelineConfigBuilder` able to pair a
     `GraphicsIndirect` shader with `.build_graphics()`, pick a mismatched `P`
     (`NoPush` vs `PushBlock<B>`), or accept an unvalidated `ShaderAtlasEntry`
     implementation.
3. **Missing pipeline resource-binding preflight in `mltrs-renderer`:**
   - Reflection JSON on the renderer side is assumed to come from our own Slang
     reflection / CLI tooling rather than an adversarial end user, so we do not
     need adversarial JSON fuzzing defenses.
   - However, [`create_descriptor_sets`](../crates/renderer/src/renderer.rs#L4820)
     indexes `uniform_buffers_in_layout_frame_order[uniform_buffer_index]`
     (`line 4840`), `textures[texture_index]` (`line 4862`), and
     `storage_images[storage_image_index]` (`line 4888`) with no length check,
     and writes `.range(uniform_buffer_description.size)` (`line 4846`) without
     verifying `raw_uniform_buffer.byte_size >= uniform_buffer_description.size`
     ([`RawUniformBuffer::byte_size`](../crates/renderer/src/renderer/uniform_buffer.rs#L29)).
     A buggy manual `PipelineConfigBuilder` or `HostPipeline.uniform_buffers`
     table (or a picking shader attempting to use a legacy bound texture, since
     `create_picking_pipeline` passes `&[], &[]` for textures/storage images—see
     [`tech_debt.md` Entry 28](tech_debt.md#28-remove-legacy-non-bindless-descriptor-texture-support-texture2d--rwtexture2d-fields-in-parameterblock)) therefore panics *after*
     allocating Vulkan objects or submits an out-of-bounds descriptor range to
     Vulkan.

### 1.3 Host-unsupported Roc API stubs (`StencilMode` and `imported_texture`)

1. **`RasterState.StencilMode` exposes `Write(U8)` and `TestEqual(U8)` in Roc, which always fail on the host:**
   - In Rust, enabled `StencilMode` variants require a `StencilSupport` token
     ([`pipeline.rs:269-289`](../crates/renderer/src/renderer/pipeline.rs#L269))
     available only when `Game::needs_stencil() -> true`
     ([`crates/mltrs/src/game/traits.rs:74`](../crates/mltrs/src/game/traits.rs#L74)).
   - In Roc, [`RasterState.StencilMode`](../roc-platform/platform/RasterState.roc#L41)
     exposes `[Disabled, Write(U8), TestEqual(U8)]`, while `RocGame` never sets
     `needs_stencil`, so `Write` and `TestEqual` always fail startup at
     [`roc-platform/src/game.rs:454-458`](../roc-platform/src/game.rs#L454).
2. **`ResourcePlanner.imported_texture` is a broken `Str`-only stub, whereas static bindless textures are needed across display/2D/3D examples:**
   - Across Rust `RenderGraph` examples, **all** textures use bindless
     `Sampler2D.Handle` / `RWTexture2D.Handle` fields (`docs/bindless.md`).
     `SampledTexBinding` values come from two sources:
     - **External ("imported") static/setup sampled textures**
       (`texture_handle.bindless_handle().into()`, lowered to
       `GraphDesc::imports` / `ResourceRef::External` in
       [`crates/render-graph/src/runtime/lower.rs:198`](../crates/render-graph/src/runtime/lower.rs#L198)):
       used for KTX2 model/2D assets (`suzanne`, `viking_room`, `depth_texture`,
       `koch_curve`, `serenity_crt`), procedural RGBA textures (`multi_mesh`),
       and setup-initialized sampled data (`watercolor`'s `paper_height`),
       which do **not** ping-pong rotate across passes.
     - **Graph-owned logical textures** (`ResourcePlanner::texture` / `GraphTex`):
       used whenever GPU compute/render passes write or ping-pong textures
       within the graph (e.g., `watercolor`'s simulation and blur passes, or any
       multi-pass compute/post-processing pipeline).
   - In Roc, [`ResourcePlanner.imported_texture`](../roc-platform/platform/ResourcePlanner.roc#L411)
     currently takes only `import_name : Str` with no KTX2 or pixel payload, and
     [`PreparedHostGraph::prepare`](../roc-platform/src/game.rs#L212)
     unconditionally rejects non-empty `import_names`. Keeping a do-nothing
     string stub misleads callers and blocks designing proper bindless texture
     declarations.

---

## 2. Settled design decisions and target invariants

### 2.1 Single non-empty `ParameterBlock<T>` enforced in Slang reflection (Option 1C)

- `mltrs-slang-reflection` ([`crates/slang-reflection/src/reflection/parameters.rs`](../crates/slang-reflection/src/reflection/parameters.rs))
  requires every entry-point shader (`reflect_entry_points` and
  `reflect_compute_entry_point`) to expose **exactly one `ParameterBlock<T>`**
  global, and requires that `ParameterBlock<T>` to be **non-empty**
  (`!element_type.fields.is_empty()`).
- **Diagnostic ordering:** Per-global checks (`non-ParameterBlock global`,
  `second push constant block`, `descriptor in push block`, empty
  `ParameterBlock`) and entry-point parameter checks (`vertex struct input`,
  `implicit push constant range`, `entry point descriptor`, varying enum/handle)
  run **before** the `parameter_block_count == 1` check so minimal single-error
  shaders continue reporting their specific root-cause diagnostic first.
- Because `mltrs-slang-reflection` backs Rust CLI codegen (`build_tasks.rs`),
  Roc CLI codegen (`roc_codegen.rs`), and live shader hot reload
  (`dev_compile_slang_*`), every tool-generated `ReflectionJson` /
  `ComputeReflectionJson` across both Rust and Roc is guaranteed up front to
  have one non-empty `ParameterBlock<T>` and a non-empty descriptor set layout.
- Shared `.slang` modules (`mltrs.slang`, `particle.slang`, etc.) are library
  modules without entry points and remain unaffected.
- `roc_codegen.rs` also retains lightweight `uniform_count == 1` and
  vertex-struct checks in `Logical::graphics` / `Logical::globals` so
  compiler-independent unit tests feeding synthetic `ReflectionJson` directly
  cannot hit unreachable branches.

### 2.2 Explicit `UniformSlot` setup binding + typed `*PipelineKey(data, bindings, push)` (Design U2)

It is essential to keep two distinct concepts separate:

1. **Per-frame uniform *data* (`*Data`, e.g., `TriangleParamsData`):**
   - Passed **every frame** in `graph.draw(frame_data)` (Roc) and
     `prepared.execute(renderer, &frame_data)` (Rust). Nothing in this plan
     caches or bakes uniform data into pipelines.
2. **Setup-time uniform *buffer slot* (`UniformSlot(data, bindings)`):**
   - Identifies which GPU uniform buffer allocation is bound to a pipeline's
     `VkDescriptorSet` at pipeline creation and staged before a draw/dispatch.

Under the settled **U2** design (matching the Rust `RenderGraph` setup flow in
[`examples/basic_triangle/src/main.rs:47-61`](../examples/basic_triangle/src/main.rs#L47)):

- Generated Roc shader descriptors carry the single parameter block's split
  types directly:
  - `GraphicsShader(data, bindings, push)`
  - `GraphicsIndirectShader(data, bindings, push)`
  - `ComputeShader(data, bindings, push)`
- `ResourcePlanner` pipeline constructors take `uniform : UniformSlot(data, bindings)`
  directly (replacing `uniforms : { params : params }`) and preserve `(data, bindings, push)`
  in the returned key:
  - `graphics_pipeline` -> `(ResourcePlanner, GraphicsPipelineKey(data, bindings, push))`
  - `graphics_indirect_pipeline` -> `(ResourcePlanner, GraphicsIndirectPipelineKey(data, bindings, push))`
  - `compute_pipeline` -> `(ResourcePlanner, ComputePipelineKey(data, bindings, push))`
- `RenderGraph.draw_*` and `RenderGraph.dispatch*` continue taking an explicit
  `UniformSlot(data, bindings)` alongside `*PipelineKey(data, bindings, push)`:

Inside a setup function or block, with `planner` already containing the
`indices` and `vertices` declarations:

```roc
var $planner = planner
($planner, params_a) = $planner.uniform_buffer("first", BasicTriangle.params)
($planner, params_b) = $planner.uniform_buffer("second", BasicTriangle.params)

($planner, pipe_a) = $planner.graphics_pipeline(
	{
		name: "first_pipe",
		shader: BasicTriangle.shader,
		uniform: params_a,
		raster: RasterState.default,
	},
)

# Valid: `pipe_a` and `params_a` agree on both static types and slot identity.
ok_node = RenderGraph.draw_indexed(pipe_a, indices, params_a, { vertices: vertices.addr() })

# Compile-time error (`roc check`): passing another shader's `UniformSlot` fails
# unification against `GraphicsPipelineKey(TriangleParamsData, TriangleParamsBindings, NoPush)`.

# Graph-construction error (`RenderGraph.new`): `params_b` has the SAME static type
# `UniformSlot(TriangleParamsData, TriangleParamsBindings)` as `params_a`, but slot 1 != slot 0.
bad_node = RenderGraph.draw_indexed(pipe_a, indices, params_b, { vertices: vertices.addr() })
```

- **Verified mutable destructuring:** With `Roc compiler version release-fast-51a69dc7`,
  a temporary nominal planner example passed `roc check` and `roc test` using
  `($planner, params_a) = $planner.uniform_buffer(...)` across repeated calls
  and a pipeline constructor. The tuple pattern updates the existing mutable
  planner and introduces a fresh immutable slot/key. `var` must be inside a
  function or block body; a separate top-level declaration test was rejected.
- **Why `CommandUniformNotInPipeline` stays at graph construction (and never runs in `draw`):**
  - Roc has no value-indexed singleton types, so `params_a` (slot 0) and
    `params_b` (slot 1) share the identical static type
    `UniformSlot(TriangleParamsData, TriangleParamsBindings)`. Without a check,
    `bad_node` would stage frame bytes into buffer 1 while `pipe_a`'s
    `VkDescriptorSet` reads stale/uninitialized buffer 0.
  - `CommandUniformNotInPipeline` (`RenderGraphLower.roc:492`) runs **once during
    `RenderGraph.new(planner, node)`**—never during per-frame `draw`.
  - **Verified Roc constant-evaluation behavior (and its boundary):** Verified
    with `Roc compiler version release-fast-51a69dc7` on
    `roc-platform/examples/basic-triangle/invalid_graph.roc` that when a graph
    is bound at module top level via `Ok(graph) = RenderGraph.new(...)`, `roc check`
    constant-evaluates `RenderGraph.new(...)` and rejects an `Err(InvalidRenderGraph(_))`
    at compile time with `non exhaustive destructure` (`Note: This non-exhaustive destructure was discovered empirically during compile-time evaluation.`).
    Two qualifications apply:
    1. **Evaluation context vs. `Err` rejection:** Whether constant evaluation
       runs depends on constant context/inputs (graphs built from non-constant
       runtime inputs cannot fold at compile time and instead evaluate once at
       `roc_config` setup before any frame draws—still zero per-frame cost).
       Separately, using `match` or `?` does *not* prevent constant evaluation,
       but an exhaustive `match` or `Try`-propagating `?` is valid Roc syntax
       even when `RenderGraph.new` evaluates to `Err`; `invalid_graph.roc` fails
       `roc check` specifically because its top-level irrefutable `Ok(graphs) = ...`
       destructure is refuted when constant evaluation produces `Err(_)`.
    2. Because `roc check`'s empirical destructure error reports `Missing patterns: Err(_)`
       without printing the `InvalidRenderGraph(Str)` payload (whereas `roc test`
       and host setup print the message), static type checking via U2 gives far
       clearer diagnostics for all cross-shader mismatches, while `roc test`
       unit expectations continue verifying the exact `CommandUniformNotInPipeline`
       diagnostic string.

### 2.3 `ResourcePlanner` incrementing IDs, chained `Provenance`, forking, and zero `draw` cost

- **Why both `$planner` state-threading and `Provenance` hashes exist (complementary roles in pure Roc):**
  1. **Incrementing IDs (`$planner` state-threading) distinguish same-shape resources *within* one graph:**
     Because Roc is pure (`f(x) == f(x)`), hashes alone cannot mint two distinct
     buffers or textures from two calls with identical arguments (e.g. a helper
     calling `uniform_buffer("object", BasicTriangle.params)` twice, or two
     passes creating `"scratch"` `512x512 Rgba32Float` textures). Threading
     `$planner` (`planner -> (planner, slot)`) is the pure incrementing allocator
     (`0, 1, 2, ...`), so duplicate debug `name`s or identical shapes on one
     planner always allocate distinct table slots.
  2. **Chained `Provenance` (`chain_digest`) enforces one true planner timeline *across* planners/forks:**
     Because Roc has no rank-2 lifetime brands (like Rust's `GhostCell<'brand>`)
     and every `ResourcePlanner.empty` starts counting at `id = 0`, passing a
     single final `$planner` to `RenderGraph.new($planner, node)` establishes one
     authoritative timeline for that graph. Every declaration mixes the planner's
     running `chain_digest : List(U8)` plus `(name, summary, contents)` into a
     BLAKE3 `Provenance` and advances `chain_digest` on the returned planner:
     - **Forking (`var $menu_planner = $planner`):** Pre-fork slots (`0..K`)
       share the exact prefix and `Provenance` in both timelines and remain
       valid in both graphs (with independent GPU allocations per `HostGraph` on
       the host); post-fork slots created after the two branches diverge in
       *any* table carry different `chain_digest`s and fail `RenderGraph.new`
       with `ForeignDeclaration` if mixed across branches (including on
       `ResourcePlanner.*_pipeline` via `PlannedPipeline.uniform : DeclaredResource`).
     - **Role of `name` in `provenance_of`:** Within a single planner, `name` is
       purely a diagnostic/debug label with no uniqueness requirement. Hashing
       `name` into `Provenance.digest` only adds distinguishing power across
       independent planners (or right at a fork point before other divergence)
       for zero-initial-data declarations (`uniform_buffer`, `texture`, empty
       `cpu_updated_buffer`) whose structural arguments are otherwise identical.
     - *Pure-Roc theoretical boundary:* Only two literally identical calls made
       at the exact same planner state (`f($base) == f($base)`) produce identical
       values by referential transparency.
- **`HostGraph` table-snapshot rule when forking:**
  - `ValidatedRenderGraph.new` (`ValidatedRenderGraph.roc:39-47`) copies *every*
    buffer, uniform buffer, and pipeline present in the `planner` passed to it
    into `HostGraph` (mapping the graph's used subset via `uniform_slots` /
    `pipeline_indices`). When branching independent graphs off shared geometry,
    fork `$planner` *before* declaring branch-specific pipelines/uniforms so
    neither graph's `HostGraph` allocates the other branch's unused GPU
    resources.
- **Zero per-frame `draw` cost for resource `Provenance`:**
  - Resource-level `Provenance` is checked once in `RenderGraph.new($planner, node)`
    (constant-folded at `roc check` / `roc build` time for top-level `Ok(...)`
    definitions) and **discarded** when constructing `ValidatedRenderGraph`—it
    never exists in `draw` and never crosses FFI.
  - At the `GraphSet` level (`GraphSet.roc:34-49`, `Game.roc:61`), each graph
    carries a single precomputed 32-byte `fingerprint : List(U8)` (`BLAKE3(HostGraph)`):
    `accept_submission` performs one 32-byte equality check per frame and strips
    `fingerprint` before returning `GraphSet.Draw { graph_id, values }` to Rust.

### 2.4 Nominal (`:=`) vs opaque (`::`) Roc types across `ShaderReflection` and `ResourcePlanner`

- **Keep `:=` nominal types where field access is wanted and generated app modules construct values:**
  - In `roc-platform/platform/ShaderReflection.roc`, `PushSpec`, `NoPush`,
    `GraphicsShader`, `GraphicsIndirectShader`, and `ComputeShader` remain `:=`
    nominal types (and `BlockSchema` and `UniformSpec` become `:=` nominal types
    rather than `:` aliases for consistency).
  - **Why `:=` rather than `::` here:** Generated `Generated/*.roc` files belong
    to the app, outside `pf`. Because Roc has no package-friend visibility
    restricted to codegen outputs, `::` opaque types would still require public
    constructors on `pf.ShaderReflection` while forcing boilerplate getter
    methods for every field read in `ResourcePlanner.roc`, `RenderGraph.roc`,
    and test consumers. Distinct `:=` nominals still keep `GraphicsShader`,
    `GraphicsIndirectShader`, and `ComputeShader` non-interchangeable at
    typecheck time while allowing direct `.field` reads.
- **Keep `::` opaque types on planner- and graph-minted capabilities:**
  - `UniformSlot`, `BufferBinding`, `ReadBufferBinding`, `ImmutableBufferBinding`,
    `SampledTexBinding`, `StorageTexBinding`, `*PipelineKey`, `RenderGraph`, and
    `ValidatedRenderGraph` remain `::` opaque inside `pf`, since apps obtain them
    through `ResourcePlanner` / `RenderGraph` functions rather than generated
    shader literals.

### 2.5 FFI & Rust `RuntimeShader<K, P>` import-boundary validation (Option 2A + 3a)

- **Tool-generated `ReflectionJson` assumption + plain-data FFI:**
  `ValidatedRenderGraph.HostGraph` continues lowering concrete resource IDs,
  `SchemaTable` byte layouts, SPIR-V byte lists, and `reflection_json`. On the
  renderer side, `reflection_json` is assumed to come from our own
  `mltrs-slang-reflection` / `mltrs` CLI tools rather than an adversarial end
  user; Rust import-time validation exists to catch **shader/pipeline interface
  and resource-wiring mismatches** once up front before allocating Vulkan
  objects.
- **Sealed `PushSlot` (`NoPush`, `PushBlock<B>`, `DynamicPush`):**
  - Seal push-constant interface markers behind `pub trait PushSlot: sealed::Sealed`
    with `const EXPECTED_PUSH_BYTES: Option<Option<u32>>`:
    - `NoPush` -> `Some(None)` (shader must declare 0 push-constant ranges);
    - `PushBlock<B: PushConstantBlock>` -> `Some(Some(size_of::<B>() as u32))`
      (shader must declare 1 push-constant range of exact byte size `size_of::<B>()`);
    - `DynamicPush` -> `None` (push-constant layout is checked dynamically by
      `PlainRenderGraph` + `FrameBackend::submit`; `PipelineHandle<_, DynamicPush>`
      converts only into `PlainPipeline` via `GraphicsPipelineKey<DynamicPush>` /
      `GraphicsIndirectPipelineKey<DynamicPush>` / `ComputePipelineKey<DynamicPush>`,
      and is statically rejected by typed `RenderGraph`, `DynDrawNode`, and
      direct `FrameRenderer` draw/dispatch methods).
- **Validate once at shader import (`RuntimeShader<K, P>` & `RuntimeComputeShader<P>`):**
  - Replace the untyped `RuntimeShader` and public unsealed `Box<dyn ShaderAtlasEntry>` /
    `Box<dyn ComputeShaderAtlasEntry>` pipeline inputs with
    `RuntimeShader<K: GraphicsDrawCall, P: PushSlot = NoPush>` and
    `RuntimeComputeShader<P: PushSlot = NoPush>` (both backed by private `Arc`
    inner structs with manual `Clone` impls that do not require `K: Clone` or
    `P: Clone`).
  - `RuntimeShader::<K, P>::new(reflection_json, vertex_spv, fragment_spv)` validates
    once at construction:
    1. JSON deserialization (`ReflectionJson`) and `CString` entry-point names.
    2. 4-byte SPIR-V word alignment and magic header (`ash::util::read_spv`) for
       vertex and fragment stages.
    3. Vertex entry point has no struct parameters (`struct_parameter_names().is_empty()`)
       and `vertex_entry_point.declares_draw_index() == K::DECLARES_DRAW_INDEX`.
    4. Push-constant range agrees with `P::EXPECTED_PUSH_BYTES` (when `Some(...)`,
       checking absence for `NoPush` or exact byte size for `PushBlock<B>`).
  - `RuntimeComputeShader::<P>::new(reflection_json, compute_spv)` validates JSON,
    `CString` compute entry-point name, SPIR-V alignment, and `P::EXPECTED_PUSH_BYTES`
    once at construction.
- **Typed `PipelineConfigBuilder<'t, K, P>`, `ComputePipelineConfigBuilder<'t, P>`, and generated Rust `Shader::init()`:**
  - `PipelineConfigBuilder<'t, K: GraphicsDrawCall, P: PushSlot = NoPush>` carries
    `pub shader: RuntimeShader<K, P>` and exposes a non-generic
    `pub fn build(self) -> PipelineConfig<'t, K, P>` (replacing
    `.build_graphics<P>()` and `.build_graphics_indirect<P>()` on an erased
    `Box<dyn ShaderAtlasEntry>`).
  - `ComputePipelineConfigBuilder<'t, P: PushSlot = NoPush>` carries
    `pub shader: RuntimeComputeShader<P>` and exposes a non-generic
    `pub fn build(self) -> ComputePipelineConfig<'t, P>`.
  - Generated Rust `Shader::init()` (`shader_atlas_entry.rs.askama`,
    `shader_compute_entry.rs.askama`) constructs `RuntimeShader::<K, P>::new(...)` /
    `RuntimeComputeShader::<P>::new(...)` once when `ShaderAtlas::init()` runs, and
    `pipeline_config` clones the `Arc`-backed shader in $O(1)$ time.
  - Because no `PipelineConfig<'t, K, P>` or `ComputePipelineConfig<'t, P>` can
    be constructed without a `RuntimeShader<K, P>` / `RuntimeComputeShader<P>`
    witness, repeated per-pipeline calls to `PipelineConfig::validate_shader_interface`
    in `Renderer::init_pipeline` and `Renderer::create_picking_pipeline` are
    removed, and `cmd_push_constants`'s range-vs-payload mismatch becomes
    statically unreachable on typed handles.
- **Pre-allocation descriptor-count and uniform-size check (`3a`):**
  - Before `PickingResources::init` / `ShaderPipelineLayout::create_from_atlas` /
    `create_graphics_pipeline` / `create_descriptor_sets` allocates any Vulkan
    handles in `init_pipeline`, `create_picking_pipeline`, and
    `create_compute_pipeline`, validate that:
    - supplied uniform-buffer, texture, and storage-image slices match the
      counts in `layout_bindings` (note: `create_picking_pipeline` intentionally
      continues passing `&[], &[]` for legacy descriptor-bound textures/storage
      images—see [`tech_debt.md` Entry 28](tech_debt.md#28-remove-legacy-non-bindless-descriptor-texture-support-texture2d--rwtexture2d-fields-in-parameterblock)—and the picking shaders
      document in a comment that bound textures are unsupported); and
    - for each `LayoutDescription::Uniform(desc)`, every flight frame's
      `RawUniformBuffer.byte_size >= desc.size`.

### 2.6 Removing Roc `stencil` / `StencilMode` and the broken `imported_texture` stub

- **Roc `RasterState` stencil removal:** Remove the `stencil` field and
  `StencilMode` type from `roc-platform/platform/RasterState.roc` altogether
  (noting in [`llm_notes/tech_debt.md`](tech_debt.md#27-roc-glue-rust_glue-emits-mut-c_void-for-single-variant-zst-tag-unions-in-the-host-abi) Entry 27 that narrowing
  `StencilMode` to a single-variant `[Disabled]` tag union triggers a `roc glue
  rust_glue` ZST ABI bug that emits `pub stencil: *mut c_void` against a 0-byte
  const size assertion), regenerate `roc-platform/src/roc_platform_abi.rs` via
  `just roc-platform glue`, default `stencil: StencilMode::DISABLED` directly in
  `roc-platform/src/host_graph.rs` / `roc-platform/src/game.rs`, and add a
  `llm_notes/tech_debt.md` entry for Roc host stencil support (`needs_stencil` +
  multi-variant `StencilMode`).
- **Roc `imported_texture`:** Remove `ResourcePlanner.imported_texture`,
  `ResourcePlanner.ImportedTex`, `PlannedImport`, `SampledTexSource.Imported`,
  and Roc's `HostGraph.import_decls` stub from `roc-platform/platform/` (keeping
  `RenderGraphDesc.roc` 1:1 with Rust's `mltrs-render-graph` `GraphDesc::imports`
  and `PlainBindings::imports`!), regenerate `roc_platform_abi.rs` via
  `just roc-platform glue`, pass `imports: vec![]` in `host_graph.rs`, and add a
  **near-term priority** entry to `llm_notes/tech_debt.md` for real bindless
  static/external sampled textures (KTX2 and RGBA pixel declarations) in Roc
  `ResourcePlanner` + `roc-platform`.

---

## 3. Concrete changes by layer

### 3.1 Roc `ShaderReflection`, `ResourcePlanner`, `RenderGraph`, and wire modules

1. **[`roc-platform/platform/ShaderReflection.roc`](../roc-platform/platform/ShaderReflection.roc):**
   - Remove `Imported(DeclaredResource)` from `SampledTexSource` (`line 243`,
     applied in Stage 3 / `#50` alongside `ResourcePlanner.roc` to avoid rebase
     conflicts with `#49`).
   - Make `BlockSchema(data, bindings)` and `UniformSpec(data, bindings)` nominal
     types (`:=`) alongside `PushSpec(data, bindings)`, `NoPush`,
     `GraphicsShader(data, bindings, push)`,
     `GraphicsIndirectShader(data, bindings, push)`, and
     `ComputeShader(data, bindings, push)` (keeping fields directly readable via
     `.field`):
     - `UniformSpec(data, bindings) := { parameter_name : Str, schema : BlockSchema(data, bindings) }`
       (the multi-block `index : U32` field is no longer needed since every Roc
       shader has one `ParameterBlock` at index 0).
     - `GraphicsShader(data, bindings, push) := { name, vertex_spv, fragment_spv, reflection_json, reflection, uniform_spec : UniformSpec(data, bindings), push : push }`
       (and matching `GraphicsIndirectShader` and `ComputeShader` with
       `compute_spv` + `workgroup_size`). Replacing
       `uniform_slots : uniforms -> List(U32)` with
       `uniform_spec : UniformSpec(data, bindings)` ties the shader descriptor's
       `(data, bindings)` type parameters directly to its reflected block!
2. **[`roc-platform/platform/RasterState.roc`](../roc-platform/platform/RasterState.roc):**
   - Remove `stencil : StencilMode` and `StencilMode` (`lines 11, 41, 51`).
3. **[`roc-platform/platform/ResourcePlanner.roc`](../roc-platform/platform/ResourcePlanner.roc):**
   - Remove `PlannedImport`, `import_decls`, `ImportedTex`, and
     `imported_texture` (`lines 38, 115, 138, 272-282, 411-418`).
   - Thread a running `chain_digest : List(U8)` through `ResourcePlanner` (starting
     at `[]` in `ResourcePlanner.empty`, mixed into
     `provenance_of(planner.chain_digest, name, summary, contents)` and updated
     on **every** declaration—`add_buffer`, `uniform_buffer`, `texture`, and
     `add_pipeline`) so two forked planners that diverge in *any* table produce
     distinct `Provenance` digests for all subsequent declarations while
     preserving shared pre-fork slots.
   - Change `PlannedPipeline.uniform_slots : List(U32)` to
     `uniform : ShaderReflection.DeclaredResource`
     (`{ id: config.uniform.index(), provenance: config.uniform.provenance() }`,
     lowering `[pipeline.uniform.id]` at `HostPipeline.uniform_buffers` so
     `HostPipeline` stays descriptor-layout-ordered).
   - Update opaque pipeline key types (`::`) to carry `(data, bindings, push)` as
     type parameters (`::` supports phantom type parameters directly, matching
     `BufferBinding(elem)` in `ShaderReflection.roc:289`, without storing
     closure-bearing `UniformSpec` values inside keys):
     - `GraphicsPipelineKey(data, bindings, push) :: { pipeline : PipelineRef, push : push }`
     - `GraphicsIndirectPipelineKey(data, bindings, push) :: { pipeline : PipelineRef, push : push }`
     - `ComputePipelineKey(data, bindings, push) :: { pipeline : PipelineRef, push : push }`
   - Update pipeline config and constructors (`lines 422-499`):
     - `RasterPipelineConfig(shader, data, bindings) : { name : Str, shader : shader, uniform : UniformSlot(data, bindings), raster : RasterState }`
     - `graphics_pipeline : ResourcePlanner, RasterPipelineConfig(GraphicsShader(data, bindings, push), data, bindings) -> (ResourcePlanner, GraphicsPipelineKey(data, bindings, push))`
     - `graphics_indirect_pipeline : ResourcePlanner, RasterPipelineConfig(GraphicsIndirectShader(data, bindings, push), data, bindings) -> (ResourcePlanner, GraphicsIndirectPipelineKey(data, bindings, push))`
     - `compute_pipeline : ResourcePlanner, { name : Str, shader : ComputeShader(data, bindings, push), uniform : UniformSlot(data, bindings) } -> (ResourcePlanner, ComputePipelineKey(data, bindings, push))`
4. **[`roc-platform/platform/RenderGraph.roc`](../roc-platform/platform/RenderGraph.roc):**
   - Thread `(data, bindings, ...)` through all 10 command constructors (`lines 47-166`)
     under **U2** (explicit `UniformSlot(data, bindings)` retained in each
     signature and checked against the pipeline key's `(data, bindings)`):
     - `dispatch : ComputePipelineKey(data, bindings, NoPush), UniformSlot(data, bindings), GroupCount, bindings -> RenderGraph(data)`
     - `dispatch_with_push : ComputePipelineKey(data, bindings, PushSpec(push_data, push_bindings)), UniformSlot(data, bindings), GroupCount, bindings, PushInput(push_data, push_bindings) -> RenderGraph(data)`
     - `draw_vertex_count : GraphicsPipelineKey(data, bindings, NoPush), UniformSlot(data, bindings), U32, bindings -> RenderGraph(data)`
     - `draw_vertex_count_with_push : GraphicsPipelineKey(data, bindings, PushSpec(push_data, push_bindings)), UniformSlot(data, bindings), U32, bindings, PushInput(push_data, push_bindings) -> RenderGraph(data)`
     - `draw_indexed : GraphicsPipelineKey(data, bindings, NoPush), IndexBufferSlot, UniformSlot(data, bindings), bindings -> RenderGraph(data)`
     - `draw_indexed_with_push : GraphicsPipelineKey(data, bindings, PushSpec(push_data, push_bindings)), IndexBufferSlot, UniformSlot(data, bindings), bindings, PushInput(push_data, push_bindings) -> RenderGraph(data)`
     - `draw_index_range : GraphicsPipelineKey(data, bindings, NoPush), IndexBufferSlot, UniformSlot(data, bindings), U32, U32, bindings -> RenderGraph(data)`
     - `draw_index_range_with_push : GraphicsPipelineKey(data, bindings, PushSpec(push_data, push_bindings)), IndexBufferSlot, UniformSlot(data, bindings), U32, U32, bindings, PushInput(push_data, push_bindings) -> RenderGraph(data)`
     - `draw_indexed_indirect : GraphicsIndirectPipelineKey(data, bindings, NoPush), IndexBufferSlot, UniformSlot(data, bindings), IndirectArgs, U32, U32, bindings -> RenderGraph(data)`
     - `draw_indexed_indirect_with_push : GraphicsIndirectPipelineKey(data, bindings, PushSpec(push_data, push_bindings)), IndexBufferSlot, UniformSlot(data, bindings), IndirectArgs, U32, U32, bindings, PushInput(push_data, push_bindings) -> RenderGraph(data)`
5. **[`roc-platform/platform/RenderGraphLower.roc`](../roc-platform/platform/RenderGraphLower.roc), [`RenderGraphValidate.roc`](../roc-platform/platform/RenderGraphValidate.roc), [`RenderGraphDesc.roc`](../roc-platform/platform/RenderGraphDesc.roc), and [`ValidatedRenderGraph.roc`](../roc-platform/platform/ValidatedRenderGraph.roc):**
   - Retain `CommandUniformNotInPipeline` in `RenderGraphLower.lower_command`
     (`line 492`, checking `command.pipeline.decl.uniform.id == command.uniform.slot`)
     for the U2 same-type/different-slot case (`pipe_a` with `params_b`), remove
     the now-unreachable `PipelineUniformCount` error variant from
     `RenderGraphValidate.roc`, and check `pipeline.uniform.provenance` against
     `planner.uniforms[pipeline.uniform.id]` in `check_pipeline_uniform`
     (`RenderGraphValidate.roc:1630`) so a foreign planner's `UniformSlot`
     passed to `ResourcePlanner.*_pipeline` reports `ForeignDeclaration` even
     when the draw call supplies a local slot of the same numeric index.
     *(Implementation note for `RenderGraphTests.roc:978-1009`: checking
     `pipeline.uniform.provenance` before `PipelineUniformMismatch` means a
     foreign `other_uniform` reports `ForeignDeclaration` rather than comparing
     against the local planner's unrelated slot 0; keep a local-slot test with a
     mismatched hand-built shader descriptor if pinning `PipelineUniformMismatch`
     directly.)*
   - Remove `SampledTex(Imported(...))` lowering (`RenderGraphLower.roc:274`)
     and `HostImport` / `import_decls` from `ValidatedRenderGraph.HostGraph`
     (`ValidatedRenderGraph.roc:44, 80, 148`), while keeping `RenderGraphDesc.roc`
     (`import_decls : List(ImportDecl)` and `ResourceRef.External`) 1:1 with Rust
     `GraphDesc` (matching `picking : MaybePicking` in `RenderGraphDesc.roc:49-51`).

### 3.2 Slang reflection (`crates/slang-reflection`) & CLI Roc codegen (`crates/cli/src/roc_codegen.rs` + templates)

1. **Enforce 1 non-empty `ParameterBlock<T>` in [`crates/slang-reflection/src/reflection/parameters.rs`](../crates/slang-reflection/src/reflection/parameters.rs):**
   - Reject any `ParameterBlock<T>` global whose reflected `element_type.fields`
     is empty (`struct Empty {}`).
   - After per-global and entry-point parameter checks complete in
     `reflect_entry_points` and `reflect_compute_entry_point`, require
     `parameter_block_count == 1` with a clear diagnostic naming the shader's
     `ParameterBlock` count (preserving existing specific diagnostics on
     minimal single-error shaders).
2. **Enforce single `ParameterBlock` and vertex-struct absence on synthetic `ReflectionJson` in [`crates/cli/src/roc_codegen.rs`](../crates/cli/src/roc_codegen.rs):**
   - In `Logical::graphics` (`line 1344`), add an explicit check:
     `ensure!(shader.vertex_entry_point.struct_parameter_names().is_empty(), ...)`
     before calling `self.entry(&shader.vertex_entry_point)`.
   - In `Logical::globals` (`line 1360`, or immediately after in `graphics` and
     `compute`), count `BlockKind::Uniform` entries and `ensure!(uniform_count == 1, "declares {uniform_count} ParameterBlock globals; Roc render-graph shaders must declare exactly one ParameterBlock<T>")`.
   - Drop `"UniformSlot"` from `exposed.extend(...)` at `roc_codegen.rs:301`
     since generated shader modules no longer mention `UniformSlot` in `shader`'s
     type signature.
3. **Emit nominal `:=` constructors and 3-parameter shader descriptors:**
   - Update [`crates/cli/templates/block_schema.roc.askama`](../crates/cli/templates/block_schema.roc.askama)
     to construct `BlockSchema.{ ... }`.
   - Update [`crates/cli/templates/shader_module.roc.askama`](../crates/cli/templates/shader_module.roc.askama)
     and `ShaderModule` / `ShaderDescriptor` in `roc_codegen.rs`:
     - Emit `UniformSpec.{ parameter_name: ..., schema: ... }`.
     - Emit `PushSpec.{ parameter_name: ..., schema: ... }` or `NoPush.{}`.
     - Emit `shader : {{ shader.kind }}({{ uniform.data_type }}, {{ uniform.bindings_type }}, {{ shader.push_type }})`
       built via `{{ shader.kind }}.{ ..., uniform_spec: {{ uniform.value }}, push: {{ shader.push_value }} }`.

### 3.3 Rust `mltrs-renderer`, CLI Rust codegen, and `roc-platform` host (Option 2A + 3a)

1. **Validated `RuntimeShader<K, P>` and `RuntimeComputeShader<P>` in [`crates/renderer/src/shaders/runtime.rs`](../crates/renderer/src/shaders/runtime.rs):**
   - Define sealed `pub trait PushSlot` (`NoPush`, `PushBlock<B>`, and
     `DynamicPush`) in [`crates/renderer/src/renderer/pipeline.rs`](../crates/renderer/src/renderer/pipeline.rs),
     and add `From<&PipelineHandle<$kind, DynamicPush>> for $key<DynamicPush>` in
     [`crates/renderer/src/renderer/render_graph.rs`](../crates/renderer/src/renderer/render_graph.rs)
     so `PlainPipeline` accepts `DynamicPush` handles while typed `RenderGraph`,
     `DynDrawNode`, and `FrameRenderer` reject them.
   - Parameterize `pub struct RuntimeShader<K: GraphicsDrawCall, P: PushSlot = NoPush> { inner: Arc<GraphicsShaderInner>, _marker: PhantomData<(K, P)> }`
     and `pub struct RuntimeComputeShader<P: PushSlot = NoPush> { inner: Arc<ComputeShaderInner>, _marker: PhantomData<P> }`
     with manual `Clone` implementations (`impl<K: GraphicsDrawCall, P: PushSlot> Clone for RuntimeShader<K, P>`
     and `impl<P: PushSlot> Clone for RuntimeComputeShader<P>`, avoiding spurious
     `K: Clone` / `P: Clone` bounds).
   - `RuntimeShader::<K, P>::new(reflection_json: &str, vertex_spv: &[u8], fragment_spv: &[u8]) -> anyhow::Result<Self>`:
     - Deserializes `ReflectionJson`, parses `vertex_spv` and `fragment_spv`
       with `read_spv` once, and stores `Vec<u32>` + `CString` entry-point names.
     - Validates `vertex_entry_point.struct_parameter_names().is_empty()` and
       `vertex_entry_point.declares_draw_index() == K::DECLARES_DRAW_INDEX`
       (moving the exact diagnostics from `PipelineConfig::validate_shader_interface`,
       updating the hint when called directly).
     - Validates `pipeline_layout.push_constant_ranges` (`len() <= 1`) against
       `P::EXPECTED_PUSH_BYTES`.
   - Update `RuntimeComputeShader::<P>::new` with `P::EXPECTED_PUSH_BYTES`
     validation so `create_compute_pipeline` also receives a pre-validated shader.
   - Make `ShaderAtlasEntry` and `ComputeShaderAtlasEntry` in
     [`crates/renderer/src/shaders/atlas.rs`](../crates/renderer/src/shaders/atlas.rs)
     `pub(crate)` (or remove the trait indirection inside `RendererPipeline` /
     `ComputeRendererPipeline` in favor of `Arc<GraphicsShaderInner>` /
     `Arc<ComputeShaderInner>`), keeping `ShaderAtlasRoot` and `NoAtlas` public.
2. **Typed `PipelineConfigBuilder<'t, K, P>` and `ComputePipelineConfigBuilder<'t, P>` in [`crates/renderer/src/renderer/pipeline.rs`](../crates/renderer/src/renderer/pipeline.rs):**
   - Change `PipelineConfig<'t, K: GraphicsDrawCall, P: PushSlot = NoPush>` to
     hold `pub(super) shader: RuntimeShader<K, P>` and
     `ComputePipelineConfig<'t, P: PushSlot = NoPush>` to hold
     `pub(super) shader: RuntimeComputeShader<P>`.
   - Change `PipelineConfigBuilder<'t, K: GraphicsDrawCall, P: PushSlot = NoPush>`
     to hold `pub shader: RuntimeShader<K, P>` (plus `texture_handles`,
     `uniform_buffer_handles`, `storage_texture_handles`) with a non-generic
     `pub fn build(self) -> PipelineConfig<'t, K, P>`.
   - Change `ComputePipelineConfigBuilder<'t, P: PushSlot = NoPush>` to hold
     `pub shader: RuntimeComputeShader<P>` with a non-generic
     `pub fn build(self) -> ComputePipelineConfig<'t, P>`.
   - Delete `PipelineConfig::validate_shader_interface` from `pipeline.rs:361`
     and remove its calls in `Renderer::init_pipeline` (`renderer.rs:1691`) and
     `Renderer::create_picking_pipeline` (`renderer.rs:1525`).
3. **Pre-allocation descriptor-count and uniform-buffer size validation (`3a`) in [`crates/renderer/src/renderer.rs`](../crates/renderer/src/renderer.rs) + picking shader comment:**
   - Add `validate_pipeline_resources(shader_name, &layout_bindings, &uniform_buffers_in_layout_frame_order, &textures, &storage_images) -> anyhow::Result<()>`
     and call it at the top of `init_pipeline`, `create_picking_pipeline`, and
     `create_compute_pipeline` **before** `PickingResources::init`,
     `ShaderPipelineLayout::create_from_atlas`, or
     `ComputeShaderPipelineLayout::create_from_atlas` creates any Vulkan objects:
     - Verify supplied uniform buffer count == total `LayoutDescription::Uniform`
       entries across all sets; supplied texture count == total
       `LayoutDescription::Texture` entries; supplied storage image count ==
       total `LayoutDescription::StorageImage` entries (`create_picking_pipeline`
       continues passing `&[], &[]` as won't-fix per
       [`tech_debt.md` Entry 28](tech_debt.md#28-remove-legacy-non-bindless-descriptor-texture-support-texture2d--rwtexture2d-fields-in-parameterblock)).
     - For each `LayoutDescription::Uniform(desc)` and corresponding
       `raw_frames`, verify `raw_frames[0].byte_size >= desc.size`.
   - Document in a comment in
     [`examples/gpu_picking/shaders/source/gpu_picking_id.shader.slang`](../examples/gpu_picking/shaders/source/gpu_picking_id.shader.slang),
     [`examples/gpu_picking/shaders/source/gpu_picking.shader.slang`](../examples/gpu_picking/shaders/source/gpu_picking.shader.slang),
     and [`crates/cli/fixtures/shaders/gpu_picking.shader.slang`](../crates/cli/fixtures/shaders/gpu_picking.shader.slang)
     that legacy descriptor-bound textures are unsupported in picking shaders
     (use bindless `Sampler2D.Handle` if a picking shader samples a texture).
4. **CLI Rust templates, `check_crate` stubs, snapshots, and example regeneration:**
   - Update [`crates/cli/templates/shader_atlas_entry.rs.askama`](../crates/cli/templates/shader_atlas_entry.rs.askama),
     [`crates/cli/templates/shader_compute_entry.rs.askama`](../crates/cli/templates/shader_compute_entry.rs.askama),
     and [`crates/cli/src/build_tasks.rs`](../crates/cli/src/build_tasks.rs) so
     generated `Shader` wraps `shader: RuntimeShader<Graphics, P>` /
     `RuntimeShader<GraphicsIndirect, P>` (or `RuntimeComputeShader<P>`),
     initializes it once in `Shader::init()` from `include_str!` +
     `include_bytes!`, calls
     `PipelineConfigBuilder { shader: self.shader.clone(), ... }.build()` (or
     `ComputePipelineConfigBuilder { shader: self.shader.clone(), ... }.build()`)
     in `pipeline_config`, and drops the now-unused `std::ffi::CString`,
     `std::io::Cursor`, and `ash::util::read_spv` imports from both templates so
     regenerated crates pass `just lint` with zero `unused_imports` warnings.
   - Update [`crates/cli/fixtures/check_crate/src/renderer/mod.rs`](../crates/cli/fixtures/check_crate/src/renderer/mod.rs)
     and `crates/cli/fixtures/check_crate/src/shaders/` stubs to match
     `PushSlot`, `RuntimeShader<K, P>`, `RuntimeComputeShader<P>`,
     `PipelineConfigBuilder<'a, K, P>::build()`, and
     `ComputePipelineConfigBuilder<'a, P>::build()`.
   - Run `just shaders` to regenerate `examples/*/src/generated/` across all 17
     examples, and review + accept updated CLI snapshots with
     `cargo insta test --workspace --accept`.
5. **Roc host (`roc-platform/src/`) and ABI glue:**
   - Run `just roc-platform glue` (`roc glue rust_glue ./src/ platform/main.roc`;
     verified `rust_glue` is installed locally for `release-fast-51a69dc7`
     matching `roc-platform/built_with_roc_version.txt`) to regenerate
     [`roc-platform/src/roc_platform_abi.rs`](../roc-platform/src/roc_platform_abi.rs)
     for the removal of `RasterState.stencil` and `HostGraph.import_decls`.
   - Update [`roc-platform/src/host_graph.rs`](../roc-platform/src/host_graph.rs)
     (remove `import_names` and `HostStencilMode`) and
     [`roc-platform/src/game.rs`](../roc-platform/src/game.rs#L390)
     (`HostPipelineHandle` holds `PipelineHandle<..., DynamicPush>`, and
     `create_pipeline` calls `RuntimeShader::<Graphics, DynamicPush>::new(...)`,
     `RuntimeShader::<GraphicsIndirect, DynamicPush>::new(...)`, and
     `RuntimeComputeShader::<DynamicPush>::new(...)`, then `.build()`).

### 3.4 Technical debt documentation (`llm_notes/tech_debt.md`)

Entries 27 (`roc glue rust_glue` single-variant ZST tag-union ABI bug) and 28
(removing legacy non-bindless descriptor texture support) are recorded in
[`llm_notes/tech_debt.md`](tech_debt.md) (after `main`'s Entries 25–26). During
implementation, append two more entries:

1. **Entry 29 (Near-term priority): Static/external bindless sampled textures (KTX2 and RGBA) in Roc `ResourcePlanner` and `roc-platform`.**
   - Explain that bindless `Sampler2D.Handle` is the default texture mechanism
     across Rust and Roc, that `ResourcePlanner.texture` (`GraphTex`) covers
     graph-owned GPU-written/ping-pong textures, and that display/2D/model
     shaders (`suzanne`, `viking_room`, `depth_texture`, `sprite_batch`,
     `space_invaders`, `watercolor`'s `paper_height`) need setup-uploaded static
     bindless sampled textures (`GraphDesc::imports` / `PlainBindings::imports`).
   - Record why the unimplemented `imported_texture(planner, Str)` stub was
     removed and outline the real design needed next (importing `.ktx2` bytes or
     declaring RGBA pixel textures with `SamplerOptions`/`TextureOptions` in
     `ResourcePlanner`, uploading via `mltrs::ktx` / `create_texture*` in
     `roc-platform`, and binding their `BindlessHandle<Sampler2D>` into
     `PlainBindings::imports`).
2. **Entry 30: Stencil-capable depth buffer and `StencilMode` support in `roc-platform`.**
   - Record that Roc `RasterState` omits `stencil` because `RocGame` currently
     initializes Vulkan with `needs_stencil = false` before `roc_config` runs
     (and single-variant `StencilMode := [Disabled]` hits Entry 27 in
     `rust_glue`), and note what enabling `Disabled` / `Write(U8)` /
     `TestEqual(U8)` requires (`needs_stencil : Bool` in `Game.Init` or host
     init ordering, plus capability-gated or validated `StencilMode`).

---

## 4. Boundary matrix: checks eliminated, moved, and retained

| Check / Invariant | Current Location | Target Disposition & Boundary |
| --- | --- | --- |
| **1 non-empty `ParameterBlock<T>` rule (`PipelineUniformCount`)** | Allowed in Rust reflection; runtime `PipelineUniformCount` in `RenderGraphValidate.roc:1631` | **Eliminated at Slang reflection time** (`crates/slang-reflection`, plus synthetic guard in `roc_codegen.rs`); unused `PipelineUniformCount` variant removed from `RenderGraphValidate.roc`. |
| **Cross-shader / wrong-schema `UniformSlot` on pipeline or draw/dispatch** | Typechecked on pipeline; runtime `CommandUniformNotInPipeline` / `CommandBlockSize` on draw/dispatch | **Eliminated at Roc compile time (`roc check`)** via `GraphicsShader(data, bindings, push)` and `*PipelineKey(data, bindings, push)` (Design U2). |
| **Same-type / different-slot `UniformSlot` (`params_a` on `pipe_a` vs `params_b` on `draw_*`)** | Runtime in `RenderGraphLower.roc:492` (`CommandUniformNotInPipeline`) | **Retained at one-time graph construction (`RenderGraph.new`)** under U2 (evaluated during `roc check` for top-level `Ok(...)` constant graphs; never runs in per-frame `draw`). |
| **Planner- and graph-minted Roc handles (`UniformSlot`, `*Binding`, `*PipelineKey`, `RenderGraph`, `ValidatedRenderGraph`)** | `::` opaque in `ShaderReflection.roc` / `ResourcePlanner.roc` / `RenderGraph.roc` | **Retained as `::` opaque** inside `pf`; codegen-constructed descriptors/schemas (`BlockSchema`, `UniformSpec`, `PushSpec`, `NoPush`, `*Shader`) use `:=` nominal types for direct field access. |
| **Synthetic `ReflectionJson` vertex struct in Roc codegen** | Dormant `Struct` arm in `roc_codegen.rs:1422` | **Rejected at CLI Roc codegen time** (`Logical::graphics` in `roc_codegen.rs`). |
| **Unsupported Roc `RasterState.stencil` & `imported_texture` stub** | Fails at host startup (`roc-platform/src/game.rs:212, 456`) | **Eliminated at Roc compile time** by removing `RasterState.stencil` and `imported_texture` / `ImportedTex` until implemented. |
| **Vertex input struct, `SV_DrawIndex` vs `Graphics`/`GraphicsIndirect`, & static `PushSlot` (`NoPush` / `PushBlock<B>`)** | Vertex checks repeated per pipeline in `pipeline.rs:361`; `P` unchecked on `PipelineConfigBuilder` | **Moved to one-time shader import (`RuntimeShader::<K, P>::new` / `RuntimeComputeShader::<P>::new`)** with sealed `PushSlot` (`DynamicPush` for plain-data hosts) + parameterless `.build()`. Deleted from `init_pipeline` and `create_picking_pipeline`. |
| **SPIR-V word alignment & JSON deserialization** | `RuntimeShader::new` / `RuntimeComputeShader::new` | **Retained at one-time shader import** (`RuntimeShader::<K, P>::new` and `RuntimeComputeShader::<P>::new`), assuming `reflection_json` was produced by our tooling. |
| **Pipeline descriptor counts & uniform buffer `byte_size >= reflected size`** | Unchecked slice indexing / unchecked range in `create_descriptor_sets` (`renderer.rs:4838-4895`) | **Added at Rust pipeline-creation preflight** (before Vulkan layout/pipeline/pool allocation in `init_pipeline`, `create_picking_pipeline`, `create_compute_pipeline`). |
| **Cross-FFI graph description, schema layouts, resource kinds/capacities/offsets (`PlainRenderGraph::new`)** | `crates/render-graph/src/runtime/plain.rs:248` (`validate` + `binding_errors`) | **Retained at Rust FFI / plain-graph setup boundary.** FFI carries plain data, not Roc type proofs; runs once at setup. |
| **Graph topology, texture read/write/mutate/previous hazards, control-flow & shared-uniform rules** | `RenderGraphLower.roc` + `RenderGraphValidate.roc` and `crates/render-graph/src/runtime/validate.rs` | **Retained at graph construction (`RenderGraph.new` / `PlainRenderGraph::new`).** Whole-graph properties cannot be proven locally per shader. |
| **Planner & `GraphSet` lineage (`ForeignDeclaration`, `GraphSet.contains` / `accept_submission`)** | Per-declaration BLAKE3 digests in `ResourcePlanner.roc`, `RenderGraphLower.roc`, `GraphSet.roc` | **Strengthened & retained.** `ResourcePlanner` chains `chain_digest` across declarations and `PlannedPipeline` records `uniform : DeclaredResource` so cross-fork slots (including on `*_pipeline`) report `ForeignDeclaration`. |
| **Buffer/index/indirect bounds & device limits (`maxImageDimension2D`, `maxDrawIndirectCount`)** | `RenderGraphValidate.roc`, `create_index_buffer`, `prepare_physical_textures`, `graph_backend.rs` | **Retained at setup / preparation / execution preflight.** Depend on runtime data values and physical Vulkan device limits. |
| **Live buffer liveness, frame value shape, mapped upload capacity, push payload range (`execute` / `submit`)** | `plain.rs:549, 568` and `graph_backend.rs:110-196` (`validate_uploads`, `validate_push_constants`, `validate_indirect_layout`) | **Retained at frame preflight.** Guards `unsafe` `copy_nonoverlapping` and raw Vulkan command recording against dropped handles or bad per-frame `PlainValue`s. |
| **Live shader hot reload interface drift (`assert_shader_interface_unchanged`)** | `crates/renderer/src/renderer.rs:5471` | **Retained at hot-reload compile time.** `.slang` files edited on disk after build time can change layouts at runtime; panicking with instructions to rerun `just shaders` is essential. |

---

## 5. Staged migration plan (in-place on the existing PR stack)

All changes will be folded directly into the existing open PR stack (`#46`–`#51`)
by editing the owning branches in place from bottom to top and rebasing upstack
after each layer (`gh stack checkout <branch>`, commit, `gh stack rebase --upstack`).
PRs `#46` (`vp/index-buffers-and-unified-graphics`) and `#47`
(`vp/shader-hot-reload-config`) are left untouched; work starts at `#48`.
*(Preflight before Stage 1: ensure any uncommitted edits to this plan or
`llm_notes/tech_debt.md` on `#51` are committed on `#51` first so the working
tree is clean for `gh stack checkout` and those commits rebase forward onto
`#51` automatically.)*

| Target PR / Branch | Scope folded into this branch |
| --- | --- |
| **#48** `vp/plain-data-graph-assembly` | Stage 1: 1 non-empty `ParameterBlock<T>` enforced in `crates/slang-reflection`, sealed `PushSlot` (`NoPush`, `PushBlock<B>`, `DynamicPush`), `RuntimeShader<K, P>`, `RuntimeComputeShader<P>`, `PipelineConfigBuilder<'t, K, P>::build()`, `ComputePipelineConfigBuilder<'t, P>::build()`, pre-allocation `validate_pipeline_resources`, picking-shader comment, CLI Rust templates + snapshots, regenerated `examples/*/src/generated/` and `roc-platform/src/generated/`, `docs/render_graph.md` (+ `AGENTS.md` if `ShaderAtlasEntry` visibility changes). |
| **#49** `vp/roc-codegen-split` | Stage 2a: 1-`ParameterBlock` + vertex-struct guards in `roc_codegen.rs`, nominal `:=` `ShaderReflection.roc` types with 3-param shader descriptors (leaving `SampledTexSource.Imported` untouched until `#50`), single-block Roc fixtures/snapshots + `#49`-local `graphics_slot` negative checks, `roc-platform/examples/basic-triangle/Generated/*`, `docs/roc_shader_codegen.md`. |
| **#50** `vp/roc-render-graph` | Stage 2b + Stage 3a: U2 typed `*PipelineKey(data, bindings, push)`, `uniform : UniformSlot(data, bindings)` config field, `PlannedPipeline.uniform : DeclaredResource` + `chain_digest` planner lineage, removal of `PipelineUniformCount`, removal of `RasterState.stencil` / `StencilMode`, removal of `imported_texture` / `ImportedTex` / `PlannedImport` / `HostImport` / `SampledTexSource.Imported` (keeping `RenderGraphDesc.roc` 1:1 with Rust `GraphDesc`), updated `BlockConsumer.roc` / `RenderGraphConsumer.roc` / `RenderGraphNegative.roc` / `RenderGraphTests.roc` / `ForeignSelection.roc`, `docs/roc_render_graph.md`. |
| **#51** `vp/roc-platform-host-and-triangle` | Stage 1 host call site + Stage 2c + Stage 3b: regenerated `roc-platform/src/roc_platform_abi.rs`, simplified `host_graph.rs` and `game.rs` (`RuntimeShader::<Graphics, DynamicPush>::new`, `RuntimeShader::<GraphicsIndirect, DynamicPush>::new`, `RuntimeComputeShader::<DynamicPush>::new` + `.build()`), updated Roc examples (`basic-triangle/*.roc`, `creative-coding-sep-23/main.roc` + `Generated/`), `invalid_uniform_slot.roc` fixture, `roc-platform/README.md`, and `llm_notes/tech_debt.md` entries 29–30 (alongside Entries 27–28). |

### Stage 1 — Edit `#48` (`vp/plain-data-graph-assembly`), then rebase upstack

1. `gh stack checkout vp/plain-data-graph-assembly`.
2. Enforce 1 non-empty `ParameterBlock<T>` per entry-point shader in
   `crates/slang-reflection/src/reflection/parameters.rs` (checked after
   per-global and entry-point parameter checks so existing single-error test
   diagnostics continue firing first).
3. Refactor `crates/renderer/src/shaders/runtime.rs` and
   `crates/renderer/src/renderer/pipeline.rs` to define sealed `PushSlot`
   (`NoPush`, `PushBlock<B>`, `DynamicPush`), `RuntimeShader<K: GraphicsDrawCall, P: PushSlot = NoPush>`,
   and `RuntimeComputeShader<P: PushSlot = NoPush>` (`Arc`-backed, private
   fields, manual `Clone` impls), moving vertex-struct, `SV_DrawIndex`, and
   `PushSlot` validation into `new`. Wire `DynamicPush` in
   `crates/renderer/src/renderer/render_graph.rs`.
4. Update `crates/renderer/src/shaders/atlas.rs` (`ShaderAtlasEntry` /
   `ComputeShaderAtlasEntry` visibility or internal representation) and
   `crates/renderer/src/renderer/pipeline.rs`
   (`PipelineConfigBuilder<'t, K, P>::build()` and
   `ComputePipelineConfigBuilder<'t, P>::build()`, removing
   `PipelineConfig::validate_shader_interface`).
5. Add pre-allocation `validate_pipeline_resources` (descriptor counts + uniform
   `byte_size >= desc.size`) in `crates/renderer/src/renderer.rs` before
   `PickingResources::init` and Vulkan layout/pipeline creation in
   `init_pipeline`, `create_picking_pipeline`, and `create_compute_pipeline`,
   and add the bound-textures-unsupported comment to
   `examples/gpu_picking/shaders/source/gpu_picking_id.shader.slang`,
   `examples/gpu_picking/shaders/source/gpu_picking.shader.slang`, and
   `crates/cli/fixtures/shaders/gpu_picking.shader.slang`.
6. Update `crates/cli/templates/shader_atlas_entry.rs.askama`,
   `crates/cli/templates/shader_compute_entry.rs.askama`,
   `crates/cli/src/build_tasks.rs`, and the stub types in
   `crates/cli/fixtures/check_crate/`.
7. Regenerate all 17 Rust examples via `just shaders`, regenerate
   `roc-platform/src/generated/` via
   `cargo run -p mltrs-cli -- shaders compile --crate-dir roc-platform` (still
   present on `#48`–`#50` before `#51` removes it) + `cargo fmt`, review diffs,
   update `docs/render_graph.md` (and `AGENTS.md` if needed), and accept updated
   CLI snapshots via `cargo insta test --workspace --accept`.
8. Verify `#48` (`cargo check --workspace --all-targets`, `just test`,
   `cargo check --manifest-path roc-platform/Cargo.toml --all-targets`), commit,
   and run `gh stack rebase --upstack` (note: `#49`'s 0/2-block Roc fixtures
   are updated immediately in Stage 2 after the rebase).
   - *Expected rebase conflict on `#51` (`vp/roc-platform-host-and-triangle`):*
     `#51` intentionally deletes `roc-platform/src/generated/` and switches
     `roc-platform/src/game.rs` to `RuntimeShader::new`. Resolve the
     modify/delete conflict by keeping the deletion (`git rm -r roc-platform/src/generated/`),
     and update `game.rs`'s `create_pipeline` call site to
     `RuntimeShader::<Graphics, DynamicPush>::new`,
     `RuntimeShader::<GraphicsIndirect, DynamicPush>::new`, and
     `RuntimeComputeShader::<DynamicPush>::new` + `.build()` during `#51`'s
     rebase (or immediately on `#51` in Stage 4 below).

### Stage 2 — Edit `#49` (`vp/roc-codegen-split`), then rebase upstack

1. `gh stack checkout vp/roc-codegen-split`.
2. Update `crates/cli/src/roc_codegen.rs` and
   `crates/cli/templates/{shader_module,block_schema}.roc.askama` to enforce
   `uniform_count == 1` (Option 1C) and vertex-struct absence, drop unused
   `"UniformSlot"` exposure from generated shader modules, and emit nominal `:=`
   constructors with 3-parameter shader types
   `GraphicsShader(data, bindings, push)`,
   `GraphicsIndirectShader(data, bindings, push)`, and
   `ComputeShader(data, bindings, push)`.
3. Update `roc-platform/platform/ShaderReflection.roc` (`BlockSchema` and
   `UniformSpec` as `:=` nominals, 3-parameter `*Shader` nominals with
   `uniform_spec`; leave `SampledTexSource.Imported(U32)` untouched on `#49` so
   `#50` rebases cleanly without a `SampledTexSource` conflict).
4. Split `crates/cli/fixtures/roc_codegen/roc_blocks.shader.slang` into
   1-`ParameterBlock` fixtures (preserving all pure-data `Tint`, mixed
   `BlockParams`, `BlockPush`, and `Std430` `float3` pointee assertions in
   `BlockConsumer.roc`), replace `#49`'s `shader.uniform_slots` helpers in
   `BlockConsumer.roc` and `crates/cli/tests/roc_codegen.rs` with a `#49`-local
   `graphics_slot : GraphicsShader(data, bindings, push), UniformSlot(data, bindings) -> U32`
   check (testing `WrongUniformType`, `IndirectAsDirect`, and `WrongPointee`
   without needing `ResourcePlanner.roc`), move 0-block (`roc_no_blocks.shader.slang`)
   and 2-block cases to `roc_codegen.rs` error unit tests, regenerate
   `roc-platform/examples/basic-triangle/Generated/*`, accept updated Roc CLI
   snapshots (`cargo insta test --workspace --accept`), and update
   `docs/roc_shader_codegen.md`.
5. Verify `#49` (`just test`, `just roc-codegen-test`), commit, and run
   `gh stack rebase --upstack` (expect small localized conflicts in `#50` on
   `BlockConsumer.roc` / `crates/cli/tests/roc_codegen.rs` and in `#51` on
   `Generated/`).

### Stage 3 — Edit `#50` (`vp/roc-render-graph`), then rebase upstack

1. `gh stack checkout vp/roc-render-graph`.
2. Update `ResourcePlanner.roc` (`chain_digest` history hashing in
   `provenance_of`, `PlannedPipeline.uniform : DeclaredResource`,
   `uniform : UniformSlot(data, bindings)` config field, and phantom-parameter
   `*PipelineKey(data, bindings, push)`) and `RenderGraph.roc` (U2 explicit
   `UniformSlot(data, bindings)` checked against key types).
3. Remove `stencil` and `StencilMode` from `RasterState.roc`, remove
   `PipelineUniformCount` and check `pipeline.uniform.provenance` in
   `RenderGraphValidate.roc`, and remove `imported_texture` / `ImportedTex` /
   `PlannedImport` / `HostImport` / `SampledTexSource.Imported` across
   `ResourcePlanner.roc`, `ShaderReflection.roc`, `RenderGraphLower.roc`, and
   `ValidatedRenderGraph.roc` (leaving `RenderGraphDesc.roc` 1:1 with Rust
   `GraphDesc`).
4. Update `BlockConsumer.roc` (replacing its `Imported` binding case with
   `ReadPrevious`), `RenderGraphConsumer.roc`, `RenderGraphNegative.roc`,
   `roc-platform/platform-tests/ForeignSelection.roc`,
   `roc-platform/platform-tests/RenderGraphTests.roc` (adding the U2 same-type /
   different-slot `CommandUniformNotInPipeline` test, foreign `UniformSlot` on
   `*_pipeline`, and post-fork `chain_digest` divergence tests; removing
   `no_block_shader` / `two_block_shader` / `imported_texture` /
   enabled-stencil cases), and `docs/roc_render_graph.md`.
5. Verify `#50` (`just test`, `just roc-codegen-test`,
   `just roc-platform roc-test`), commit, and run `gh stack rebase --upstack`.

### Stage 4 — Edit `#51` (`vp/roc-platform-host-and-triangle`) and push the stack

1. `gh stack checkout vp/roc-platform-host-and-triangle`.
2. Regenerate `roc-platform/src/roc_platform_abi.rs` via
   `just roc-platform glue`, and simplify `roc-platform/src/host_graph.rs` and
   `roc-platform/src/game.rs` (remove `import_names` and `HostStencilMode`; use
   `RuntimeShader::<Graphics, DynamicPush>::new`,
   `RuntimeShader::<GraphicsIndirect, DynamicPush>::new`, and
   `RuntimeComputeShader::<DynamicPush>::new` + `.build()`).
3. Update the Roc examples (`basic-triangle/*.roc`,
   `creative-coding-sep-23/main.roc`). Migrate hand-written Roc code throughout
   `roc-platform/examples/` to method syntax where the function belongs to the
   receiver's nominal type module: use `$planner.uniform_buffer(...)` and
   `$planner.graphics_pipeline(...)`, not `ResourcePlanner.uniform_buffer(planner, ...)`
   or `ResourcePlanner.graphics_pipeline(planner, ...)`. Use a local
   `var $planner = ...` and mixed tuple destructuring
   (`($planner, params) = $planner.uniform_buffer(...)`) instead of numbered
   planner bindings; keep module-qualified constructors and functions without a
   matching nominal receiver (such as `RenderGraph.new(...)` and
   `RenderGraph.draw_indexed(...)`):
   - **Single-graph fixtures (`main.roc`, `creative-coding-sep-23/main.roc`, `invalid_values.roc`, `invalid_extra_values.roc`, `invalid_value_type.roc`, `invalid_game.roc`, and top-level destructure fixtures `invalid_graph.roc`, `invalid_index_bounds.roc`, `invalid_uniform_slot.roc`):**
     Bind `Ok(graphs) = { var $planner = ResourcePlanner.empty ... RenderGraph.new($planner, node).map_ok(GraphSet.single) }`
     directly at top level so constant evaluation still folds the block and
     `roc-platform/ci/all_tests.sh`'s `check_rejects` grep (`"Ok(graphs)"`)
     continues matching the exact destructure site.
   - **Multi-graph / shared-planner fixtures (`local_graphs.roc`, `invalid_selected_values.roc`):**
     Bind `(Ok(graphs), Ok(single)) = { var $planner = ... }` so `graphs` is
     built from `$planner` after the first two `draw_triangle` calls and `single`
     is built after the third (preserving immutable planner snapshots without
     leaking `"third"`'s pipeline/uniform into `graphs`'s `HostGraph`).
   - **Post-setup `expect` fixtures (`two_draws.roc`, `tuple_render_graphs.roc`):**
     Return the needed immutable planner snapshot / slots alongside `Ok(graphs)`
     from the setup block—specifically, in `two_draws.roc`, build `Ok(graphs)`
     *before* the negative `"range"` `expect` grows its own local planner copy
     so `host.pipelines.len() == 2` and `host.uniform_buffers.len() == 2` stay
     exact; in `tuple_render_graphs.roc`, return `(planner, nodes, Ok(graphs))`
     so `values_of` reuses the immutable 12-draw `planner` across all arity
     expectations.
   - Add the `invalid_uniform_slot.roc` negative fixture in `basic-triangle/`
     (wired into `roc-platform/ci/all_tests.sh`), and regenerate example
     `Generated/` trees via `just roc-platform roc-shaders`.
4. Add entries 29 (near-term static/external bindless sampled textures in Roc)
   and 30 (Roc host stencil support, referencing Entry 27's `rust_glue` ZST
   note) to `llm_notes/tech_debt.md`, and update `roc-platform/README.md`.
5. Run the full verification matrix (§6.2) on `#51`, commit, and push the
   updated stack with `gh stack push` (and update PR descriptions for `#48`–`#51`
   if needed).

---

## 6. Test strategy, repository commands, and regeneration impact

### 6.1 Test coverage required

1. **Negative Roc compile-time checks (`crates/cli/tests/roc_codegen.rs` + `RenderGraphNegative.roc`):**
   - `WrongPipelineUniformType`: passing `pull_params` (`VertexPullingFloat3`)
     to `ResourcePlanner.graphics_pipeline` for `BasicTriangle.shader` fails
     `roc check` with 1 type mismatch.
   - `WrongCommandUniformType`: passing `pull_params` to `RenderGraph.draw_indexed`
     with `BasicTriangle`'s `pipe` fails `roc check` with 1 type mismatch.
   - `WrongBufferElement`, `IndirectShaderAsGraphics`, `MissingPushConstant`,
     `PushOnNoPushPipeline`, `IndirectArgsNotCommands`,
     `IndirectOnGraphicsPipeline`, and `WrongPointee` continue failing `roc check`
     with 1 error and 0 warnings.
   - `StencilFieldRemoved`: attempting to pass a `stencil` field on `RasterState`
     fails `roc check`.
2. **Same-type / different-slot U2 identity & planner-lineage checks (`RenderGraphTests.roc` + `basic-triangle` fixture):**
   - In `roc-platform/platform-tests/RenderGraphTests.roc`:
     - two `UniformSlot`s `params_a` and `params_b` minted from the *same*
       `triangle_params` spec, `pipe_a` created with `uniform: params_a`, and
       `RenderGraph.draw_indexed(pipe_a, indices, params_b, bindings)` asserted
       to fail `RenderGraph.new` with `CommandUniformNotInPipeline`
       (`"draw0 writes uniform ..., which pipeline ... does not read"`);
     - a foreign `UniformSlot` of the same `triangle_params` schema passed to
       `ResourcePlanner.graphics_pipeline` (while `draw_*` passes the local slot
       0) asserted to fail `RenderGraph.new` with `ForeignDeclaration`;
     - two forked planners that diverge in `buffers` before both declaring an
       identically-named `uniform_buffer` at slot `0` asserted to fail with
       `ForeignDeclaration` when mixed (`chain_digest`).
   - Add a negative fixture `invalid_uniform_slot.roc` beside
     `roc-platform/examples/basic-triangle/main.roc` (registered in
     `roc-platform/ci/all_tests.sh`) proving top-level `Ok(graphs) = { ... RenderGraph.new(...) ... }`
     with `pipe_a` + `params_b` fails `roc check` via constant evaluation.
3. **Slang reflection & CLI Roc codegen error + positive fixture tests (`crates/cli/src/build_tasks.rs`, `crates/cli/src/roc_codegen.rs`, `BlockConsumer.roc`):**
   - Unit tests (compiler-independent, run in `just test`) proving:
     - 0-`ParameterBlock`, empty-`ParameterBlock` (`struct Empty {}`), and
       2-`ParameterBlock` shaders fail Slang reflection (`prepare_reflected_shader` /
       `prepare_reflected_compute_shader`) with clear diagnostics, without
       shadowing existing single-error entry-point or push-block diagnostics;
     - synthetic `ReflectionJson` with 0/2 `ParameterBlock`s or a vertex
       `EntryPointParameter::Struct` fails `roc_codegen.rs`.
   - Positive `BlockConsumer.roc` and `RenderGraphConsumer.roc` pass `roc test`
     over freshly generated single-uniform fixtures covering pure-data uniform
     blocks, mixed data/pointer/handle blocks, push blocks, compute repeat
     passes, and `Std430` `float3` pointees (`PairVertex`, `TailVertex`,
     `WideVertex`).
4. **Rust `RuntimeShader` interface and pipeline resource preflight tests (`crates/renderer/`):**
   - GPU-free unit tests in `crates/renderer/src/shaders/runtime.rs` and
     `crates/renderer/src/renderer/pipeline.rs` (or `renderer.rs`):
     - `RuntimeShader::<Graphics, NoPush>::new` accepts a `SV_VertexID` shader and
       rejects a `SV_DrawIndex` shader (naming `RuntimeShader::<GraphicsIndirect, _>::new`).
     - `RuntimeShader::<GraphicsIndirect, NoPush>::new` accepts a `SV_DrawIndex` shader
       and rejects a non-`SV_DrawIndex` shader.
     - Both `RuntimeShader::<K, P>::new` and `RuntimeComputeShader::<P>::new`
       enforce `PushSlot`: `NoPush` rejects a push-constant shader, `PushBlock<B>`
       rejects a `NoPush` or wrong-size push-constant shader, and `DynamicPush`
       accepts both `0` and `1` push ranges while statically preventing use in
       typed `RenderGraph`, `DynDrawNode`, or `FrameRenderer`.
     - Both reject a vertex `EntryPointParameter::Struct` with the `SV_VertexID`
       + `mltrs::ImmutableAddr<T>` diagnostic, and return `Err` on misaligned
       SPIR-V or malformed JSON.
     - `validate_pipeline_resources` returns `Err` (never panics) when
       `uniform_buffer_handles.len()` != reflected `ConstantBuffer` count, when
       texture/storage-image counts mismatch, or when a uniform buffer's logical
       `byte_size` is smaller than `uniform_buffer_description.size`.
   - Verify `crates/renderer/tests/render_graph_api_compile.rs` passes (and add
     negative cases confirming `PipelineConfigBuilder` / `ComputePipelineConfigBuilder`
     cannot flip a `Shader`'s `Graphics` vs `GraphicsIndirect` kind or `PushSlot`,
     and that `DynamicPush` handles cannot enter typed `RenderGraph` or `DynDrawNode`).
5. **Shader hot reload verification:**
   - `just roc-platform test` runs both `basic-triangle` and
     `creative-coding-sep-23` headlessly under lavapipe with
     `VKR_SHADER_HOT_RELOAD=0` (precompiled SPIR-V via `RuntimeShader<K, DynamicPush>`) and
     `VKR_SHADER_HOT_RELOAD=1` (live Slang recompilation +
     `assert_shader_interface_unchanged`).
   - Add/retain unit test coverage on `assert_shader_interface_unchanged`
     confirming interface drift on hot reload still panics as documented.

### 6.2 Verification commands (per `AGENTS.md` and `docs/testing.md`)

```bash
# 1. Regenerate Rust example shaders (plus roc-platform/src/generated/ on #48) and format Rust sources (Stage 1)
just shaders
cargo run -p mltrs-cli -- shaders compile --crate-dir roc-platform  # on #48 only (deleted on #51)
cargo fmt

# 2. Fast workspace-wide check (all targets) and lint gate (`just lint` runs clippy in debug and --release)
cargo check --workspace --all-targets
just lint

# 3. Normal test suite (CLI codegen, render-graph, renderer API compile harness, CPU tests)
#    If CLI templates changed, inspect diffs and accept snapshots with:
#    cargo insta test --workspace --accept
just test

# 4. Regenerate Roc example shaders and ABI glue (Stages 2–4)
just roc-platform roc-shaders
just roc-platform glue
cargo check --manifest-path roc-platform/Cargo.toml --all-targets

# 5. Real-Roc codegen gate and full Roc platform + headless lavapipe hot-reload suite
just roc-codegen-test
just roc-platform test

# 6. Headless Vulkan validation-layer sweep across GPU readback and all Rust examples
just sweep
```

*(Note: if `crates/renderer/fixtures/api_compile/cases/` files are added or
edited, format them directly with
`rustfmt --edition 2024 crates/renderer/fixtures/api_compile/cases/*/*.rs`, as
`api_compile` is excluded from the workspace.)*

### 6.3 Regenerated artifacts and documentation impact

- **Regenerated tool-owned directories (never hand-edited):**
  - `examples/*/shaders/compiled/*` and `examples/*/src/generated/*` (via `just shaders`)
  - `crates/cli/src/snapshots/*.snap` (via `cargo insta test --workspace --accept`)
  - `roc-platform/examples/*/shaders/compiled/*` and `roc-platform/examples/*/Generated/*` (via `just roc-platform roc-shaders`)
  - `roc-platform/src/roc_platform_abi.rs` (via `just roc-platform glue`)
- **Reference docs to update alongside code (`AGENTS.md` rule):**
  - [`docs/roc_shader_codegen.md`](../docs/roc_shader_codegen.md): single-`ParameterBlock`
    requirement and 3-parameter `GraphicsShader(data, bindings, push)` /
    `GraphicsIndirectShader` / `ComputeShader` nominal descriptors.
  - [`docs/roc_render_graph.md`](../docs/roc_render_graph.md): `uniform : params`
    pipeline config field, `*PipelineKey(data, bindings, push)`, U2 setup-time
    slot identity check + const-evaluation qualification, `chain_digest`
    history-chained `Provenance` + `PlannedPipeline.uniform` lineage check,
    removal of `PipelineUniformCount`, removal of `RasterState.stencil`, and
    removal of `imported_texture`.
  - [`docs/render_graph.md`](../docs/render_graph.md): `PushSlot` (`NoPush`,
    `PushBlock<B>`, `DynamicPush`), `RuntimeShader<K, P>` / `RuntimeComputeShader<P>`
    typed import validation, and `PipelineConfigBuilder<'t, K, P>::build()`.
  - [`roc-platform/README.md`](../roc-platform/README.md): update `uniforms: { params: params }`
    in the platform snippet to `uniform: params`.
  - [`AGENTS.md`](../AGENTS.md): update line 39 if `ShaderAtlasEntry` becomes
    crate-internal while `ShaderAtlasRoot` remains the public `atlas` trait.
  - [`llm_notes/tech_debt.md`](tech_debt.md): add entries 29 and 30 (alongside
    Entries 27–28).

---

## 7. Residual risks and verification boundaries

1. **Roc compiler & `rust_glue` version coupling:**
   - Local checkout has `Roc compiler version release-fast-51a69dc7` with
     matching `rust_glue` installed (`~/.local/share/roc/release-fast-51a69dc7/rust_glue`),
     matching `roc-platform/built_with_roc_version.txt`. Compatibility with
     other Roc builds (such as `roc-platform/ci/roc_nightly.txt`, if different)
     remains unverified until CI runs or that toolchain is invoked explicitly.
2. **Roc nonblocking compilation in ad-hoc `roc` runs:**
   - As documented in `roc-coding`, plain `roc main.roc` can still attempt
     execution despite static type errors (while exiting nonzero). All compile-time
     guarantees rely on `roc check` (which `just roc-codegen-test`,
     `just roc-platform roc-test`, `just roc-platform test`, and `just pre-commit`
     enforce).
3. **Tool-generated metadata assumption (`ReflectionJson` & `ShaderReflection`):**
   - Renderer and Roc validation assume `ReflectionJson` and generated
     `ShaderReflection` descriptors come from `mltrs-slang-reflection` / `mltrs
     shaders compile` rather than adversarial hand-crafted inputs.
   - `RuntimeShader::<K, P>::new`, `RuntimeComputeShader::<P>::new`,
     `validate_pipeline_resources`, `PlainRenderGraph::new`, and frame-submit
     preflight (`validate_uploads`, `validate_push_constants`,
     `validate_indirect_layout`) enforce caller/host interface and capacity
     invariants against that tool-generated metadata, without re-reflecting
     SPIR-V bytecode or attempting to prove in-bounds shader BDA dereferences.
4. **Rust typed `RenderGraph` same-type `UniformBufferHandle` mismatch:**
   - Just like Roc U2, Rust's typed `RenderGraph` (`draw_indexed(&pipeline, &index_buffer, &uniform_buffer, bindings)`)
     takes `&uniform_buffer` separately from `Resources { params_buffer: &uniform_buffer }`,
     and `PipelineHandle<K, P>` does not currently verify that the draw's
     `UniformSlot` is the exact `UniformBufferHandle` bound into `pipeline`'s
     `VkDescriptorSet`. Changing Rust's typed `RenderGraph` node API is out of
     scope of this plan, though worth noting as the exact Rust counterpart to U2.
