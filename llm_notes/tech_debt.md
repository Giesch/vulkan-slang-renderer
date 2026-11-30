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
>
> **Audit note (`main` `a5c9fa3`):** Current-status annotations below come from
> static code and test inspection at `main` (`a5c9fa3`). No builds, test suites,
> GPU sweeps, or benchmarks were executed; original entry bodies are preserved
> below each annotation as historical record.
>
> **Archive note:** Completed, closed, and superseded entries (§3, §7, §9, §10,
> §11, §20, §21, §22) have been moved to
> [`archived/tech_debt.md`](archived/tech_debt.md). Original entry numbers are
> preserved in both files so cross-references from other notes stay valid.

- **1.** [Vulkan objects leak when an init function fails partway](#1-vulkan-objects-leak-when-an-init-function-fails-partway) — **partially resolved**: pipeline, layout, hot-reload shader module, and bindless-heap creation now use `std::mem::DropGuard`; renderer startup, swapchain resize, buffer/index/texture uploads, and picking setup leaks remain
- **2.** [Dangling pipeline when a hot reload's `create_graphics_pipeline` fails](#2-dangling-pipeline-when-a-hot-reloads-create_graphics_pipeline-fails--done) — **done**: graphics and compute hot reload build replacement pipelines before swapping layouts and retiring old handles
- **4.** [Duplicate struct names across shared slang modules resolve by silent last-write-wins](#4-duplicate-struct-names-across-shared-slang-modules-resolve-by-silent-last-write-wins) — **open, broader scope**: bare-name overwrite covers structs and enums across namespaces and collapsed Rust module owners
- **5.** [Validation and fault injection cannot run in release builds](#5-validation-and-fault-injection-cannot-run-in-release-builds) — **open, expanded scope**: release sweeps must also propagate profile and validation into the nested GPU readback fixture
- **6.** [Fresh-environment builds: friction log from the workspace-migration session](#6-fresh-environment-builds-friction-log-from-the-workspace-migration-session) — **partially resolved**: vendored `shader-slang` superseded local Slang CMake/env setup; Linux/`cargo-insta` onboarding and remeasured disk policy remain (timing tracked in §12)
- **8.** [The `fixtures/shaders` corpus is hand-maintained copies of example shaders](#8-the-fixturesshaders-corpus-is-hand-maintained-copies-of-example-shaders) — **open, scope changed**: consolidated from 14 to 9 files, with 3 already drifted; touches Rust, branching, Roc, and CLI tests
- **12.** [The sweep's fixed timeout fails the two pipeline-heaviest examples on a GPU-less box](#12-the-sweeps-fixed-timeout-fails-the-two-pipeline-heaviest-examples-on-a-gpu-less-box) — **open, remeasure needed**: `watercolor` dropped from 21 to 11 pipelines and sweep always pins lavapipe, but fixed budgets and ambiguous signal diagnostics remain
- **13.** [The engine cannot screenshot itself, so the gate for validation-invisible bugs is external tooling](#13-the-engine-cannot-screenshot-itself-so-the-gate-for-validation-invisible-bugs-is-external-tooling) — **open**: sweep now checks typed compute readback, but F12 and frame-N color PNG capture remain unimplemented
- **14.** [Multiple `ParameterBlock` globals are supported end-to-end but never exercised](#14-multiple-parameterblock-globals-are-supported-end-to-end-but-never-exercised) — **open, scope changed**: reflection now requires one non-empty `ParameterBlock<T>` (`require_one_parameter_block`), leaving multi-set code in codegen and direct pipeline creation unreachable; `validate_pipeline_resources` checks per-kind counts but not cross-block ordering
- **15.** [`Game::draw` takes `&mut self`, so a frame-scoped GPU address can be stashed across frames](#15-gamedraw-takes-mut-self-so-a-frame-scoped-gpu-address-can-be-stashed-across-frames) — **partially resolved**: singleton buffers give static data stable addresses, while per-frame ring addresses remain cacheable and undocumented
- **16.** [Typed device-address minting is split across two layers](#16-typed-device-address-minting-is-split-across-two-layers) — **open, cross-crate scope**: `Addr` types moved to `mltrs-render-graph` with `pub from_raw`, and graph/readback paths also mint addresses
- **17.** [Picking is a second rendering path rather than a pass, so every new capability must be re-implemented or refused](#17-picking-is-a-second-rendering-path-rather-than-a-pass-so-every-new-capability-must-be-re-implemented-or-refused) — **partially resolved**: `NoPush` is type-checked and render-graph exposes `picking()`, but lowering still feeds the bespoke recorder and `gpu_picking` stays legacy
- **18.** [Reference-counted handles instead of copied buffer slot keys](#18-reference-counted-handles-instead-of-copied-buffer-slot-keys) — **open**: `validate_buffers` still runs per execute across split buffer slot kinds; real handle drops do not yet reclaim renderer slots
- **19.** [Borrow upload frame inputs instead of cloning into a Vec](#19-borrow-upload-frame-inputs-instead-of-cloning-into-a-vec) — unnecessary per-frame allocation and copy
- **23.** [Profile zeroed-holes packing vs. step-by-step `AssemblyProgram` splicing for split uniform/push blocks](#23-profile-zeroed-holes-packing-vs-step-by-step-assemblyprogram-splicing-for-split-uniformpush-blocks) — **open, deferred**: `AssemblyProgram` now runs in `PreparedPlainRenderGraph` and the Roc host executes split Roc render graphs, but heavy multi-draw profiling has not yet been measured
- **24.** [Runtime flag for dev-time bounds and resource validation in prebuilt hosts](#24-runtime-flag-for-dev-time-bounds-and-resource-validation-in-prebuilt-hosts) — **open, scope changed**: the Roc host now creates user-supplied index buffers and executes Roc graphs (with Roc-side `RenderGraphValidate.roc::check_indices`), while `create_index_buffer` and `RuntimeShader::new` / `RuntimeComputeShader::new` interface re-checks remain gated on `cfg!(debug_assertions)`
- **25.** [`GPURead::read_gpu` implementations each hand-roll their deserialization](#25-gpureadread_gpu-implementations-each-hand-roll-their-deserialization) — **open**: runtime codecs and generated decoders duplicate length checks, report inconsistent type names in errors, and omit error locations
- **26.** [`transition_image_layout` takes arbitrary layout pairs and panics on unsupported ones](#26-transition_image_layout-takes-arbitrary-layout-pairs-and-panics-on-unsupported-ones) — **open**: replace the two layout parameters with an enum of the four supported transitions so unsupported transitions fail to compile
- **27.** [`roc glue rust_glue` emits `*mut c_void` for single-variant (ZST) tag unions in the host ABI](#27-roc-glue-rust_glue-emits-mut-c_void-for-single-variant-zst-tag-unions-in-the-host-abi) — **open**: a one-variant wire enum breaks the generated ABI
- **28.** [Remove legacy non-bindless descriptor texture support (`Texture2D` / `RWTexture2D` fields in `ParameterBlock`)](#28-remove-legacy-non-bindless-descriptor-texture-support-texture2d--rwtexture2d-fields-in-parameterblock) — **open**: dead descriptor-bound texture plumbing
- **29.** [Static bindless sampled textures in the Roc resource planner and host](#29-static-bindless-sampled-textures-in-the-roc-resource-planner-and-host) — **open, near-term priority**: Roc apps cannot sample setup-uploaded textures
- **30.** [Stencil support in the Roc host](#30-stencil-support-in-the-roc-host) — **open**: Roc pipelines cannot use stencil

## 1. Vulkan objects leak when an init function fails partway

> **Current status: Partially resolved.** Debug-only `RuntimeShader::new` /
> `RuntimeComputeShader::new` interface re-checks, unconditional
> `validate_pipeline_resources` (checking descriptor counts and per-frame
> uniform buffer sizes before any Vulkan object is created), and vertex pulling
> retired the old `vertex_config` and combined `create_mesh` repros, and
> pipeline, layout, hot-reload, and
> bindless-heap creation are now guarded with `std::mem::DropGuard` (MSRV
> 1.100) using disjoint field borrows (`let device = &self.device;`) and shared
> teardown helpers (`destroy_pipeline_layout_objects`,
> `destroy_descriptor_set_layouts`, `destroy_created_pipelines` in
> [`renderer.rs`](../crates/renderer/src/renderer.rs)): `init_pipeline`,
> `create_compute_pipeline`, and `create_picking_pipeline` guard
> `pipeline_layout`, `pipeline`, and `descriptor_pool`;
> `create_graphics_pipeline` and `create_compute_vk_pipeline` guard temporary
> `vk::ShaderModule`s and destroy any non-null pipelines returned from a failed
> batch create (so failed hot reloads no longer leak modules or candidate
> layouts); `VkCreate::vk_create` on `ReflectedPipelineLayout` guards its
> `descriptor_set_layouts` vector, and `ShaderPipelineLayout` /
> `ComputeShaderPipelineLayout` validate `single_push_constant_range` before
> calling `vk_create`; and `DescriptorHeap::new`
> ([`descriptor_heap.rs`](../crates/renderer/src/renderer/descriptor_heap.rs))
> guards `layout` and `pool`. Non-GPU stub-device tests in
> [`failure_cleanup_tests.rs`](../crates/renderer/src/renderer/failure_cleanup_tests.rs)
> verify partial-failure cleanup for those paths. Partial-failure cleanup still
> remains open across `Renderer::init` and its swapchain/sync/resolve/MSAA/depth
> helpers, `Renderer::recreate_swapchain` and `PickingResources::recreate_images`
> (which also destroy old handles up front before rebuilding), texture
> creation/upload helpers (`upload_texture_levels`, `create_texture_from_levels`,
> `create_storage_texture`, `storage_texture_as_sampled`,
> `write_storage_texture`), ringed/index buffer helpers
> (`create_uniform_buffer_sized`, `create_storage_buffers_per_frame`,
> `upload_index_buffer`), `PickingResources::init` and picking helpers
> ([`picking.rs`](../crates/renderer/src/renderer/picking.rs)), and single-time
> command buffers skipped on error. `headless-sweep.sh` checks normal teardown
> rather than forced mid-init failures, so extend `failure_cleanup_tests.rs`
> (plus allocator-backed coverage) as remaining sites are guarded. Historical
> note follows.

**The problem.** The `create_*` / `init_*` family creates Vulkan objects one at
a time with `?` between the steps. Any error after the first successful
creation drops the earlier handles without destroying them. `vk::Pipeline`,
`vk::Buffer` and friends are plain `Copy` handles with no `Drop`, so nothing
reclaims them.

Observed live while testing the missing-vertex-data error path — bailing out of
`init_pipeline` produced three validation errors at teardown:

```
vkDestroyDevice(): VkPipelineLayout 0x290000000029 has not been destroyed.
vkDestroyDevice(): VkPipeline 0x2c000000002c[basic_triangle] has not been destroyed.
vkDestroyDevice(): VkDescriptorSetLayout 0x280000000028 has not been destroyed.
```

Confirmed sites (read, not exhaustively audited — the rest of the `create_*`
family still needs a pass):

- `init_pipeline` (`src/renderer.rs:1263`) — `pipeline_layout` and `pipeline`
  are created up front, then every later `?` and both `anyhow::bail!`s in the
  `vertex_config` match leak them. Widest window in the codebase.
- `create_compute_pipeline` (`src/renderer.rs:1147`) — leaks
  `pipeline_layout` on any later failure, and additionally leaks
  `shader_module` if `create_compute_pipelines` fails, since the explicit
  `destroy_shader_module` sits *after* pipeline creation.
- `create_mesh` (`src/renderer.rs:1002`) — leaks the vertex buffer and its
  allocation if `create_index_buffer` fails.
- `create_texture_image` (`src/renderer.rs:4174`) — leaks the staging buffer if
  `write_to_gpu_buffer`, `create_vk_image` or the layout transition fails.

**Why it's tolerable today.** Every one of these is startup-only and its error
is fatal, so process exit reclaims the memory. Hot reload is *not* affected: it
recreates only the pipeline and retires the old objects through
`self.old_pipelines` (`src/renderer.rs:2648`), never calling `init_pipeline`.
The real cost is diagnostic — a genuine bring-up error arrives buried in
object-tracking noise, which is exactly when you can least afford it.

**Fix.** A scope-guard crate (`scopeguard`, or hand-rolled — it's ~20 lines and
avoids a dependency) so each created object registers its own destructor that
is disarmed once ownership transfers to the returned struct:

```rust
let pipeline_layout = ShaderPipelineLayout::create_from_atlas(&self.device, &*config.shader)?;
let layout_guard = scopeguard::guard(pipeline_layout, |l| l.destroy(&self.device));
// ...fallible steps...
let pipeline_layout = scopeguard::ScopeGuard::into_inner(layout_guard); // disarm
```

Note the borrow-checker friction: the guards close over `&self.device` while
`init_pipeline` takes `&mut self`, so the device handle likely needs cloning
(`ash::Device` is cheap to clone — it's an `Arc`-like handle) or the guarded
sections need to avoid `&mut self`. Worth prototyping on `init_pipeline` alone
before committing to the pattern across the family.

**Done means.** Each init function is leak-free on every error path, verified by
temporarily forcing a failure at each `?` and confirming a clean
`vkDestroyDevice`. A `destroy`-shaped method on `ShaderPipelineLayout` would
help; `destroy_compute_pipeline` (`src/renderer.rs:1247`) already shows the
teardown order.

The confirming half of that is already automated: `scripts/headless-sweep.sh`
exits every example through `timeout`'s SIGTERM, which SDL turns into
`SDL_QUIT`, so `Drop` runs and `vkDestroyDevice` reports any survivors. Verified
non-vacuous by skipping a `destroy_image_view` and watching
`VUID-vkDestroyDevice-device-05137` appear (`build_reproducibility.md` §7.2/§7.4).
Only the forcing-a-failure-at-each-`?` half is still manual.

## 2. Dangling pipeline when a hot reload's `create_graphics_pipeline` fails — **done**

Fixed. Both graphics (`try_shader_recompile`) and compute
(`try_compute_shader_recompile`) hot reload previously swapped in the candidate
layout and queued the active `vk::Pipeline` on `old_pipelines` before pipeline
creation succeeded. A failed rebuild propagated out as a `DrawError` and left
the live pipeline slot paired with a replaced layout and a handle already
queued for deferred destruction, risking double destruction at teardown or
use-after-free if rendering continued.

Both reload paths now build the candidate layout and replacement `vk::Pipeline`
first, and only swap them in and queue the previous pipeline and layouts for
deferred destruction once creation succeeds. If shader compilation, shader
module creation, or pipeline creation fails, the reload logs the error and
returns `Ok(())` so the existing pipeline stays untouched and rendering
continues. When failure happens after `create_from_atlas` succeeds, the unused
candidate pipeline layout and descriptor set layouts are destroyed immediately,
and both `create_graphics_pipeline` and the shared `create_compute_vk_pipeline`
destroy their temporary shader modules on the error path. Partial failures
inside `VkCreate::vk_create` itself (creating some descriptor set layouts or
the pipeline layout before a later step fails) are also guarded with
`std::mem::DropGuard` and covered by
[`failure_cleanup_tests.rs`](../crates/renderer/src/renderer/failure_cleanup_tests.rs),
so failed reloads no longer leak layouts either.

Verified by temporarily forcing the rebuild to fail in `try_shader_recompile`
and touching `basic_triangle`'s shader under lavapipe with `VKR_SWEEP=1`: the
reload logged its error, frames kept presenting, and teardown exited 0 with no
validation messages.

Hot reload is now a runtime setting (`RendererConfig::shader_hot_reload`,
`VKR_SHADER_HOT_RELOAD`) rather than debug-only, making safe failure recovery
important outside debug builds as well.

## 4. Duplicate struct names across shared slang modules resolve by silent last-write-wins

> **Current status (`main` `a5c9fa3`): Still open, broader scope.** Bare-name
> overwrites cover **both structs and enums** across nested namespaces
> ([`slang-reflection/src/lib.rs:347-380`](../crates/slang-reflection/src/lib.rs#L347-L380)),
> and distinct Slang load names such as `util/a` and `util/b` collapse to one
> Rust owner (`util`) before tagging
> ([`build_tasks.rs:1807-1863`](../crates/cli/src/build_tasks.rs#L1807-L1863),
> [`1949-1969`](../crates/cli/src/build_tasks.rs#L1949-L1969)), so the
> `prev_module != module_name` check below is insufficient. Retain both Slang
> load names, propagate collision errors through the recursive visitor and CLI
> rather than panicking, and test both distinct and identical Rust owners in
> isolated negative tests. Monolith paths and inventory below are historical.

**The problem.** The codegen resolves Slang struct names through a single flat
namespace with no qualification by module. `reflect_shared_module_types`
(`src/shaders.rs:207-253`) walks every shared (non-shader) `.slang` module and
records each struct it declares:

```rust
let mut type_to_module: HashMap<String, String> = HashMap::new();
for &module_name in module_names {
    // ...
    type_to_module.insert(name.to_string(), module_name.to_string());   // :247
}
```

The key is the bare struct name. If two shared modules declare the same struct
name, the second `insert` silently overwrites the first — no warning, no error.
That map is not cosmetic: `tag_source_modules` (`src/shaders/build_tasks.rs:1347`)
uses it to set each definition's `source_module`, which decides **which
`src/generated/shader_atlas/<module>.rs` owns the generated type** and which
`use` line every consuming shader emits. So a name collision silently relocates a
generated type, and the shader that "lost" gets a `use` pointing at the other
module's definition of a same-named but potentially differently-laid-out struct.

**Why it's tolerable today.** No collision exists. The 11 shared modules in
`shaders/source/` declare 10 struct names, all distinct: `ClosestShape` and
`RayHitDistance` (`ray_march`), `Cube` / `FragInput` / `RayMarchHit`
(`gpu_picking_common`), `FullscreenPosition` (`fullscreen_triangle`),
`MVPMatrices` (`mvp`), `Particle` (`particle`), `Projection` (`projection`),
`RayMarchCamera` (`ray_march_camera`). The remaining modules (`addr`,
`dragon_curve`, `super_sample`, `watercolor_common`) declare no structs.

Note what changed and what didn't when the codegen was made
order-independent (`link_rendering/follow_up.md` §5b): `reflect_slang_module_types`
now sorts its module list, so the collision *winner* is at least reproducible
across machines. But reproducible is not correct — the rule is now "whichever
module name sorts last," which nobody would choose on purpose and which will read
as a bug the first time someone hits it. Sorting removed the
machine-to-machine variation that would have made this *undebuggable*; it did
not remove the hazard.

**The in-repo precedent for the fix.** One level down, the analogous case is
already handled the right way. `collect_shared_modules`
(`src/shaders/build_tasks.rs:1368-1397`) panics when the same shared type turns up
with an incompatible layout in two shaders, and its comment says exactly why:

```rust
// a shared type must have the same layout in every shader
// that uses it; first-definition-wins would silently drop
// one of two diverging layouts
```

§4 is that same principle applied one level up, at module-level name collisions.
It also matches the policy the vec4-array mini-phase settled on
(`link_rendering/follow_up.md` §1): support the honest subset, hard actionable
error otherwise.

**Fix.** Cheap — `HashMap::insert` already returns the displaced value, so detect
the collision instead of discarding it:

```rust
if let Some(prev_module) = type_to_module.insert(name.to_string(), module_name.to_string())
    && prev_module != module_name
{
    anyhow::bail!(
        "struct '{name}' is declared in two shared slang modules \
         ('{prev_module}' and '{module_name}'); generated types are keyed by \
         bare struct name, so rename one",
    );
}
```

The function already returns `anyhow::Result`, so this needs no signature change.

**Done means.** Two shared modules declaring the same struct name fail
`just shaders` with a message naming the type and both modules. Coverage wrinkle:
this case **cannot** live in `shaders/test/` as an atlas fixture, because a
fixture that fails would break `alignment_tests` for every other case in the
directory. It needs a unit test that writes two colliding modules into a temp dir
and calls `reflect_shared_module_types` directly.

## 5. Validation and fault injection cannot run in release builds

> **Current status: Still open, scope changed.** Renderer validation
> layers/messenger (`ENABLE_VALIDATION`) and `viewport_width` fault injection in
> [`renderer.rs`](../crates/renderer/src/renderer.rs) remain gated on
> `cfg!(debug_assertions)`, and `headless-sweep.sh` still builds dev binaries
> (alongside the `just release` recipe and the prebuilt release `roc-platform`
> host). The old debug/release `create_from_atlas` split is gone: shader hot
> reload is now a runtime setting (`RendererConfig::shader_hot_reload` /
> `VKR_SHADER_HOT_RELOAD`), so `VKR_SHADER_HOT_RELOAD=0` can exercise
> precompiled SPIR-V in debug builds and `EnvConfig::shader_hot_reload` /
> `resolve_shader_hot_reload`
> ([`env_config.rs`](../crates/renderer/src/env_config.rs)) establishes the
> `optional_flag` pattern a runtime `VKR_VALIDATION` switch can follow. Other
> `cfg!(debug_assertions)` divergences still remain in release
> (`Game::shader_hot_reload` default, `enable_egui`, shader-`println` device
> features, and the dev-time checks in §24: `RuntimeShader::new` /
> `RuntimeComputeShader::new` interface re-checks and
> `index_buffer::validate_indices`). In addition, full sweeps now run
> `gpu_readback`
> ([`scripts/headless-sweep.sh:211-223`](../scripts/headless-sweep.sh#L211-L223)),
> which spawns a nested dev `cargo run` whose fixture explicitly rejects release
> builds
> ([`fixtures/gpu_readback/src/main.rs:10`](../crates/renderer/fixtures/gpu_readback/src/main.rs#L10));
> `--release` sweeps must propagate profile and runtime validation into that
> nested fixture too. Historical entry follows.

**The problem.** Validation is gated by a single compile-time switch,
`ENABLE_VALIDATION: bool = cfg!(debug_assertions)` (`src/renderer.rs:61`), and
fault injection piggybacks on it via the `cfg!(debug_assertions) &&` conjunct
in `Renderer::viewport_width` (`src/renderer.rs:1441`). The consequence is that
a release build validates nothing and cannot be swept: `game/traits.rs:98`
self-reports `exit_code::VALIDATION_DISABLED` under `VKR_SWEEP`, and
`scripts/headless-sweep.sh` is structurally debug-only anyway (since the
workspace split it builds the per-example packages and runs
`target/debug/<example>`, still with no release path). Release builds get zero
validation coverage — a release-only regression (e.g. from the release half of
the debug/release `create_from_atlas` pair, `src/renderer.rs:5026`) would ship
silently.

**Why it's tolerable today.** Nothing ships from this repo; release builds are
used mostly for `just lint`'s second clippy pass and `just paper-texture`
(which never constructs a `Renderer`). The debug sweep covers the shared code
paths, and the debug/release divergences are few.

**Fix.** Three pieces:

1. **EnvConfig setting.** Add a `validation` field to `EnvConfig` (e.g.
   `VKR_VALIDATION`, the design sketched in `offscreen_testing.md` §11):
   default on in debug, off in release, overridable either way. Replace the
   five `ENABLE_VALIDATION` consumers (`get_required_layers`,
   `check_required_layers` transitively, the `push_next` at
   `src/renderer.rs:291`, `maybe_create_debug_messager_extension` at
   `renderer/debug.rs:80`, and `Drop` at `src/renderer.rs:2739`) with the
   runtime value. **Trap:** the const is what keeps messenger creation and
   `Drop` in agreement; a runtime value must be read once and stored (on
   `Renderer`, which already holds `env: EnvConfig`) or `Drop` will destroy a
   null messenger / leak a real one (flagged in `offscreen_testing.md:684`).
   The message-counting path (`renderer/debug.rs` statics,
   `game/traits.rs:145`) is already unconditional and needs no change.
2. **Fault injection in release.** Drop the `cfg!(debug_assertions) &&`
   conjunct at `src/renderer.rs:1441` — the branch is `cfg!` (an expression),
   so the code already compiles in release and the env var is already parsed
   there; only the conjunct blocks it.
3. **Sweep release flag.** Teach `scripts/headless-sweep.sh` (and
   `just sweep`) a `--release` flag: build with `--release`, run
   `target/release/<example>`, and update the `VALIDATION_DISABLED` check at
   `game/traits.rs:98` to key off the runtime setting rather than the const.

Watch for: `VK_LAYER_KHRONOS_validation` becomes a *runtime* requirement of any
release run that opts in (`check_required_layers` bails if the layer package is
missing — see `build_reproducibility.md:348`); the shader-`println` device
features (`src/renderer.rs:3211`, `:3228`) are gated on the same
`cfg!(debug_assertions)` but are logically independent — committed SPIR-V using
`println` on a release device without those features can itself trip
validation, so decide whether they follow the new setting or stay debug-only;
and `docs/testing.md`'s exit-code table plus the `env_config.rs` doc comments
("Debug builds only, like validation itself") both assert the old model and
must be updated.

**Done means.** `just sweep --release` runs every example under lavapipe with
validation active and passes; `just sweep-self-test --release` proves the
injected fault is still detected in a release binary; a plain release run with
the setting unset behaves exactly as today (no layer loaded, no messenger, no
new runtime dependency).

---

## 6. Fresh-environment builds: friction log from the workspace-migration session

> **Current status (`main` `a5c9fa3`): Partially resolved; historical migration
> log.** Pinned `shader-slang`
> ([`crates/slang-reflection/Cargo.toml:13`](../crates/slang-reflection/Cargo.toml#L13))
> extracts vendored prebuilt Slang archives, superseding the local CMake/OptiX
> build (`§3`) and `$PWD`-relative `SLANG_*` env setup (`§5`). Still open:
> Linux system packages (e.g. `libasound2-dev` via `sdf_2d` audio) and
> `cargo-insta` installation remain undocumented in
> [`README.md:13-30`](../README.md#L13-L30), and workspace dev debuginfo/disk
> policy ([`Cargo.toml:56-58`](../Cargo.toml#L56-L58)) needs fresh measurement
> rather than the historical 30 GB / 7 GB figures below. Track slow-sweep
> timeouts exclusively in
> [§12](#12-the-sweeps-fixed-timeout-fails-the-two-pipeline-heaviest-examples-on-a-gpu-less-box).
> Original session log follows.

**Context.** The 2026-08 workspace migration ran in a fresh container (no
direnv, no display, restricted network via proxy, a fixed disk allowance, 4
cores, lavapipe only). Everything below was hit in one session. Items marked
*known* re-confirm an existing entry in
[`build_reproducibility.md`](build_reproducibility.md); the disk and
sweep-timing items are new.

**Hit again, exactly as documented (annotations added there):**

- ***known*, §3 — slang-rhi's OptiX fetch.** `cmake --preset default
  -DSLANG_LIB_TYPE=STATIC` failed configuring: slang-rhi unconditionally
  fetches the OptiX headers from GitHub, which a restricted proxy 403s.
  Fixed with the flags the Windows recipe already passes:
  `-DSLANG_ENABLE_SLANG_RHI=OFF -DSLANG_ENABLE_TESTS=OFF`. **The unix
  `build-slang` recipe now passes them too** (applied during this session, as
  §3 prescribed). Also re-confirmed: the static build produces no
  `libslang.a` — `libslang-compiler.a` + `libcompiler-core.a` + `libcore.a`
  are the artifacts to wait for.
- ***known*, §4 — undocumented system deps.** `libasound2-dev` (alsa-sys ←
  rodio) was the first build failure; the sweep set
  (`mesa-vulkan-drivers vulkan-validationlayers libvulkan-dev`) was needed
  exactly as listed. One wrinkle worth a word in §4: on a stale image the
  pinned package index 404s, so it's `apt-get update` *then* install.
- ***known*, §5 — env vars without direnv.** Every non-interactive shell needs
  the `SLANG_*` exports by hand. A sharper footgun surfaced: `.env` computes
  the paths from `$PWD`, so sourcing it (or exporting inline) from a
  subdirectory silently bakes a wrong absolute path, and the eventual
  `shader-slang-sys` build-script panic points at a nonsense nested path far
  from the actual mistake. A `load-env.sh` that resolves relative to its own
  file location (not `$PWD`) would remove the trap; `.cargo/config.toml
  [env] relative = true` (§5's option 2) would too.
- ***known*, §6 — `cargo-insta` not installed by anything.** Needed
  `cargo install cargo-insta` before the snapshot-rename step could run.

**New — disk footprint of the debug workspace build.** A full
`cargo test --workspace` at the default dev profile overflowed a ~30 GB
allowance mid-link (`ld terminated with signal 7`, `No space left on
device`): `target/` alone reached ~21 GB, ~12 GB of which was
`target/debug/examples` — each example binary statically links slang + SDL
and carries full debuginfo, several hundred MB apiece, and the workspace
split doubles the count of linked test/bin artifacts. The slang build tree
adds ~7 GB (~1.3 GB of it deletable `*.o` files). Session workaround:
`CARGO_PROFILE_DEV_DEBUG=0`, which shrank the example binaries by an order
of magnitude with no effect on `debug_assertions` (validation, hot reload
and the sweep all still work). Candidate real fixes, undecided: workspace
`[profile.dev] debug = "line-tables-only"` (keeps usable backtraces), or
`split-debuginfo`, or accepting the cost and documenting the disk
requirement. Whoever picks one should re-run `just sweep` and a
backtrace-bearing failure to check the trade.

**New — watercolor vs. the sweep window on slow machines.** Under lavapipe
on 4 cores, watercolor's first frame (10 compute pipeline creations) can
exceed the default `SWEEP_TIMEOUT`, producing `FAIL(no frames): watercolor`
— a false failure that reads exactly like the real no-frames regression the
exit code exists to catch. `SWEEP_TIMEOUT=60` passed reliably. Options:
per-example timeout overrides in the sweep script, a longer default (costs
~every example's window), or a note in `docs/testing.md` telling a slow-box
operator to retry the failing example with a bigger window before treating
it as red. The last is cheapest and probably enough.

> **Promoted to [§12](#12-the-sweeps-fixed-timeout-fails-the-two-pipeline-heaviest-examples-on-a-gpu-less-box) (2026-08).** Re-measured in a later container
> session, and the paragraph above understates it in two ways: `multi_mesh`
> is affected too, and below ~15s the failure is not `no frames` at all but
> `FAIL(no clean teardown) … exit 137`, which accuses §1. The numbers there
> supersede the ones here.

**Done means.** §3/§4/§5/§6 of `build_reproducibility.md` get their fixes
(the §3 recipe half landed with the workspace migration); the disk footprint
has a chosen policy recorded in the workspace `Cargo.toml` or the README;
and a slow-machine sweep either passes or fails with a message that says
"widen the window", not "no frames".

---

## 8. The `fixtures/shaders` corpus is hand-maintained copies of example shaders

> **Current status (`main` `a5c9fa3`): Still open, scope changed.** Engine
> consolidation shrank the corpus from 14 files to 9 (1 `mltrs.slang` + 8
> example shaders, reducing the "6-file partial win" below to 1 file;
> [`build_tasks.rs:2255-2282`](../crates/cli/src/build_tasks.rs#L2255-L2282)),
> and 3 files have already drifted from their sources (`mltrs.slang` comments,
> [`particle_render.shader.slang:20-25`](../crates/cli/fixtures/shaders/particle_render.shader.slang#L20-L25)
> quad winding, and `sdf_2d.shader.slang` helpers). Choosing purpose-built
> fixtures or checked regeneration must also account for unoptimized branching
> snapshots, Roc codegen tests
> ([`roc_codegen.rs:1326-1337`](../crates/cli/src/roc_codegen.rs#L1326-L1337)),
> and CLI compile tests. Historical entry follows.

**Context.** Surfaced while moving the engine slang modules under a `mltrs`
namespace (2026-08). The refactor is done and is not the debt — this entry
records the cost it exposed.

**The problem.** The `generated_files` test
(`crates/cli/src/build_tasks.rs:1784`) points `shaders_source_dir` at
`manifest_path(["fixtures", "shaders"])` with `import_root: "crate"`, i.e. one
synthetic consumer crate. Every `.slang` file in that corpus is a byte-identical
copy of a file that lives somewhere else in the repo — nothing there is unique
to the fixtures:

| fixture files | copy of | real source of truth |
|---|---|---|
| `mltrs.slang` + `mltrs/*.slang` (6) | `crates/cli/vendor/`, and every example's seeded copy | `crates/cli/vendor/` |
| `basic_triangle.shader.slang`, `sdf_2d.shader.slang`, `gpu_picking.shader.slang`, `gpu_picking_common.slang`, `particle.slang`, `particle_render.shader.slang`, `particles.compute.slang`, `ray_march_camera.slang` (8) | one example each (`ray_march_camera.slang` also exists identically in 3 examples) | the example crate |

The copies are maintained by hand, and nothing checks that a copy still matches
its origin. The namespace refactor had to rewrite every engine import twice —
once across the fixtures, once across the 16 examples — and the two passes were
kept in sync only by remembering to do both. Drift doesn't fail: it silently
weakens what the snapshots cover, since the corpus would keep exercising the
codegen paths, just not the ones any real consumer uses.

Note the corpus *was* deliberately curated, not accidentally accumulated —
`mltrs_workspace.md:462-470` specifies "a curated set exercising every codegen
path" and lists them by the path each covers (vertex-buffer graphics,
vertex-less fullscreen, compute + shared module, cross-module import). That
intent is still right. What's missing is anything that keeps the files honest to
it.

**Why it's tolerable today.** The copies are currently identical (verified
file-by-file, 2026-08), the corpus is 14 files, and the failure mode is degraded
coverage rather than wrong output. Neither `crates/cli/fixtures/alignment/` (21
purpose-built std140/std430/pointer files) nor `fixtures/check_crate/` has this
problem — alignment fixtures are self-contained and named for the codegen branch
they cover, which is arguably the shape this corpus should have too.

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

**Cheap partial win, independent of that choice.** The 6 engine files already
have both a source of truth and a seeding mechanism:
`mltrs shaders init --dir crates/cli/fixtures/shaders --force` is the same
command `just vendor-shaders` (`justfile:62-67`) already runs for every example.
Adding the fixtures dir to that loop retires 6 of the 14 hand-maintained copies
today, whichever way the other 8 go.

**Done means.** No file under `crates/cli/fixtures/shaders/` is a
hand-maintained copy of another file in the repo: each is either purpose-built
for a named codegen path, or regenerated by a recipe that fails when it drifts.
`just test` still passes with the corpus covering every branch it does now —
graphics with vertex buffers, vertex-less fullscreen, compute, shared module,
cross-module import, BDA pointers, enums.

## 12. The sweep's fixed timeout fails the two pipeline-heaviest examples on a GPU-less box

> **Current status (`main` `a5c9fa3`, updated for runtime hot reload): Still
> open; remeasure after `watercolor`'s graph migration.** `headless-sweep.sh`
> keeps fixed 10s/5s budgets, labels any `143 | 137` exit
> `FAIL(no clean teardown)`
> ([`scripts/headless-sweep.sh:300-317`](../scripts/headless-sweep.sh#L300-L317)),
> and pins `VK_ICD_FILENAMES` to lavapipe on every host
> ([`scripts/headless-sweep.sh:40-54`](../scripts/headless-sweep.sh#L40-L54),
> ruling out proposal 2's separate GPU budget). Shader hot reload is now a
> runtime setting (`RendererConfig::shader_hot_reload`, defaulting to
> `cfg!(debug_assertions)`), and because `headless-sweep.sh` does not set
> `VKR_SHADER_HOT_RELOAD=0`, debug sweeps still slang-compile shaders at startup
> through `create_from_atlas` unless overridden. `watercolor` now builds 11
> pipelines rather than 21 parity variants
> ([`examples/watercolor/src/main.rs:388-490`](../examples/watercolor/src/main.rs#L388-L490)),
> while `multi_mesh` still builds 17; honest signal diagnostics need explicit
> startup/running/teardown phase tracking (`app.rs` counts draw returns before
> `drain_gpu`). Historical timings follow.

**Context.** Measured in a fresh container (4 cores, no GPU, lavapipe
`llvmpipe (LLVM 20.1.2, 256 bits)` as the only working ICD) while investigating
a reported watercolor failure. Sharpens the `SWEEP_TIMEOUT` paragraph in §6,
which saw one of the two failure modes on one of the two affected examples.
Nothing is wrong with either example — this is a measurement-harness entry.

**The problem.** `scripts/headless-sweep.sh` gives every example the same
`SWEEP_TIMEOUT` (default 10s) to reach its first frame. That budget is tuned for
a real GPU. Under lavapipe every pipeline is JIT-compiled by LLVM at creation,
and debug builds additionally slang-compile every shader at startup through the
hot-reload path (`create_from_atlas`). A full sweep at the default gives
**13 ok / 1 skip / 2 fail**, both failures spurious:

| example | pipelines | verdict at 10s | at 16s | at 18s |
|---|---|---|---|---|
| `watercolor` | 21 (11 shaders × ping/pong parity) | `no clean teardown`, exit 137 | `no frames` | ok |
| `multi_mesh` | 17 (1 shader, `P_CUBE`…`P_GRAY_UNORM`) | `no frames` | ok | ok |
| every other example | 1–2 | ok | ok | ok |

The driver is **pipeline count, not shader count** — `multi_mesh` has a single
`.shader.slang` and is the second-slowest to first frame. Slang compilation is
the smaller half: compiling watercolor's 11 shaders via `mltrs shaders compile`
takes ~4.8s of its ~17-18s startup (`basic_triangle`, 1 shader: ~1.0s), so the
remaining ~12s is pipeline creation.

**Why the 10s spelling is the bad one.** Where SIGTERM lands decides which
failure you get, and the early one points at the wrong entry:

- **before SDL's event loop exists** (watercolor at 10s) — SDL never converts
  SIGTERM to `SDL_QUIT`, so `-k 5` SIGKILLs it 5s later. Exit 137 hits the
  `143 | 137` arm (`headless-sweep.sh:282`), whose message —
  `FAIL(no clean teardown): watercolor died on a signal` — was written to catch
  a process that skipped `drain_gpu` and `Drop for Renderer`, i.e. **§1**. The
  log is empty at `RUST_LOG=warn`, so there is nothing in it to contradict the
  reading. A process that never finished *starting* is indicted for a teardown
  bug it does not have.
- **after the loop is up, before the first frame** (both at 15-16s) — clean
  exit, zero frames, `VKR_SWEEP` exit 3, `FAIL(no frames)`. This is §6's
  spelling: still false, but at least it names the thing that went wrong.

Both are false reds, and the sweep's whole value is that a red means something.

**Why it's tolerable today.** On a developer box with a real GPU the margin is
wide and the sweep is green. The knob already exists and needs no code change —
`SWEEP_TIMEOUT=25 ./scripts/headless-sweep.sh` passes clean. The cost is
paid by whoever runs the sweep somewhere new: two failures, one of which sends
them reading `Drop for Renderer`.

**Adjacent, same cause, smaller margin.** The self-test's own budget is
`SWEEP_SELF_TEST_TIMEOUT` (5s) against `basic_triangle`. It SIGKILLed once on a
cold page cache immediately after a build — `FAIL: self-test: exit 137, but not
from the injected viewport fault`, empty log — then passed at 5s, 10s and 15s
once warm. That message aborts the entire sweep by design (a broken detector is
worse than no sweep), so the flakiest budget in the script is also the one that
takes everything else down with it.

**Fix — pick one; they are not exclusive.**

1. **Per-example overrides.** An associative array of exceptions in the script
   (`watercolor=30 multi_mesh=25`), defaulting to today's 10s. Cheapest, keeps
   the fast examples fast, but hard-codes a list that drifts as examples grow —
   the next pipeline-heavy example is red until someone edits the script.
2. **Scale the budget when the ICD is software.** The script already resolves
   `$lvp_icd` and pins `VK_ICD_FILENAMES` to it (`:44-53`), so it knows it is on
   lavapipe before it runs anything: multiply the default there. Self-adjusting,
   one line, and it targets the actual variable — a GPU box keeps the tight
   window that makes a hang obvious.
3. **Make the diagnosis honest regardless of the budget.** Independent of 1/2
   and the most valuable of the three: have the `137` arm distinguish
   "died before presenting a frame" from "died during teardown" before blaming
   the latter. The renderer already counts presented frames for `VKR_SWEEP`'s
   exit 3; a marker line at first present would let the script say
   *"never reached the first frame in Ns — widen `SWEEP_TIMEOUT`"* instead of
   accusing §1. Note the sequencing constraint: raising the default (1 or 2)
   *hides* the 137 spelling without fixing it, so if only one lands, land this.

**Done means.** `just sweep` passes on a GPU-less 4-core box with no env vars
set. An example that genuinely hangs, and one that genuinely leaks at teardown,
still fail — with different messages, neither of which says `no clean teardown`
for a startup that ran out of time. `just sweep-self-test` does not depend on
page-cache warmth.

## 13. The engine cannot screenshot itself, so the gate for validation-invisible bugs is external tooling

> **Current status (`main` `a5c9fa3`): Still open.** `headless-sweep.sh` now runs
> `gpu_readback`
> ([`scripts/headless-sweep.sh:215-227`](../scripts/headless-sweep.sh#L215-L227))
> to check typed compute buffer values, narrowing non-visual BDA gaps, but no F12
> or `VKR_CAPTURE_FRAME` color PNG capture exists (`BLIT`-only resolve barriers
> remain at
> [`renderer.rs:2269-2288`](../crates/renderer/src/renderer.rs#L2269-L2288)).
> Beyond the sketch below, interactive F12 must manage buffer completion and
> swapchain recreation without exit-time `drain_gpu()`, and `render_extent`
> scales with display size
> ([`renderer.rs:241-246`](../crates/renderer/src/renderer.rs#L241-L246)) so
> pre-upscale capture alone does not equalize window dimensions. Historical entry
> follows.

**Context.** Written after Phase 6 of
[`bindless_textures.md`](bindless_textures.md) (2026-08), which is the fourth
piece of work in this repo whose *actual* verification was a screenshot. Not a
bug — the renderer is correct; this entry is about the verification path being
outside the repo.

**The problem.** There is a whole class of change here that validation, the
sweep, the snapshots and the compile-time layout asserts all pass cleanly on,
and that is only falsifiable by looking at pixels:

- **BDA layouts** — `vulkan_1_3_migration.md:147` says it outright: "visual
  confirmation via window screenshots (**the real gate** — BDA layout bugs are
  invisible to validation)".
- **Bindless heap slots** — a wrong slot samples the wrong texture with no
  validation output at all (bindless_textures.md Phase 6).
- **Per-draw material indices** — bindless_textures.md Phase 9 states "a green
  sweep is weak evidence here" and specifies a four-point visual A/B as the
  real check.
- **Asset conversion correctness** — `link_rendering/` phases 6-9 are built
  almost entirely on screenshot comparison against a noclip.website oracle.

For every one of those, the engine's contribution is nothing. `just sweep`
answers "did it emit validation errors and present a frame", which is a
different question. The capture has to come from whatever the developer's
desktop happens to provide, which makes the gate a property of the machine
rather than of the project — and it silently degrades to "not checked" on any
box where the tooling doesn't work.

**Measured, this session.** The recipe recorded as reusable in
`link_rendering/phase_07.md:497-500` —
`cosmic-screenshot --interactive=false --modal=false --notify=false -s DIR` —
**failed**, twice, with `Error taking screenshot: Portal request didn't
succeed: Other`. The XDG desktop portal needs an interactive session and this
one wasn't. Of `grim`, `scrot`, `maim`, `gnome-screenshot` and `spectacle`,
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
where `link_rendering/phase_07.md:508-518` records the whole visual gate being
deferred to "a machine with a GPU", weeks after the code landed.

**Why it's tolerable today.** It has always eventually worked, because the
person doing the work has been on a desktop. The cost is that every session
re-derives the capture method (this one burned four tool probes before finding
a working path), the recorded recipe rots, and the evidence that a phase was
visually verified lives in prose rather than in an artifact anyone can re-run.

**The important scoping point: the blocked thing is not the needed thing.**
[`offscreen_testing.md`](offscreen_testing.md) §9 already designs the capture
machinery in detail — `src/renderer/capture.rs`, where the
`cmd_copy_image_to_buffer` goes (right after the `resolve_to_blit_src` barrier,
pre-upscale and pre-egui), the `BufferMemory::Readback` allocation, the
BGRA→RGBA swizzle, and the three prerequisite fixes (`format_block_info` must
learn BGRA; two barrier stage masks must widen `BLIT` → `ALL_TRANSFER` or the
copy is itself a sync-validation error; `recreate_swapchain` must drop the
capture). But that is filed under "**Phase 2 — golden images**", and Phase 2 is
deferred on §12's genuinely hard, deliberately-open question: *which driver do
you bless goldens on?*

**Capture does not depend on that question.** Golden *comparison* needs
determinism, a virtual clock (§10), reproducible SPIR-V (§11) and a blessed
driver. Writing the current frame to a PNG on request needs none of them — a
human looks at it. Bundling the two is what has kept a ~150-line feature behind
a research problem for a year. Splitting them off is the entire content of this
entry.

**The in-repo precedent is already load-bearing.** `picking.rs` does exactly
this copy every frame — `cmd_copy_image_to_buffer` from the picking image into
per-flight-slot readback buffers (`crates/renderer/src/renderer.rs:1868`).
A screenshot is that same call with a full-extent region instead of a 1×1 one,
and single-buffered instead of per-flight-slot. The synchronization is *easier*
than picking's, not harder: picking tolerates two frames of staleness by design,
while a capture can simply be read after the `drain_gpu()` that `run_loop`
already performs.

**Fix — the smallest useful version.**

1. `src/renderer/capture.rs` per `offscreen_testing.md` §9, including its three
   prerequisite fixes. Land the two barrier-mask widenings first and confirm a
   clean `just sweep`, as §9 advises — the sweep makes that check free.
2. Trigger it two ways: a **key binding** (F12, alongside the existing debug
   keys) for interactive use, and a **`VKR_CAPTURE_FRAME=N`** env setting on
   `EnvConfig` (`crates/renderer/src/env_config.rs` — the only place allowed to
   read env vars) that captures frame N and exits, for scripted and headless
   use. The latter is what makes a capture work under
   `SDL_VIDEODRIVER=offscreen`, i.e. in a container with no compositor at all,
   which no external tool can do.
3. PNG via the `image` crate — already a workspace dependency with the `png`
   feature (`Cargo.toml:28`), though currently only `convert-link` pulls it in,
   so `mltrs-renderer` gains a dependency.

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

## 14. Multiple `ParameterBlock` globals are supported end-to-end but never exercised

> **Current status: Still open, scope changed.** Reflection now enforces
> exactly one non-empty `ParameterBlock<T>` global per entry-point shader via
> `require_one_parameter_block`
> ([`parameters.rs`](../crates/slang-reflection/src/reflection/parameters.rs)),
> and `crates/render-graph` models a single uniform slot per pipeline, leaving
> the multi-set machinery in codegen (`crates/cli`) and direct pipeline
> creation (`crates/renderer`) unreachable until `require_one_parameter_block`
> is relaxed. `validate_pipeline_resources`
> ([`renderer.rs`](../crates/renderer/src/renderer.rs)) now rejects mismatched
> per-kind descriptor counts and undersized uniform buffers before Vulkan
> allocation, while `create_descriptor_sets` still spans sets with three
> per-kind indices (uniform buffers, textures, storage images) where same-kind
> ordering swaps across blocks would still bind without error — so any future
> two-block alignment fixture
> ([`build_tasks.rs:3072-3159`](../crates/cli/src/build_tasks.rs#L3072-L3159))
> must both relax `require_one_parameter_block` and verify binding identity or
> distinguishable resources rather than counts alone. Historical entry follows.

**The problem.** Reflection accepts any number of `ParameterBlock<T>` globals
per shader, and the whole pipeline behind that is deliberately multi-set aware —
yet **no shader in the workspace declares more than one**. Counted across every
`examples/*/shaders/source/` and every `crates/cli/fixtures/` shader: the
maximum is 1. So the N-block path has never run in a test, a snapshot, or a
sweep, and nothing in CI would notice if it broke.

It is not vestigial. Probed directly (throwaway test, two sibling blocks each
holding a `float4` and a `Sampler2D`):

```
GLOBALS: 2
SETS: [ {binding 0 constantBuffer, binding 1 combinedTextureSampler},
        {binding 0 constantBuffer, binding 1 combinedTextureSampler} ]
TEXTURES: ["atex", "btex"]
BUFFERS:  ["pa_buffer", "pb_buffer"]
```

Two descriptor sets, and `Resources` gains one field per texture plus one buffer
per block, in set order. The renderer consumes it correctly too:
`create_descriptor_sets` (`crates/renderer/src/renderer.rs:4310`) walks sets in
layout order carrying a running index *per resource kind*, so set 0 takes
`pa_buffer`/`atex` and set 1 takes `pb_buffer`/`btex`.

**The design is intentional**, on four pieces of in-repo evidence:
`create_descriptor_sets` carries a comment diagramming
`frame_0_set_0_binding_0 … frame_0_set_1_binding_1`;
`DescriptorSetLayoutBuilder::reserve_slot` cites slang's nested-parameter-block
ordering rules and reserves a slot to keep indices correct; `build()` handles a
`None` slot for "a ParameterBlock that ended up only containing other
ParameterBlocks"; and the generated `pipeline_config` carries "NOTE each of
these must be in descriptor set layout order in the reflection json" — a
contract that is vacuous with one set.

**Why it's tolerable today.** One block per shader is what every example wants,
and the single-block path is covered by 25+ fixtures.

**Why it is nonetheless a hazard.** The ordering contract between codegen's flat
per-kind vectors and the renderer's running per-kind indices is currently held
together by that comment alone. A single-block shader cannot distinguish a
correct implementation from several wrong ones, so any refactor of
`collect_parameter_block`, `resources_struct` or `create_descriptor_sets` is
unverifiable in that dimension. There is also a live subtlety no test pins:
within a block, codegen pushes textures *before* the block's uniform buffer,
while the layout puts the buffer at binding 0 and the textures after. That
reordering is harmless only because the two kinds live in separate vectors with
independent indices — order matters within a kind, not across. Nothing states
that, and nothing would catch someone merging the vectors.

**On removing support instead — the slang docs argue against it.** There is no
explicit multi-block example in the slang documentation; every sample shows one
(`docs/language-guide.md:81`, `docs/user-guide/09-reflection.md:359,657`). But
the stated *rationale* only pays off with more than one.
`docs/user-guide/a2-01-spirv-target-specific.md:196-200`: "a `ParameterBlock<T>`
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
   `fixtures/check_crate` — this pins the codegen half, including the flat-vector
   ordering, for the price of one `.slang` file.
2. Write the ordering contract down where it can be checked: a debug assert in
   `create_descriptor_sets` that each per-kind index lands exactly at the end of
   its vector once every set is walked. A miscount currently writes the wrong
   resource into a descriptor with no validation error at all.
3. Only if an example ever wants it: a real multi-block example, which is what
   would actually exercise the renderer half under `just sweep`.

**Done means.** A two-block fixture is committed and snapshotted, and
`create_descriptor_sets` fails loudly rather than silently mis-binding when the
flat vectors and the set layouts disagree. The `Resources` ordering comment in
`shader_atlas_entry.rs.askama` can then point at the fixture instead of asking
the reader to take it on faith.

## 15. `Game::draw` takes `&mut self`, so a frame-scoped GPU address can be stashed across frames

> **Current status (`main` `a5c9fa3`): Partially resolved.** Option 3 shipped via
> `create_singleton_buffer`
> ([`renderer.rs:1147-1168`](../crates/renderer/src/renderer.rs#L1147-L1168),
> used e.g. by `toon_link` skinning), giving static data stable allocation-scoped
> addresses. Per-frame ring accessors
> ([`renderer.rs:5804-5852`](../crates/renderer/src/renderer.rs#L5804-L5852);
> `write_storage` is now `write_cpu_updated`) remain undocumented and cacheable
> across `Game::draw(&mut self, ...)`. Because `mltrs-render-graph` shares one
> `Copy` address family with `pub from_raw` / `to_raw` across singleton and frame
> origins
> ([`render-graph/src/addr.rs:8-36`](../crates/render-graph/src/addr.rs#L8-L36)),
> docs and any compile-time branding must distinguish both origins. Historical
> entry follows.

**Context.** Raised while landing Phase 7c of
[`bindless_textures.md`](bindless_textures.md) (2026-08-09), as a question about
whether a `&self` receiver could have replaced the `flight_slot` assert that
phase added. It cannot — see "What this is *not*" below — but the underlying
hazard it points at is real and unowned, so it is recorded here.

**The problem.** `Game::draw` takes `&mut self`
(`crates/mltrs/src/game/traits.rs:32`):

```rust
fn draw(&mut self, renderer: FrameRenderer) -> Result<(), DrawError>;
```

Every device address the engine hands a game is valid for **one frame only**.
`create_immutable_buffer` (`renderer.rs:1035`) allocates one buffer per flight
slot, so `Gpu::current_immutable_addr` and its `FrameRenderer`
twin return a different `u64` depending on `flight_slot`, which cycles with
`MAX_FRAMES_IN_FLIGHT = 2`. A game that caches one in a field and reuses it next
frame reads the *other* slot's buffer — stale data, not a crash. Nothing in the
type system says so: `ImmutableAddr<T>` is an 8-byte `Copy` newtype whose
`to_raw()` is public, and `&mut self` lets a game write it straight into its own
state.

The failure mode is the worst kind: the address is a live, mapped, correctly
aligned allocation of the right type, so there is no validation message, no
fault, and no crash — just data one frame out of date, alternating every frame.

**Why it's tolerable today.** No example does it. The only address-bearing
example is `sprite_batch`, which mints inside the `submit_draws` closure and
writes the result straight into the param struct it is building. And a stale
address is *self-consistent* in the common case — a buffer the CPU rewrites with
similar data every frame looks fine when read one slot late, which is precisely
why this would be found by staring at a diff rather than by a tool.

**What this is *not*.** It is not the invariant the Phase 7c assert
(`renderer.rs:2481`) protects. That one is entirely renderer-internal: it checks
that `flight_slot` is unchanged between `FrameRenderer` reading it at queue time
and `Gpu` being built from it later in the same `Renderer::draw_frame`. The game
is not a participant, so no receiver on `Game::draw` can detect or prevent it.
The two entries share a subject (per-frame addresses) and nothing else.

**Fix — and `&self` alone is not it.** Three options, weakest first:

1. **`fn draw(&self, …)`.** Blocks the obvious `self.cached = addr`. It does not
   block `Cell`/`RefCell`, a `static`, or `addr.to_raw()` into a plain `u64`
   field. It also **breaks the entire write API**: `write_uniform`,
   `write_storage` and `write_immutable` all take `&mut` *handles*
   (`renderer.rs:5399`, `:5420`, and the `get_mapped_mem_for_frame_*` family in
   `renderer/storage_buffer.rs`), and those
   handles live on the game struct — `sprite_batch` does
   `gpu.write_uniform(&mut self.params_buffer, params)` inside its closure. Every
   example would have to move its handles behind interior mutability, which is
   the same escape hatch the change was meant to close. Not recommended on its
   own.
2. **A lifetime brand: `ImmutableAddr<'f, T>`,** tied to the `Gpu<'f>` /
   `FrameRenderer<'f>` borrow, so the address cannot outlive the frame. This is
   the mechanism that actually makes stashing a compile error. The cost is that
   the generated param structs hold `ImmutableAddr<T>` fields and are `#[repr(C)]`
   PODs memcpy'd into mapped memory, so the lifetime propagates through
   `gather_struct_defs` (`crates/cli/src/build_tasks.rs`) into every generated
   struct and every example that names one. Worth pricing before committing.
   Note it must *not* forbid the legitimate case — writing the address into a
   param struct that outlives the closure is the whole point (the same
   realization that moved `bindless_handle` off `Gpu` in Phase 5 of
   `bindless_textures.md`: "a handle written into a param struct outlives the
   draw closure regardless").
3. **Remove the hazard for the buffers that don't need the ring.**
   [`bindless_textures/phase_07d.md`](bindless_textures/phase_07d.md) proposes a
   non-ringed handle for upload-once static data: one allocation, one stable
   address for the process's life. An address minted from that type is safe to
   stash by construction, which shrinks this entry to the genuinely per-frame
   buffers rather than solving it. Cheapest real progress, and already planned.

**Widened by Phase 7c, worth knowing.** Before 7c, addresses could only be minted
inside the `submit_draws` closure. `FrameRenderer::current_immutable_addr` and
`::current_immutable_addr_at` now mint at queue time too, where `&mut self` is
plainly in scope and the natural place to put the result is a local — or a field.
The surface is wider than when this was last implicitly safe.

**Done means.** Either a game cannot hold a frame-scoped address past the frame
(option 2), or every address a game *can* hold is one whose validity does not
expire (option 3 covering the static case, with the per-frame remainder
documented at the accessors). Failing both, at minimum: `addr.rs` and the four
`current_*_addr*` accessors say in their doc comments that the value is valid for
exactly one frame and must not be cached, which today none of them do.

## 16. Typed device-address minting is split across two layers

> **Current status (`main` `a5c9fa3`): Still open, cross-crate scope.** `Addr`,
> `ReadAddr`, and `ImmutableAddr` moved to `mltrs-render-graph` with **public**
> `from_raw`
> ([`render-graph/src/addr.rs:61-84`](../crates/render-graph/src/addr.rs#L61-L84)),
> and raw addresses are now minted by `Gpu` (`GpuOnly` renamed `GpuUpdated`),
> `StorageBufferStorage`, `dispatch_readback`
> ([`renderer.rs:2777-2793`](../crates/renderer/src/renderer.rs#L2777-L2793)),
> and render-graph execution
> ([`render-graph/src/runtime.rs:680-699`](../crates/render-graph/src/runtime.rs#L680-L699)).
> Because Rust's `pub(in ...)` cannot cross crates, the `storage_buffer`-only
> visibility fix below no longer applies; decide the public construction boundary
> across `mltrs-render-graph` and `mltrs-renderer`. Historical entry follows.

**Context.** Phase 7c of [`bindless_textures.md`](bindless_textures.md)
(2026-08-09) needed `ImmutableAddr` minting from *two* surfaces — `Gpu` inside
the submit closure and `FrameRenderer` at queue time — and de-duplicating them
pushed the `ImmutableAddr::from_raw` wrap down into `StorageBufferStorage`
(`immutable_addr_for_frame` / `immutable_element_addr_for_frame`,
`renderer/storage_buffer.rs:186`). That was the right move for those two, and it
left the codebase with the wrap applied in two different layers depending on
which pointer type you ask for.

**The problem.** `u64` → typed wrapper now happens in two places:

| accessor | mints in | via |
|---|---|---|
| `Gpu::addr` (`renderer.rs:5435`) | `Gpu` | `Addr::from_raw` |
| `Gpu::current_addr` (`:5446`) | `Gpu` | `Addr::from_raw` |
| `Gpu::previous_addr` (`:5457`) | `Gpu` | `ReadAddr::from_raw` |
| `Gpu::current_immutable_addr{,_at}` | `StorageBufferStorage` | already moved |
| `FrameRenderer::current_immutable_addr{,_at}` | `StorageBufferStorage` | already moved |

Three raw-mint sites remain, all in `Gpu`, and they are the only callers of
`get_device_address_for_frame` (`storage_buffer.rs:104`) and
`get_device_address_for_frame_gpu_only` (`:243`) outside the module.

The cost is not the split itself — it is what the split prevents.
`Addr::from_raw`, `ReadAddr::from_raw` and `ImmutableAddr::from_raw` are all
`pub(super)` in `renderer::addr`, i.e. callable from *anywhere* in `renderer` and
its descendants. `addr.rs:136-138` states the actual rule in a comment:

```rust
// pub(crate): minting is restricted to Renderer/Gpu accessors that take
// an ImmutableBufferHandle, which upholds the never-GPU-written invariant
// Access.Immutable requires.
```

"Restricted to accessors that take a handle" is exactly the kind of claim a
visibility modifier can enforce, and today it is enforced by nobody. A future
accessor that fabricates an address from arithmetic — the thing Phase 7c's
blocker 2 exists to prevent — compiles fine.

**Why it's tolerable today.** Three call sites, all correct, all in one `impl`
block, and the immutable family (the one with the strongest invariant, and the
one Phase 9's push-constant work will lean on) is already consolidated. Nothing
is wrong; the wrap is just applied inconsistently.

**Fix.** Move the remaining three, then tighten the visibility — the second half
is the point, and doing only the first half buys tidiness and nothing else.

1. Add `addr_for_frame`, `gpu_only_addr_for_frame` and
   `gpu_only_read_addr_for_frame` to `StorageBufferStorage`, alongside the two
   immutable ones. The `Gpu` accessors become single-line forwarders, as
   `current_immutable_addr` already is.
2. `previous_addr` is the only one with logic to place: the
   `(flight_slot + MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT` step
   (`renderer.rs:5458`). Leave it in `Gpu` and pass the resolved frame — the
   storage layer has no business knowing about ping-pong semantics, which
   `GpuOnlyBufferHandle`'s own doc comment frames as a property of the *handle
   kind*, not of the slab.
3. Then narrow all three `from_raw`s from `pub(super)` to
   `pub(in crate::renderer::storage_buffer)`, and rewrite the `addr.rs` comment
   above from a promise into a description of what the compiler now checks. Also
   consider making the raw `get_device_address_for_frame*` getters private to the
   module once nothing outside calls them.

**Two things this does not cover**, named so they don't read as oversights:

- `From<Addr<T>> for ReadAddr<T>` and `From<ImmutableAddr<T>> for ReadAddr<T>`
  (`addr.rs:84`, `:152`) build the struct literally rather than through
  `from_raw`. They convert an address that was already minted legitimately, so
  they do not weaken the invariant — but they do mean `addr.rs` keeps a
  construction path of its own, and "one layer" is precise only about *raw u64*
  entry.
- `TextureHandle::bindless_handle` mints a `BindlessHandle` from a heap slot
  (`renderer/bindless.rs`, `renderer/texture.rs`). Same shape of idea, but the
  raw is a `u32` slot rather than a device address and the owner is the texture
  slab, not the buffer slab. If a general "one place mints typed handles" rule is
  wanted it should follow this entry, not be folded into it.

**Done means.** `Addr`, `ReadAddr` and `ImmutableAddr` can only be constructed
from a raw `u64` inside `renderer/storage_buffer.rs`, enforced by their
`from_raw` visibility rather than asserted in a comment; every `Gpu` and
`FrameRenderer` address accessor is a forwarder with no `from_raw` of its own;
and `just sweep` still passes, since this is behaviour-preserving throughout.

## 17. Picking is a second rendering path rather than a pass, so every new capability must be re-implemented or refused

> **Current status (`main` `a5c9fa3`): Partially resolved, core duplication still
> open.** Push refusal is now type-checked (`NoPush`) and `mltrs-render-graph`
> exposes `picking()` alongside ordinary draws
> ([`render-graph/src/runtime.rs:1207-1215`](../crates/render-graph/src/runtime.rs#L1207-L1215)),
> lifting universal queue exclusion for graph callers. However, graph lowering
> still feeds a singleton `PickingDrawConfig` side channel
> ([`graph_backend.rs:197-210`](../crates/renderer/src/renderer/graph_backend.rs#L197-L210))
> into the bespoke `PickingPipelineHandle`, duplicated descriptor lookup, and
> hardcoded-triangle recorder, while `examples/gpu_picking` still calls legacy
> `draw_vertex_count_with_picking`
> ([`renderer.rs:6310-6338`](../crates/renderer/src/renderer.rs#L6310-L6338));
> unifying picking as a real graphics pass remains open. Historical entry follows.

**Context.** Phase 8 of [`bindless_textures.md`](bindless_textures.md)
(2026-08-11) added per-draw push constants, and could not give them to picking.
The result is an `anyhow::ensure!` in `create_picking_pipeline`
(`renderer.rs:1283`) rejecting any picking shader that declares a push block.
That check is correct and cheap — but it is the *third* time a feature has had to
carve picking out, and the carve-outs are the symptom rather than the problem.

**The problem.** Picking is not a pass in the rendering system; it is a parallel
copy of one. Grep `picking` in `renderer.rs` and the pattern is unmistakable —
almost every core concept has a picking-shaped twin:

| the main path | picking's twin |
|---|---|
| `PipelineHandle<T>` (`pipeline.rs:88`) | `PickingPipelineHandle` (`:104`) |
| `PipelineStorage::add` (`:117`) | `add_picking` (`:128`), `get_picking` (`:142`) |
| `create_pipeline` (`renderer.rs:1209`) | `create_picking_pipeline` (`:1262`) |
| `descriptor_sets_for_frame` (`:2419`) | `picking_descriptor_sets_for_frame` (`:2517`) |
| the `pending_draws` queue | `PickingDrawConfig` (`:6037`), threaded as an `Option` through `draw_frame` and `record_command_buffer` |
| `DrawCallConfig` | a hardcoded `cmd_draw(3, 1, 0, 0)` (`:1880`) |
| `submit_draws` | `draw_vertex_count_with_picking` (`:5972`) |

The two descriptor-set accessors are **byte-identical** apart from how they
resolve the pipeline — a duplication `original_compute_shaders_plan.md:431`
already flagged when compute threatened to add a third copy. And both handle
kinds index the *same* `PipelineStorage`; the split is purely at the API surface,
not in the storage.

The compounding cost is what the parallel path forces on each new feature:

- **Multi-draw:** picking and the draw queue are mutually exclusive, enforced by
  `debug_assert!(self.pending_draws.is_empty())` (`:5983`). Deferred in
  [`link_rendering.md`](link_rendering.md) §4.5.
- **Push constants:** refused outright, the `ensure!` above. Reopening it is
  Phase 13 of `bindless_textures.md`, and the reason it is not trivial is that
  the main and picking pipelines are different shaders, so the entry point would
  need *two* independent payloads.
- **Next feature:** whatever it is, it inherits the same decision.

None of these is expensive alone. The pattern is what costs — each one is
individually cheap enough to defer, so the asymmetry never gets paid down, and
the bill lands on whoever adds the feature after next.

**Why it's tolerable today.** Everything about picking *works*, and one example
uses it (`gpu_picking`). The bespoke path is small, self-contained, and its
limitations are all guarded rather than silent: the mutual exclusion is a
`debug_assert!`, the push refusal is an `Err` at pipeline creation. Nothing is
wrong; it is just built beside the system instead of inside it.

**Fix — deliberately deferred to a declarative/graph API.** Do not restructure
picking on its own. Every twin above exists because the current API has exactly
one shape for "render the frame", and picking does not fit it; a piecemeal fix
would invent a second abstraction to sit beside the first, which is the thing
that already went wrong. The right moment is whenever the render-graph work in
[`render-graph/`](render-graph/) lands, where picking is naturally just another
node: its own color target and format, one draw, a readback edge.
`original_compute_shaders_plan.md:170` already assumes this — it calls picking's
migration into a unified `PipelineKind::Graphics` "a trivial migration", which is
true of the *pipeline* and not of the six other twins above.

**One thing that happens sooner, and is not this entry's win.** Phase 8b of
`bindless_textures.md` threads the push block type through `PipelineHandle`,
which turns the `ensure!` at `:1283` into a compile error at the call site and
deletes the runtime check. That is a real improvement, but it removes a
*diagnostic*, not the asymmetry — picking still has no push-constant channel.
Do not read 8b landing as this entry being addressed.

**Done means.** Picking is expressed with the same vocabulary as any other pass:
no `PickingPipelineHandle` distinct from `PipelineHandle`, no second
`create_*_pipeline`, no duplicated descriptor-set accessor, no `Option<PickingDrawConfig>`
threaded through the record path, and no mutual exclusion with the draw queue.
The `debug_assert!` at `:5983` and the `ensure!` at `:1283` both delete
themselves rather than being relocated. `gpu_picking` still picks, and
`just sweep` still passes.

## 18. Reference-counted handles instead of copied buffer slot keys

> **Current status (`main` `a5c9fa3`): Still open.** `validate_buffers` still
> checks split buffer slot keys (`CpuUpdatedSlot`, `GpuUpdatedSlot`,
> `ImmutableSlot`, singleton, index) on every `execute`
> ([`render-graph/src/runtime.rs:1755-1796`](../crates/render-graph/src/runtime.rs#L1755-L1796)),
> though dropping a Rust handle in `mltrs-renderer` does not currently free its
> registry slot until teardown
> ([`graph_backend.rs:61-83`](../crates/renderer/src/renderer/graph_backend.rs#L61-L83);
> only fake-backend tests flip liveness today). Deleting `validate_buffers`
> requires defining backend-backed refcounted ownership and reclamation across
> all buffer kinds while preserving staged-write checks and index counts
> ([`render-graph/src/backend.rs:64-79`](../crates/render-graph/src/backend.rs#L64-L79)).
> Original note follows.

Address the TODO on `PreparedRenderGraph::validate_buffers` in
`crates/render-graph/src/runtime.rs`. The graph captures `Copy` slot keys
(`UniformSlot`, `StorageSlot`, …) instead of references to owned handles, so
`execute` re-checks every captured buffer slot against `FrameLookup` liveness
every frame and errors on any dropped buffer. The TODO names the alternative:
reference-counted handles that keep resources alive while a graph referencing
them is alive.

**Done means.** Dropping a handle cannot invalidate a live graph;
`validate_buffers` and the `FrameLookup` liveness methods delete.

## 19. Borrow upload frame inputs instead of cloning into a Vec

> **Current status (`main` `a5c9fa3`): Still open as described**
> ([`render-graph/src/runtime.rs:737-743`](../crates/render-graph/src/runtime.rs#L737-L743),
> [`1237-1259`](../crates/render-graph/src/runtime.rs#L1237-L1259);
> [`examples/ray_marching/src/main.rs:173-206`](../examples/ray_marching/src/main.rs#L173-L206)).
> Scope detail for acceptance: migrating `GraphNode::Frame` to a borrowing GAT
> must also propagate through `Vec`/array graph compositions
> ([`runtime.rs:1274-1401`](../crates/render-graph/src/runtime.rs#L1274-L1401))
> and dynamic nodes
> ([`runtime/dynamic.rs:142`](../crates/render-graph/src/runtime/dynamic.rs#L142))
> alongside tuples, `repeat`, and `Option`.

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

## 23. Profile zeroed-holes packing vs. step-by-step `AssemblyProgram` splicing for split uniform/push blocks

> **Current status: Still open, deferred.** `AssemblyProgram` splicing now
> runs in plain-data frame execution via `mltrs_render_graph::plain`
> (`PlainRenderGraph` / `PreparedPlainRenderGraph` in
> [`runtime/plain.rs`](../crates/render-graph/src/runtime/plain.rs)), Roc
> shader codegen ([`roc_codegen.rs`](../crates/cli/src/roc_codegen.rs),
> [`block_schema.roc.askama`](../crates/cli/templates/block_schema.roc.askama),
> [`ShaderReflection.roc`](../roc-platform/platform/ShaderReflection.roc))
> emits split `*Data`, `*Bindings`, and `BlockSchema(data, bindings)`
> definitions, and `roc-platform`
> ([`roc-platform/src/game.rs`](../roc-platform/src/game.rs)) now executes
> Roc-declared render graphs (including `basic-triangle`, `two_draws.roc`, and
> `creative-coding-sep-23`) through `PlainRenderGraph`. Profiling
> `AssemblyProgram` scatter costs vs. zeroed-holes packing remains deferred
> until a heavier multi-draw Roc scene is benchmarked. Historical entry
> follows.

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

> **Current status: Still open, scope changed.** `validate_indices` already
> implements the bounds scan
> ([`index_buffer.rs:92-122`](../crates/renderer/src/renderer/index_buffer.rs#L92-L122)),
> and `validate_pipeline_resources` runs unconditionally before Vulkan
> allocation, but `create_index_buffer` still hardcodes
> `cfg!(debug_assertions)` and `RuntimeShader::new` /
> `RuntimeComputeShader::new`
> ([`runtime.rs`](../crates/renderer/src/shaders/runtime.rs)) also gate their
> vertex entry-point and push-slot re-checks on `cfg!(debug_assertions)`.
> `EnvConfig` lacks a runtime dev-validation switch for the prebuilt release
> `roc-platform` host — though `EnvConfig`
> ([`env_config.rs`](../crates/renderer/src/env_config.rs)) now establishes the
> `cfg!(debug_assertions)`-defaulted runtime override pattern with
> `VKR_SHADER_HOT_RELOAD` / `RendererConfig::shader_hot_reload`. `roc-platform`
> ([`roc-platform/src/game.rs`](../roc-platform/src/game.rs)) now executes Roc
> render graphs and creates user-supplied index buffers (with `Game.Init` /
> `Game.new` replacing `InitConfig`), while Roc-side `RenderGraph.new` already
> checks index bounds via `check_indices` in
> [`RenderGraphValidate.roc`](../roc-platform/platform/RenderGraphValidate.roc)
> before the host receives them. Historical entry follows.

**The problem.** In Rust, dev-only checks—such as validating at index buffer
creation time that every index in `indices` is `< vertex_count` for vertex
pulling, or `debug_assert!` index-range checks—can be gated on
`cfg!(debug_assertions)` so debug builds catch out-of-bounds BDA vertex reads
while release builds pay zero scan cost. A Roc application, however, links
against a prebuilt `roc-platform` host library (`libhost.a`, built in release
mode) and cannot recompile the Rust host to toggle `debug_assertions`. Adjacent
to [entry 5](#5-validation-and-fault-injection-cannot-run-in-release-builds),
any check gated solely on `cfg!(debug_assertions)` in the Rust renderer is
permanently off for Roc users unless also duplicated in Roc or controlled at
runtime.

**Why it's tolerable today.** Roc setup-time validation can check static index
lists in Roc (`RenderGraphValidate.roc`), and `EnvConfig` already centralizes
startup environment parsing (`crates/renderer/src/env_config.rs`).

**Fix.** Add a runtime dev-validation setting in `EnvConfig` (potentially
unified with entry 5's `VKR_VALIDATION` or a `VKR_DEV_CHECKS` flag, and/or
exposed in `Game.Init` / host config) that defaults to `cfg!(debug_assertions)`
in Rust binaries and can be enabled at runtime when running against the
prebuilt Roc platform host. Alternatively or additionally, perform index-in-bounds
checks in Roc validation when vertex and index counts are known in Roc.

**Done means.** Running a Roc app with dev validation enabled catches an
out-of-bounds vertex index at index-buffer / graph setup time without
recompiling the platform host, and disabling it in release skips the $O(N)$
index scan.

## 25. `GPURead::read_gpu` implementations each hand-roll their deserialization

**The problem.** Every `GPURead` implementation slices bytes, checks lengths,
and builds errors on its own. The scalar, array, vector, and matrix codecs in
[`gpu_read.rs`](../crates/renderer/src/renderer/gpu_read.rs) and the generated
struct and enum decoders from
[`gpu_read.rs.askama`](../crates/cli/templates/gpu_read.rs.askama) share a
trait, not common decoding logic:

- **Length checks.** Scalars, arrays, and vectors call private `check_len`,
  generated structs inline a copy of it, and matrices and enums rely on their
  inner array or tag read. Scalars and arrays also handle a second, unreachable
  length mismatch when converting to a fixed-size array.
- **Type names in errors.** `check_len` uses `std::any::type_name`, whereas
  generated decoders embed a short string literal. Wrong-length errors report
  `Mat4` as `[f32; 16]` and enums as their tag type.
- **No location.** A bad enum tag inside a nested struct or array names the enum
  type, not the field, element index, or byte offset.
- **Field reads are strings.** `read_fields` in
  [`build_tasks.rs`](../crates/cli/src/build_tasks.rs) formats a literal byte
  range per field and special-cases `glam::Vec3`. `Vec3` has no `GPURead`
  implementation because its size (12) differs from its std430 array stride
  (16), and `GPU_SIZE` stands for both.

**Why it's tolerable today.** Decoding is checked and never reinterprets raw
bytes as Rust values. Tests cover the runtime codecs, generated output, and
compiled decoders. The only runtime caller is `Renderer::dispatch_readback`, a
blocking diagnostic path, so neither the duplication nor the vague errors affect
a frame loop. This came up while migrating errors to `eros` in PR #45 and was
left out of scope there.

**Fix.** Move all implementations onto one decoding path. One option is a small
byte-slice reader (for example, `GpuReader`) that owns the length check, reads
typed fields at reflected offsets, and tracks the current field or element for
errors; generated decoders would then only list fields and offsets. At the same
time, decide whether to split value size from array stride so `Vec3` no longer
needs a special case. Keep explicit reflected offsets, zeroed Rust padding, enum
tag validation, and the exclusion of address and handle types.

**Investigate first: `facet`.** Before building a GPU-specific reader, check
whether `facet` can provide a more general solution: one decoder driven by a
type's reflected `Shape` instead of a generated `read_gpu` per type. The
workspace already depends on `facet` 0.42 with the `reflect` feature, and
[`facet_egui.rs`](../crates/renderer/src/renderer/facet_egui.rs) walks shapes
to build editor UI. Generated enums derive `Facet`; generated structs do not.
`facet-reflect` can build a value field by field via `Partial`, and shapes
expose field offsets and enum discriminants. Questions to answer:

- How to handle `glam` types. Neither `facet` 0.42 nor `glam` implements
  `Facet` for those types, and the orphan rule stops this workspace from adding
  `Facet` impls. Check `facet`'s field proxies or a table of leaf decoders.
- Whether Rust field offsets can stand in for the reflected shader offsets, or
  whether the shader layout must be attached to the shape separately.
- How to keep address and handle types unreadable at compile time.

**Done means.** Runtime codecs and generated decoders share one length-check and
error-construction path, with no copy in the template. Type names in errors are
consistent across scalars, vectors, matrices, enums, and structs. A bad tag in a
nested struct or array reports where it was found, covered by a test. Existing
readback tests pass, and `just sweep readback` passes on a Vulkan device.

## 26. `transition_image_layout` takes arbitrary layout pairs and panics on unsupported ones

**The problem.** `transition_image_layout` in
[`renderer.rs`](../crates/renderer/src/renderer.rs) takes `old_layout` and
`new_layout` as separate `vk::ImageLayout` parameters, but its `match` supports
only four pairs. Any other pair compiles and hits `unreachable!` at runtime. The
panic message names both layouts, but the reported location is inside
`transition_image_layout`, so finding the caller needs `RUST_BACKTRACE=1`.
Before PR #45, an unsupported pair returned an error instead.

**Why it's tolerable today.** All four callers are in `renderer.rs` and pass
hardcoded, supported layouts, so only a programming mistake can reach the panic.

**Fix.** Replace the two layout parameters with a private enum that has one
variant per supported transition:

```rust
#[derive(Clone, Copy)]
enum LayoutTransition {
    UndefinedToTransferDst,
    TransferDstToShaderRead,
    UndefinedToGeneral,
    UndefinedToDepthStencil,
}
```

An exhaustive `match` on `LayoutTransition` supplies the old and new layouts,
stage masks, and access masks. Keep the depth/stencil aspect mask handling,
which depends on the image format.

**Done means.** The catch-all arm and its `unreachable!` are gone. A new
`LayoutTransition` variant does not compile until its barrier settings are
filled in. The barriers recorded for the four existing transitions are
unchanged, and `just sweep` passes.

## 27. `roc glue rust_glue` emits `*mut c_void` for single-variant (ZST) tag unions in the host ABI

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

## 28. Remove legacy non-bindless descriptor texture support (`Texture2D` / `RWTexture2D` fields in `ParameterBlock`)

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

## 29. Static bindless sampled textures in the Roc resource planner and host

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

## 30. Stencil support in the Roc host

**The problem.** Roc's `RasterState` has no stencil field, and the host
creates every pipeline with `StencilMode::DISABLED`. `RocGame` initializes
Vulkan with `needs_stencil = false` before `roc_config` runs, so the depth
buffer has no stencil component. An enabled Rust `StencilMode` needs the
`StencilSupport` token that only a stencil-capable depth buffer provides.

**Why it's tolerable today.** No Roc example uses stencil. A Roc
`StencilMode := [Disabled]` placeholder would hit
[entry 27](#27-roc-glue-rust_glue-emits-mut-c_void-for-single-variant-zst-tag-unions-in-the-host-abi),
so the field was removed rather than narrowed.

**Fix.** Let the app request stencil before the renderer starts, for example a
`needs_stencil : Bool` in `Game.Init`, which the host reads before it creates
the device. Then restore a multi-variant
`StencilMode := [Disabled, Write(U8), TestEqual(U8)]` on `RasterState`, and
reject enabled modes at setup when the app did not request stencil, or make
the request part of the type.

**Done means.** A Roc example draws with `Write` and `TestEqual` stencil modes
and runs under `just roc-platform test`, and `Disabled` needs no stencil
buffer.
