# Archived tech debt

Completed, closed, and superseded entries moved out of
[`../tech_debt.md`](../tech_debt.md). Original entry numbers are preserved so
historical references from other notes remain easy to locate; active and
partially resolved entries stay in [`../tech_debt.md`](../tech_debt.md).

> **Path note (2026-08, workspace split):** entries written before the cargo
> workspace migration cite monolith paths. Mapping: `src/renderer*` and
> `src/shaders.rs` → `crates/renderer/src/…`; `src/shaders/build_tasks.rs` →
> `crates/cli/src/build_tasks.rs`; `src/game/traits.rs` and `src/app.rs` →
> `crates/mltrs/src/…`; `shaders/source/` → per-example
> `examples/<name>/shaders/source/`. Line numbers have drifted; grep for the
> named item.
>
> **Audit note (`main` `a5c9fa3`):** Current-status and correction annotations
> below come from static code and test inspection at `main` (`a5c9fa3`). No
> builds, test suites, GPU sweeps, or benchmarks were executed; original entry
> bodies are preserved below each annotation as historical record.

- **3.** [Remove the legacy `disable_depth_test` flag](#3-remove-the-legacy-disable_depth_test-flag--done) — **done**
- **7.** [The Y-down clip space flip is applied in three different places, none documented](#7-the-y-down-clip-space-flip-is-applied-in-three-different-places-none-documented) — **superseded**: negative-height viewports replaced all three flip mechanisms; documented in `docs/coordinates.md`
- **9.** [`pipeline_config` consumes the atlas entry, so a shader can build only one pipeline](#9-pipeline_config-consumes-the-atlas-entry-so-a-shader-can-build-only-one-pipeline--done) — **done**
- **10.** [The codegen emits unformatted Rust and relies on the caller running `cargo fmt`](#10-the-codegen-emits-unformatted-rust-and-relies-on-the-caller-running-cargo-fmt) — **closed for reported churn**: rustfmt-aware templates/helpers plus a raw-output `rustfmt --check` regression test (no CLI subprocess needed)
- **11.** [Vendored slang modules conflate engine API with example-shared conveniences](#11-vendored-slang-modules-conflate-engine-api-with-example-shared-conveniences) — **superseded**: proposed split not pursued; engine ships one namespaced `mltrs.slang` and keeps example modules intentionally local
- **20.** [Remove the placeholder VertexDescription implementation on VertexBytes](#20-remove-the-placeholder-vertexdescription-implementation-on-vertexbytes) — **no longer necessary**: superseded by vertex pulling
- **21.** [A vertex struct with no attribute fields becomes a zero-stride indexed input](#21-a-vertex-struct-with-no-attribute-fields-becomes-a-zero-stride-indexed-input) — **no longer necessary**: superseded by vertex pulling
- **22.** [A scalar system-value field in a vertex struct panics reflection](#22-a-scalar-system-value-field-in-a-vertex-struct-panics-reflection) — **no longer necessary**: vertex-stage struct inputs are rejected before struct-field reflection

## 3. Remove the legacy `disable_depth_test` flag — **done**

> **Correction (`main` `a5c9fa3`):** Still **done**, but Vulkan's
> `VkPipelineDepthStencilStateCreateInfo::depthWriteEnable` suppresses depth
> writes whenever depth testing is disabled (`depthTestEnable == VK_FALSE`). The
> old flag combination did **not** write depth unconditionally; migrating to
> `RasterState::no_depth()`
> ([`pipeline.rs:319-329`](../../crates/renderer/src/renderer/pipeline.rs#L319-L329))
> made both settings explicit without changing effective GPU writes (note the
> same inaccurate comment remains at
> [`pipeline.rs:248-252`](../../crates/renderer/src/renderer/pipeline.rs#L248-L252)).
> API names and monolith paths below are historical.

Removed. The flag is gone from `PipelineConfig`, `IndexedPipelineConfig`,
`PipelineConfigBuilder`, the codegen template, and the `create_pipeline`
override that let it silently beat `RasterState.depth_test`. Depth state now
has exactly one spelling.

The two consumers (`examples/sprite_batch.rs`, `examples/space_invaders.rs`)
migrated to a new `RasterState::no_depth()` constructor. That was a deliberate
behavior change, not a 1:1 port: the old flag set the depth *test* to disabled
and never touched `depth_write`, so both examples had been writing depth
unconditionally (Vulkan honors writes with the test off). `no_depth()` sets
both, and exists so that pairing is hard to get wrong for the next caller.

Kept numbered so [§4](../tech_debt.md#4-duplicate-struct-names-across-shared-slang-modules-resolve-by-silent-last-write-wins)/[§5](../tech_debt.md#5-validation-and-fault-injection-cannot-run-in-release-builds) references from other notes stay valid.

## 7. The Y-down clip space flip is applied in three different places, none documented

> **Superseded (2026-08-29).** The decision below changed. The renderer records
> every viewport with negative height, and all three flip mechanisms named
> here (`reflectY` in the MVP helper, `reflectY` in the fullscreen helper, the
> swapped orthographic bounds) are gone. The convention is in
> `docs/coordinates.md`. The rest of this entry is the historical record.

**Context.** Surfaced while upgrading glam 0.30.8 → 0.33.2 (2026-08). The
upgrade itself is done and is *not* the debt — this entry records what the
upgrade exposed and deliberately did not fix.

> **Correction (same session).** A first draft of this entry claimed the flip
> was absent from the shared code and hand-rolled per example. That was wrong,
> and it was wrong in the direction that would have caused damage: acting on it
> would have double-flipped six examples. The flip *is* centralized — in two
> vendored slang modules, below. The draft also read `Vec3::Z` in
> `viking_room`/`depth_texture` as clip-space compensation; it is the model's
> orientation. Kept visible rather than silently rewritten, since the
> mischaracterization is the kind a reader might repeat.

**The problem.** The repo's convention is a **Y-up (`directx`-style)
projection matrix on the CPU, flipped to Vulkan's Y-down clip space downstream.**
That is a coherent choice, and consistency with it is the goal. What's missing
is that "downstream" means three unrelated mechanisms, and no document names
any of them:

1. **`crates/cli/vendor/mltrs/mvp.slang`** — `MVPMatrices::project` computes
   `mul(reflectY, this.proj)`, with the Vulkan-tutorial citation inline. This
   covers `basic_triangle`, `suzanne`, `multi_mesh`, `viking_room`,
   `depth_texture` and `toon_link`.
2. **`crates/cli/vendor/mltrs/fullscreen_triangle.slang`** — a *second*,
   independent `reflectY` producing `centeredCoords`, annotated "OpenGL-style
   Y-up" against the same struct's Y-down `svPosition`/`texCoord`. Sixteen
   examples read it; only `gpu_picking` and `ray_marching` invert a projection
   against it, and for them it is what makes the Y-up matrix correct. The other
   consumers are 2D SDFs that simply want Y-up math.
3. **Swapped orthographic bounds** — `examples/sprite_batch/src/main.rs:141`
   and `examples/space_invaders/src/main.rs:380` pass
   `bottom = height, top = 0.0`. `Projection` (`projection.slang`) applies no
   flip of its own, so for these two the swap *is* the flip.

Not a mechanism, listed because a first read mistakes it for one:
`viking_room`/`depth_texture` pass `Vec3::Z` as the up vector because
`viking_room.obj` is Z-up — the same reason the spin is `Mat4::from_rotation_z`.
Unrelated to clip space, and it must not be "fixed".

Whoever writes the next example has to work out which of the three applies
before their first frame is the right way up, and the answer depends on
something invisible from the Rust side: whether the shader went through
`MVPMatrices` or bare `Projection`.

**Why it's tolerable today.** Every example looks right, `just sweep` covers
them, and the convention is at least *consistent* even if it is unwritten.
Nothing ships from this repo, so the cost is the next author's time.

**What the glam upgrade changed.** glam 0.33.2 deprecated the whole
view/projection family (`Mat4::look_at_rh`, `Mat4::perspective_rh`,
`Mat4::orthographic_lh`, …) and moved it to free functions under
`glam::camera::{lh,rh}::{view,proj}`, where the `proj` sub-module *names the
NDC convention*:

| module    | NDC Z   | NDC Y |
|-----------|---------|-------|
| `opengl`  | [-1, 1] | Up    |
| `directx` | [0, 1]  | Up    |
| `vulkan`  | [0, 1]  | Down  |

`vulkan::perspective` is `directx::perspective` with the Y row negated. The old
`Mat4::perspective_rh` was Z ∈ [0,1] **Y-up** — i.e. `directx`. The migration
therefore used `directx::perspective` / `directx::orthographic` /
`view::look_at_mat4`. Each call site carries a short comment naming *which* of
the three mechanisms above flips it, because `directx` in a Vulkan renderer
reads as a mistake otherwise.

Checked rather than assumed: replaying every example's actual arguments through
both the deprecated method and its replacement gives bit-identical matrices in
12 of 13 cases. The exception is `ray_marching`'s `far = 1000.0` perspective,
where the two depth terms differ by exactly 1 ULP (`-1.0001` vs `-1.0000999`,
relative 1.19e-7). The formula was rearranged — old:
`r = far / (near - far)`; new: `z_range_inv = 1.0 / (far - near)` then
`-far * z_range_inv`. Same value mathematically, different rounding. Worst-case
NDC depth error across that frustum is 1.19e-7, which is one ULP of `f32` near
1.0 — at the representational floor of the depth buffer, and `ray_marching` only
feeds the matrix through `(proj * view).inverse()` to reconstruct ray
directions. Not worth compensating for; worth knowing before someone diffs a
matrix and thinks something moved.

**Decision (2026-08): keep the `directx`-style convention.** glam 0.33.2 ships
`camera::rh::proj::vulkan::*`, which would move the flip into the projection
matrix and let all three mechanisms go away. Considered and declined — the goal
is internal consistency, and the repo is already consistently Y-up-plus-
downstream-flip. Switching would mean deleting `reflectY` from `mvp.slang`
(a vendored engine module, so every consumer's contract, not just the
examples'), and either growing `FullscreenPosition` with a Y-down centered
coordinate or flipping `centeredCoords` for the six 2D SDF examples that
legitimately want it Y-up. Large blast radius, no behavioral win.

**Fix — documentation, not code.** The debt is that the convention is unwritten,
so record it in `docs/`: CPU builds Y-up (`directx`) projections; the flip is
applied by `mvp.slang` for `MVPMatrices` shaders, by `fullscreen_triangle.slang`
for shaders that reconstruct rays from `centeredCoords`, and by swapped
orthographic bounds for bare-`Projection` 2D shaders. State which one a new
example inherits, and that a Y-up projection paired with the wrong one is an
upside-down first frame with no other symptom.

Worth doing at the same time: `fullscreen_triangle.slang` and `mvp.slang`
each define their own private `reflectY` with no cross-reference, so neither
tells a reader the other exists.

**Done means.** `docs/` has a section a new example's author can follow to get
the right orientation on the first frame without reading either slang module;
the two `reflectY` definitions reference it; and the per-call-site comments in
`examples/*/src/main.rs` point at it rather than restating it.

**Adjacent, deliberately out of scope.** glam 0.33 made its non-`f32` types
optional (`default = ["std", "all-types"]`), so the workspace pin could set
`default-features = false` and drop `f64` plus unused integer widths for a
compile-time win — the used surface is only `Vec2/3/4`, `UVec4`, `IVec4`,
`Mat3`, `Mat4`, `Quat`. Separately, `crates/mltrs/Cargo.toml:17` declares glam
but `crates/mltrs/src/**` contains zero references to it. Neither is worth a
numbered entry; both are free wins for whoever is next in the neighborhood.

The layout half of the glam contract is *not* debt and must not be disturbed by
any of the above — see Phase 6 of
[`vulkan_1_3_migration.md`](vulkan_1_3_migration.md) for the model (sizes
stable, alignments feature-dependent, never substitute `Vec3A`, and the
`align_of::<glam::Vec4>() == 16` assert the templates emit to catch a
transitively-enabled `scalar-math`). The 0.33.2 upgrade left it intact:
`just shaders` regenerated every example with no diff.

## 9. `pipeline_config` consumes the atlas entry, so a shader can build only one pipeline — **done**

Fixed with option (a) below, `&self` + `Clone`. `pipeline_config` now takes
`&self` and boxes `self.clone()`; `Clone` is derived on the generated entry
struct in both templates and across the reflection JSON tree
(`crates/renderer/src/shaders/json.rs` and its two submodules, plus the
`check_crate` fixture's stub of the same types). The lifetime is spelled out
rather than elided — with `&self` present, elision would tie the returned
config to the atlas entry instead of to the `Resources` it actually borrows —
so `config_return_type` (`crates/cli/src/build_tasks.rs`) emits `'a`.

`watercolor` lost all 17 `ShaderAtlas::init()` repeats and the comment that
explained them; it now builds every parity variant from the single `shaders`
atlas it is handed. `multi_mesh` and `toon_link` lost their per-pipeline
`Shader::init()` too — `toon_link`'s `build_material_pipelines` takes a
`&Shader` parameter instead.

Option (b) (`Box` → `Arc` across the four config structs and two pipeline
structs) was not taken and stays available as a pure renderer-side refactor.
The reason to reach for it is memory, not ergonomics: (a) unblocked the call
sites, but each pipeline still holds its own copy of the reflection data, so
`watercolor`'s 21 pipelines carry 21 copies. That trade was worth taking here
because (a) is template-local and (b) is not.

Verified beyond the usual `just test` / `just sweep`: hot reload is the
consumer that keeps the boxed entry alive for the pipeline's whole life, so
both reload paths were exercised headlessly by editing a `.slang` file
mid-run — `watercolor`'s `wc_gaussian_blur.compute.slang` (one shader backing
three pipelines) and `basic_triangle`'s graphics shader (the vertex-description
readback). Both recompiled and exited 0, i.e. with no validation messages.

Kept numbered so references from other notes stay valid. The original entry
follows.

**Context.** Surfaced while reading `examples/watercolor/src/main.rs` (2026-08).
Not a bug — the by-value signature is load-bearing today; this entry records why
it doesn't have to be.

**The problem.** The generated `pipeline_config` takes `self` and boxes it
(`crates/cli/templates/shader_atlas_entry.rs.askama:137`,
`shader_compute_entry.rs.askama:112`):

```rust
pub fn pipeline_config(self, resources: Resources<'_>) -> ComputePipelineConfig<'_> {
    // ...
    ComputePipelineConfig { shader: Box::new(self), /* ... */ }
}
```

The owned box is not just a creation-time convenience — `create_compute_pipeline`
stores it in `ComputeRendererPipeline { shader: config.shader }`
(`crates/renderer/src/renderer.rs:1238`), and hot reload reads it back for the
pipeline's whole life: `source_file_name()` (`renderer.rs:1402`, `:1843`,
`:2630`), `create_from_atlas` on recompile (`:2514`, `:2570`), and the graphics
path's `vertex_binding_descriptions()` / `vertex_attribute_descriptions()`
(`:2551-2552`). So the config does need an owned `Box<dyn …>`; taking `self` is
just the cheapest way to get one.

The consequence at the call site is that `shaders.wc_divergence_compute` is a
**field move out of the atlas**. Fine once per shader; watercolor builds two
pipelines per compute shader (ping/pong parity variants) and so re-inits the
whole atlas to get a second copy — 17 `ShaderAtlas::init()` calls
(`main.rs:487`, `:532`, `:552-553`, `:576-577`, `:600-601`, `:630-631`, `:652`,
`:665-666`, `:696`, `:730-731`, `:763`), each re-parsing all 10 reflection JSONs
(~84 KB), i.e. ~1.4 MB of `serde_json` at startup where ~84 KB would do.
`multi_mesh:372` and `toon_link:789` hit a milder form of the same thing with a
bare `Shader::init()`.

**Why it's tolerable today.** It is correct, and the workaround is one line at
each site with a comment explaining it (`watercolor/src/main.rs:32`). The
startup cost is real but small in absolute terms, and only watercolor pays it at
this scale. ([§6](../tech_debt.md#6-fresh-environment-builds-friction-log-from-the-workspace-migration-session) notes watercolor's first frame can exceed `SWEEP_TIMEOUT` on a
4-core lavapipe box, but attributes that to the 10 compute pipeline creations,
not to JSON parsing — the redundant parses contribute, they are not the cause.)

**Fix — pick one.**

- **(a) `&self` + `Clone`.** `Box::new(self.clone())`. The entry structs hold
  nothing but `reflection_json`, so this needs `Clone` derived on
  `ReflectionJson` / `ComputeReflectionJson`
  (`crates/renderer/src/shaders/json.rs:11,27`, currently
  `Debug, Serialize, Deserialize`) and on the generated entry struct in both
  templates. Cheapest change, strictly less work than the `init()` it replaces,
  but every pipeline still holds its own copy of the reflection data.
- **(b) `Arc<dyn …>`.** Change the four config structs and the two pipeline
  structs from `Box` to `Arc` (`crates/renderer/src/renderer/pipeline.rs:174`,
  `:289`, `:320`, `:377`, `:425`, `:472`) and have `pipeline_config` clone the
  `Arc`. No duplicated reflection data, wider blast radius, and it changes the
  atlas entry's own shape (`Arc<Self>` receiver or an `Arc` field).

Either way the signature needs an explicit lifetime, since elision currently
ties the return type to `self`'s position:

```rust
pub fn pipeline_config<'a>(&self, resources: Resources<'a>) -> ComputePipelineConfig<'a>
```

(a) is the better first move: it's a template-local change that unblocks the
call sites, and (b) stays available afterwards as a pure renderer-side refactor.

**Done means.** `examples/watercolor/src/main.rs` builds all its parity-variant
pipelines from the single `shaders` atlas with no `ShaderAtlas::init()` repeats,
and the comment at `main.rs:32` is deleted rather than reworded. `just shaders`
regenerates every example, `just test` passes with the `mltrs-cli` snapshots
re-accepted (`cargo insta test --workspace --accept`), `cargo check --workspace
--all-targets` is clean, and `just sweep` still passes — hot reload is the
consumer that keeps the boxed entry alive, so a manual edit to a watercolor
`.slang` file while it runs is worth confirming too.

## 10. The codegen emits unformatted Rust and relies on the caller running `cargo fmt`

> **Current status (`main` `a5c9fa3`): Closed for the reported churn.** Askama
> whitespace controls and codegen helpers sort imports and wrap atlas
> initializers without spawning a CLI `rustfmt` subprocess
> ([`build_tasks.rs:498-530`](../../crates/cli/src/build_tasks.rs#L498-L530)), and a
> non-Windows regression generates `fixtures/shaders` and `fixtures/alignment`
> directly and runs `rustfmt --check --edition 2024` on the raw output
> ([`build_tasks.rs:2798-2854`](../../crates/cli/src/build_tasks.rs#L2798-L2854)).
> The missing-tool CLI warning/fallback below is therefore unnecessary (remaining
> `cargo fmt` calls in [`justfile:73-81`](../../justfile#L73-L81) are separate
> recipe cleanup, not evidence of reliance). Caveat: template formatting does not
> guarantee universal parity for arbitrarily long identifiers, custom
> `rustfmt.toml` settings, or future `rustfmt` changes. Original task follows.

**Context.** Surfaced while adding the `just mltrs` passthrough recipe
(`justfile:82`), which runs the cli with arbitrary arguments and — unlike
`just shaders` — does not append `cargo fmt`. Running
`just mltrs shaders compile --crate-dir examples/sdf_2d` immediately produced a
three-file diff in `examples/sdf_2d/src/generated*` against the committed,
formatted output. Nothing semantic changed: a missing newline at EOF in all
three files, two blank lines the templates emit, and one line rustfmt wraps
(`const SHADERS_SOURCE_DIR: &'static str = concat!(…)`).

**The problem.** `write_precompiled_shaders` renders askama templates and writes
the result verbatim — `write_generated_file`
(`crates/cli/src/build_tasks.rs:1256`) is a `create_dir_all` plus an
`fs::write` with no formatting pass. The committed files under
`examples/*/src/generated/` are formatted only because the two recipes that
invoke the cli follow it with a whole-workspace `cargo fmt`
(`justfile:69`, `:77`, and the windows arm at `:103`).

That makes formatting a property of *how the cli was invoked*, not of the cli.
A consumer following the documented workflow in `CLAUDE.md` —
`cargo add mltrs`, `mltrs shaders init`, `mltrs shaders compile` — gets
unformatted files with no newline at EOF, and then gets a spurious diff in
generated code the first time they run `cargo fmt` on their own crate. The
generated module is committed by design (that is the whole point of checking in
`src/generated/`), so the churn lands in their version control.

**Why it's tolerable today.** Only the examples consume the cli, and both
recipes that drive it format afterwards, so nothing in-repo is visibly wrong.
The output is valid Rust either way — this is cosmetic churn, not miscompiled
code.

**Fix — Option A: shell out to `rustfmt` from `write_generated_file`.**

Pipe `source_file.content` into `rustfmt --edition 2024 --emit stdout` on
stdin and write what comes back. Best-effort: if the binary is missing (rustup's
minimal profile omits the `rustfmt` component) or exits non-zero, write the raw
content and warn rather than failing the compile. Piping instead of passing a
path means a rustfmt failure can never leave a half-written file on disk.

Details that matter:

- **Not `cargo fmt`.** It formats the consumer's entire crate, which is the
  collateral damage this entry is about — the cli must touch only the files it
  generates.
- **`--edition` must be explicit.** rustfmt defaults to edition 2015; the
  workspace is 2024 (`Cargo.toml:8`).
- **No env-var override.** Cargo honors `RUSTFMT` for the binary path, but
  adopting that would collide with the repo rule against `std::env::var` outside
  `crates/renderer/src/env_config.rs`. Plain `PATH` lookup is the fit here.
- Once this lands, `just shaders` and `just vendor-shaders` can drop their
  trailing `cargo fmt`, and `just mltrs` inherits correct output for free.

**Rejected alternatives**, recorded so they aren't re-litigated:

- **`prettyplease` + `syn`** (in-process, hermetic, no toolchain dependency) —
  ruled out because it drops non-doc `//` comments, and the templates carry
  load-bearing ones: the `repr(int)` UB explanation
  (`crates/cli/templates/shader_atlas_entry.rs.askama:51-54`), the glam
  scalar-math warning, and the descriptor-set-order `NOTE` at `:142`.
- **Fixing the templates alone** (askama whitespace control `{%-`/`-%}` plus a
  trailing newline) — kills the specific diffs above with zero dependencies, but
  cannot match rustfmt's line-wrapping, so a consumer running `cargo fmt` still
  gets churn. Worth doing anyway as the quality floor for Option A's
  rustfmt-unavailable fallback path.

**The cost to accept, and it is the reason this is an entry rather than a
commit.** The snapshot tests glob generated files off disk
(`crates/cli/src/build_tasks.rs:1806`, `:1973`, both
`insta::glob!(…, "**/*.{rs,json}")`), so formatting at write time changes every
`.rs` snapshot — a one-time `cargo insta test -p mltrs-cli --accept` — and
afterwards those snapshots encode the *local* rustfmt's output. A rustfmt
version bump could then fail CI on formatting alone. For generated code this
simple that is unlikely, but whoever takes this should decide knowingly. The
alternative that avoids it entirely is to snapshot `GeneratedFile.content`
before the format pass instead of reading the files back from disk, which is a
larger change to the test's shape.

**Done means.** `mltrs shaders compile` in a bare consumer crate — no justfile,
no `cargo fmt` — writes files that a subsequent `cargo fmt` leaves byte-identical.
`just shaders` produces no diff against the committed `examples/*/src/generated/`
with its `cargo fmt` removed. A `PATH` with no `rustfmt` still compiles
successfully, with a warning and unformatted-but-valid output.

## 11. Vendored slang modules conflate engine API with example-shared conveniences

> **Current status (`main` `a5c9fa3`): Superseded by intentional single-module and
> local-copy policy (proposed split not pursued).** The two-tier split below was
> **not** implemented: `mltrs shaders init` now seeds one namespaced
> [`crates/cli/vendor/mltrs.slang:6-129`](../../crates/cli/vendor/mltrs.slang#L6-L129)
> containing all five helpers, while shared example modules (`ray_march.slang`,
> `ray_march_camera.slang`) stay intentionally duplicated per example
> ([`AGENTS.md:105-114`](../../AGENTS.md#L105-L114)). Five-file `VENDORED_MODULES` /
> `LEGACY_MODULES` and dual `reflectY` ([§7](#7-the-y-down-clip-space-flip-is-applied-in-three-different-places-none-documented))
> are gone, `columnMajor` is generated in
> [`slang-reflection/src/lib.rs:86-96`](../../crates/slang-reflection/src/lib.rs#L86-L96),
> and the two `ray_march.slang` copies already differ in comments. No split or
> sync work is active unless that policy is revisited. Historical proposal follows.

**The problem.** `crates/cli/vendor/` holds five slang modules, and
`mltrs shaders init` writes all five into every consumer's `shaders/source/`
(`VENDORED_MODULES`, `crates/cli/src/main.rs:65-84`; `just vendor-shaders`,
`justfile:71-77`, re-seeds all 16 examples). They are delivered as one
undifferentiated set. They are not one thing:

| module | example crates using it | engine coupling |
|---|---|---|
| `addr.slang` | 7 — dragon, gpu_picking, particles, ray_marching, space_invaders, sprite_batch, watercolor | **hard**: mirrors `crates/renderer/src/renderer/addr.rs` |
| `mvp.slang` | 16 (all) | soft: the `columnMajor` extern |
| `projection.slang` | 5 — dragon, gpu_picking, ray_marching, space_invaders, sprite_batch | soft: the same extern |
| `fullscreen_triangle.slang` | 7 — dragon, gpu_picking, koch_curve, ray_marching, sdf_2d, serenity_crt, watercolor | none |
| `super_sample.slang` | 2 — ray_marching, sdf_2d | none |

`addr.slang` is genuine engine API: its three typealiases have to stay in lockstep
with `Addr`/`ReadAddr`/`ImmutableAddr` (`crates/renderer/src/renderer/addr.rs:9`,
`:64`, `:128`), the comments in both files say so, and a consumer could not write
them correctly on their own. The other four are conveniences that the examples
happen to share. `MVPMatrices` bakes in one particular model/view/proj triple and
one Y-flip convention (§7); `superSample` is a twenty-line unrolled loop that
touches nothing engine-owned. Shipping them through `shaders init` presents them
as engine contract, which means a change to a convenience utility is a breaking
change to every consumer's source tree.

The mirror image of the same gap: the modules that examples *actually* share are
duplicated by hand with no mechanism at all. `ray_march.slang` lives in dragon and
ray_marching; `ray_march_camera.slang` in dragon, gpu_picking and ray_marching.
Byte-identical today (md5-verified, 2026-08), but nothing makes them stay that way.
The single-crate shared modules — `dragon_curve`, `gpu_picking_common`, `particle`,
`tev`, `watercolor_common` — are not duplicated and are not part of this.

So one mechanism vendors things that don't need vendoring, and nothing covers the
things that are in fact being copied.

**Why it's tolerable today.** Nothing ships from this repo and there is no outside
consumer, so the oversized public surface costs nothing yet. Every example's seeded
`mltrs/` copy is byte-identical to `crates/cli/vendor/` (verified 2026-08), and the
hand-duplicated example modules are two files across three crates. The bill arrives
the first time an external consumer pins against `MVPMatrices`, or the first time
one of those two files is edited in one crate and not the others.

**Two things a split does *not* fix, both worth knowing before starting.**

1. **`columnMajor` stays engine API even if `MVPMatrices` doesn't.** Both
   `mvp.slang:8` and `projection.slang:8` declare
   `extern static const bool columnMajor`, and the value comes from a module the
   renderer *generates at compile time*: `load_cpu_constants_module`
   (`crates/renderer/src/shaders.rs:23-35`) emits
   `export static const bool columnMajor = …` inside `namespace mltrs`, driven by
   `MATRIX_LAYOUT` (`shaders.rs:14`). Demoting those two modules to the examples
   side does not decouple them — it just moves the coupling somewhere less
   visible. Either the extern becomes documented public API in its own right, or
   `mvp`/`projection` keep a foot in the engine set.
2. **It buys no namespace isolation.** Reflection records type names *unqualified*
   into a flat map, so every public struct/enum name must still be unique across a
   crate's entire `shaders/source/` regardless of which side it came from — see [§4](../tech_debt.md#4-duplicate-struct-names-across-shared-slang-modules-resolve-by-silent-last-write-wins),
   which is the same flat-map hazard one level up. The win here is API surface and
   churn control, not scoping.

**Fix — two delivery paths instead of one.**

- **Engine set**, staying in `VENDORED_MODULES` with `mltrs shaders init` as its
  delivery: `addr.slang`, plus whatever the `columnMajor` extern forces to come
  along. This is the set the engine promises to keep stable.
- **Examples set**, delivered by a separate recipe (`just sync-example-shaders` or
  similar) from a single in-repo home, never written into a consumer project. It
  should cover both the demoted engine modules and the already-hand-duplicated
  `ray_march.slang` / `ray_march_camera.slang` — absorbing those is the concrete
  payoff, since they get a source of truth they have never had.

Mechanical consequences to plan for: `VENDORED_MODULES` becomes two lists, and
`LEGACY_MODULES` (`crates/cli/src/main.rs:88-94`) — which *deletes* stale
pre-namespace copies — needs a story for files that change sides, since a demoted
module left behind in a consumer's `shaders/source/` is exactly the case it exists
to clean up. The `mltrs.slang` prelude (`crates/cli/vendor/mltrs.slang`)
`__exported import`s all five, so dropping any changes what `import mltrs;` yields
and every affected example's imports move with it. `just vendor-shaders` grows a
second loop rather than being replaced — the examples need both mechanisms.

Whichever way it lands, the new recipe wants the drift check that [§8](../tech_debt.md#8-the-fixturesshaders-corpus-is-hand-maintained-copies-of-example-shaders)(b) describes:
copies with a source of truth and no verification are what this entry is about.

**Interaction with [§8](../tech_debt.md#8-the-fixturesshaders-corpus-is-hand-maintained-copies-of-example-shaders).** §8's cheap partial win is adding
`crates/cli/fixtures/shaders` to the `shaders init` loop, retiring 6 of its 14
hand-maintained copies. If modules leave the init set that win shrinks to whatever
stays vendored, and the fixture copies of the demoted modules have to come from the
new mechanism instead. Doing §8 first is fine; doing this first means §8's partial
win has to be re-scoped. Related: `fullscreen_triangle.slang` carries its own
`reflectY` (`:26-29`) independent of `mvp.slang`'s, already flagged in §7 — if
those two modules end up on opposite sides of the split, §7's "neither module tells
a reader the other exists" gets meaningfully worse, so land §7's documentation
first or at the same time.

**Open question, left visible rather than resolved.** Whether `mvp`/`projection`
can honestly be demoted at all given the `columnMajor` coupling. The clean split
may be `addr` + `mvp` + `projection` as engine, `fullscreen_triangle` +
`super_sample` as examples — which is a smaller win, but an honest one.

**Done means.** `mltrs shaders init` in a bare consumer crate writes only the
modules the engine is prepared to keep stable, and each one's docs say why it is
engine API. The example-shared modules have exactly one in-repo source of truth and
a recipe that regenerates every copy from it. Editing a copy in place is caught —
by that recipe or by `just pre-commit` — rather than committed. `just shaders` and
`just test` pass with the examples' imports updated for whatever left the `mltrs`
prelude.

## 20. Remove the placeholder VertexDescription implementation on VertexBytes

> **Current status (`main` `a5c9fa3`): No longer necessary — superseded by
> vertex pulling.** `PipelineConfig` and `PipelineHandle` are now keyed by
> draw-call kind and push type without vertex witnesses
> ([`pipeline.rs:332-364`](../../crates/renderer/src/renderer/pipeline.rs#L332-L364)),
> vertex-stage struct inputs are rejected, Vulkan receives empty vertex input
> arrays
> ([`renderer.rs:4256-4260`](../../crates/renderer/src/renderer.rs#L4256-L4260)),
> and both Rust and `roc-platform`
> ([`roc-platform/src/game.rs:48-79`](../../roc-platform/src/game.rs#L48-L79)) pass
> typed vertex addresses via shader params while binding `IndexBufferHandle` at
> draw time. The original entry and Phase 1 note below are historical.

**The problem.** In
[vertex_description.rs](../../crates/renderer/src/renderer/vertex_description.rs#L17),
VertexBytes implements VertexDescription with empty binding and attribute
descriptions solely to satisfy pipeline config bounds. It also implements
GPUWrite despite being a zero-sized marker. The generic builder consequently
exposes typed operations such as `with_vertices(Vec<VertexBytes>, ...)` that
do not describe a meaningful vertex upload.

**Why it's tolerable today.** Pipeline creation takes its actual layout from
the shader entry. RuntimeShader supplies descriptions derived from reflection,
and the intended packed-byte path checks the byte count against the shader's
stride. The empty methods do not configure that pipeline. Their non-use is a
convention, however, and the trait implementation advertises a false contract.

**Fix.** Follow the revised option 2 in
[Vertex input types and independent mesh binding](../vertex_input_and_mesh_binding.md).
Erase owned upload storage behind a private implementation while retaining a
typed vertex-interface witness in public configs and graphics handles. Give
runtime packed data its own construction path and remove VertexBytes. Put
layout/upload bounds on actual vertex operations, not interface markers.
Preserve the interface information needed for the near-term independent
pipeline/mesh binding work; removing all vertex identity from the returned
handle is not the chosen design.

**Done means.** VertexBytes and its placeholder trait implementations are gone;
packed data cannot access typed vertex/mesh methods; typed builders still check
matching vertices and meshes; typed configs and returned handles retain their
vertex interface. Generated Rust and the later Roc host use the revised API,
with compile checks and rendering validation covering the affected paths.
Independent draw-time mesh binding is Phase 2 of the linked plan and is tracked
separately from completion of this immediate cleanup.

**Status (Phase 1 implemented).** VertexBytes and the NoVertex
VertexDescription/GPUWrite impls are deleted. Configs and returned
`GraphicsPipelineHandle`s carry `TypedVertex<V>`, `RuntimeVertex`, or `NoVertex`;
packed data goes through `PipelineConfigBuilder::build_indexed_bytes`, which
has no typed methods. Typed vertices are owned by a private upload object that
keeps `V: GPUWrite` on its impl. `create_pipeline` checks a typed interface's
layout against the shader entry, and a vertex-count config against a shader
without vertex input, before allocating. Compile cases in
`crates/renderer/fixtures/api_compile` cover the typed, runtime, and relabeling
restrictions. Still open: the Roc host branches above this one need the same
builder and handle migration, and Phase 2 (independent mesh binding).

## 21. A vertex struct with no attribute fields becomes a zero-stride indexed input

> **Current status (`main` `a5c9fa3`): No longer necessary — superseded by
> vertex pulling.** Reflection rejects all vertex-stage `TypeKind::Struct`
> parameters before inspecting fields
> ([`parameters.rs:32-56`](../../crates/slang-reflection/src/reflection/parameters.rs#L32-L56)),
> codegen classifies direct vs. indirect graphics from `SV_DrawIndex`
> ([`build_tasks.rs:360-366`](../../crates/cli/src/build_tasks.rs#L360-L366)), and
> Vulkan receives empty vertex binding/attribute slices
> ([`renderer.rs:4256-4260`](../../crates/renderer/src/renderer.rs#L4256-L4260)).
> The zero-stride layout, 0-byte upload hazard, and packed-byte diagnostics below
> no longer exist. Historical entry follows.

**The problem.** The renderer has three representations of "this shader has no
vertex input":

- [vertex_layout.rs](../../crates/slang-reflection/src/json/vertex_layout.rs#L71)
  returns `None` when the vertex entry point takes no struct parameter.
- The same function returns `Some(VertexLayout { stride: 0, attributes: [] })`
  when the entry point takes a struct and every field is skipped. Skipped
  fields are semantic vectors without a binding and resources
  ([line 121](../../crates/slang-reflection/src/json/vertex_layout.rs#L121)).
  The stride is `align_to(0, 16)`, which is 0.
- `PipelineConfig::validate_vertex_input` in
  [pipeline.rs](../../crates/renderer/src/renderer/pipeline.rs#L544) reads the
  first binding's stride with `.unwrap_or(0)`. A shader without bindings and a
  binding with stride 0 give the same value.

The second representation gives a shader that reads no vertex data an indexed
interface:

- `RuntimeShader` emits one binding with stride 0 and no attributes.
- Codegen sets `vertex_type_name` for any struct parameter
  ([build_tasks.rs](../../crates/cli/src/build_tasks.rs#L365)). It generates a
  zero-field `#[repr(C, align(16))]` struct. Its `size_of` is 0, so its binding
  stride is 0 and the generated size assertion passes.
- `build_vertex_count` is not generated. A hand-built vertex-count config is
  rejected because `shader_bindings` is not empty.
- `build_indexed_bytes` is rejected with "vertex stride 0", the same message as
  a shader without vertex input.
- A typed config passes the layout check, because both sides have one stride-0
  binding and no attributes. `with_vertices` with a nonempty `Vec` of the
  zero-sized type passes the emptiness check. `create_vertex_buffer` then
  creates a 0-byte buffer. Vulkan requires `VkBufferCreateInfo::size` to be
  greater than 0.

The shader itself is valid Slang. A pipeline with a stride-0 binding that no
attribute reads is valid Vulkan. Only the classification is wrong.

**Why it's tolerable today.** No example declares such a struct. Scalar
system-value fields, the usual contents of such a struct, panic in reflection
first (entry 22). The remaining inputs are a struct of only resources, a
semantic vector without a binding, or an empty struct. No test confirms that
Slang reflects any of these as a vertex struct parameter.

**Fix.** Give "no vertex input" one representation, decided where the layout is
computed:

- Either `vertex_layout` returns `None` when no field becomes an attribute, and
  codegen emits `build_vertex_count` and `NoVertex` for that shader,
- or reflection rejects the struct with an error that names the entry point.

Expose the layout from `ShaderAtlasEntry` as `Option<VertexLayout>` (or an enum
with a no-input variant), not only as flattened Vulkan vectors.
`RuntimeShader::vertex_stride` already returns `Option<u32>`. Remove the
`.unwrap_or(0)` in `validate_vertex_input`, and give the no-input case its own
error message.

**Done means.** A stride of 0 never stands for "no vertex input". A vertex
struct with no attribute fields produces either a vertex-count config or a
reflection error. A reflection fixture covers that shader. The packed-bytes
check reports a shader without vertex input separately from a stride mismatch.

## 22. A scalar system-value field in a vertex struct panics reflection

> **Current status (`main` `a5c9fa3`): No longer necessary — superseded by
> vertex-struct input rejection.** Fixed-function vertex input structs are
> unsupported: `reflect_entry_points` rejects vertex-stage `TypeKind::Struct`
> parameters before `reflect_struct_fields`
> ([`parameters.rs:45-52`](../../crates/slang-reflection/src/reflection/parameters.rs#L45-L52)),
> while scalar `SV_VertexID` parameters are supported directly
> ([`parameters.rs:65-75`](../../crates/slang-reflection/src/reflection/parameters.rs#L65-L75)).
> This is **not** general reflection panic cleanup: scalar struct-field
> `binding.unwrap()`
> ([`parameters.rs:356-360`](../../crates/slang-reflection/src/reflection/parameters.rs#L356-L360))
> and `param_binding`'s `todo!()`
> ([`parameters.rs:963`](../../crates/slang-reflection/src/reflection/parameters.rs#L963))
> remain, and the rejection test
> ([`build_tasks.rs:4164-4193`](../../crates/cli/src/build_tasks.rs#L4164-L4193))
> lacks a specific scalar-system-value struct-field case. Historical entry follows.

**The problem.** In
[reflection/parameters.rs](../../crates/slang-reflection/src/reflection/parameters.rs#L332),
a scalar struct field is reflected with `binding: binding.unwrap()`. A
system-value field, such as `uint id : SV_VertexID`, has no binding: the vector
branch of the same match maps `(None, Some(semantic))` to
`VectorStructField::Semantic`. `param_binding` returns `None` for
`ParameterCategory::None`, and it reaches `todo!()` for categories it does not
handle. A vertex input struct with a scalar system-value field therefore panics
during `mltrs shaders compile`, instead of producing a skipped field or an error.
Vertex-stage system values are scalars: `SV_VertexID`, `SV_InstanceID`, and
the draw-index and base-vertex values. This analysis comes from reading the
code. No test reproduces the panic.

**Why it's tolerable today.** Examples pass system values as scalar entry point
parameters, which reflect as `ScalarEntryPointParameter::Semantic`. No example
puts a system value inside a vertex input struct.

**Fix.** Add a semantic scalar struct field variant, parallel to
`SemanticVectorStructField`, and skip it in `vertex_layout` the same way. If
the field is unsupported, return an `anyhow` error that names the field and the
semantic. Replace the `todo!()` in `param_binding` with an error for the same
reason.

**Done means.** A reflection fixture with a vertex struct that mixes bound
attributes and a scalar system value compiles. The system value is absent from
the vertex layout. A struct with only system values follows the rule chosen in
entry 21. No reflection path panics on a valid shader input.
