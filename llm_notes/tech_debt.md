# Tech debt

Cross-cutting cleanups that don't belong to any one feature plan. Unlike the
per-project follow-up files (e.g.
[`link_rendering/follow_up.md`](link_rendering/follow_up.md)), entries here are
renderer-wide and have no owning phase — they get picked up when someone is
already in the neighborhood, or when the cost of leaving them starts showing up
in debugging time.

Each entry states what's wrong, why it's tolerable today, and what "done" means.

> **Path note (2026-08, workspace split):** entries written before the cargo
> workspace migration cite monolith paths. Mapping: `src/renderer*` and
> `src/shaders.rs` → `crates/renderer/src/…`; `src/shaders/build_tasks.rs` →
> `crates/cli/src/build_tasks.rs`; `src/game/traits.rs` and `src/app.rs` →
> `crates/mltrs/src/…`; `shaders/source/` → per-example
> `examples/<name>/shaders/source/`. Line numbers have drifted; grep for the
> named item.

1. [Vulkan objects leak when an init function fails partway](#1-vulkan-objects-leak-when-an-init-function-fails-partway) — partly done — pipeline and descriptor-heap builders guarded (`590b096`); remaining init, texture, buffer, picking, and swapchain paths still leak
2. [Dangling pipeline when a hot reload's `create_graphics_pipeline` fails](#2-dangling-pipeline-when-a-hot-reloads-create_graphics_pipeline-fails--done) — **done**
3. [Remove the legacy `disable_depth_test` flag](#3-remove-the-legacy-disable_depth_test-flag--done) — **done**
4. [Duplicate struct names across shared slang modules resolve by silent last-write-wins](#4-duplicate-struct-names-across-shared-slang-modules-resolve-by-silent-last-write-wins) — latent **silent-wrong-output** hazard in Rust codegen
5. [Validation and fault injection cannot run in release builds](#5-validation-and-fault-injection-cannot-run-in-release-builds) — release builds are unsweepable, coverage gap
6. [Fresh-environment builds: friction log from the workspace-migration session](#6-fresh-environment-builds-friction-log-from-the-workspace-migration-session) — partly done (slang build and env vars resolved); system deps, `cargo-insta`, dev disk footprint, and §12 timeout remain
7. [The Y-down clip space flip is applied in three different places, none documented](#7-the-y-down-clip-space-flip-is-applied-in-three-different-places-none-documented--superseded) — **superseded**
8. [The `fixtures/shaders` corpus is hand-maintained copies of example shaders](#8-the-fixturesshaders-corpus-is-hand-maintained-copies-of-example-shaders) — lockstep edits, 3 of 9 files have already drifted from their origins
9. [`pipeline_config` consumes the atlas entry, so a shader can build only one pipeline](#9-pipeline_config-consumes-the-atlas-entry-so-a-shader-can-build-only-one-pipeline--done) — **done**
10. [The codegen emits unformatted Rust and relies on the caller running `cargo fmt`](#10-the-codegen-emits-unformatted-rust-and-relies-on-the-caller-running-cargo-fmt--done) — **done**
11. [Vendored slang modules conflate engine API with example-shared conveniences](#11-vendored-slang-modules-conflate-engine-api-with-example-shared-conveniences) — public API surface wider than intended, and no mechanism for the modules actually being duplicated (one has already drifted)
12. [The sweep's fixed timeout fails the two pipeline-heaviest examples on a GPU-less box](#12-the-sweeps-fixed-timeout-fails-the-two-pipeline-heaviest-examples-on-a-gpu-less-box) — **false red** on slow lavapipe hosts, and one of its two spellings accuses §1
13. [The engine cannot screenshot itself, so the gate for validation-invisible bugs is external tooling](#13-the-engine-cannot-screenshot-itself-so-the-gate-for-validation-invisible-bugs-is-external-tooling) — compute readback exists, but pixel capture still depends on the desktop environment
14. [Multiple `ParameterBlock` globals are rejected by reflection, so the multi-set code is unreachable](#14-multiple-parameterblock-globals-are-rejected-by-reflection-so-the-multi-set-code-is-unreachable) — untested path, an ordering contract held together by a comment; `crates/render-graph` is single-block
15. [`Game::draw` takes `&mut self`, so a frame-scoped GPU address can be stashed across frames](#15-gamedraw-takes-mut-self-so-a-frame-scoped-gpu-address-can-be-stashed-across-frames) — partly done — singleton buffers and 13 graph examples avoid it; ringed direct-path addresses still unprotected
16. [Typed device-address minting is split across two layers](#16-typed-device-address-minting-is-split-across-two-layers--superseded) — **superseded**
17. [Picking is a second rendering path rather than a pass, so every new capability must be re-implemented or refused](#17-picking-is-a-second-rendering-path-rather-than-a-pass-so-every-new-capability-must-be-re-implemented-or-refused) — recurring per-feature carve-outs mirrored into `crates/render-graph` until offscreen passes land
18. [Reference-counted handles instead of copied buffer slot keys](#18-reference-counted-handles-instead-of-copied-buffer-slot-keys) — execute-time liveness checks delete
19. [Borrow upload frame inputs instead of cloning into a Vec](#19-borrow-upload-frame-inputs-instead-of-cloning-into-a-vec) — unnecessary per-frame allocation and copy
20. [Remove the placeholder VertexDescription implementation on VertexBytes](#20-remove-the-placeholder-vertexdescription-implementation-on-vertexbytes--done) — **done**
21. [A vertex struct with no attribute fields becomes a zero-stride indexed input](#21-a-vertex-struct-with-no-attribute-fields-becomes-a-zero-stride-indexed-input--superseded) — **superseded**
22. [A scalar system-value field in a vertex struct panics reflection](#22-a-scalar-system-value-field-in-a-vertex-struct-panics-reflection) — partly done — vertex structs are now rejected before field reflection, but scalar system-value fields in fragment structs and unhandled `param_binding` categories can still panic
23. [Profile zeroed-holes packing vs. step-by-step `AssemblyProgram` splicing for split uniform/push blocks](#23-profile-zeroed-holes-packing-vs-step-by-step-assemblyprogram-splicing-for-split-uniformpush-blocks) — potential per-frame assembly simplification/speedup once measured
24. [Runtime flag for dev-time bounds and resource validation in prebuilt hosts](#24-runtime-flag-for-dev-time-bounds-and-resource-validation-in-prebuilt-hosts) — Roc apps link against a precompiled release platform host, so `cfg!(debug_assertions)` checks never run
25. [`roc glue rust_glue` emits `*mut c_void` for single-variant (ZST) tag unions in the host ABI](#25-roc-glue-rust_glue-emits-mut-c_void-for-single-variant-zst-tag-unions-in-the-host-abi) — a one-variant wire enum breaks the generated ABI
26. [Remove legacy non-bindless descriptor texture support](#26-remove-legacy-non-bindless-descriptor-texture-support-texture2d--rwtexture2d-fields-in-parameterblock) — dead descriptor-bound texture plumbing
27. [Static bindless sampled textures in the Roc resource planner and host](#27-static-bindless-sampled-textures-in-the-roc-resource-planner-and-host) — **near-term priority**: Roc apps cannot sample setup-uploaded textures
28. [Stencil support in the Roc host](#28-stencil-support-in-the-roc-host) — Roc pipelines cannot use stencil

## 1. Vulkan objects leak when an init function fails partway

**The problem.** Many `create_*` / `init_*` functions in `crates/renderer/src`
create Vulkan objects one at a time with `?` between the steps. Any error after
the first successful creation drops the earlier handles without destroying them.
`vk::Pipeline`, `vk::Buffer`, `vk::Image`, and friends are plain `Copy` handles
with no `Drop`, so nothing reclaims them.

Observed live originally while testing the missing-vertex-data error path —
bailing out of `init_pipeline` produced three validation errors at teardown:

```
vkDestroyDevice(): VkPipelineLayout 0x290000000029 has not been destroyed.
vkDestroyDevice(): VkPipeline 0x2c000000002c[basic_triangle] has not been destroyed.
vkDestroyDevice(): VkDescriptorSetLayout 0x280000000028 has not been destroyed.
```

**What is done.** Commit `590b096` guarded the pipeline and bindless-heap
creation paths with `std::mem::DropGuard` (stabilized in Rust 1.100; MSRV
bumped in `01aeae5`) and added the shared teardown helpers
`destroy_pipeline_layout_objects`, `destroy_descriptor_set_layouts`, and
`destroy_created_pipelines` in `crates/renderer/src/renderer.rs`:

- `Renderer::init_pipeline`, `Renderer::create_compute_pipeline`, and
  `Renderer::create_picking_pipeline` guard `pipeline_layout`, `pipeline`, and
  `descriptor_pool` until ownership transfers to the returned struct. (The old
  `vertex_config` match in `init_pipeline` was also removed when vertex pulling
  landed in `d7f27eb`/`a4f1175`; `validate_pipeline_resources` checks descriptor
  counts and uniform buffer sizes before any Vulkan object is created.
  `create_picking_pipeline`'s lazy `PickingResources::init` still has its own
  unguarded steps below.)
- `create_graphics_pipeline` and `create_compute_vk_pipeline` guard their
  temporary `vk::ShaderModule`s on both success and failure and destroy any
  non-null pipelines returned from a failed batch create.
- `VkCreate::vk_create` on `ReflectedPipelineLayout` guards its
  `descriptor_set_layouts` `Vec` (leaving the borrowed bindless heap layout
  untouched), and `ShaderPipelineLayout` / `ComputeShaderPipelineLayout` check
  `single_push_constant_range` before calling `vk_create`.
- `DescriptorHeap::new` (`crates/renderer/src/renderer/descriptor_heap.rs`)
  guards `layout` and `pool` in reverse drop order.
- Stub-device unit tests in `crates/renderer/src/renderer/failure_cleanup_tests.rs`
  verify partial-failure cleanup without a GPU for `VkCreate::vk_create`,
  `create_graphics_pipeline`, `create_compute_vk_pipeline`,
  `destroy_created_pipelines`, and `DescriptorHeap::new`.

Separately, `Renderer::register_texture` (since `b4e6cb8`) and
`Renderer::register_storage_texture` (since `4a3f539`) destroy the passed-in
texture if inserting into `DescriptorHeap` fails.

Two earlier sites from this list no longer exist under their old names:
`create_mesh` was removed by vertex pulling (`d7f27eb`/`a4f1175`, replaced by
`create_index_buffer` / `upload_index_buffer`), and `create_texture_image` was
replaced by `upload_texture_levels` (`c6ed71e`).

**What remains.** An audit of the rest of the `create_*` / `init_*` /
`recreate_*` family in `crates/renderer/src` finds these functions still leak
earlier handles on a later `?`:

- **Renderer startup (`crates/renderer/src/renderer.rs`):**
  - `Renderer::init` — leaks every earlier non-`Drop` handle (`instance`,
    `debug_ext`, `surface`, `device`, `ManuallyDrop<vk_mem::Allocator>`,
    `descriptor_heap`, `swapchain`, `swapchain_image_views`, semaphores,
    `command_pool`, `resolve_*`, `msaa_color`, `depth_*`) on any later `?`.
    (`EguiIntegration::new` in `crates/renderer/src/renderer/egui.rs` is a
    single fallible call into `egui_ash_renderer`, and `EguiIntegration` drops
    its own Vulkan resources while `device` is still alive.)
  - `create_swapchain_image_views` — leaks earlier `vk::ImageView`s if a later
    view fails.
  - `create_sync_objects` — leaks earlier `image_available` / `render_finished`
    semaphores if a later semaphore or `create_timeline_semaphore` fails.
  - `create_resolve_images` — leaks the image+allocation if `create_image_view`
    fails, and earlier flight slots if a later slot fails.
  - `create_color_image` — leaks the MSAA image+allocation if
    `create_image_view` fails.
  - `create_depth_buffer_image` — leaks the depth image+allocation (and view) if
    `create_image_view` or `transition_image_layout` fails.
- **Swapchain resize (`crates/renderer/src/renderer.rs`,
  `crates/renderer/src/renderer/picking.rs`):**
  - `Renderer::recreate_swapchain` and `PickingResources::recreate_images` —
    destroy the old handles up front before calling the unguarded helpers above,
    so a midway failure both leaks partially recreated handles and leaves
    already-destroyed handles in `self` (everything except `msaa_color`, which
    uses `.take()`) for `Drop` to double-destroy.
- **Textures (`crates/renderer/src/renderer.rs`):**
  - `upload_texture_levels` — leaks `staging_buffer`+allocation on any failure
    in `map_memory`, `create_vk_image`, `transition_image_layout`, or
    `copy_buffer_to_image`, and also leaks `vk_image`+allocation on any failure
    after `create_vk_image`.
  - `create_texture_from_levels` (called by `create_texture`,
    `create_texture_with_options`, `create_texture_with_mips`) — leaks the
    uploaded image+allocation (and view) if `create_image_view` or
    `create_texture_sampler` fails.
  - `create_storage_texture` — leaks image+allocation if
    `transition_image_layout` or `create_image_view` fails.
  - `storage_texture_as_sampled` — leaks `image_view` if
    `create_texture_sampler` fails.
  - `write_storage_texture` — leaks `staging_buffer`+allocation if
    `write_to_gpu_buffer`, `begin_single_time_commands`, or
    `end_single_time_commands` fails.
- **Buffers (`crates/renderer/src/renderer.rs`):**
  - `create_uniform_buffer_sized` (used by `create_uniform_buffer` and
    `create_uniform_buffer_bytes`) — leaks earlier flight slots'
    buffers+allocations if a later slot's `create_memory_buffer` fails.
  - `create_storage_buffers_per_frame` (used by `create_cpu_updated_buffer`,
    `create_immutable_buffer`, `create_indirect_buffer`,
    `create_gpu_updated_buffer`) — leaks earlier flight slots on a later slot
    failure. (`create_singleton_buffer` and `create_raw_storage_buffer` do only
    one fallible allocation.)
  - `upload_index_buffer` (used by `create_index_buffer`) — leaks
    `staging_buffer`+allocation on any later failure, and also leaks
    `index_buffer`+allocation if `copy_memory_buffer` fails.
- **Picking (`crates/renderer/src/renderer/picking.rs`):**
  - `PickingResources::init` — leaks all picking images, allocations, and views
    if `create_picking_readback_buffers` fails.
  - `create_picking_images` — leaks image+allocation if `create_image_view`
    fails, and earlier flight slots if a later slot fails.
  - `create_picking_readback_buffers` — leaks earlier flight slots'
    buffers+allocations if a later slot fails.
- **Single-time command buffers (`crates/renderer/src/renderer.rs`):**
  - `begin_single_time_commands` / `end_single_time_commands` (and callers such
    as `transition_image_layout`'s unsupported-transition bail) skip
    `free_command_buffers` on error. Command buffers are pool-owned and
    reclaimed when `command_pool` is destroyed, so they do not fail
    `vkDestroyDevice`, but they leak inside the pool until teardown.

**Why it's tolerable today.** Almost every remaining site is startup-only and
its error is fatal, so process exit reclaims the memory (the exceptions are
`recreate_swapchain` / `PickingResources::recreate_images` on window resize and
`write_storage_texture`, though resize errors also tear down the app). Hot
reload is not affected: `try_shader_recompile` and
`try_compute_shader_recompile` build replacements through the now-guarded
`VkCreate::vk_create`, `create_graphics_pipeline`, and
`create_compute_vk_pipeline`, destroy unused layouts on failure, and retire old
pipelines through `self.old_pipelines`. The real cost is diagnostic — a genuine
bring-up error on an unguarded path arrives buried in object-tracking noise,
which is exactly when you can least afford it.

**Fix.** Extend the `std::mem::DropGuard` pattern established in `590b096`
across the remaining sites (no external crate needed now that `DropGuard` is in
`std`):

```rust
let image = create_vk_image(allocator, image_options)?;
let image = DropGuard::new(image, |(img, mut alloc)| unsafe {
    allocator.destroy_image(img, &mut alloc);
});
// ...fallible steps...
let (image, allocation) = DropGuard::dismiss(image);
```

Commit `590b096` also resolved the earlier borrow-checker friction without
cloning `ash::Device`: binding disjoint field borrows (`let device = &self.device;`,
and similarly `let allocator = &self.allocator;`) lets the guards live alongside
immutable reads of other `Renderer` fields. For `Renderer::recreate_swapchain`
and `PickingResources::recreate_images`, build the replacement handles (or wrap
and replace them) so a failure neither leaks new handles nor leaves destroyed
handles in `self` for `Drop`.

**Done means.** Every remaining creation, init, and recreate function is
leak-free on every error path, verified by extending the fault-injection tests
in `crates/renderer/src/renderer/failure_cleanup_tests.rs` (plus coverage for
allocator-backed paths) and confirming a clean `vkDestroyDevice`.

The live-teardown half of that check is already automated:
`scripts/headless-sweep.sh` exits every example through `timeout`'s SIGTERM,
which SDL turns into `SDL_QUIT`, so `Drop` runs and `vkDestroyDevice` reports
any survivors. Verified non-vacuous by skipping a `destroy_image_view` and
watching `VUID-vkDestroyDevice-device-05137` appear
(`build_reproducibility.md` §7.2/§7.4).

## 2. Dangling pipeline when a hot reload's `create_graphics_pipeline` fails — **done**

Fixed in `c4afef5`. `try_shader_recompile` (`crates/renderer/src/renderer.rs`)
used to push the live `vk::Pipeline` onto `old_pipelines` *before*
`create_graphics_pipeline` built its replacement, so a failed build left the
renderer drawing with a handle queued for destruction (a use-after-free a few
frames later).

Both `try_shader_recompile` and `try_compute_shader_recompile` now build the
replacement first and only then swap it in and retire the old pipeline. A
compile failure, or a shader-module or pipeline failure after
`create_from_atlas` succeeds, logs an error and returns with the previous
pipeline untouched and drawing; in the latter case the freshly created pipeline
layout and descriptor set layouts are destroyed, and `create_graphics_pipeline`
and the shared `create_compute_vk_pipeline` destroy their temporary shader
modules on the failure path. Commit `590b096` subsequently guarded
`VkCreate::vk_create` itself with `std::mem::DropGuard` (covered in
`crates/renderer/src/renderer/failure_cleanup_tests.rs`), so a failure partway
through creating descriptor set layouts or the pipeline layout no longer leaks
either.

Verified at the time of `c4afef5` by temporarily forcing the rebuild to fail in
`try_shader_recompile` and touching `basic_triangle`'s shader under lavapipe
with `VKR_SWEEP=1`: the reload logged its error, frames kept presenting, and
teardown exited 0 with no validation messages.

Hot reload became a runtime setting in `0e95279`
(`RendererConfig::shader_hot_reload`, `VKR_SHADER_HOT_RELOAD`) rather than
debug-only, which is what made the fix worth making when it landed.

## 3. Remove the legacy `disable_depth_test` flag — **done**

Removed in `1814b9f`. The flag was removed from `PipelineConfig`, the
then-existing `IndexedPipelineConfig` and `PipelineConfigBuilder` (since
removed in the unified graphics / vertex-pulling refactor), the codegen
template, and the `create_pipeline` override that let it silently beat
`RasterState.depth_test`. Depth state now has exactly one spelling.

The two consumers (`examples/sprite_batch/src/main.rs`,
`examples/space_invaders/src/main.rs`) migrated to a new
`RasterState::no_depth()` constructor
(`crates/renderer/src/renderer/pipeline.rs`). That was a deliberate behavior
change, not a 1:1 port: the old flag set the depth *test* to disabled and never
touched `depth_write`, so both examples had been writing depth unconditionally
(Vulkan honors writes with the test off). `no_depth()` sets both, and exists
so that pairing is hard to get wrong for the next caller.

Kept numbered so §4/§5 references from other notes stay valid.

## 4. Duplicate struct names across shared slang modules resolve by silent last-write-wins

**The problem.** The Rust shader codegen resolves Slang struct and enum names
through a single flat namespace with no qualification by module.
`reflect_shared_module_types` and its recursive helper
`collect_struct_and_enum_declarations` (`crates/slang-reflection/src/lib.rs`)
walk every shared (non-shader) `.slang` module — including declarations nested
inside `namespace` blocks such as `namespace mltrs` — and record each struct or
enum it declares:

```rust
slang::DeclKind::Struct | slang::DeclKind::Enum => {
    if let Some(name) = child.name() {
        type_to_module.insert(name.to_string(), rust_module_name.to_string());
    }
}
```

The key is the bare type name. If two shared modules declare the same struct or
enum name (including a struct colliding with an enum, or two `.slang` files in
a subdirectory collapsing into the same `rust_module_name`), the second
`insert` silently overwrites the first — no warning, no error. That map is not
cosmetic: `tag_source_modules` (`crates/cli/src/build_tasks.rs`) uses it to set
each definition's `source_module`, which decides **which
`src/generated/shader_atlas/<module>.rs` owns the generated type** and which
`use` line every consuming shader emits. So a name collision silently relocates
a generated type, and the shader that "lost" gets a `use` pointing at the other
module's definition of a same-named but potentially differently-laid-out struct
or enum. (Roc codegen in `crates/cli/src/roc_codegen.rs` does not call
`reflect_shared_module_types`.)

**Why it's tolerable today.** No collision exists in any of the 17 example
crates under `examples/*/shaders/source/`. Each example vendors `mltrs.slang`
(`FullscreenPosition`, `MVPMatrices`, `Projection`), and the examples with
additional shared modules (`dragon`, `gpu_picking`, `particles`, `ray_marching`,
`recipes`, `toon_link`, `watercolor`) declare distinct struct and enum names
within their own crate.

One latent duplication existed in `roc-platform/shaders/source/` until PR #51
removed that directory: leftover pre-consolidation files
(`mltrs/fullscreen_triangle.slang`, `mltrs/mvp.slang`, `mltrs/projection.slang`
from `60073b9`) sat next to the consolidated `mltrs.slang` (`47c2bf0`),
declaring `FullscreenPosition`, `MVPMatrices`, and `Projection` twice. Both
mapped to `rust_module_name = "mltrs"`, and `basic_triangle.shader.slang` did
not hoist those types, so the duplication went unnoticed.

Note what changed and what didn't when the codegen was made order-independent
(`link_rendering/follow_up.md` §5b): `reflect_slang_module_types`
(`crates/cli/src/build_tasks.rs`) sorts its `(load_name, rust_module_name)`
module list, so the collision *winner* is at least reproducible across
machines. But reproducible is not correct — the rule is now "whichever module
name sorts last," which nobody would choose on purpose and which will read as a
bug the first time someone hits it. Sorting removed the machine-to-machine
variation that would have made this *undebuggable*; it did not remove the
hazard.

**The in-repo precedent for the fix.** Downstream in
`crates/cli/src/build_tasks.rs`, the analogous cases are already rejected:
`collect_shared_modules` panics when the same shared struct turns up with an
incompatible layout (or a shared enum with incompatible cases/tag type) in two
shaders, and its comment says why:

```rust
// a shared type must have the same layout in every shader
// that uses it; first-definition-wins would silently drop
// one of two diverging layouts
```

Similarly, `TypeOwnerIndex::shared` (`crates/cli/src/build_tasks.rs`) rejects
a type name owned by two shared modules or used for both a struct and an enum,
and its doc comment explicitly notes that duplicates already flattened by
`reflect_slang_module_types` cannot be caught there. §4 is that same principle
applied at the source of the map, matching the policy the vec4-array mini-phase
settled on (`link_rendering/follow_up.md` §1): support the honest subset, hard
actionable error otherwise.

**Fix.** Still small, though `collect_struct_and_enum_declarations` currently
returns `()` and receives only `rust_module_name`. Change it to return
`anyhow::Result<()>` and track each bare name's declaring `load_name` (in a
side map inside `reflect_shared_module_types`), so any duplicate declaration —
whether across different Rust modules, across two `.slang` files collapsing
into the same subdirectory module, or across two namespaces in one file — bails
with the type name and both declaring modules:

```rust
if let Some(prev_load_name) = type_to_source.insert(name.to_string(), load_name.to_string()) {
    anyhow::bail!(
        "type '{name}' is declared more than once across shared slang modules \
         ('{prev_load_name}' and '{load_name}'); generated types are keyed by \
         bare name, so rename one",
    );
}
type_to_module.insert(name.to_string(), rust_module_name.to_string());
```

`reflect_shared_module_types` already returns `anyhow::Result`, so its public
signature does not change; `reflect_slang_module_types` in
`crates/cli/src/build_tasks.rs` currently unwraps with a panic rather than
propagating via `?` into `write_precompiled_shaders`, which can also be switched
to return `anyhow::Result`.

**Done means.** Two shared modules declaring the same struct or enum name fail
`just shaders` with a message naming the type and both modules. Coverage
wrinkle: this case **cannot** live in `crates/cli/fixtures/alignment/` as an
atlas fixture, because a fixture that fails would break `alignment_tests` for
every other case in the directory. It needs a unit test that writes two
colliding modules into a temp dir and calls `reflect_shared_module_types`
directly.

## 5. Validation and fault injection cannot run in release builds

**The problem.** Validation is gated by a single compile-time switch,
`ENABLE_VALIDATION: bool = cfg!(debug_assertions)`
(`crates/renderer/src/renderer.rs`), and fault injection piggybacks on it via
the `cfg!(debug_assertions) &&` conjunct in `Renderer::viewport_width`
(`crates/renderer/src/renderer.rs`). The consequence is that a release build
validates nothing and cannot be swept: `Game::run`
(`crates/mltrs/src/game/traits.rs`) self-reports
`exit_code::VALIDATION_DISABLED` under `VKR_SWEEP`, and
`scripts/headless-sweep.sh` is structurally debug-only anyway (it builds the
per-example packages with `cargo build`, runs `target/debug/<example>` and
`target/debug/basic_triangle` for `--self-test`, and runs the `gpu_readback`
diagnostic whose fixture `crates/renderer/fixtures/gpu_readback/src/main.rs`
also asserts `cfg!(debug_assertions)`).

The old debug/release `create_from_atlas` split is gone: commit `0e95279` made
shader hot reload a runtime `RendererConfig::shader_hot_reload` /
`VKR_SHADER_HOT_RELOAD` setting with a single `create_from_atlas` per pipeline
kind. Release builds still get zero validation coverage, however, and several
`cfg!(debug_assertions)` divergences remain: `Game::shader_hot_reload` defaults
to off in release, `enable_egui` in `Game::run` is off in release,
shader-`println` device features in `create_logical_device` are off in release,
and dev-time checks (the interface checks in `RuntimeShader::new` and
`RuntimeComputeShader::new`, `index_buffer::validate_indices`) are disabled in
release (see also
[§24](#24-runtime-flag-for-dev-time-bounds-and-resource-validation-in-prebuilt-hosts)).

**Why it's tolerable today.** Nothing ships from the main workspace; release
builds are used mostly for `just lint`'s second clippy pass,
`just watercolor paper-texture` (which never constructs a `Renderer`),
`just release`, and the prebuilt `roc-platform` host (`roc-platform/build.sh`
builds `libhost.a` with `cargo build --release --lib`). The debug sweep covers
the shared code paths, and `VKR_SHADER_HOT_RELOAD=0` can now exercise the
precompiled-SPIR-V path in debug builds too.

**Fix.** Three pieces:

1. **EnvConfig setting.** Add a `validation: Option<bool>` field to `EnvConfig`
   (`crates/renderer/src/env_config.rs`, e.g. `VKR_VALIDATION`, matching the
   `optional_flag` + resolver pattern already used by `shader_hot_reload` and
   the design sketched in `offscreen_testing.md` §11): default on in debug, off
   in release, overridable either way. Replace the `ENABLE_VALIDATION`
   consumers (`get_required_layers` and `check_required_layers` transitively,
   the `create_info.push_next(&mut debug_create_info)` branch in
   `Renderer::init`, `debug::maybe_create_debug_messager_extension` in
   `crates/renderer/src/renderer/debug.rs`, and `Drop for Renderer` in
   `crates/renderer/src/renderer.rs`) with the runtime value. **Trap:** the
   const is what keeps messenger creation and `Drop` in agreement; a runtime
   value must be read once and stored (on `Renderer`, which already holds
   `env: EnvConfig`) or `Drop` will destroy a null messenger / leak a real one
   (flagged in `offscreen_testing.md`). The message-counting path
   (`VALIDATION_MESSAGES` / `validation_message_count` in
   `crates/renderer/src/renderer/debug.rs`, checked in `Game::run` in
   `crates/mltrs/src/game/traits.rs`) is already unconditional and needs no
   change.
2. **Fault injection in release.** Drop the `cfg!(debug_assertions) &&`
   conjunct in `Renderer::viewport_width` (`crates/renderer/src/renderer.rs`) —
   the branch uses `cfg!`, so the code already compiles in release and
   `VKR_INJECT_VALIDATION_FAULT` is already parsed there; only the conjunct
   blocks it.
3. **Sweep release flag.** Teach `scripts/headless-sweep.sh` (and
   `just sweep` / `just sweep-self-test`) a `--release` flag: build with
   `--release`, run `target/release/<example>` (and handle or gate the
   `gpu_readback` diagnostic, whose fixture
   `crates/renderer/fixtures/gpu_readback/src/main.rs` currently asserts
   `cfg!(debug_assertions)`), and update the `VALIDATION_DISABLED` check in
   `Game::run` (`crates/mltrs/src/game/traits.rs`) to key off the runtime
   setting rather than the const.

Watch for: `VK_LAYER_KHRONOS_validation` becomes a *runtime* requirement of any
release run that opts in (`check_required_layers` bails if the layer package is
missing — see `build_reproducibility.md`); the shader-`println` device features
in `create_logical_device` (`crates/renderer/src/renderer.rs`:
`fragment_stores_and_atomics`, `vertex_pipeline_stores_and_atomics`,
`shader_int64` on `PhysicalDeviceFeatures`, and `vulkan_memory_model`,
`vulkan_memory_model_device_scope`, `storage_buffer8_bit_access` on
`PhysicalDeviceVulkan12Features`) are gated on `cfg!(debug_assertions)` but are
logically independent — committed SPIR-V using `println` on a release device
without those features can itself trip validation, so decide whether they
follow the new setting or stay debug-only; and `docs/testing.md`'s exit-code
table plus the doc comments on `EnvConfig::inject_validation_fault`,
`exit_code::VALIDATION_DISABLED` (`crates/renderer/src/env_config.rs`), and
`Renderer::viewport_width` all assert the old model and must be updated.

**Done means.** `just sweep --release` runs every example under lavapipe with
validation active and passes; `just sweep-self-test --release` proves the
injected fault is still detected in a release binary; a plain release run with
the setting unset behaves exactly as today (no layer loaded, no messenger, no
new runtime dependency).

---

## 6. Fresh-environment builds: friction log from the workspace-migration session

**Context.** The 2026-08 workspace migration ran in a fresh container (no
direnv, no display, restricted network via proxy, a fixed disk allowance, 4
cores, lavapipe only). Everything below was hit in one session. Items marked
*known* re-confirm an existing entry in
[`build_reproducibility.md`](build_reproducibility.md); the disk and
sweep-timing items were new.

**Resolved since 2026-08:**

- ***known*, §3 — slang-rhi's OptiX fetch and local slang build (moot).**
  Commit `61f5743` dropped the in-repo `slang` git submodule, `.gitmodules`,
  and the `init-submodules` / `build-slang` / `clean-slang` recipes from
  `justfile`, replacing the local CMake build with the `shader-slang` git
  dependency on `Giesch/slang-rs` (currently tag `v0.1.1+slang-2026.24.1` in
  root `Cargo.toml`, updated in `6e3c526`), which vendors prebuilt static
  archives. Neither the OptiX configure fetch nor the ~7 GB local `slang/build`
  tree from 2026-08 exists anymore.
- ***known*, §5 — `SLANG_*` env vars without direnv (moot / addressed).**
  Commit `61f5743` removed all `SLANG_*` variables from `.env` and
  `scripts/headless-sweep.sh`. Commit `4fb4c01` replaced tracked `.env` with
  `.env.example`, which holds only `RUST_LOG` and optional `TWW_DIR` (neither
  uses `$PWD` and neither is needed to build). Commit `b4ca988` enabled
  `set dotenv-load` in the root `justfile`, every example `justfile`, and
  `roc-platform/justfile` (documented in `.env.example` in `a5c9fa3`), so
  `just` loads `.env` even without `direnv`. (`scripts/load-env.ps1` still
  expands `$PWD` on Windows, though `.env.example` no longer uses `$PWD`.)

**Still open:**

- ***known*, §4 — undocumented system deps.** `examples/sdf_2d/Cargo.toml`
  still depends on `rodio` (pulling `alsa-sys`), so Linux builds still need
  `libasound2-dev`. `README.md` still lists only `rust/cargo`, `vulkan sdk`,
  `cmake`, `direnv`, and `just` — neither `libasound2-dev` nor the sweep set
  (`mesa-vulkan-drivers vulkan-validationlayers libvulkan-dev`, which
  `docs/testing.md` and `scripts/headless-sweep.sh` do list) appears in
  `README.md`, and the stale-image `apt-get update` prerequisite before install
  is still unrecorded.
- ***known*, §6 — `cargo-insta` not installed by anything.** `AGENTS.md` and
  `just insta` still depend on `cargo-insta` for reviewing/accepting snapshots
  (while `just test` runs `INSTA_UPDATE=no cargo test --workspace` without it),
  and neither `README.md` nor any setup script installs or mentions
  `cargo install cargo-insta`.
- **Disk footprint of the debug workspace build.** In the 2026-08 session, a
  full `cargo test --workspace` at the default dev profile overflowed a ~30 GB
  allowance mid-link (`ld terminated with signal 7`, `No space left on
  device`): `target/` alone reached ~21 GB, ~12 GB of which was
  `target/debug/examples` — each example binary statically links slang + SDL
  and carries full debuginfo, several hundred MB apiece, and the workspace
  split doubled the count of linked test/bin artifacts. The ~7 GB local slang
  build tree from that measurement is gone (`61f5743`), but the `target/`
  footprint has not been re-measured since 2026-08; root `Cargo.toml` still
  sets only `[profile.dev.package."*"] opt-level = 3` with no `[profile.dev]`
  `debug` or `split-debuginfo` policy, and `README.md` records no disk
  requirement. Session workaround (2026-08): `CARGO_PROFILE_DEV_DEBUG=0`, which
  shrank the example binaries by an order of magnitude with no effect on
  `debug_assertions`. Candidate real fixes, undecided: workspace
  `[profile.dev] debug = "line-tables-only"` (keeps usable backtraces),
  `split-debuginfo`, or accepting the cost and documenting the disk
  requirement. Whoever picks one should re-run `just sweep` and a
  backtrace-bearing failure to check the trade.
- **Watercolor vs. the sweep window on slow machines (promoted to §12).**
  `scripts/headless-sweep.sh` still defaults `SWEEP_TIMEOUT=10`, and
  `docs/testing.md` shows `SWEEP_TIMEOUT=30` only as a CLI example without a
  slow-machine retry note.

> **Promoted to [§12](#12-the-sweeps-fixed-timeout-fails-the-two-pipeline-heaviest-examples-on-a-gpu-less-box) (2026-08).** Re-measured in a later container
> session, which superseded the original 2026-08 `watercolor` / `no frames`
> observation (`SWEEP_TIMEOUT=60` passed): `multi_mesh` is affected too, and
> below ~15s the failure is not `no frames` at all but
> `FAIL(no clean teardown)` / exit 137, which accuses §1.

**Done means.** §4 and §6 of `build_reproducibility.md` get their fixes (§3 and
§5 are already resolved); the dev disk footprint has a chosen policy recorded
in root `Cargo.toml` or `README.md`; and §12's slow-machine sweep issue is
resolved.

---

## 7. The Y-down clip space flip is applied in three different places, none documented — **superseded**

Superseded in commit `221d1b8` ("adopt y-up clip space and remove
centeredCoords", 2026-08-31; superseded note recorded 2026-08-29). The earlier
2026-08 decision to keep three separate downstream flips was reversed: the
renderer now records every viewport with negative height in
`Renderer::flipped_viewport` (`crates/renderer/src/renderer.rs`, used by both
the main and picking passes), mapping clip-space +Y to the top of the
framebuffer.

All three flip mechanisms named by the original entry are gone:

- `mltrs::MVPMatrices::project` in `crates/cli/vendor/mltrs.slang`
  (consolidated from the per-file `crates/cli/vendor/mltrs/*.slang` modules in
  commit `006b461`) applies `this.proj` unchanged with no `reflectY`.
- `mltrs::fullscreenPosition` / `mltrs::FullscreenPosition` in
  `crates/cli/vendor/mltrs.slang` dropped `centeredCoords` and its `reflectY`,
  returning only Y-up `svPosition` (`[-1, 1]`) and Y-down `texCoord`
  (`[0, 1]`).
- `examples/sprite_batch/src/main.rs` and
  `examples/space_invaders/src/main.rs` now pass un-swapped Y-up bounds
  `directx::orthographic(0.0, width, 0.0, height, 0.0, -1.0)`.

The full convention is documented in [`docs/coordinates.md`](../docs/coordinates.md)
(added in `221d1b8`).

**Lasting rationale and rejected alternative.** Switching CPU projections to
`glam::camera::rh::proj::vulkan::*` (which negates the Y row of `directx::*`)
was considered during the 2026-08 glam 0.30.8 → 0.33.2 upgrade and declined;
keeping Y-up `directx` projections plus a negative-height viewport centralizes
the flip in the rasterizer while keeping clip space and shader math Y-up. Note
that `examples/viking_room/src/main.rs` and
`examples/depth_texture/src/main.rs` still pass `Vec3::Z` as up (with
`Mat4::from_rotation_z`) because `viking_room.obj` is Z-up — unrelated to clip
space.

**Preserved 2026-08 glam 0.33.2 notes.** Replaying every example's arguments
against the deprecated `Mat4::*` methods gave bit-identical matrices in 12 of
13 cases; `ray_marching` (`far = 1000.0`) differed by 1 ULP (`-1.0001` vs
`-1.0000999`, relative `1.19e-7`) from formula rearrangement, at the
depth-buffer representational floor. The layout contract
(`align_of::<glam::Vec4>() == 16`, never substitute `Vec3A`; see
[`archived/vulkan_1_3_migration.md`](archived/vulkan_1_3_migration.md) Phase 6)
was unaffected. Two adjacent out-of-scope cleanups noted in 2026-08 remain
untouched: root `Cargo.toml` still enables glam's default features (`glam = {
version = "0.33.2", features = ["serde"] }`), and `crates/mltrs/Cargo.toml`
still declares `glam.workspace = true` despite zero references to `glam` in
`crates/mltrs/src/`.

## 8. The `fixtures/shaders` corpus is hand-maintained copies of example shaders

**Context.** Surfaced while moving the engine slang modules under a `mltrs`
namespace (2026-08). The refactor is done and is not the debt — this entry
records the cost it exposed.

**The problem.** The `generated_files` test in `crates/cli/src/build_tasks.rs`
(along with `slang_file_names_are_sorted`,
`generated_rust_source_is_rustfmt_clean`,
`compiled_dir_is_regenerated_only_after_every_compile_succeeds`,
`shader_branching_snapshots`, tests in `crates/cli/src/roc_codegen.rs`, and
`crates/cli/tests/shaders_compile.rs`) points `shaders_source_dir` at
`manifest_path(["fixtures", "shaders"])` with `import_root: "crate"`, i.e. one
synthetic consumer crate. Every `.slang` file in that corpus was copied from
somewhere else in the repo — nothing there is unique to the fixtures:

| fixture files | copy of | real source of truth |
|---|---|---|
| `mltrs.slang` (1) | `crates/cli/vendor/mltrs.slang`, and every example's seeded copy | `crates/cli/vendor/mltrs.slang` |
| `basic_triangle.shader.slang`, `sdf_2d.shader.slang`, `gpu_picking.shader.slang`, `gpu_picking_common.slang`, `particle.slang`, `particle_render.shader.slang`, `particles.compute.slang`, `ray_march_camera.slang` (8) | one example each (`ray_march_camera.slang` also exists identically in 3 examples) | the example crate |

(Commit `006b461` collapsed the earlier 6 vendored files — `mltrs.slang` plus
`mltrs/*.slang` — into the single `mltrs.slang`, shrinking the corpus from 14
files to 9.)

The copies are maintained by hand, and nothing checks that a copy still matches
its origin. The 2026-08 namespace refactor had to rewrite every engine import
twice — once across the fixtures, once across the 16 examples then in the repo
(now 17) — and the two passes were kept in sync only by remembering to do both.
Drift doesn't fail: it silently weakens what the snapshots cover, since the
corpus keeps exercising the codegen paths, just not the ones any real consumer
uses.

That drift has already happened in 3 of the 9 files:

- `mltrs.slang` differs from `crates/cli/vendor/mltrs.slang` in comments from
  commit `221d1b8` (the `docs/coordinates.md` and `fullscreenPosition`
  comments). Every example's seeded `mltrs.slang` matches `vendor/`.
- `particle_render.shader.slang` differs from
  `examples/particles/shaders/source/particle_render.shader.slang`: commit
  `221d1b8` flipped `quadOffsets` winding to Y-up clip space in the example
  without updating the fixture.
- `sdf_2d.shader.slang` differs from
  `examples/sdf_2d/shaders/source/sdf_2d.shader.slang`: commit `dc9c509` added
  `sierpinskyCarpet` in the example without updating the fixture.

The remaining 6 files (`basic_triangle.shader.slang`,
`gpu_picking.shader.slang`, `gpu_picking_common.slang`, `particle.slang`,
`particles.compute.slang`, `ray_march_camera.slang`) are still byte-identical to
their origins (`basic_triangle.shader.slang` was updated in lockstep when commit
`3efeec6` removed fixed-function vertex inputs in favor of vertex pulling).

Note the corpus *was* deliberately curated, not accidentally accumulated —
`llm_notes/archived/mltrs_workspace.md` (§7) specifies "a curated set exercising
every codegen path" and lists them by the path each covers (vertex-buffer
graphics at the time — now vertex pulling — vertex-less fullscreen, compute +
shared module, cross-module import). That intent is still right. What's missing
is anything that keeps the files honest to it.

**Why it's tolerable today.** The corpus is 9 files, and although 3 have already
drifted, the differences so far are comments, quad winding, and an unused helper
function rather than reflected interface changes — the failure mode remains
degraded fidelity rather than wrong output. Neither
`crates/cli/fixtures/alignment/` (31 purpose-built std140/std430/pointer/handle/
push-constant/readback files), `crates/cli/fixtures/check_crate/`, nor
`crates/cli/fixtures/roc_codegen/` has this problem — alignment fixtures are
self-contained and named for the codegen branch they cover, which is arguably
the shape this corpus should have too.

**Fix — pick one; the tradeoff is real in both directions.**

- **(a) Replace the duplicates with purpose-built fixtures.** Follow the
  `fixtures/alignment` model: name each file for the codegen branch it exercises
  rather than the example it was lifted from, and let it diverge from any
  example. Keeps cli snapshots insulated from cosmetic example edits — which is
  the reason for having a separate corpus at all — at the cost of the "fixtures
  mirror real usage" property.
- **(b) Make the example crates the source of truth and regenerate.** A `just
  sync-fixtures` recipe that copies the 8 example-owned files from their example
  homes, plus a test (or `pre-commit` step) that fails when they drift.
  Guarantees the corpus tracks real usage; couples cli snapshot churn to every
  example shader edit, so a purely visual tweak in `sdf_2d` starts producing
  snapshot diffs in `mltrs-cli`.

(a) is the better end state for the reason the corpus exists — stable,
branch-complete coverage — and the pattern is already proven one directory over.
(b) is the cheaper stopgap if the drift guarantee is wanted before anyone has
time for the rewrite.

**Cheap partial win, independent of that choice.** The vendored `mltrs.slang`
already has both a source of truth and a seeding mechanism: `mltrs shaders init
--dir crates/cli/fixtures/shaders --force` is the same command `just
vendor-shaders` in `justfile` already runs for every Rust and Roc example
(appending `/shaders/source` to each target). Adding a
`crates/cli/fixtures/shaders` invocation to `just vendor-shaders` retires 1 of
the 9 hand-maintained copies and clears the existing `mltrs.slang` drift today,
whichever way the other 8 go.

**Done means.** No file under `crates/cli/fixtures/shaders/` is a
hand-maintained copy of another file in the repo: each is either purpose-built
for a named codegen path, or regenerated by a recipe that fails when it drifts.
`just test` still passes with the corpus covering every branch it does now —
graphics with vertex pulling (`SV_VertexID` + `ImmutableAddr`), fullscreen
graphics, compute, shared module, cross-module import, and BDA pointers
(`Addr`/`ReadAddr`/`ImmutableAddr`). (Enums are already covered by
`crates/cli/fixtures/alignment/`.)

## 9. `pipeline_config` consumes the atlas entry, so a shader can build only one pipeline — **done**

Fixed in commit `9353862` using option (a), `&self` + `Clone`. `pipeline_config`
in both `crates/cli/templates/shader_atlas_entry.rs.askama` and
`crates/cli/templates/shader_compute_entry.rs.askama` took `&self` and boxed
`self.clone()`; `Clone` was derived on the generated entry struct, on
`ReflectionJson` / `ComputeReflectionJson` and their `parameters` and
`pipeline_builders` submodules (moved into `crates/slang-reflection/src/json.rs`
in `e72b6a4`, re-exported from `crates/renderer/src/shaders/json.rs`), and on
the since-removed `crates/cli/fixtures/check_crate/src/shaders/json.rs` stubs.
The lifetime `'a` is spelled out by `config_return_type` in
`crates/cli/src/build_tasks.rs` so elision does not tie the returned config to
`&self` instead of `Resources<'a>`.

`watercolor` dropped all 17 `ShaderAtlas::init()` repeats and the comment
explaining them (its parity pipelines were later collapsed in `79ce02b` and
`4a3f539`, leaving 11 pipelines total with `wc_gaussian_blur_compute` backing
2). `multi_mesh` and `toon_link` also dropped their per-pipeline
`Shader::init()` calls; `toon_link` passes `&Shader` into `build_materials`.

Option (b) (`Box` → `Arc` across `PipelineConfig`, `ComputePipelineConfig`,
`RendererPipeline`, and `ComputeRendererPipeline` in
`crates/renderer/src/renderer/pipeline.rs`) was not taken then; PR #48 later
replaced the boxed entries with `Arc`-backed `RuntimeShader<K, P>` and
`RuntimeComputeShader<P>`, so pipelines built from the same shader share its
SPIR-V and reflection. Option (a) was preferred because it was template-local
and unblocked all call sites without changing the atlas entry's shape.

When `9353862` landed, hot reload (the consumer keeping the boxed entry alive
for the pipeline's lifetime) was verified headlessly on both reload paths by
editing `watercolor`'s `wc_gaussian_blur.compute.slang` and `basic_triangle`'s
graphics shader mid-run; both recompiled and exited 0 with no validation
messages.

## 10. The codegen emits unformatted Rust and relies on the caller running `cargo fmt` — **done**

Fixed in commit `08ada73` without shelling out to `rustfmt` at codegen time.
Instead, the Askama templates (`crates/cli/templates/*.rs.askama`) and small
Rust-side formatting helpers in `crates/cli/src/build_tasks.rs` emit
rustfmt-clean Rust directly, so `write_generated_file` remains a plain
`create_dir_all` + `fs::write` with no runtime dependency on `rustfmt`, and
insta snapshots stay byte-identical to committed example files.

The Rust-side rules in `crates/cli/src/build_tasks.rs` cover what templates
alone cannot express:

- `ShaderAtlasModule.module_names` is sorted alphabetically (matching rustfmt's
  `mod` list sorting; template `use` groups are likewise sorted).
- `SharedModuleImport::use_path` strips braces around a single-name import list.
- `ShaderAtlasField::init_line` wraps a struct-literal field after the colon
  past `RUSTFMT_MAX_WIDTH` (`100`, matching default rustfmt with root
  `rustfmt.toml` setting only `edition = "2024"`), pinned by
  `atlas_init_line_wraps_only_past_the_rustfmt_width`.
- `GraphSplitTemplate::compact_data_field` and `compact_binding_field` (added in
  `d866126`) match rustfmt's default `struct_lit_width` of 18 for single-field
  struct literals.
- `#[rustfmt::skip]` marks the `texture_handles`, `uniform_buffer_handles`, and
  `storage_texture_handles` `vec![...]` initializers in
  `shader_atlas_entry.rs.askama` and `shader_compute_entry.rs.askama`.

The gate is `generated_rust_source_is_rustfmt_clean` (`#[cfg(not(windows))]`) in
`crates/cli/src/build_tasks.rs`, which runs `rustfmt --check --edition 2024`
over the generated Rust for both `fixtures/shaders` and `fixtures/alignment`
(documented in `docs/testing.md`). `cargo fmt` remains at the end of
`just shaders` (both `[unix]` and `[windows]` arms) and `just vendor-shaders` in
`justfile` as belt-and-braces; per `08ada73`, it is a no-op for the generated
tree (and `vendor-shaders` writes only `.slang` files).

Rejected alternatives kept for the record:

- **Shelling out to `rustfmt` from `write_generated_file` (Option A)** — this
  entry's original proposal; it was not needed once the generator emitted
  rustfmt-clean code, and its recorded cost was a formatting step at write time
  that tied snapshots to the local `rustfmt` version.
- **`prettyplease` + `syn`** — ruled out because it drops non-doc `//` comments,
  and the templates carry load-bearing ones (the `repr(int)` UB explanation, the
  glam scalar-math warning, and the descriptor-set-order `NOTE`).

The original entry had also rejected fixing the templates alone because
templates cannot match `rustfmt`'s line wrapping; the landed fix took that route
and closed the gap with the Rust-side helpers.

## 11. Vendored slang modules conflate engine API with example-shared conveniences

**The problem.** `crates/cli/vendor/` holds a single vendored file,
`mltrs.slang` (collapsed from five per-module files in `006b461`), and `mltrs
shaders init` writes it into every consumer's `shaders/source/`
(`VENDORED_MODULES` in `crates/cli/src/build_tasks.rs`; `just vendor-shaders` in
`justfile` re-seeds all 17 examples plus `roc-platform/examples/*/`). Everything
inside `namespace mltrs` is delivered as one undifferentiated engine contract.
It is not one thing:

| section in `mltrs.slang` | example crates using it | engine coupling |
|---|---|---|
| `Addr` / `ReadAddr` / `ImmutableAddr` | 14 — basic_triangle, depth_texture, dragon, gpu_picking, multi_mesh, particles, ray_marching, recipes, space_invaders, sprite_batch, suzanne, toon_link, viking_room, watercolor | **hard**: mirrors `crates/render-graph/src/addr.rs` |
| `MVPMatrices` | 6 — basic_triangle, depth_texture, multi_mesh, suzanne, toon_link, viking_room (plus `roc-platform`) | soft: the `columnMajor` extern |
| `Projection` | 5 — dragon, gpu_picking, ray_marching, space_invaders, sprite_batch | soft: the same extern |
| `FullscreenPosition` / `fullscreenPosition` | 8 — dragon, gpu_picking, koch_curve, ray_marching, recipes, sdf_2d, serenity_crt, watercolor | none |
| `ISuperSampler` / `superSample` | 2 — ray_marching, sdf_2d | none |

The `Addr` typealiases are genuine engine API: they have to stay in lockstep
with `Addr`/`ReadAddr`/`ImmutableAddr` (`crates/render-graph/src/addr.rs`,
re-exported from `crates/renderer/src/renderer/addr.rs`; the comments in
`mltrs.slang` still point at the pre-workspace `src/renderer/addr.rs`), and a
consumer could not write them correctly on their own. The other four sections
are conveniences that the examples happen to share. `MVPMatrices` bakes in one
particular model/view/proj triple; `superSample` is a twenty-line unrolled loop
that touches nothing engine-owned. Shipping all of them through `shaders init`
presents them as engine contract, which means a change to a convenience utility
is a breaking change to every consumer's source tree.

The mirror image of the same gap: the shared library modules that examples
*actually* share are duplicated by hand with no mechanism at all.
`ray_march.slang` lives in `dragon` and `ray_marching`; `ray_march_camera.slang`
lives in `dragon`, `gpu_picking`, and `ray_marching`. `ray_march_camera.slang`
remains byte-identical across its three copies, while `ray_march.slang` has
already drifted (minor comment-formatting differences introduced in `6f48010`).
The single-crate shared modules — `dragon_curve`, `font`, `gpu_picking_common`,
`particle`, `shared`, `skinning`, `tev`, `watercolor_common` — are not
duplicated and are not part of this. (Separately, `depth_texture.shader.slang`
is byte-identically duplicated as an entry-point shader between `depth_texture`
and `viking_room`.)

So one mechanism vendors things that don't need vendoring, and nothing covers
the things that are in fact being copied.

**Why it's tolerable today.** Nothing ships from this repo and there is no
outside consumer, so the oversized public surface costs nothing yet. Every
example's seeded `mltrs.slang` (and both `roc-platform` copies) is
byte-identical to `crates/cli/vendor/mltrs.slang`. The hand-duplicated shared
modules are two files across three crates, and `ray_march.slang`'s drift so far
is only comment formatting. The bill arrives the first time an external consumer
pins against `MVPMatrices`, or the first time a real logic edit lands in one
copy of `ray_march.slang` or `ray_march_camera.slang` and not the others.

**Two things a split does *not* fix, both worth knowing before starting.**

1. **`columnMajor` stays engine API even if `MVPMatrices` doesn't.**
   `crates/cli/vendor/mltrs.slang` declares
   `extern static const bool columnMajor`, and the value comes from a module
   the compiler *generates at compile time*: `load_cpu_constants_module`
   (`crates/slang-reflection/src/lib.rs`) emits
   `export static const bool columnMajor = …` inside `namespace mltrs`, driven
   by `MATRIX_LAYOUT` in the same file. Demoting `MVPMatrices` and `Projection`
   to the examples side does not decouple them — it just moves the coupling
   somewhere less visible. Either the extern becomes documented public API in
   its own right, or `MVPMatrices`/`Projection` keep a foot in the engine set.
2. **It buys no namespace isolation.** Reflection records type names
   *unqualified* into a flat map, so every public struct/enum name must still
   be unique across a crate's entire `shaders/source/` regardless of which side
   it came from — see §4, which is the same flat-map hazard one level up. The
   win here is API surface and churn control, not scoping.

**Fix — two delivery paths instead of one.**

- **Engine set**, staying in `VENDORED_MODULES` (`crates/cli/src/build_tasks.rs`)
  with `mltrs shaders init` as its delivery: the `Addr` typealiases, plus
  whatever the `columnMajor` extern forces to come along. This is the set the
  engine promises to keep stable.
- **Examples set**, delivered by a separate recipe (`just sync-example-shaders`
  or similar) from a single in-repo home, never written into a consumer project.
  It should cover both the demoted conveniences and the already-hand-duplicated
  `ray_march.slang` / `ray_march_camera.slang` — absorbing those is the concrete
  payoff, since they get a source of truth they have never had.

Mechanical consequences to plan for: `mltrs.slang` currently holds all five
sections in one file, so dropping any section shrinks what `import mltrs;`
yields and every affected example's imports move with it. `LEGACY_MODULES` was
removed in `d6c4842` because `shaders init` now writes a single file; if a
split moves files across delivery paths later, `shaders init` will need cleanup
handling so stale files left in a consumer's `shaders/source/` don't collide.
`just vendor-shaders` grows a second loop rather than being replaced — the
examples need both mechanisms.

Whichever way it lands, the new recipe wants the drift check that §8(b)
describes: copies with a source of truth and no verification are what this entry
is about.

**Interaction with §8.** §8's cheap partial win is adding
`crates/cli/fixtures/shaders` to the `just vendor-shaders` loop, retiring its
hand-maintained `mltrs.slang` (1 of 9 files in `fixtures/shaders/`, which has
already drifted slightly in comments from `crates/cli/vendor/mltrs.slang`). If
conveniences leave `mltrs.slang`, fixture copies of the demoted declarations
have to come from the new mechanism instead. Doing §8 first is fine; doing this
first means §8's partial win has to be re-scoped. (The former §7 interaction
around duplicate `reflectY` constants is gone: `221d1b8` removed `reflectY` from
both `MVPMatrices` and `fullscreenPosition` and adopted negative-height
viewports; see `docs/coordinates.md`.)

**Open question, left visible rather than resolved.** Whether `MVPMatrices` and
`Projection` can honestly be demoted at all given the `columnMajor` coupling.
The clean split may be `Addr` + `MVPMatrices` + `Projection` as engine,
`fullscreenPosition` + `superSample` as examples — which is a smaller win, but
an honest one.

**Done means.** `mltrs shaders init` in a bare consumer crate writes only the
declarations the engine is prepared to keep stable, and each one's docs say why
it is engine API. The example-shared modules have exactly one in-repo source of
truth and a recipe that regenerates every copy from it. Editing a copy in place
is caught — by that recipe or by `just pre-commit` — rather than committed.
`just shaders` and `just test` pass with the examples' imports updated for
whatever left `mltrs.slang`.

## 12. The sweep's fixed timeout fails the two pipeline-heaviest examples on a GPU-less box

**Context.** Measured in a fresh container (2026-08; 4 cores, no GPU, lavapipe
`llvmpipe (LLVM 20.1.2, 256 bits)` as the only working ICD) while investigating
a reported watercolor failure. Sharpens the `SWEEP_TIMEOUT` paragraph in §6,
which saw one of the two failure modes on one of the two affected examples.
Nothing is wrong with either example — this is a measurement-harness entry.

**The problem.** `scripts/headless-sweep.sh` still gives every example the same
`SWEEP_TIMEOUT` (default 10s) to reach its first frame. Under lavapipe every
pipeline is JIT-compiled by LLVM at creation, and because `Game::shader_hot_reload`
defaults to `cfg!(debug_assertions)` (`RendererConfig::shader_hot_reload`,
`0e95279`) and the sweep script does not pass `VKR_SHADER_HOT_RELOAD=0`, debug
sweeps additionally slang-compile every shader at startup through
`create_from_atlas`.

In the 2026-08 measurement (when the repo had 16 examples and `watercolor`
still duplicated its compute pipelines for ping/pong parity), a full sweep at
the default gave **13 ok / 1 skip / 2 fail**, both failures spurious:

| example | pipelines (2026-08) | verdict at 10s | at 16s | at 18s |
|---|---|---|---|---|
| `watercolor` | 21 (11 shaders × ping/pong parity) | `no clean teardown`, exit 137 | `no frames` | ok |
| `multi_mesh` | 17 (1 shader, `P_CUBE`…`P_GRAY_UNORM`) | `no frames` | ok | ok |
| every other example | 1–2 | ok | ok | ok |

The driver in that measurement was **pipeline count, not shader count** —
`multi_mesh` had a single `.shader.slang` and was the second-slowest to first
frame. Slang compilation was the smaller half: compiling watercolor's shaders
via `mltrs shaders compile` took ~4.8s of its ~17–18s startup (`basic_triangle`,
1 shader: ~1.0s), so the remaining ~12s was pipeline creation.

Since then, `watercolor`'s ping/pong parity pipelines were eliminated by the
bindless (`53ed0ae`, `6cfc7b9`, `195ab2b`) and render-graph (`713c091`)
migrations: today `watercolor` creates **11 pipelines** across **10 entry-point
shaders** (9 compute — with `wc_gaussian_blur` built twice for H and V — plus
`paint_display`). `multi_mesh` still creates **17 pipelines** from 1 shader
(`P_CUBE`…`P_GRAY_UNORM`), so it remains exposed to the 10s ceiling on a slow
host. (There are now 17 examples total after adding `recipes` with 2 pipelines;
`toon_link` creates per-material pipelines when its local assets exist but is
skipped in a bare container; and `just sweep` also runs the untimed
`gpu_readback` test added in `113e737`.) Whether `watercolor` now clears 10s on
a 4-core box is unverified — the sweep has not been re-measured since the
pipeline reduction — and the harness bugs below remain unchanged.

**Why the 10s spelling is the bad one.** Where SIGTERM lands decides which
failure you get, and the early one points at the wrong entry:

- **before SDL's event loop exists** (observed on `watercolor` at 10s in
  2026-08) — SDL never converts SIGTERM to `SDL_QUIT`, so `-k 5` SIGKILLs it 5s
  later. Exit 137 hits the `143 | 137` arm in `scripts/headless-sweep.sh`, whose
  message — `FAIL(no clean teardown): <example> died on a signal` — was written
  to catch a process that skipped `drain_gpu` and `Drop for Renderer`, i.e.
  **§1**. The log is empty at `RUST_LOG=warn`, so there is nothing in it to
  contradict the reading. A process that never finished *starting* is indicted
  for a teardown bug it does not have.
- **after the loop is up, before the first frame** (observed on both at 15–16s
  in 2026-08) — clean exit, zero frames, `VKR_SWEEP` exit 3
  (`exit_code::NO_FRAMES` in `crates/renderer/src/env_config.rs`, checked in
  `Game::run`), `FAIL(no frames)`. This is §6's spelling: still false, but at
  least it names the thing that went wrong.

Both are false reds, and the sweep's whole value is that a red means something.

**Why it's tolerable today.** On a fast developer CPU the margin is wide and
the sweep is green (note that `scripts/headless-sweep.sh` unconditionally pins
`VK_ICD_FILENAMES=$lvp_icd`, so even boxes with a hardware GPU sweep on
lavapipe — the difference is host CPU speed, not ICD). The knob already exists
and needs no code change — `SWEEP_TIMEOUT=25 ./scripts/headless-sweep.sh`
passed clean in the 2026-08 measurement. The cost is paid by whoever runs the
sweep on a slower host: spurious failures, one of which sends them reading
`Drop for Renderer`.

**Adjacent, same cause, smaller margin.** The self-test's own budget is still
`SWEEP_SELF_TEST_TIMEOUT` (5s) against `basic_triangle`. In the 2026-08
measurement it SIGKILLed once on a cold page cache immediately after a build —
`FAIL: self-test: exit 137, but not from the injected viewport fault`, empty
log — then passed at 5s, 10s, and 15s once warm. That message aborts the entire
sweep by design (a broken detector is worse than no sweep), so the flakiest
budget in the script is also the one that takes everything else down with it.

**Fix — pick one; they are not exclusive.**

1. **Per-example overrides.** An associative array of exceptions in the script
   (`multi_mesh=25`, plus `watercolor` if still needed), defaulting to today's
   10s. Cheapest, keeps the fast examples fast, but hard-codes a list that
   drifts as examples grow — the next pipeline-heavy example is red until
   someone edits the script.
2. **Raise the default budget for software rendering.** `scripts/headless-sweep.sh`
   already resolves `$lvp_icd` and unconditionally pins `VK_ICD_FILENAMES` to it
   before running anything, so every sweep runs under lavapipe; raising the
   default timeout (or scaling it when the ICD is lavapipe, if hardware-ICD
   sweeps are ever supported) targets the actual cause in one line.
3. **Make the diagnosis honest regardless of the budget.** Independent of 1/2
   and the most valuable of the three: have the `137` arm distinguish
   "died before presenting a frame" from "died during teardown" before blaming
   the latter. The renderer already counts presented frames for `VKR_SWEEP`'s
   exit 3 (`Game::run` in `crates/mltrs/src/game/traits.rs`); a marker line at
   first present would let the script say *"never reached the first frame in Ns
   — widen `SWEEP_TIMEOUT`"* instead of accusing §1. Note the sequencing
   constraint: raising the default (1 or 2) *hides* the 137 spelling without
   fixing it, so if only one lands, land this.

**Done means.** `just sweep` passes on a GPU-less 4-core box with no env vars
set. An example that genuinely hangs, and one that genuinely leaks at teardown,
still fail — with different messages, neither of which says `no clean teardown`
for a startup that ran out of time. `just sweep-self-test` does not depend on
page-cache warmth.

## 13. The engine cannot screenshot itself, so the gate for validation-invisible bugs is external tooling

**Context.** Written after Phase 6 of
[`bindless_textures.md`](bindless_textures.md) (2026-08), which was the fourth
piece of work in this repo whose *actual* verification was a screenshot. Not a
bug — the renderer is correct; this entry is about the verification path being
outside the repo.

**The problem.** There is a whole class of change here that validation, the
sweep, the snapshots, and the compile-time layout asserts all pass cleanly on,
and that is only falsifiable by looking at pixels:

- **BDA layouts** —
  [`archived/vulkan_1_3_migration.md`](archived/vulkan_1_3_migration.md) says
  it outright: "visual confirmation via window screenshots (**the real gate** —
  BDA layout bugs are invisible to validation)".
- **Bindless heap slots** — a wrong slot samples the wrong texture with no
  validation output at all (`bindless_textures.md` Phase 6).
- **Per-draw material indices** — `bindless_textures.md` Phase 9 states "a
  green sweep is weak evidence here" and specifies a four-point visual A/B as
  the real check.
- **Asset conversion correctness** — `link_rendering/` phases 6–9 are built
  almost entirely on screenshot comparison against a noclip.website oracle.

For rendered pixels, the engine's contribution is still nothing.
`Renderer::dispatch_readback` (`crates/renderer/src/renderer.rs`, `bf593df`)
with generated `gpu_read::GPURead` decoders now provides a blocking,
diagnostic-only compute-buffer readback path (documented in `docs/testing.md`
under "Typed GPU readback" and run automatically by `just sweep` since
`113e737`). That verifies compute shader math and reflected buffer layouts,
including the `toon_link` skinning oracle, without external tooling — but it
does not acquire a swapchain image, advance frames, or read back rendered
pixels. `just sweep` answers "did compute readback decode cleanly, did examples
present a frame, and were there zero validation errors", which is still a
different question from what appears on screen. Frame capture still has to come
from whatever the developer's desktop happens to provide, which makes the visual
gate a property of the machine rather than of the project — and it silently
degrades to "not checked" on any box where the tooling doesn't work.

**Measured (2026-08).** The recipe recorded as reusable in
`link_rendering/phase_07.md` —
`cosmic-screenshot --interactive=false --modal=false --notify=false -s DIR` —
**failed**, twice, with `Error taking screenshot: Portal request didn't
succeed: Other`. The XDG desktop portal needs an interactive session and that
one wasn't. Of `grim`, `scrot`, `maim`, `gnome-screenshot`, and `spectacle`,
**none** were installed; only ImageMagick's `import` and `ffmpeg` were. What
worked was a three-step workaround that has nothing to do with the renderer:

```bash
SDL_VIDEODRIVER=x11 ./target/debug/depth_texture &     # force an XWayland window
W=$(DISPLAY=:1 xwininfo -root -tree | grep '"Depth Texture"' | awk '{print $1}')
DISPLAY=:1 import -window "$W" out.png
```

It captures the window including its letterboxed black margins, at whatever
moment the compositor happens to hand over, and it is specific to
Wayland-with-XWayland. On a pure-Wayland box without XWayland, or in a
container with no compositor, there is no fallback at all — which is precisely
where `link_rendering/phase_07.md` records the whole visual gate being deferred
to "a machine with a GPU", weeks after the code landed.

**Why it's tolerable today.** It has always eventually worked, because the
person doing the work has been on a desktop. The cost is that every session
re-derives the capture method (the 2026-08 session burned four tool probes
before finding a working path), the recorded recipe rots, and the evidence that
a phase was visually verified lives in prose rather than in an artifact anyone
can re-run.

**The important scoping point: the blocked thing is not the needed thing.**
[`offscreen_testing.md`](offscreen_testing.md) §9 already designs the capture
machinery in detail — `crates/renderer/src/renderer/capture.rs` (written as
`src/renderer/capture.rs` in the pre-workspace plan), where the
`cmd_copy_image_to_buffer` goes (right after the `resolve_to_blit_src` barrier,
pre-upscale and pre-egui), the `BufferMemory::Readback` allocation, the
BGRA→RGBA swizzle, and the three prerequisite fixes — all three still open in
`crates/renderer/src/renderer.rs`: `format_block_info` only knows the four
upload formats in `TEXTURE_FORMATS` and must learn BGRA; both resolve-image
barriers (`resolve_barrier` `src_stage_mask` and `resolve_to_blit_src`
`dst_stage_mask`) still use `BLIT` and must widen to `ALL_TRANSFER` or the copy
is itself a sync-validation error; and `recreate_swapchain` must drop the
capture. But that is filed under "**Phase 2 — golden images**", and Phase 2 is
deferred on §12's genuinely hard, deliberately-open question: *which driver do
you bless goldens on?*

**Capture does not depend on that question.** Golden *comparison* needs
determinism, a virtual clock (§10), reproducible SPIR-V (§11), and a blessed
driver. Writing the current frame to a PNG on request needs none of them — a
human looks at it. Bundling the two is what has kept a ~150-line feature behind
a research problem. Splitting them off is the entire content of this entry.

**The in-repo precedent is already load-bearing.**
`crates/renderer/src/renderer/picking.rs` does this copy every frame —
`cmd_copy_image_to_buffer` in `crates/renderer/src/renderer.rs` from the
picking image into per-flight-slot `BufferMemory::Readback` buffers. A
screenshot is that same call with a full-extent region instead of a 1×1 one,
and single-buffered instead of per-flight-slot. The synchronization is *easier*
than picking's, not harder: picking tolerates two frames of staleness by design,
while a capture can simply be read after the `drain_gpu()` that `App::run_loop`
(`crates/mltrs/src/app.rs`) already performs.

**Fix — the smallest useful version.**

1. `crates/renderer/src/renderer/capture.rs` per `offscreen_testing.md` §9,
   including its three prerequisite fixes. Land the two barrier-mask widenings
   first and confirm a clean `just sweep`, as §9 advises — the sweep makes that
   check free.
2. Trigger it two ways: a **key binding** (F12, alongside the existing debug
   keys) for interactive use, and a **`VKR_CAPTURE_FRAME=N`** env setting on
   `EnvConfig` (`crates/renderer/src/env_config.rs` — the only place allowed to
   read env vars) that captures frame N and exits, for scripted and headless
   use. The latter is what makes a capture work under
   `SDL_VIDEODRIVER=offscreen`, i.e. in a container with no compositor at all,
   which no external tool can do.
3. PNG via the `image` crate — already a workspace dependency with the `png`
   feature (`Cargo.toml`), currently pulled in by `convert-link`, `toon_link`,
   and `watercolor`, though not yet by `mltrs-renderer`.

Explicitly **not** in scope: golden comparison, blessing, a virtual clock, and
`VKR_VALIDATION` (§5 owns that one). Those stay with `offscreen_testing.md`
Phase 2 and its open §12. If capture lands here, Phase 2 shrinks to exactly the
determinism problem, which is the honest shape of what's actually hard.

**Done means.** `VKR_CAPTURE_FRAME=60 ./target/debug/depth_texture` writes a PNG
of frame 60 and exits 0 under `SDL_VIDEODRIVER=offscreen` with lavapipe, on a
box with no compositor and no screenshot tool installed. F12 in a windowed run
writes the same thing. The captured pixels are pre-upscale and pre-egui at
`render_extent`, so two runs at different window sizes are comparable.
`link_rendering/phase_07.md`'s tooling note and this entry both get replaced by
a pointer at the engine feature, and the next phase that needs a visual A/B
produces artifacts a reviewer can open rather than a paragraph asserting someone
looked.

## 14. Multiple `ParameterBlock` globals are rejected by reflection, so the multi-set code is unreachable

**The problem.** Codegen (`crates/cli`) and the Vulkan renderer
(`crates/renderer`) are deliberately multi-set aware, but reflection
(`crates/slang-reflection`) rejects any entry-point shader that does not declare
exactly one `ParameterBlock<T>` global (`require_one_parameter_block` in
`crates/slang-reflection/src/reflection/parameters.rs`, added in PR #48). **No
shader in the workspace declares more than one**. Counted across
`examples/*/shaders/source/` (31 shaders), `crates/cli/fixtures/` (39 shaders),
`crates/renderer/fixtures/` (10 shaders), and `roc-platform/` (2 shaders): the
maximum is 1. So the N-block path has never run in a test, a snapshot, or a
sweep, and nothing in CI would notice if it broke.

Note also that since `crates/render-graph` landed, multi-block support is no
longer end-to-end across the graph-driven path: `ComputeNode`, `DrawNode`,
`IndirectDrawNode`, and `DynDrawNode` (`crates/render-graph/src/runtime.rs`,
`runtime/dynamic.rs`) each take a single `UniformSlot<S>`, and the lowered
`GraphDesc` (`PipelineDecl.params`, `DispatchDesc.uniform`, `DrawDesc.uniform`
in `crates/render-graph/src/runtime/desc.rs`) models one uniform block per
pipeline and command. Multi-block handling remains only in codegen and direct
pipeline creation.

It is not vestigial at those layers. An earlier direct probe (throwaway test
when this entry was written, two sibling blocks each holding a `float4` and a
`Sampler2D`) produced:

```
GLOBALS: 2
SETS: [ {binding 0 constantBuffer, binding 1 combinedTextureSampler},
        {binding 0 constantBuffer, binding 1 combinedTextureSampler} ]
TEXTURES: ["atex", "btex"]
BUFFERS:  ["pa_buffer", "pb_buffer"]
```

Two descriptor sets, and `Resources` gains one field per texture plus one
buffer per block, in set order. The renderer consumes it the same way:
`create_descriptor_sets` (`crates/renderer/src/renderer.rs`) walks sets in
layout order carrying a running index *per resource kind*, so set 0 takes
`pa_buffer`/`atex` and set 1 takes `pb_buffer`/`btex`.

**The design is intentional**, on four pieces of in-repo evidence:
`create_descriptor_sets` carries a comment diagramming
`frame_0_set_0_binding_0 … frame_0_set_1_binding_1`;
`DescriptorSetLayoutBuilder::reserve_slot`
(`crates/slang-reflection/src/reflection/pipeline_layout.rs`) cites slang's
nested-parameter-block ordering rules and reserves a slot to keep indices
correct; `PipelineLayoutBuilder::build` handles a `None` slot for "a
ParameterBlock that ended up only containing other ParameterBlocks"; and the
generated `pipeline_config` in both `shader_atlas_entry.rs.askama` and
`shader_compute_entry.rs.askama` carries "NOTE each of these must be in
descriptor set layout order in the reflection json" — a contract that is
vacuous with one set.

**Why it's tolerable today.** One block per shader is what every example wants,
and the single-block path is covered by 39 shader fixtures in
`crates/cli/fixtures/` (30 in `alignment/` alone).

**Why it is nonetheless a hazard.** The ordering contract between codegen's
flat per-kind vectors and the renderer's running per-kind indices is currently
held together by that comment alone. A single-block shader cannot distinguish a
correct implementation from several wrong ones, so any refactor of
`collect_parameter_block`, `collect_graphics_shader_data` /
`collect_compute_shader_data` (`crates/cli/src/build_tasks.rs`), the `Resources`
templates, or `create_descriptor_sets` is unverifiable in that dimension. There
is also a live subtlety no test pins: within a block, `collect_parameter_block`
pushes textures *before* the block's uniform buffer, while the layout puts the
buffer at binding 0 and the textures after. That reordering is harmless only
because the two kinds live in separate vectors with independent indices — order
matters within a kind, not across. Nothing states that, and nothing would catch
someone merging the vectors.

**On removing support instead — the slang docs argue against it.** There is no
explicit multi-block example in the slang documentation; every sample shows one
(`docs/language-guide.md`, `docs/user-guide/09-reflection.md`). But the stated
*rationale* only pays off with more than one.
`docs/user-guide/a2-01-spirv-target-specific.md`: "a `ParameterBlock<T>`
introduces a new descriptor set ID … designed specifically for
D3D12/Vulkan/Metal/WebGPU, so that parameters defined in `T` can be placed into
an independent descriptor table/descriptor set … This allows the user
application to create and pre-populate the descriptor set and reuse it during
command encoding". Independent pre-population and reuse *is* the
per-update-frequency split — per-frame view params, per-material, per-object —
and that is the canonical reason to have several. Removing support would
foreclose the pattern parameter blocks exist to enable, to delete a loop that
already works. Not recommended.

**Fix.** Cover it rather than remove it, cheapest first:

1. An alignment fixture with two blocks, each carrying a texture and distinct
   field layouts. `alignment_tests` discovers fixtures automatically, snapshots
   the two-set reflection, and `cargo check`s the generated `Resources` against
   `crates/cli/fixtures/check_crate` — this pins the codegen half, including the
   flat-vector ordering, for the price of one `.slang` file. Relax
   `require_one_parameter_block` first; until then a two-block fixture fails to
   compile.
2. Write the ordering contract down where it can be checked: a debug assert in
   `create_descriptor_sets` that each per-kind index lands exactly at the end of
   its slice once every set is walked. `validate_pipeline_resources` rejects a
   config whose per-kind counts differ from the layout, but misordered resources
   still bind without error.
3. Only if an example ever wants it: a real multi-block example, which is what
   would actually exercise the renderer half under `just sweep` (and would also
   require extending `crates/render-graph` beyond one `UniformSlot<S>` per node
   if built on the render graph).

**Done means.** A two-block fixture is committed and snapshotted, and
`create_descriptor_sets` fails loudly rather than silently mis-binding when the
flat vectors and the set layouts disagree. The `Resources` ordering comment in
`shader_atlas_entry.rs.askama` and `shader_compute_entry.rs.askama` can then
point at the fixture instead of asking the reader to take it on faith.

## 15. `Game::draw` takes `&mut self`, so a frame-scoped GPU address can be stashed across frames

**Context.** Raised while landing Phase 7c of
[`bindless_textures.md`](bindless_textures.md) (2026-08-09), as a question
about whether a `&self` receiver could have replaced the `flight_slot` assert
that phase added. It cannot — see "What this is *not*" below — but the
underlying hazard it points at is real and unowned, so it is recorded here.

**What is done.** Two major parts of this hazard have been narrowed since it
was recorded:

- **Option 3 (singleton buffers) landed** in `6a73e29` (`create_singleton_buffer`
  and `SingletonBufferHandle` in `crates/renderer/src/renderer.rs` and
  `crates/renderer/src/renderer/storage_buffer.rs`). Upload-once static data
  now uses a single non-ringed allocation whose `ImmutableAddr<T>`
  (`singleton_addr` / `singleton_addr_at`) stays valid for the buffer's
  lifetime and is safe to stash by construction.
- **The render graph removes direct address minting for migrated examples.**
  13 of the 17 examples (`basic_triangle`, `depth_texture`, `dragon`,
  `koch_curve`, `multi_mesh`, `particles`, `ray_marching`, `recipes`, `sdf_2d`,
  `serenity_crt`, `suzanne`, `viking_room`, `watercolor`) now execute a
  compiled graph (`CompiledGraph::execute`). Game code on the graph path
  declares typed buffer slots and bindings at build time and never receives an
  `Addr`, `ReadAddr`, or `ImmutableAddr`; `BindingResolver`
  (`crates/render-graph/src/runtime.rs`) resolves the flight slot's address
  through `BindingLookup::buffer_address`
  (`crates/renderer/src/renderer/graph_backend.rs`) and writes it directly into
  the staged payload.

**What remains.** `Game::draw` still takes `&mut self`
(`crates/mltrs/src/game/traits.rs`):

```rust
fn draw(&mut self, renderer: FrameRenderer) -> Result<(), DrawError>;
```

Every device address minted from a **ringed** buffer handle
(`CpuUpdatedBufferHandle`, `GpuUpdatedBufferHandle`, `ImmutableBufferHandle`)
is still valid for **one frame only**. `create_immutable_buffer` (and the other
ringed creators in `crates/renderer/src/renderer.rs`) allocate one buffer per
flight slot, so `Gpu::addr`, `Gpu::current_addr`, `Gpu::previous_addr`,
`Gpu::current_immutable_addr{,_at}`, and `FrameRenderer::current_immutable_addr{,_at}`
return a different `u64` depending on `flight_slot`, which cycles with
`MAX_FRAMES_IN_FLIGHT = 2`. A game on the legacy direct path that caches one in
a field and reuses it next frame reads the *other* slot's buffer — stale data,
not a crash. Nothing in the type system says so: `Addr<T>`, `ReadAddr<T>`, and
`ImmutableAddr<T>` (now in `crates/render-graph/src/addr.rs`, re-exported by
`crates/renderer/src/renderer/addr.rs`) are 8-byte `Copy` wrappers with public
`to_raw()`, and `&mut self` lets a game write one straight into its own state.

The failure mode is the worst kind: the address is a live, mapped, correctly
aligned allocation of the right type, so there is no validation message, no
fault, and no crash — just data one frame out of date, alternating every frame.

**Why it's tolerable today.** No example stashes a ringed address. Only four
examples remain off the render graph and mint addresses directly:
`sprite_batch` (`gpu.current_immutable_addr`), `space_invaders` (`gpu.addr`),
`gpu_picking` (`gpu.addr`), and `toon_link` (`renderer.current_immutable_addr`
for its skinning palette in `examples/toon_link/src/skinning.rs`, plus
`singleton_addr{,_at}` for static buffers). All four write the minted address
straight into the current frame's param or push struct. Still, a stale address
is *self-consistent* in the common case — a buffer the CPU rewrites with
similar data every frame looks fine when read one slot late, which is precisely
why this would be found by staring at a diff rather than by a tool.

**What this is *not*.** It is not the invariant the Phase 7c assert in
`Renderer::draw_frame` (`crates/renderer/src/renderer.rs`) protects. That one
is entirely renderer-internal: it checks that `flight_slot` is unchanged
between `FrameRenderer` reading it at queue time and `Gpu` being built from it
later in the same `draw_frame`. The game is not a participant, so no receiver
on `Game::draw` can detect or prevent it. The two share a subject (per-frame
addresses) and nothing else.

**Fix — and `&self` alone is not it.** With option 3 (`SingletonBufferHandle`)
done and the render graph already handling 13 examples, the remaining paths are
either retiring the direct address accessors as the last four examples move
onto the render graph, or hardening the direct surface:

1. **`fn draw(&self, …)` (rejected).** Blocks the obvious `self.cached = addr`,
   but does not block `Cell`/`RefCell`, a `static`, or `addr.to_raw()` into a
   plain `u64` field. It also **breaks the entire legacy write API**:
   `Gpu::write_uniform`, `Gpu::write_cpu_updated`, and `Gpu::write_immutable`
   all take `&mut` *handles* (`crates/renderer/src/renderer.rs`, backed by the
   `get_mapped_mem_for_frame*` family in
   `crates/renderer/src/renderer/storage_buffer.rs` and `uniform_buffer.rs`),
   and those handles live on the game struct. Every direct-path example would
   have to move its handles behind interior mutability, which is the same
   escape hatch the change was meant to close. Not recommended.
2. **A lifetime brand: `ImmutableAddr<'f, T>`,** tied to the `Gpu<'f>` /
   `FrameRenderer<'f>` borrow, so the address cannot outlive the frame. This is
   the mechanism that actually makes stashing a compile error, at the cost of
   propagating a lifetime through `gather_struct_defs`
   (`crates/cli/src/build_tasks.rs`) into every generated param struct and
   every example that names one (while still allowing writing the address into
   a param struct that outlives the draw closure). Likely not worth it if the
   direct `Gpu`/`FrameRenderer` address accessors are retiring in favor of the
   render graph.
3. **Retire the direct ringed-address accessors** once the remaining four
   examples (`gpu_picking`, `space_invaders`, `sprite_batch`, `toon_link`)
   migrate onto `crates/render-graph`, where `BindingResolver` never exposes
   frame-scoped addresses to game code.

**Widened by Phase 7c, worth knowing.** Before 7c, addresses could only be
minted inside the `submit_draws` closure.
`FrameRenderer::current_immutable_addr` and `::current_immutable_addr_at` still
mint at queue time too, where `&mut self` is plainly in scope and the natural
place to put the result is a local — or a field.

**Done means.** Either game code can no longer hold a frame-scoped address past
the frame (by retiring the legacy direct address accessors onto the render
graph, or via option 2), or — at minimum — `crates/render-graph/src/addr.rs`
and the ringed address accessors (`Gpu::addr`, `Gpu::current_addr`,
`Gpu::previous_addr`, `Gpu::current_immutable_addr{,_at}`, and
`FrameRenderer::current_immutable_addr{,_at}`) state in their doc comments that
ringed addresses are valid for exactly one frame and must not be cached, which
none of them do today.

## 16. Typed device-address minting is split across two layers — **superseded**

Superseded by commit `d0d97a4` ("feat(render-graph): extract backend-neutral
runtime and add backend contracts").

This entry's point was not the cosmetic split itself — it explicitly noted that
moving the remaining `Addr::from_raw` / `ReadAddr::from_raw` calls down into
`StorageBufferStorage` bought tidiness and nothing else unless `from_raw` was
then narrowed from `pub(super)` to `pub(in crate::renderer::storage_buffer)` so
the compiler enforced the invariant instead of a comment.

Commit `d0d97a4` moved `Addr`, `ReadAddr`, and `ImmutableAddr` out of
`crates/renderer/src/renderer/addr.rs` (now a one-line `pub use`) into the
backend-neutral `crates/render-graph/src/addr.rs`, with **`pub fn from_raw`**
as part of the public backend contract. The old `pub(crate)` restriction
comment was replaced with a doc comment noting that `from_raw` does not
validate liveness, bounds, layout, or access and that the backend must uphold
the shader access contract. Because `mltrs-render-graph` is a separate crate
that cannot depend on `mltrs-renderer`, Rust module visibility can no longer
restrict `from_raw` to `crates/renderer/src/renderer/storage_buffer.rs`.

On the render-graph path, `BindingResolver`
(`crates/render-graph/src/runtime.rs`) mints all three wrapper types (`buf`,
`read_buf`, `immutable_buf`) from raw `u64`s returned by
`BindingLookup::buffer_address` (`crates/renderer/src/renderer/graph_backend.rs`).
Inside `crates/renderer`, the original split still exists on the legacy path
(`StorageBufferStorage::immutable_addr_for_frame{,_at}` and
`SingletonBufferStorage::addr`/`::element_addr` wrap `ImmutableAddr`, while
`Gpu::addr`, `Gpu::current_addr`, `Gpu::previous_addr`, and
`Renderer::dispatch_readback` call `Addr::from_raw` / `ReadAddr::from_raw`
directly), and `From<Addr<T>>` / `From<ImmutableAddr<T>>` for `ReadAddr<T>` in
`crates/render-graph/src/addr.rs` now delegate to `Self::from_raw`. None of
those can be sealed behind crate-internal visibility anymore.

## 17. Picking is a second rendering path rather than a pass, so every new capability must be re-implemented or refused

**Context.** Phase 8 of [`bindless_textures.md`](bindless_textures.md)
(2026-08-11) added per-draw push constants and could not give them to picking,
initially refusing them with an `anyhow::ensure!` in `create_picking_pipeline`.
Phase 8b (`6dd3262`, "tie the push block to its pipeline in the type system")
subsequently typed `create_picking_pipeline` to take
`PipelineConfig<Graphics, NoPush>`, turning that runtime `ensure!` into a
compile error at the call site. As predicted when this entry was written, that
removed a diagnostic rather than the asymmetry: picking still has no
push-constant channel, and the bespoke path has since been mirrored into
`crates/render-graph` as well.

**The problem.** Picking is not a pass in the rendering system; it is a
parallel copy of one. Almost every core concept in `crates/renderer` — and now
in `crates/render-graph` — has a picking-shaped twin:

| the main path | picking's twin |
|---|---|
| `PipelineHandle<T, P>` (`crates/renderer/src/renderer/pipeline.rs`) | `PickingPipelineHandle` |
| `PipelineStorage::add` (`crates/renderer/src/renderer/pipeline.rs`) | `add_picking`, `get_picking` |
| `create_pipeline` (`crates/renderer/src/renderer.rs`) | `create_picking_pipeline` |
| `descriptor_sets_for_frame` (`crates/renderer/src/renderer.rs`) | `picking_descriptor_sets_for_frame` |
| `pending_draws` / `CommandBatch::draws` | `PickingDrawConfig`, threaded as `Option` through `CommandBatch`, `draw_frame`, `draw_frame_with_submission`, and `record_command_buffer` |
| `DrawCallConfig` | a hardcoded `cmd_draw(command_buffer, 3, 1, 0, 0)` in `record_command_buffer` |
| `submit_draws` | `draw_vertex_count_with_picking` |
| `GraphicsPipelineKey<P>` / `DrawNode` (`crates/render-graph/src/runtime.rs`) | `PickingPipelineKey` / `PickingNode<C>` / `picking()` |

The two descriptor-set accessors in `crates/renderer/src/renderer.rs` are still
**byte-identical** apart from how they resolve the pipeline (`get_by_index` vs.
`get_picking`) — a duplication `original_compute_shaders_plan.md` already
flagged when compute threatened to add a third copy. Both handle kinds index
the *same* `PipelineStorage`; the split is purely at the API surface, not in
the storage. When bindless texture heaps landed, `cmd_bind_texture_heap` had to
be mirrored into the picking branch of `record_command_buffer` by hand too.

The compounding cost is what the parallel path forces on each new feature:

- **Multi-draw:** on the legacy `FrameRenderer::draw_vertex_count_with_picking`
  path (which `examples/gpu_picking` still uses), picking and the draw queue
  remain mutually exclusive, enforced by
  `debug_assert!(self.pending_draws.is_empty())`. On the render-graph path,
  `PickingNode` can coexist with multiple `DrawNode`s (lower/validate enforces
  `MultiplePickingNodes` and `PickingWithoutDraw` in
  `crates/render-graph/src/runtime/lower.rs`), though the picking pass itself
  still records a single hardcoded 3-vertex draw and carries no `UniformSlot`
  or bindings of its own.
- **Push constants:** refused at compile time (`PipelineConfig<Graphics, NoPush>`
  in `create_picking_pipeline`, and `PickingPipelineKey` has no push slot).
  Reopening it is Phase 13 of `bindless_textures.md`, and the reason it is not
  trivial is that the main and picking pipelines are different shaders, so the
  entry point would need *two* independent payloads.
- **Next feature:** whatever it is, it inherits the same decision.

None of these is expensive alone. The pattern is what costs — each one is
individually cheap enough to defer, so the asymmetry never gets paid down, and
the bill lands on whoever adds the feature after next.

**Why it's tolerable today.** Everything about picking *works*, and one example
uses it (`examples/gpu_picking`, still on `draw_vertex_count_with_picking`).
The bespoke path is small, self-contained, and its limitations are guarded
rather than silent: legacy mutual exclusion is a `debug_assert!`, push refusal
is a compile error, and the graph enforces at most one picking node and at
least one draw. Nothing is wrong; it is just built beside the system instead of
inside it.

**Fix — still waiting on offscreen raster passes in `crates/render-graph`.** Do
not restructure picking on its own. Every twin above exists because the
renderer and render graph currently have only one real raster pass shape (the
main swapchain/resolve pass), and picking does not fit it; a piecemeal fix
would invent a second abstraction to sit beside the first, which is the thing
that already went wrong. `crates/render-graph` has landed (`e97728f`,
`d0d97a4`), but offscreen raster targets are not yet implemented —
`crates/render-graph/src/runtime/validate.rs` still rejects
`RasterTargets::Offscreen` as `UnsupportedFeature::OffscreenTargets` ("phase 5,
ledger S6") — so the graph wrapped the existing bespoke picking path instead of
replacing it. The right moment is when offscreen raster passes and readback
edges land in `crates/render-graph`, where picking becomes just another pass:
its own `R32_UINT` color target, normal `DrawNode`(s), and a readback edge.
`original_compute_shaders_plan.md` already assumes this — it calls picking's
migration into a unified `PipelineKind::Graphics` "a trivial migration", which
is true of the *pipeline* and not of the seven other twins above.

**Done means.** Picking is expressed with the same vocabulary as any other
pass: no `PickingPipelineHandle` distinct from `PipelineHandle`, no
`PickingPipelineKey` or `PickingNode` distinct from normal graphics passes, no
second `create_*_pipeline`, no duplicated descriptor-set accessor, no
`Option<PickingDrawConfig>` threaded through `CommandBatch` or the record path,
and no mutual exclusion with the draw queue. `draw_vertex_count_with_picking`
(and its `debug_assert!`) deletes itself rather than being relocated.
`examples/gpu_picking` still picks, and `just sweep` still passes.

## 18. Reference-counted handles instead of copied buffer slot keys

Address the TODO on `PreparedRenderGraph::validate_buffers` in
`crates/render-graph/src/runtime.rs`. The graph captures `Copy` slot keys
(`UniformSlot`, `CpuUpdatedSlot`, …) instead of references to owned handles, so
`execute` re-checks every captured buffer slot against `FrameLookup` liveness
every frame and errors on any dropped buffer. The TODO names the alternative:
reference-counted handles that keep resources alive while a graph referencing
them is alive.

**Done means.** Dropping a handle cannot invalidate a live graph;
`validate_buffers` and the `FrameLookup` liveness methods delete.

## 19. Borrow upload frame inputs instead of cloning into a Vec

**The problem.** `UploadNode<T>` in `crates/render-graph/src/runtime.rs`
defines `GraphNode::Frame` as `Vec<T>`. This forces `frame_inputs` in
`examples/ray_marching/src/main.rs` to call `boxes.to_vec()` every frame,
allocating and copying data that the example already owns. The upload planner
only needs a slice: `stage_storage` accepts `&[T]` and copies its contents into
staging storage during `execute`. The intermediate owned vector is an API
constraint, not a GPU lifetime requirement.

**Why it's tolerable today.** The ray-marching example uploads one animated box,
so the extra allocation and copy are small. The same API becomes wasteful for
larger or more numerous uploads.

**Fix.** Allow frame inputs to borrow for the duration of execution, for example
through a lifetime-parameterized `GraphNode::Frame<'a>` with upload inputs of
`&'a [T]`. Carry that lifetime through graph composition and execution, then
pass the existing boxes slice directly. Preserve staging ownership after
planning; this removes the intermediate clone, not the required staging copy.

**Done means.** The ray-marching upload borrows `self.boxes` without allocating
an intermediate vector. Borrowed inputs work through tuples, repeat nodes, and
optional nodes. Update the example's test that currently requires a cloned
snapshot to verify current-frame values and staging ownership instead, and
verify that submitted upload bytes remain valid after the input borrow ends.

## 20. Remove the placeholder VertexDescription implementation on VertexBytes — **done**

Removed. Commit `64f25fe` deleted `VertexBytes` and the placeholder
`VertexDescription`/`GPUWrite` impls on `NoVertex`, introducing typed/runtime
vertex interfaces (`TypedVertex<V>`, `RuntimeVertex`, `NoVertex`,
`GraphicsPipelineHandle`, `PipelineConfigBuilder::build_indexed_bytes`) as
Phase 1 of [`vertex_input_and_mesh_binding.md`](vertex_input_and_mesh_binding.md).

PR #46 (`49d56cc` — commits `3efeec6`, `d7f27eb`, `a4f1175`, and `df86dc9`) then
removed fixed-function Vulkan vertex input altogether in favor of BDA vertex
pulling plus untyped hardware index buffers (`IndexBufferHandle`).
`VertexDescription`, `TypedVertex`, `RuntimeVertex`, `NoVertex`, `MeshHandle`,
`GraphicsPipelineHandle`, the original `PipelineConfigBuilder`, and
`crates/renderer/src/renderer/vertex_description.rs` are gone (PR #48 reuses the
name `PipelineConfigBuilder` for the builder called by generated
`pipeline_config`); all graphics pipelines use an empty vertex input state and
return unified `PipelineHandle<K, P>` (`Graphics` or `GraphicsIndirect`), and
all examples plus `roc-platform/src/game.rs` are migrated. That also superseded
the planned Phase 2 independent mesh binding, since shaders now pull vertices
through address bindings and indexed draws bind an `IndexBufferHandle` at draw
time.

## 21. A vertex struct with no attribute fields becomes a zero-stride indexed input — **superseded**

Superseded by vertex pulling (PR #46, `49d56cc`). Commit `3efeec6` deleted
`crates/slang-reflection/src/json/vertex_layout.rs` and changed
`reflect_entry_points` (`crates/slang-reflection/src/reflection/parameters.rs`)
to reject any `Struct` parameter on a vertex entry point unconditionally with an
error naming the entry point, parameter, and type (`vertex_struct_input_message`,
covered by `vertex_struct_inputs_are_rejected` in `crates/cli/src/build_tasks.rs`).

Commits `d7f27eb` and `df86dc9` removed the remaining fixed-function vertex
input machinery (`validate_vertex_input`, `build_indexed_bytes`,
`build_vertex_count`, `RuntimeShader::vertex_stride`, `NoVertex`, and
`PipelineConfigBuilder`). Every graphics pipeline now has empty vertex input
state, and in debug builds `RuntimeShader::new`
(`crates/renderer/src/shaders/runtime.rs`) re-checks
`EntryPoint::struct_parameter_names` when the shader is imported.

## 22. A scalar system-value field in a vertex struct panics reflection

**What is done.** Vertex input structs can no longer trigger this panic: commit
`3efeec6` changed `reflect_entry_points` in
`crates/slang-reflection/src/reflection/parameters.rs` to reject every
`slang::TypeKind::Struct` parameter on a vertex entry point before
`reflect_struct_fields` is called (and `reject_non_varying_entry_point_parameter`
rejects non-varying categories with an error). `vertex_layout.rs` was also
deleted in `3efeec6`, so vertex-stage system values (`SV_VertexID`,
`SV_InstanceID`, `SV_DrawIndex`) are passed as scalar entry point parameters
rather than inside a vertex struct.

**What remains.** `reflect_entry_points` still calls `reflect_struct_fields` for
fragment entry point struct parameters, and the underlying unwrap and `todo!()`
are unchanged in `crates/slang-reflection/src/reflection/parameters.rs`:

- The `slang::TypeKind::Scalar` arm of `reflect_struct_fields` constructs
  `ScalarStructField` with `binding: binding.unwrap()` instead of handling
  `(None, Some(semantic))` the way the `Vector` arm maps to
  `VectorStructField::Semantic`.
- `param_binding` returns `None` for `slang::ParameterCategory::None` and hits
  `todo!("param category not handled: {c:?}")` for unhandled categories.

A fragment input struct containing a scalar system-value field (such as
`uint primId : SV_PrimitiveID` or `uint sampleId : SV_SampleIndex`; `bool`
semantics like `SV_IsFrontFace` would hit `scalar_from_slang`'s `todo!()` first)
or an unhandled `ParameterCategory` therefore still risks panicking during
`mltrs shaders compile` instead of reflecting a semantic scalar field or
returning an error. This analysis comes from reading the code; no test
reproduces the panic.

**Why it's tolerable today.** No example puts a scalar system value inside a
fragment input struct; examples pass system values as scalar entry point
parameters, which reflect as `ScalarEntryPointParameter::Semantic`.

**Fix.** Add a semantic scalar struct field variant, parallel to
`SemanticVectorStructField`, or return an `anyhow` error that names the field
and semantic if unsupported. Replace the `todo!()` in `param_binding` with an
`anyhow` error for the same reason.

**Done means.** A reflection fixture with a fragment input struct that mixes
bound varyings and a scalar system value compiles (or fails with a clear
diagnostic if unsupported), and no reflection path in `reflect_struct_fields`
or `param_binding` panics on a valid shader input.

## 23. Profile zeroed-holes packing vs. step-by-step `AssemblyProgram` splicing for split uniform/push blocks

**The problem.** When a shader parameter block or push constant block is split
into a per-frame `Data` half and a build-time `Bindings` half (for dynamic/Roc
graph nodes via `AssemblyProgram` in
`crates/render-graph/src/runtime/compile.rs`), the straightforward model packs
`Data` contiguously and uses `AssemblyStep` (`FrameBytes` + `ResolveBuf` /
`ResolveTex` / `External`) to copy data slices and resolved 8-byte handles/addresses
into their final GPU offsets each frame. An alternative "zeroed-holes" layout
would have the `Data` packer emit a buffer of the full GPU block size with
data fields already placed at their final `dst_offset`s and zeroed 8-byte holes
where bindings live, so the host only patches the 8-byte resolved handles in
place without `FrameBytes` copy steps. However, zeroed-holes packing couples the
`Data` wire format to binding holes and makes independent unit testing of `Data`
packers harder.

**Why it's tolerable today.** Uniform and push constant blocks are small (tens
to hundreds of bytes) and copy counts per frame are tiny compared to command
recording, so step-by-step `AssemblyProgram` splicing keeps `Data` and
`Bindings` cleanly separated and easy to test without a proven bottleneck.

**Fix.** Profile real workloads once the full-parity Roc render graph is running
many-draw scenes. Only adopt zeroed-holes packing if `AssemblyProgram` `FrameBytes`
scatter copies show up measurably in frame CPU time; otherwise close this entry
with the benchmark numbers recorded.

**Done means.** A benchmark or profile over a multi-draw Roc scene measures
`AssemblyProgram` assembly overhead, and either confirms the current separation
is fast enough (closing the item) or replaces `FrameBytes` scatter steps with
direct-offset packing backed by layout tests.

## 24. Runtime flag for dev-time bounds and resource validation in prebuilt hosts

**The problem.** In Rust, dev-only setup checks in `crates/renderer` are gated
on `cfg!(debug_assertions)` — notably `Renderer::create_index_buffer` passing
`cfg!(debug_assertions)` to `index_buffer::validate_indices` so debug builds
scan that every index in `indices` is `< vertex_count` while release builds skip
the scan, and `RuntimeShader::new` and `RuntimeComputeShader::new` checking the
shader interface only when `cfg!(debug_assertions)` is true. A Roc application,
however, links against a prebuilt `roc-platform` host library
(`platform/targets/x64glibc/libhost.a`, built with `cargo build --release` by
`roc-platform/build.sh`) and cannot recompile the Rust host to toggle
`debug_assertions`. Adjacent to [entry
5](#5-validation-and-fault-injection-cannot-run-in-release-builds), any check
gated solely on `cfg!(debug_assertions)` in the Rust renderer is permanently off
for Roc users unless also duplicated in Roc or controlled at runtime.

**Why it's tolerable today.** The Roc host creates user-supplied index buffers
and executes Roc render graphs (`roc-platform/src/game.rs`), but
`RenderGraph.new` checks index bounds in Roc before the host receives them.
`EnvConfig` already centralizes startup environment parsing
(`crates/renderer/src/env_config.rs`) and establishes the runtime-override
pattern with `VKR_SHADER_HOT_RELOAD` / `RendererConfig::shader_hot_reload`.

**Fix.** Add a runtime dev-validation setting in `EnvConfig` (potentially
unified with entry 5's `VKR_VALIDATION` or a `VKR_DEV_CHECKS` flag, and/or
exposed in `Game.Init`) that defaults to `cfg!(debug_assertions)` in Rust
binaries and can be enabled at runtime when running against the prebuilt Roc
platform host, threading it into `validate_indices` (and similar setup checks
like those in `RuntimeShader::new`). Roc validation already covers index bounds:
`RenderGraph.new` rejects any index at or past its buffer's vertex count
(`check_indices` in `roc-platform/platform/RenderGraphValidate.roc`).

**Done means.** Running a Roc app with dev validation enabled catches an
out-of-bounds vertex index at index-buffer / graph setup time without
recompiling the platform host, and disabling it in release skips the $O(N)$
index scan.

## 25. `roc glue rust_glue` emits `*mut c_void` for single-variant (ZST) tag unions in the host ABI

**The problem.** With `Roc compiler version release-fast-51a69dc7` and its
bundled `rust_glue`, a single-variant payloadless nominal tag union such as
`StencilMode := [Disabled]` is laid out by Roc as a 0-byte, 1-aligned ZST when
embedded in an ABI-reachable struct (such as `RasterState` inside
`ValidatedRenderGraph.HostGraphicsStages`). `roc glue rust_glue` emits const
layout assertions expecting 0 bytes (`size_of::<Mode>() == ...` and
`align_of::<Mode>() == 1`), **while generating `pub stencil: *mut c_void` (8
bytes, align 8)** on the Rust `#[repr(C)]` struct—causing `roc_platform_abi.rs`
to fail compilation with `E0080` (`size mismatch` and `alignment mismatch`).
Types only listed in `exposes` without appearing in `provides` or `hosted`
signatures are unaffected because `rust_glue` omits them from
`roc_platform_abi.rs`.

**Why it's tolerable today.** `RasterState.roc` removes the `stencil` field
entirely until the Roc host supports stencil buffers, so no single-variant tag
union crosses the `roc-platform` host ABI.

**Fix.** Avoid single-variant / 0-byte tag unions in types reachable from
`provides` or `hosted` in `roc-platform/platform/main.roc` (either omit constant
fields from wire structs in `ValidatedRenderGraph.roc`, or only expose multi-case
enums across FFI) until upstream `rust_glue` emits a 0-sized Rust representation
instead of `*mut c_void`.

**Done means.** Either upstream `rust_glue` handles single-variant tag unions
with matching Rust size/alignment assertions, or any re-introduced `StencilMode`
crosses the ABI only once it carries multiple variants (`Disabled`, `Write(U8)`,
`TestEqual(U8)`).

## 26. Remove legacy non-bindless descriptor texture support (`Texture2D` / `RWTexture2D` fields in `ParameterBlock`)

**The problem.** All 17 Rust examples (`docs/bindless.md`) and all Roc shader
codegen (`docs/roc_shader_codegen.md`) already use bindless texture handles
(`Sampler2D.Handle` and `RWTexture2D.Handle` stored as 8-byte uniform/push
fields) exclusively. However, `mltrs-slang-reflection`, Rust CLI codegen
(`crates/cli/src/build_tasks.rs`), and `mltrs-renderer` still carry the older
per-pipeline descriptor-bound texture plumbing: `StructField::Resource`
(`Texture2D` / `RWTexture2D`), `ReflectedBindingType::{Texture,
CombinedTextureSampler, StorageImage, Sampler}`, `Resources` texture/storage
fields, `texture_handles` / `storage_texture_handles` on
`PipelineConfig` / `PipelineConfigBuilder` / `ComputePipelineConfig` /
`ComputePipelineConfigBuilder`, and `LayoutDescription::{Texture, StorageImage}`
in `create_descriptor_sets`—which `Renderer::create_picking_pipeline` already
hardcodes to `&[], &[]` rather than supporting.

**Why it's tolerable today.** No example or render-graph node uses
descriptor-bound textures; only one alignment test fixture
(`crates/cli/fixtures/alignment/handle_params.compute.slang`) still includes a
descriptor `RWTexture2D<float4>` alongside bindless handles, and picking shaders
document that bound descriptor textures are unsupported.

**Fix.** Reject `Texture2D` / `RWTexture2D` / `SamplerState` descriptor fields
in `ParameterBlock`s directly in `mltrs-slang-reflection` with a diagnostic
pointing to `Sampler2D.Handle` and `RWTexture2D.Handle` (mirroring the existing
push-block and `StructuredBuffer` diagnostics); migrate
`handle_params.compute.slang` to `RWTexture2D<float4>.Handle`; and delete
`StructField::Resource`, `Resources` texture/storage fields,
`texture_handles` / `storage_texture_handles` on pipeline configs/builders, and
non-UBO `LayoutDescription` arms in `mltrs-renderer`.

**Done means.** Slang reflection rejects descriptor-bound textures with a
clear `Sampler2D.Handle` / `RWTexture2D.Handle` hint, pipeline configs only
bind their uniform buffer descriptor(s) plus the global bindless heap, and no
dead descriptor-bound texture plumbing remains in `slang-reflection`, `cli`, or
`renderer`.

## 27. Static bindless sampled textures in the Roc resource planner and host

**Near-term priority.**

**The problem.** Bindless `Sampler2D.Handle` is the texture mechanism in both
Rust and Roc. In Roc, `ResourcePlanner.texture` (`GraphTex`) declares only
graph-owned storage textures that passes write or ping-pong. Display, 2D, and
model shaders also need static sampled textures uploaded once at setup: the
Rust `suzanne`, `viking_room`, and `depth_texture` examples load KTX2 assets,
`multi_mesh` uploads procedural RGBA textures, and `watercolor` initializes
`paper_height` (`sprite_batch` and `space_invaders` also sample setup KTX2
textures on the direct draw path). Rust render graphs lower these to
`GraphDesc::imports`, which the plain path binds through
`PlainBindings::imports`. The Roc planner has no way to declare one.

The planner used to have `imported_texture(planner, Str)`, which declared an
import by name only. It carried no KTX2 bytes or pixels, and the host rejected
every graph that used it. It was removed with `SampledTexSource.Imported`,
`ImportedTex`, `PlannedImport`, and `HostGraph.import_decls`.
`RenderGraphDesc` keeps an empty `import_decls` list and `ResourceRef.External`
for parity with Rust's `GraphDesc`.

**Why it's tolerable today.** The Roc examples only sample graph textures or
use vertex colors.

**Fix.** Add planner declarations for KTX2 bytes and for RGBA pixel textures,
with sampler and texture options. Carry them in `HostGraph`, upload them in
`roc-platform` through `mltrs::ktx` and the renderer's `create_texture*`
constructors, and bind each `BindlessHandle<Sampler2D>` into
`PlainBindings::imports`. Give each declaration a `Provenance` like every other
planner table.

**Done means.** A Roc example samples a KTX2 texture and a procedural RGBA
texture declared through `ResourcePlanner`, and runs under `just roc-platform
test`.

## 28. Stencil support in the Roc host

**The problem.** Roc's `RasterState` has no stencil field, and the host
creates every pipeline with `StencilMode::DISABLED`. `RocGame` initializes
Vulkan with `needs_stencil = false` before `roc_config` runs, so the depth
buffer has no stencil component. An enabled Rust `StencilMode` needs the
`StencilSupport` token that only a stencil-capable depth buffer provides.

**Why it's tolerable today.** No Roc example uses stencil. A Roc
`StencilMode := [Disabled]` placeholder would hit entry 25, so the field was
removed rather than narrowed.

**Fix.** Let the app request stencil before the renderer starts, for example a
`needs_stencil : Bool` in `Game.Init`, which the host reads before it creates
the device. Then restore a multi-variant
`StencilMode := [Disabled, Write(U8), TestEqual(U8)]` on `RasterState`, and
reject enabled modes at setup when the app did not request stencil, or make
the request part of the type.

**Done means.** A Roc example draws with `Write` and `TestEqual` stencil modes
and runs under `just roc-platform test`, and `Disabled` needs no stencil
buffer.
