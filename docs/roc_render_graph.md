# Roc render graph

The Roc platform builds render graphs in pure Roc, mirroring the Rust
`mltrs-render-graph` API: explicit resource declarations, typed nodes,
lowering into the plain-data `GraphDesc` + `SchemaTable` that
`mltrs_render_graph::plain` executes, and the same logical validation. The
modules live in `roc-platform/platform/`; apps import the exposed ones as
`pf.ResourcePlanner`, `pf.RenderGraph`, `pf.GraphSet`, and `pf.RasterState`.

An app hands its graphs to the platform with `Game.new`; the host copies
every `HostGraph` once at setup, creates its resources, and executes the graph
each frame's `draw` selects (see [Host execution](#host-execution)).

## Building a graph

```roc
Ok(graph) = {
    var $planner = ResourcePlanner.empty
    ($planner, vertices) = $planner.singleton_buffer(
        "vertices",
        BasicTriangle.Vertex.packer,
        [{ position: left, color: red }, { position: top, color: blue }, { position: right, color: green }],
    )
    ($planner, indices) = $planner.index_buffer("indices", [0, 1, 2], 3)
    ($planner, params) = $planner.uniform_buffer("params", BasicTriangle.params)
    ($planner, pipe) = $planner.graphics_pipeline(
        { name: "basic_triangle", shader: BasicTriangle.shader, uniform: params, raster: RasterState.default },
    )
    node = RenderGraph.draw_indexed(pipe, indices, params, { vertices: vertices.addr() })

    RenderGraph.new($planner, node).map_ok(GraphSet.single)
}

game = Game.new({ init!, graphs: graph, draw })

draw = |frame| graph.draw({ mvp: mvp_with_aspect_ratio(frame.aspect_ratio) })
```

`roc-platform/examples/basic-triangle/main.roc` is this graph in full.

`RenderGraph.new` returns `Try(_, [InvalidRenderGraph(Str)])`. The new
compiler's `Try` has `map_ok`, not `and_then`/`try`; `GraphSet.single` cannot
fail, so it composes with `map_ok`.

## Resources (`ResourcePlanner`)

Each constructor appends a declaration and returns the grown planner with a
typed slot: `singleton_buffer`, `immutable_buffer`, `indirect_buffer`
(`DrawIndexedIndirectCommand` records), `cpu_updated_buffer`,
`gpu_updated_buffer`, `index_buffer`, `uniform_buffer` (from a generated
`UniformSpec`), `texture`, and the `graphics_pipeline`,
`graphics_indirect_pipeline`, and `compute_pipeline` keys. Slots expose the
Rust binding methods (`addr`, `addr_at`, `read_addr`, `current`, `previous`,
`read`, `read_previous`, `write`, `mutate`) as Roc methods.

A planner only grows, so slots from earlier states in one chain stay valid.
Every resource and pipeline declaration records a `ShaderReflection.Provenance`
with its name and a BLAKE3 digest. That digest hashes the planner's previous
`chain_digest`, the declaration metadata, and any initial bytes or SPIR-V.
Slots, `UniformSlot`s, and bindings carry `DeclaredResource` values of `{ id,
provenance }`, and pipeline keys keep their full `PlannedPipeline` declaration.
`RenderGraph.new` rejects any reference whose provenance differs from the
planner entry at its id (`ForeignDeclaration`), so separate planners cannot
alias ids. `RenderGraph.new` checks provenance once and omits it from
`ValidatedRenderGraph`, so `draw` does not inspect it.

Branching from one planner forks it:

- Both forks keep the pre-fork slots, and graphs built from either fork accept
  them.
- Once the forks declare different resources or pipelines, `chain_digest`
  diverges and every post-fork declaration gets a distinct provenance, even at
  the same id and name. Mixing post-fork slots across branches reports
  `ForeignDeclaration`.
- Only identical calls made on the same planner state share a provenance.
- `ValidatedRenderGraph` includes every buffer, uniform buffer, and pipeline in
  the planner passed to `RenderGraph.new`. Fork before declaring branch-only
  resources so neither branch's `HostGraph` allocates the other's resources.

The Roc host allocates no stencil buffer, so `RasterState` omits stencil mode.
`ResourcePlanner` has no external texture declarations, so sampled bindings
read only logical graph textures. `RenderGraphDesc` retains an empty
`import_decls` list and `ResourceRef.External` to match Rust's `GraphDesc`.

## One parameter block per pipeline

As in Rust's `GraphDesc` (`PipelineDecl::params`) and `PlainRenderGraph`, each
render-graph shader declares one non-empty `ParameterBlock<T>` global. Each
command stages one uniform buffer, so additional parameter blocks would receive
no data and their bindings would bypass hazard analysis. Slang reflection
enforces this rule, so every generated shader descriptor qualifies.

Each shader descriptor carries its block's split types, such as
`GraphicsShader(data, bindings, push)`. Pipeline constructors take `uniform :
UniformSlot(data, bindings)` and return a matching `*PipelineKey(data,
bindings, push)`. Every command takes both the key and a `UniformSlot(data,
bindings)`, so passing another block's slot to a pipeline or command is a type
error.

Two slots from one `UniformSpec` share a static type, so `RenderGraph.new`
checks slot identity and planner ownership:

- `CommandUniformNotInPipeline`: a command writes a different uniform slot id
  than the slot bound to its pipeline.
- `ForeignDeclaration`: a pipeline or command references a `UniformSlot` from
  another planner chain or diverged fork.
- `PipelineUniformUndeclared`: a hand-built `UniformSlot` names a slot id
  outside the planner's uniform table.
- `PipelineUniformMismatch`: a hand-built shader descriptor or `UniformSpec`
  disagrees with the shader's reflected `ParameterBlock` name or byte size.

When a module binds `Ok(graph) = RenderGraph.new(...)` at top level from
constant inputs, `roc check` folds the call at compile time. If validation
returns `Err`, `roc check` reports a non-exhaustive destructure without the
`InvalidRenderGraph` string, while `roc test` and host setup print the message.
Graphs built from runtime inputs run `RenderGraph.new` once at setup.

## Nodes (`RenderGraph`)

`dispatch`, `draw_vertex_count`, `draw_indexed`, `draw_index_range`, and
`draw_indexed_indirect` take a `NoPush` pipeline key and a `UniformSlot` of the
key's `(data, bindings)` types. A shader with a `PushSpec` uses the
`*_with_push` variant, which also takes the complete push input
`{ data, bindings }`, fixed at build time as in Rust.
Passing push input to a `NoPush` pipeline or omitting it for a push pipeline
is a type error. A node's frame value is its uniform's `*Data`.

`upload(cpu_slot)` takes `List(elem)` each frame; `optional(inner)` takes
`[None, Some(frame)]` and supplies `Absent` for every inner value on `None`;
`repeat(body)` takes `{ count, body }`; `from_tuple_2`..`from_tuple_12` and
`list` compose graphs.

Nodes sharing a uniform slot must supply the same data each frame, since the
buffer is written once per frame: packing crashes on a mismatch, and sharing a
slot across `repeat` or `optional` scopes is a validation error.

## Lowering and validation

`RenderGraphLower.roc` mirrors `runtime/lower.rs`, except that every block
schema carries its field layout, planner buffers and textures lower
one-to-one, and uniforms and pipelines intern on use. `RenderGraphValidate.roc`
ports `runtime/validate.rs` error for error, plus the binding checks of the
Rust plain path (block sizes, layouts, buffer address bounds) and declaration
checks Rust makes at resource creation: index buffers are nonempty, have a
nonzero vertex count, and every index is below it (the error names the
buffer, position, index, and vertex count); index ranges and indirect command
ranges fit; initial items fit capacities.

## Host wire form

`ValidatedRenderGraph.HostGraph` carries every buffer (role, element size,
length, packed bytes or indices with their vertex count), uniform buffer size,
pipeline (SPIR-V, reflection JSON, uniform buffer slot, `RasterState`), and
the lowered `GraphDesc` and `SchemaTable`, with
`uniform_slots`/`pipeline_indices` mapping description ids to host tables. A
frame is `GraphSet.Draw { graph_id, values : List(HostFrameValue) }`, one
value per `ValueDecl`. `GraphSet.select` crashes when its selector returns a
graph the set did not register, and `GraphSet.draw` selects through it: each `ValidatedGraph` carries its host
graph's digest, and `GraphSet.contains` matches it against the set's graph at
that id. Every type at this boundary, including each tag
payload record, is nominal and non-polymorphic so `roc glue` names each Rust
struct.

## Game

`platform/main.roc` requires a `game : Game`, built by `Game.new` from:

- `init! : {} => Game.Init`, run once before the window opens. `Game.Init` is
  `{ window_title, shader_hot_reload, shaders_source_dir }`;
  `Game.Init.titled(title)` leaves hot reload off with no source dir.
- `graphs : GraphSet(g)`, the registered render graphs.
- `draw : Game.Frame -> GraphSet.Submission(g)`, called every frame with
  `{ aspect_ratio, elapsed }` (width over height, and seconds since startup).

`Game.new` ties `draw`'s submissions to the registered set's type, so drawing
from a set of another type is a type error. Two sets of the same type share a
`Submission` type, so each submission also carries its graph's digest, and
`GraphSet.accept_submission` crashes when it does not match the registered
set's graph at that id. The platform provides three entrypoints:
`roc_init` (`Game.Init`), `roc_config` (`Game.HostConfig`, every graph's
`HostGraph`, read once at setup without calling `draw`), and `roc_draw`
(`GraphSet.Draw`).

### Shader hot reload

`shader_hot_reload: Bool.True` with `shaders_source_dir:
ShaderAtlas.shaders_source_dir` makes the release host recompile the app's
slang sources when they change, without rebuilding the host.
`VKR_SHADER_HOT_RELOAD=1`/`=0` overrides `shader_hot_reload` at launch.
`ShaderAtlas.shaders_source_dir` is relative to the Roc project root; the host
resolves a relative dir against the working directory, then the executable's
directory, so `just roc-platform run` (which runs from the example's
directory) and a built `examples/<name>/main` launched from anywhere both find
it. A dir found in neither place, or `""`, leaves hot reload off (with a
warning under `RUST_LOG=warn`). A reload that changes a shader's reflected
interface panics; regenerate `Generated/` and restart.

## Host execution

`roc-platform/src/host_graph.rs` copies each `HostGraph` out of Roc memory
once, converting its description and schemas one-to-one into
`mltrs_render_graph::plain::{GraphDesc, SchemaTable}`. `src/game.rs`
(`RocGame`, whose atlas is `NoAtlas`) then creates each declaration with the
renderer's byte-level constructors: `Singleton` and `Immutable` buffers from
their packed bytes, `IndirectArgs` as `DrawIndexedIndirectCommand` records,
`CpuUpdated` and `GpuUpdated` buffers of `len` elements initialized from their
leading bytes, `Index` buffers through `create_index_buffer` (whose debug-build
bounds scan repeats the Roc check), one uniform buffer per
`HostUniformBuffer`, and each pipeline as a `RuntimeShader` or
`RuntimeComputeShader` with its `RasterState` and stencil disabled. Pipelines
use `DynamicPush`, because push layouts arrive as plain data: the plain graph
checks push schemas at setup, and frame submission checks each payload
against the pipeline's push range.

It binds those resources in a `PlainBindings`, prepares a
`PlainRenderGraph`, and keeps every handle beside it for the game's lifetime.
Each frame it calls `roc_draw` with `{ aspect_ratio, elapsed }` and executes
the selected graph, borrowing the frame values from Roc's lists as
`PlainValue`s. `src/graph_lifecycle.rs` holds that setup and frame control
flow, tested without the host's link inputs by
`roc-platform/tests/lifecycle/`.

## Verification

`just roc-platform roc-test` format-checks and checks every platform module
and runs the platform and `roc-platform/platform-tests/` expects, which build
graphs from hand-written shader descriptors, then checks that
`ForeignSelection.roc` crashes in `GraphSet.select`, `GraphSet.draw`, and a
`Game.new` game whose `draw` submits from another set of the same type. `just roc-codegen-test` runs it
too, and additionally builds graphs from freshly generated shader modules
(`crates/cli/fixtures/roc_codegen/RenderGraphConsumer.roc`) and proves API
misuse fails to typecheck (`RenderGraphNegative.roc` and its edits). It
checks the basic-triangle example as the generated tree's app.

`just roc-platform test` runs the host CPU tests and the fixtures beside
`examples/basic-triangle/main.roc`: `two_draws.roc`, `tuple_render_graphs.roc`,
and `local_graphs.roc` must pass `roc test`; `invalid_graph.roc` (an index
range past its buffer), `invalid_index_bounds.roc` (an index past its
vertex count), and `invalid_uniform_slot.roc` (a draw passing a uniform slot
its pipeline was not declared with) must fail `roc check` at their top-level
`Ok` destructure;
`invalid_values.roc`, `invalid_selected_values.roc`,
`invalid_extra_values.roc`, and `invalid_value_type.roc` must fail with a type
mismatch at `draw`; and `invalid_game.roc` must fail at `Game.new`. It then
builds `libhost.a`, builds every example, and runs each headlessly under
lavapipe twice: with `VKR_SHADER_HOT_RELOAD=0` (precompiled SPIR-V) and with
`VKR_SHADER_HOT_RELOAD=1` (shaders compiled from `shaders_source_dir`).
