# AGENTS.md

Last verified: 2026-09-19

## Docs

- **`docs/`** — current reference material, kept up to date. Trust it, and update
  it when you change what it describes.
- **[`docs/error_handling.md`](docs/error_handling.md)**: the eros
  conventions. When to use typed sets and when AnyError, `#[context]`
  placement and gotchas, and why context only shows in `{:#?}`.
- **[`docs/toon_link.md`](docs/toon_link.md)** — Toon Link's independent GameCube
  and Modern rendering modes, controls, color policy, BCK skeletal animation
  playback, verification boundary, and hot-reload limitation.
- **[`docs/link_animations.md`](docs/link_animations.md)** and
  **[`docs/link_model_metadata.md`](docs/link_model_metadata.md)** — the Link
  animation and model conversion contracts: preservation schema and frozen
  goldens, the runtime catalog compatibility audit, and the joint scaling
  metadata that playback requires from the model manifest.
- **[`docs/roc_shader_codegen.md`](docs/roc_shader_codegen.md)** — Roc selection,
  public API and logical-value mapping, managed paths, safety boundaries, and
  compiler-independent versus real-Roc verification.
- **[`docs/roc_render_graph.md`](docs/roc_render_graph.md)** — the pure-Roc
  resource planner, render graph nodes, lowering, validation, the
  `HostGraph`/`Draw` wire form, and how the platform host executes it.
- **`llm_notes/`** — historical plans and phase records, written before or during
  a piece of work. **Treat as possibly out of date**: much of it is a snapshot of
  what was believed at the time, some of it was superseded by the work it
  describes, and a few claims turned out to be wrong (those are annotated in
  place rather than deleted, so the record stays honest). Useful for _why_ a
  thing is the way it is; verify against the code before acting on it.

## Workspace layout

- `crates/slang-reflection` (package `mltrs-slang-reflection`) — the slang
  compile/reflect machinery and the `json` reflection format. **The only crate
  in the workspace that may depend on `shader-slang`**, and no `shader_slang`
  type appears in its public API: `OptimizationLevel` and `ShaderStage` are
  ours, not re-exports. Keep it free of `ash`, `vk-mem` and `sdl3` — that is
  what lets `mltrs shaders compile` build without a graphics stack.
- `crates/render-graph` (package `mltrs-render-graph`) — backend-neutral graph
  construction, validation, scheduling, staging, and execution. Renderer depends
  on graph, not the reverse. Keep its dependency closure free of ash, vk-mem,
  SDL, and shader-slang. See `crates/render-graph/AGENTS.md` for backend contracts.
- `crates/renderer` (package `mltrs-renderer`) — the renderer, editor widgets,
  env_config, and the shader watcher. `Renderer::dispatch_readback` with the
  generated `gpu_read::GPURead` decoders is a blocking, diagnostic-only
  readback path for tests, not a frame-loop API (see `docs/testing.md`).
  `shaders.rs` is a façade over `mltrs-slang-reflection` plus the vulkan-facing
  pieces: the `atlas` root trait, the `runtime` shader import witnesses
  (`RuntimeShader<K, P>`, `RuntimeComputeShader<P>`; constructed only by
  generated code, with interface checks in debug builds only),
  and the `ReflectionLayoutBindings` / `ToVk` / `VkCreate` / `SpvBytes`
  extension traits (the reflected types are defined in the other crate, so
  these cannot be inherent impls).
- `crates/mltrs` — the consumer-facing engine crate: `Game` trait, app loop,
  asset helpers; re-exports the renderer modules.
- `crates/cli` (package `mltrs-cli`, binary `mltrs`) — shader codegen
  (`mltrs shaders compile`) and project seeding (`mltrs shaders init`);
  owns the askama templates, the vendored engine slang modules, and the
  snapshot-test fixtures. Depends on `mltrs-slang-reflection`, _not_ the
  renderer — keep it that way.
- `crates/gx` — GameCube manifest schemas shared by the converters and the
  example: `model_manifest` (converted models) and `animation_manifest`
  (converted Link animations, read/written by `convert_link_animations`).
  Serde-only, no graphics dependencies.
- `crates/convert-link` (package `convert-link`) — Wind Waker asset
  converters: `convert_link` (models/textures) and `convert_link_animations`
  (Link BCK/BTP/BTK animations from the extracted raw tree; see
  `docs/link_animations.md`).
- `examples/<name>/` — one crate per example, each with its own
  `shaders/source/`, committed `shaders/compiled/` + `src/generated/`
  bindings, and its own assets. The examples are the first consumers of the
  `mltrs` CLI workflow.

Keep the root justfile for workspace-wide tasks only (`shaders`, `sweep`,
`test`, `lint`, `dev`, `pre-commit`); per-example recipes live in the example's
own justfile (see `examples/CLAUDE.md`).

## Build Commands

`just --list` shows every workspace recipe and every example's own recipes.

```bash
cat examples/EXAMPLE/shaders/compiled/EXAMPLE.json | jq '.' # inspect reflection json
```

### After changes

- Always run `just shaders EXAMPLE` after modifying an example's `.slang`
  files (`just shaders` regenerates all of them), and
  `just roc-platform roc-shaders` after modifying a Roc example's `.slang`
  files. `just check-generated` (run by `just test`) regenerates every managed
  tree and fails with a list of affected files if the working-tree generated
  output is stale.
- Always run `just EXAMPLE textures` after adding or replacing an example's
  source image, and commit the regenerated `.ktx2` alongside it. See
  [`docs/textures.md`](docs/textures.md).
- Always use `cargo check --workspace --all-targets` when changing rust files
  as a first pass. NOTE both flags: `--workspace` covers every member crate
  (each example is one), `--all-targets` covers tests, benches and
  `#[cfg(test)]` code. Same for clippy (`just lint` uses both).
- Always use `just test` when making changes to `crates/cli/src/build_tasks.rs`
  or `crates/cli/templates/`.
- Run `cargo fmt` after a set of rust file changes are complete
- Never edit `examples/*/src/generated/` by hand — `just shaders` regenerates it.
- Never call `std::env::var` outside `crates/renderer/src/env_config.rs`.
  Every variable is parsed once at startup into `EnvConfig` and passed down
  from there.

## Shader System

**Workflow:**

1. Create/edit `examples/<name>/shaders/source/*.shader.slang`
2. Run `just shaders <name>`
3. Generates: SPIR-V bytecode + reflection JSON in `shaders/compiled/`, and
   Rust bindings in `src/generated/` — all inside the example's crate

**Hot reload** is a runtime renderer setting, not a build-profile gate:
`RendererConfig::shader_hot_reload`, which `Game::shader_hot_reload()` defaults
to `cfg!(debug_assertions)`; `VKR_SHADER_HOT_RELOAD=1`/`=0` overrides it in any
build. When on, the renderer watches `Game::shaders_source_dir()` (the
atlas's `SHADERS_SOURCE_DIR` unless overridden, as the Roc host does with the
dir its app supplies), recompiles edited `.slang` sources, and swaps the rebuilt pipelines; a reload
that changes the reflected interface panics and asks for `just shaders` plus a
rebuild. When off (or the source dir is empty), pipelines load the precompiled
SPIR-V without invoking slang.

The engine slang module is one vendored file, `crates/cli/vendor/mltrs.slang`,
with every declaration (`Addr<T>`, `MVPMatrices`, `Projection`,
`fullscreenPosition`, `superSample`, …) inside `namespace mltrs`. Shaders
write `import mltrs;` and qualified references (`mltrs::MVPMatrices`,
`mltrs::Addr<T>`, …). `just vendor-shaders` re-seeds every example's copy
(`shaders/source/mltrs.slang`). Shared example modules (`ray_march.slang`, …)
are intentionally duplicated between examples and stay un-namespaced.

The namespace is ergonomics, not isolation: reflection records type names
unqualified into a flat map, so every public struct/enum name must still be
unique across all of a crate's `shaders/source/`.

**Consumer workflow** (what the examples model):

```bash
cargo add mltrs            # path/git dep for now
mltrs shaders init         # seeds shaders/source with mltrs.slang
# write shaders/source/my_game.shader.slang
mltrs shaders compile      # Cargo.toml selects Rust: SPIR-V + JSON + src/generated
# src/main.rs: mod generated; impl Game for MyGame; MyGame::run()
```

For a Roc project, a directly contained `main.roc` selects Roc codegen: SPIR-V,
reflection JSON, and module-owned Roc types, GPU byte packers, render-graph
block schemas (`*Data` / `*Bindings` splits), shader descriptors, and typed
reflection in the tool-owned `Generated/` directory, rooted at
`Generated/ShaderAtlas.roc`. Use `--language rust|roc` when both or neither
project marker exists. Handles and addresses carry no GPU validity; a Roc app
renders by building `ResourcePlanner` + `RenderGraph` graphs from those modules
and handing them to `Game.new`, which the `roc-platform` host executes (see
`docs/roc_render_graph.md`). Generated Roc modules import
`pf.ShaderReflection` from `roc-platform/platform/`, so the app header must bind
the platform as `pf`. Keep separate `--compiled-dir` values when retaining both
Rust and Roc artifacts, because successful generation replaces managed output
directories.

## Textures

See [`docs/textures.md`](docs/textures.md) before adding a texture or changing
the encode flags.

## Testing

`cargo insta test --workspace --accept` accepts every changed snapshot.

Run `just sweep` when a change could affect what the renderer records or destroys.

See [`docs/testing.md`](docs/testing.md) before writing a validation check or accepting a snapshot.

## Other Rules

Never edit todo.org
