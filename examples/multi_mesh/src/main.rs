//! Demonstrates the multi-draw queue, a vertex buffer and index buffer shared
//! by many pipelines, per-pipeline raster state and per-texture options.
//!
//! The foreground is the original multi-draw scene: three shapes concatenated
//! into one mesh, each baked centered at the origin and placed by its own model
//! matrix. Behind it sit two rows of test panels, each one existing to make a
//! single renderer knob visually unmistakable — see `pipeline_specs()`.
//!
//! Uniform buffers are per-pipeline, so every draw sharing a pipeline must
//! share a model matrix: distinctly-moving shapes need their own pipelines,
//! one per (shape, color) pair here. That per-object pipeline growth is a
//! consequence of this renderer's no-per-draw-uniform design, not a general
//! rule — a single articulated model (like the planned toon_link example)
//! shares one transform across all of its material pipelines.
//!
//! NOTE the order of `DRAWS` is semantically load-bearing now, not incidental:
//! the translucent panel must be queued after its backdrop, and the
//! depth-write-off panel before the panel that it fails to occlude. Reordering
//! them silently destroys what they test. That is the same two-pass rule
//! (opaque before translucent) that the Link example will follow.

mod generated;

use std::time::Instant;

use glam::camera::rh::{proj::directx, view::look_at_mat4};
use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

use mltrs::game::Game;
use mltrs::renderer::{
    BlendMode, CullMode, DrawError, DrawNode, FrameRenderer, IndexBufferHandle,
    PreparedRenderGraph, RasterState, RenderGraph, Renderer, ResourcePlanner, RgbaPixels,
    SamplerOptions, SingletonBufferHandle, SingletonSlot, TextureColorSpace, TextureFilter,
    TextureHandle, TextureOptions, TextureWrap, UniformBufferHandle, draw_index_range,
};

use crate::generated::shader_atlas::ShaderAtlas;
use crate::generated::shader_atlas::multi_mesh::*;

fn main() -> eros::Result<()> {
    MultiMesh::run()
}

const CUBE: usize = 0;
const PYRAMID: usize = 1;
const DISC: usize = 2;

const RED: Vec4 = Vec4::new(0.9, 0.2, 0.15, 1.0);
const GREEN: Vec4 = Vec4::new(0.2, 0.85, 0.3, 1.0);
const BLUE: Vec4 = Vec4::new(0.25, 0.4, 0.95, 1.0);

const WHITE: Vec4 = Vec4::new(1.0, 1.0, 1.0, 1.0);
const ORANGE: Vec4 = Vec4::new(0.95, 0.55, 0.15, 1.0);
const SLATE: Vec4 = Vec4::new(0.25, 0.3, 0.45, 1.0);
/// deliberately half-transparent; two panels carry this exact tint and differ
/// only in their BlendMode
const HALF_YELLOW: Vec4 = Vec4::new(0.95, 0.9, 0.2, 0.5);
const CYAN: Vec4 = Vec4::new(0.2, 0.8, 0.85, 1.0);
const MAGENTA: Vec4 = Vec4::new(0.85, 0.25, 0.7, 1.0);

// --- textures, in creation order ---

const T_WHITE: usize = 0;
const T_CHECK_CLAMP_LINEAR: usize = 1;
const T_CHECK_REPEAT_LINEAR: usize = 2;
const T_CHECK_CLAMP_NEAREST: usize = 3;
const T_CHECK_REPEAT_NEAREST: usize = 4;
const T_GRAY_SRGB: usize = 5;
const T_GRAY_UNORM: usize = 6;

// --- pipelines, in creation order; DRAWS indexes into these ---

const P_CUBE: usize = 0;
const P_PYRAMID: usize = 1;
const P_DISC_RED: usize = 2;
const P_DISC_GREEN: usize = 3;
const P_DISC_BLUE: usize = 4;
const P_CULL_FRONT: usize = 5;
const P_BACKDROP: usize = 6;
const P_ALPHA: usize = 7;
const P_OPAQUE: usize = 8;
const P_DEPTH_WRITE_OFF: usize = 9;
const P_DEPTH_WRITE_ON: usize = 10;
const P_GRID_CLAMP_LINEAR: usize = 11;
const P_GRID_REPEAT_LINEAR: usize = 12;
const P_GRID_CLAMP_NEAREST: usize = 13;
const P_GRID_REPEAT_NEAREST: usize = 14;
const P_GRAY_SRGB: usize = 15;
const P_GRAY_UNORM: usize = 16;

/// A test panel pinned to a fixed spot on screen.
///
/// Panels are positioned in *view* space rather than world space, so the
/// layout is immune to the camera's orbit, its downward tilt and the window's
/// aspect ratio — and, sitting nearer than any shape, no panel is ever
/// occluded. A panel that you can only read for part of an orbit is a panel
/// that you cannot check.
///
/// `pos` and `half` are both in units of the viewport's half-height, y up, so
/// equal half extents look square and the whole layout scales together. The
/// row geometry below fits any viewport at least as wide as ~0.85 of its
/// height; wider windows just leave margins at the sides.
struct Panel {
    pos: Vec2,
    /// distance in front of the camera; the shapes never come nearer than
    /// about 2.8, and within a group it also orders the panels
    depth: f32,
    half: Vec2,
}

/// world placement of a pipeline's draws
enum Placement {
    /// one of the three original animated shapes, by index
    Shape(usize),
    Panel(Panel),
}

struct PipelineSpec {
    tint: Vec4,
    placement: Placement,
    raster: RasterState,
    /// index into the texture list built by `create_textures`
    texture: usize,
}

const PANEL_TOP: f32 = 0.78;
const PANEL_BOTTOM: f32 = -0.78;
const PANEL_DEPTH: f32 = 2.5;

/// One entry per pipeline, in `P_*` order. Built at runtime rather than as a
/// const so `..RasterState::default()` reads as "today's behavior, except".
fn pipeline_specs() -> Vec<PipelineSpec> {
    let shape = |tint, shape| PipelineSpec {
        tint,
        placement: Placement::Shape(shape),
        raster: RasterState::default(),
        texture: T_WHITE,
    };

    let panel = |tint, panel: Panel, raster, texture| PipelineSpec {
        tint,
        placement: Placement::Panel(panel),
        raster,
        texture,
    };

    // the checkerboard panels vary only in sampler options, never in state
    let grid = |x: f32, texture: usize| {
        panel(
            WHITE,
            Panel {
                pos: Vec2::new(x, PANEL_BOTTOM),
                depth: PANEL_DEPTH,
                half: Vec2::splat(0.12),
            },
            RasterState::default(),
            texture,
        )
    };

    vec![
        // the original scene: unchanged geometry, tints and default state, so
        // it doubles as the proof that RasterState::default() and the white
        // texture are true no-ops
        shape(RED, CUBE),
        shape(GREEN, PYRAMID),
        shape(RED, DISC),
        shape(GREEN, DISC),
        shape(BLUE, DISC),
        // cull: a closed cube rendered front-face-culled shows its interior
        // back faces — inside-out
        panel(
            ORANGE,
            Panel {
                pos: Vec2::new(-0.58, PANEL_TOP),
                depth: PANEL_DEPTH,
                half: Vec2::splat(0.12),
            },
            RasterState {
                cull: CullMode::Front,
                ..Default::default()
            },
            T_WHITE,
        ),
        // blend: a wide opaque backdrop, queued first, that the next two
        // panels are read against (translucency is invisible over nothing)
        panel(
            SLATE,
            Panel {
                pos: Vec2::new(0.10, PANEL_TOP),
                depth: PANEL_DEPTH + 0.1,
                half: Vec2::new(0.23, 0.15),
            },
            RasterState {
                blend: BlendMode::Opaque,
                ..Default::default()
            },
            T_WHITE,
        ),
        // ... the same half-transparent tint, twice: Alpha lets the backdrop
        // through, Opaque discards the alpha entirely
        panel(
            HALF_YELLOW,
            Panel {
                pos: Vec2::new(-0.01, PANEL_TOP),
                depth: PANEL_DEPTH,
                half: Vec2::splat(0.095),
            },
            RasterState::default(), // BlendMode::Alpha
            T_WHITE,
        ),
        panel(
            HALF_YELLOW,
            Panel {
                pos: Vec2::new(0.21, PANEL_TOP),
                depth: PANEL_DEPTH,
                half: Vec2::splat(0.095),
            },
            RasterState {
                blend: BlendMode::Opaque,
                ..Default::default()
            },
            T_WHITE,
        ),
        // depth_write: this panel is nearer the camera and queued first, but
        // writes no depth, so the farther panel below draws straight over it
        // where they overlap
        panel(
            CYAN,
            Panel {
                pos: Vec2::new(0.55, PANEL_TOP),
                depth: PANEL_DEPTH - 0.2,
                half: Vec2::splat(0.12),
            },
            RasterState {
                depth_write: false,
                ..Default::default()
            },
            T_WHITE,
        ),
        panel(
            MAGENTA,
            Panel {
                pos: Vec2::new(0.68, PANEL_TOP),
                depth: PANEL_DEPTH + 0.2,
                half: Vec2::splat(0.12),
            },
            RasterState::default(),
            T_WHITE,
        ),
        // wrap x filter: four panels, same checkerboard image and same UVs
        // (which run past the [0, 1] edge in both directions), differing only
        // in sampler options
        grid(-0.70, T_CHECK_CLAMP_LINEAR),
        grid(-0.43, T_CHECK_REPEAT_LINEAR),
        grid(-0.16, T_CHECK_CLAMP_NEAREST),
        grid(0.11, T_CHECK_REPEAT_NEAREST),
        // color space: one mid-gray image sampled two ways. Srgb applies the
        // sRGB->linear transfer on read and the sRGB swapchain undoes it, so
        // that panel lands back on the authored gray; Unorm hands the raw
        // 0.502 to the shader and the swapchain encodes it, so that panel is
        // the visibly lighter one. They are placed edge to edge because the
        // difference is a brightness step, not a pattern.
        panel(
            WHITE,
            Panel {
                pos: Vec2::new(0.45, PANEL_BOTTOM),
                depth: PANEL_DEPTH,
                half: Vec2::splat(0.12),
            },
            RasterState::default(),
            T_GRAY_SRGB,
        ),
        panel(
            WHITE,
            Panel {
                pos: Vec2::new(0.70, PANEL_BOTTOM),
                depth: PANEL_DEPTH,
                half: Vec2::splat(0.12),
            },
            RasterState::default(),
            T_GRAY_UNORM,
        ),
    ]
}

/// index counts into the shared mesh, and which pipeline draws each; each
/// draw starts where the previous one ended (a running sum at queue time),
/// so the ranges are contiguous and disjoint by construction. The order must
/// match the order in which `build_mesh` appends geometry.
const DRAWS: [(u32, usize); 18] = [
    (18, P_CUBE),       // cube faces 0-2 [0, 18)
    (18, P_CUBE),       // cube faces 3-5 [18, 36)  (the same pipeline, queued twice)
    (18, P_PYRAMID),    // pyramid        [36, 54)
    (18, P_DISC_RED),   // disc sector 1  [54, 72)
    (18, P_DISC_GREEN), // disc sector 2  [72, 90)
    (18, P_DISC_BLUE),  // disc sector 3  [90, 108)
    (36, P_CULL_FRONT), // second cube, front-face culled
    (6, P_BACKDROP),    // queued before the two panels drawn over it
    (6, P_ALPHA),
    (6, P_OPAQUE),
    (6, P_DEPTH_WRITE_OFF), // queued before the panel that it fails to occlude
    (6, P_DEPTH_WRITE_ON),
    (6, P_GRID_CLAMP_LINEAR),
    (6, P_GRID_REPEAT_LINEAR),
    (6, P_GRID_CLAMP_NEAREST),
    (6, P_GRID_REPEAT_NEAREST),
    (6, P_GRAY_SRGB),
    (6, P_GRAY_UNORM),
];

/// cube (36) + pyramid (18) + disc (54) + cull cube (36) + 11 panel quads (66);
/// build_mesh must produce exactly this many indices, checked in setup
const INDEX_COUNT: u32 = 210;

const fn draws_total(draws: &[(u32, usize)]) -> u32 {
    let mut sum = 0;
    let mut i = 0;
    while i < draws.len() {
        sum += draws[i].0;
        i += 1;
    }
    sum
}
// with the derived starts, full coverage means the draws tile the index
// buffer exactly
const _: () = assert!(draws_total(&DRAWS) == INDEX_COUNT);

type MultiMeshGraph = PreparedRenderGraph<[DrawNode<MultiMeshParams>; DRAWS.len()]>;

/// The per-frame values matching [`MultiMeshGraph`]
type MultiMeshFrame = [MultiMeshParamsData; DRAWS.len()];

pub struct MultiMesh {
    start_time: Instant,
    graph: MultiMeshGraph,
    specs: Vec<PipelineSpec>,
    /// The graph bound these at build time; kept here for ownership.
    _textures: Vec<TextureHandle>,
    // The graph captured these buffers' slots at build time; the handles
    // stay here to keep the buffers alive.
    _params_buffers: Vec<UniformBufferHandle<MultiMeshParams>>,
    _vertex_buffer: SingletonBufferHandle<Vertex>,
    _index_buffer: IndexBufferHandle,
}

impl Game for MultiMesh {
    type EditState = ();
    type Atlas = ShaderAtlas;

    fn window_title() -> &'static str {
        "Multi Mesh"
    }

    fn setup(renderer: &mut Renderer, shaders: ShaderAtlas) -> eros::Result<Self>
    where
        Self: Sized,
    {
        let (vertices, indices) = build_mesh();

        // ties INDEX_COUNT (which DRAWS provably covers) to the actual mesh
        assert_eq!(indices.len(), INDEX_COUNT as usize);

        // one shared vertex buffer and index buffer; every draw binds both
        let vertex_buffer = renderer.create_singleton_buffer(&vertices)?;
        let index_buffer = renderer.create_index_buffer(&indices, vertex_buffer.len())?;
        let vertex_slot = SingletonSlot::from(&vertex_buffer);

        let textures = create_textures(renderer)?;

        let specs = pipeline_specs();
        assert_eq!(
            specs.len(),
            DRAWS
                .iter()
                .map(|(_, pipeline)| pipeline + 1)
                .max()
                .unwrap()
        );

        let mut pairs = vec![];
        for spec in &specs {
            let params_buffer = renderer.create_uniform_buffer::<MultiMeshParams>()?;
            let resources = Resources {
                params_buffer: &params_buffer,
            };
            let pipeline_config = shaders
                .multi_mesh
                .pipeline_config(resources)
                .with_raster_state(spec.raster);
            let pipeline = renderer.create_pipeline(pipeline_config)?;
            pairs.push((pipeline, params_buffer));
        }

        // One node per DRAWS entry, in declaration (= draw) order. The ranges
        // come from the same running sum used by the queue-time code.
        let ranges = draw_ranges();
        let node = |i: usize| {
            let (first_index, index_count, pipeline_index) = ranges[i];
            let (pipeline, params_buffer) = &pairs[pipeline_index];

            draw_index_range(
                pipeline,
                &index_buffer,
                params_buffer,
                first_index,
                index_count,
                MultiMeshParamsBindings {
                    texture: textures[specs[pipeline_index].texture]
                        .bindless_handle()
                        .into(),
                    vertices: vertex_slot.addr(),
                },
            )
        };

        let graph = RenderGraph::new(ResourcePlanner::new(), std::array::from_fn(node))?
            .prepare(renderer)?;

        let _params_buffers = pairs
            .into_iter()
            .map(|(_, params_buffer)| params_buffer)
            .collect();

        Ok(Self {
            start_time: Instant::now(),
            graph,
            specs,
            _textures: textures,
            _params_buffers,
            _vertex_buffer: vertex_buffer,
            _index_buffer: index_buffer,
        })
    }

    fn draw(&mut self, renderer: FrameRenderer) -> Result<(), DrawError> {
        let elapsed = (Instant::now() - self.start_time).as_secs_f32();
        let aspect_ratio = renderer.aspect_ratio();

        let frame = frame_inputs(&self.specs, elapsed, aspect_ratio);
        self.graph.execute(renderer, &frame)?;
        Ok(())
    }
}

/// Derives each draw's `(first_index, index_count, pipeline)` from `DRAWS`
/// with the same running sum used by the queue-time code, so the ranges stay
/// contiguous, disjoint, and exactly cover `INDEX_COUNT`.
fn draw_ranges() -> Vec<(u32, u32, usize)> {
    let mut next_first_index = 0;
    DRAWS
        .iter()
        .map(|&(index_count, pipeline)| {
            let first_index = next_first_index;
            next_first_index += index_count;
            (first_index, index_count, pipeline)
        })
        .collect()
}

/// The per-frame value for every draw, in `DRAWS` order: each pipeline's
/// params are computed exactly once (so the two cube draws — which share
/// P_CUBE's pipeline, params buffer, and model matrix — receive identical
/// current-frame data), then cloned per draw.
fn frame_inputs(specs: &[PipelineSpec], elapsed: f32, aspect_ratio: f32) -> MultiMeshFrame {
    let orbit = orbit_angle(elapsed);
    let (view, proj) = camera(orbit, aspect_ratio);
    let inverse_view = view.inverse();
    let models = shape_models(elapsed);

    let per_pipeline: Vec<MultiMeshParamsData> = specs
        .iter()
        .map(|spec| {
            let model = match &spec.placement {
                Placement::Shape(shape) => models[*shape],
                Placement::Panel(panel) => panel_model(inverse_view, aspect_ratio, panel),
            };
            MultiMeshParamsData {
                mvp: MVPMatrices { model, view, proj },
                tint: spec.tint,
            }
        })
        .collect();

    // DRAWS maps each frame element to its pipeline's shared params value.
    std::array::from_fn(|i| per_pipeline[DRAWS[i].1])
}

// --- textures ---

/// All test images are procedural, so the example needs no asset files.
fn create_textures(renderer: &mut Renderer) -> eros::Result<Vec<TextureHandle>> {
    // reproduces the un-textured look of the original scene exactly
    let white = solid_image(255, 255, 255);
    // 2x2 checkerboard of 4x4 texel cells: big enough features that Nearest
    // vs Linear and ClampToEdge vs Repeat are both unmissable at panel size
    let checker = checker_image();
    // the color-space probe; 128 is far enough from both endpoints that the
    // sRGB transfer moves it a lot
    let gray = solid_image(128, 128, 128);

    let sampling = |wrap: TextureWrap, filter: TextureFilter| TextureOptions {
        sampler: SamplerOptions {
            filter,
            wrap_u: wrap,
            wrap_v: wrap,
        },
        ..Default::default()
    };

    let mut textures = vec![renderer.create_texture_with_options(
        "white",
        pixels(&white)?,
        TextureOptions::default(),
    )?];

    for (name, wrap, filter) in [
        (
            "checker clamp linear",
            TextureWrap::ClampToEdge,
            TextureFilter::Linear,
        ),
        (
            "checker repeat linear",
            TextureWrap::Repeat,
            TextureFilter::Linear,
        ),
        (
            "checker clamp nearest",
            TextureWrap::ClampToEdge,
            TextureFilter::Nearest,
        ),
        (
            "checker repeat nearest",
            TextureWrap::Repeat,
            TextureFilter::Nearest,
        ),
    ] {
        textures.push(renderer.create_texture_with_options(
            name,
            pixels(&checker)?,
            sampling(wrap, filter),
        )?);
    }

    // identical in every respect except the color space
    for (name, color_space) in [
        ("gray srgb", TextureColorSpace::Srgb),
        ("gray unorm", TextureColorSpace::Unorm),
    ] {
        textures.push(renderer.create_texture_with_options(
            name,
            pixels(&gray)?,
            TextureOptions {
                color_space,
                ..Default::default()
            },
        )?);
    }

    Ok(textures)
}

const TEXTURE_SIZE: u32 = 8;

fn pixels(bytes: &[u8]) -> eros::Result<RgbaPixels<'_>> {
    Ok(RgbaPixels::new(TEXTURE_SIZE, TEXTURE_SIZE, bytes)?)
}

fn solid_image(r: u8, g: u8, b: u8) -> Vec<u8> {
    [r, g, b, 255].repeat((TEXTURE_SIZE * TEXTURE_SIZE) as usize)
}

fn checker_image() -> Vec<u8> {
    const CELL: u32 = TEXTURE_SIZE / 2;

    let mut bytes = Vec::with_capacity((TEXTURE_SIZE * TEXTURE_SIZE * 4) as usize);
    for y in 0..TEXTURE_SIZE {
        for x in 0..TEXTURE_SIZE {
            bytes.extend_from_slice(if (x / CELL + y / CELL).is_multiple_of(2) {
                &[245, 245, 245, 255]
            } else {
                &[20, 20, 60, 255]
            });
        }
    }

    bytes
}

// --- camera and placement ---

const ORBIT_DEGREES_PER_SECOND: f32 = 20.0;
const FOV_Y_DEGREES: f32 = 45.0;

fn orbit_angle(elapsed: f32) -> f32 {
    elapsed * ORBIT_DEGREES_PER_SECOND.to_radians()
}

fn camera(orbit: f32, aspect_ratio: f32) -> (Mat4, Mat4) {
    let eye = Mat3::from_rotation_y(orbit) * Vec3::new(0.0, 2.2, 5.5);
    let view = look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
    let proj = directx::perspective(FOV_Y_DEGREES.to_radians(), aspect_ratio, 0.1, 20.0);

    (view, proj)
}

/// Places a unit-sized panel at its fixed spot on screen: build the placement
/// in view space (where the frustum's half extents at a given depth are just
/// trigonometry) and then lift it into world space with the inverse view. The
/// scale is uniform in both axes so a panel with equal half extents renders
/// square whatever the window's aspect ratio.
fn panel_model(inverse_view: Mat4, aspect_ratio: f32, panel: &Panel) -> Mat4 {
    let half_height = panel.depth * (FOV_Y_DEGREES.to_radians() * 0.5).tan();
    let half_width = half_height * aspect_ratio;

    let center = Vec3::new(
        panel.pos.x * half_height,
        panel.pos.y * half_height,
        -panel.depth,
    );
    // guard against a panel drifting off a very narrow window
    debug_assert!(
        (panel.pos.x.abs() + panel.half.x) * half_height <= half_width,
        "panel is off screen horizontally at this aspect ratio"
    );
    // depth scales with the height too, so the one panel that is a solid
    // (the cull-front cube) stays a cube instead of a box stretched at the
    // camera; the flat quads sit at z == 0 and don't care
    let scale = Vec3::new(
        panel.half.x * half_height,
        panel.half.y * half_height,
        panel.half.y * half_height,
    );

    inverse_view * Mat4::from_translation(center) * Mat4::from_scale(scale)
}

/// world placement and animation live here, not in the vertex data; the
/// shader rotates normals by the model matrix so lighting follows along
fn shape_models(elapsed: f32) -> [Mat4; 3] {
    let cube = Mat4::from_translation(Vec3::new(-2.2, 0.0, 0.0))
        * Mat4::from_rotation_y(elapsed * 40.0f32.to_radians());

    let pyramid = Mat4::from_translation(Vec3::new(2.2, 0.0, 0.0))
        * Mat4::from_rotation_y(elapsed * -60.0f32.to_radians());

    // spins in its own plane, then tilts so the orbiting camera never sees
    // it edge-on
    let disc = Mat4::from_rotation_x(20.0f32.to_radians())
        * Mat4::from_rotation_y(elapsed * 30.0f32.to_radians());

    [cube, pyramid, disc]
}

// --- geometry ---

/// Everything is concatenated into one vertex/index buffer, each object baked
/// centered at the origin in model space, CCW winding, flat per-face normals.
/// The append order must match `DRAWS`, which derives each draw's first index
/// as a running sum.
fn build_mesh() -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = vec![];
    let mut indices = vec![];

    build_cube(&mut vertices, &mut indices, 0.75);
    build_pyramid(&mut vertices, &mut indices);
    build_disc(&mut vertices, &mut indices);

    // the cull-front cube; a unit cube, scaled into place like the panels
    build_cube(&mut vertices, &mut indices, 1.0);

    // Every panel is the same unit quad — its on-screen size lives in the
    // model matrix (see `panel_model`), not here. Only the UVs differ.
    let unit_uv = (Vec2::ZERO, Vec2::ONE);
    // UVs that run a half tile past the edge in every direction, so clamp and
    // repeat cannot look the same
    let overhang_uv = (Vec2::splat(-0.5), Vec2::splat(1.5));

    // blend: wide backdrop, then the alpha and opaque panels over it
    build_panel(&mut vertices, &mut indices, unit_uv);
    build_panel(&mut vertices, &mut indices, unit_uv);
    build_panel(&mut vertices, &mut indices, unit_uv);

    // depth_write: two overlapping panels
    build_panel(&mut vertices, &mut indices, unit_uv);
    build_panel(&mut vertices, &mut indices, unit_uv);

    // wrap x filter row
    for _ in 0..4 {
        build_panel(&mut vertices, &mut indices, overhang_uv);
    }

    // color space pair
    build_panel(&mut vertices, &mut indices, unit_uv);
    build_panel(&mut vertices, &mut indices, unit_uv);

    (vertices, indices)
}

/// a std430 `Vertex`, whose float3 fields each pad to 16 bytes
fn vertex(position: Vec3, normal: Vec3, uv0: Vec2) -> Vertex {
    Vertex {
        position,
        _padding_0: [0; 4],
        normal,
        _padding_1: [0; 4],
        uv0,
        _padding_2: [0; 8],
    }
}

/// quad [p0, p1, p2, p3] in CCW order viewed from outside, with matching UVs
fn push_quad(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    corners: [Vec3; 4],
    normal: Vec3,
    uvs: [Vec2; 4],
) {
    let base = vertices.len() as u32;
    for (position, uv0) in corners.into_iter().zip(uvs) {
        vertices.push(vertex(position, normal, uv0));
    }
    indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn push_triangle(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>, corners: [Vec3; 3]) {
    let normal = (corners[1] - corners[0])
        .cross(corners[2] - corners[0])
        .normalize();
    let base = vertices.len() as u32;
    for position in corners {
        vertices.push(vertex(position, normal, Vec2::ZERO));
    }
    indices.extend([base, base + 1, base + 2]);
}

/// The unit quad that every test panel is drawn from: centered at the origin in
/// the xy plane facing +Z, corners at +/-1, 6 indices. `panel_model` does the
/// scaling and placing. `uv` spans the quad from its top-left to its
/// bottom-right, so values outside [0, 1] reach the sampler unmodified.
fn build_panel(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>, (uv_min, uv_max): (Vec2, Vec2)) {
    let corners = [
        Vec3::new(-1.0, -1.0, 0.0),
        Vec3::new(1.0, -1.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(-1.0, 1.0, 0.0),
    ];
    // v grows downward in image space, so the image's top edge lands on the
    // quad's top edge
    let uvs = [
        Vec2::new(uv_min.x, uv_max.y),
        Vec2::new(uv_max.x, uv_max.y),
        Vec2::new(uv_max.x, uv_min.y),
        Vec2::new(uv_min.x, uv_min.y),
    ];

    push_quad(vertices, indices, corners, Vec3::Z, uvs);
}

/// 24 vertices, 36 indices
fn build_cube(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>, h: f32) {
    let corner = |x: f32, y: f32, z: f32| Vec3::new(x, y, z) * h;

    let faces: [([Vec3; 4], Vec3); 6] = [
        // +Z
        (
            [
                corner(-1.0, -1.0, 1.0),
                corner(1.0, -1.0, 1.0),
                corner(1.0, 1.0, 1.0),
                corner(-1.0, 1.0, 1.0),
            ],
            Vec3::Z,
        ),
        // -Z
        (
            [
                corner(1.0, -1.0, -1.0),
                corner(-1.0, -1.0, -1.0),
                corner(-1.0, 1.0, -1.0),
                corner(1.0, 1.0, -1.0),
            ],
            Vec3::NEG_Z,
        ),
        // +X
        (
            [
                corner(1.0, -1.0, 1.0),
                corner(1.0, -1.0, -1.0),
                corner(1.0, 1.0, -1.0),
                corner(1.0, 1.0, 1.0),
            ],
            Vec3::X,
        ),
        // -X
        (
            [
                corner(-1.0, -1.0, -1.0),
                corner(-1.0, -1.0, 1.0),
                corner(-1.0, 1.0, 1.0),
                corner(-1.0, 1.0, -1.0),
            ],
            Vec3::NEG_X,
        ),
        // +Y
        (
            [
                corner(-1.0, 1.0, 1.0),
                corner(1.0, 1.0, 1.0),
                corner(1.0, 1.0, -1.0),
                corner(-1.0, 1.0, -1.0),
            ],
            Vec3::Y,
        ),
        // -Y
        (
            [
                corner(-1.0, -1.0, -1.0),
                corner(1.0, -1.0, -1.0),
                corner(1.0, -1.0, 1.0),
                corner(-1.0, -1.0, 1.0),
            ],
            Vec3::NEG_Y,
        ),
    ];

    for (corners, normal) in faces {
        push_quad(vertices, indices, corners, normal, [Vec2::ZERO; 4]);
    }
}

/// 16 vertices, 18 indices (4 sides + square base)
fn build_pyramid(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>) {
    let apex = Vec3::new(0.0, 0.9, 0.0);
    let base = [
        Vec3::new(-0.75, -0.6, 0.75),
        Vec3::new(0.75, -0.6, 0.75),
        Vec3::new(0.75, -0.6, -0.75),
        Vec3::new(-0.75, -0.6, -0.75),
    ];

    for i in 0..4 {
        push_triangle(vertices, indices, [base[i], base[(i + 1) % 4], apex]);
    }
    push_quad(
        vertices,
        indices,
        [base[0], base[3], base[2], base[1]],
        Vec3::NEG_Y,
        [Vec2::ZERO; 4],
    );
}

/// 20 vertices (center + 19 rim), 54 indices: 18 wedges laid out wedge-major
/// so the three 120° sectors are contiguous index ranges; flat in the xz
/// plane facing +Y (the tilt lives in the disc's model matrix)
fn build_disc(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>) {
    const WEDGES: u32 = 18;
    const RADIUS: f32 = 1.2;

    let normal = Vec3::Y;

    let base = vertices.len() as u32;
    vertices.push(vertex(Vec3::ZERO, normal, Vec2::ZERO));
    // 19 rim vertices: rim 18 duplicates rim 0's position so wedge 17 doesn't
    // need to wrap around
    for i in 0..=WEDGES {
        let angle = i as f32 / WEDGES as f32 * std::f32::consts::TAU;
        let position = Vec3::new(angle.cos(), 0.0, angle.sin()) * RADIUS;
        vertices.push(vertex(position, normal, Vec2::ZERO));
    }

    for i in 0..WEDGES {
        // (center, rim i+1, rim i) is CCW viewed from above (+Y)
        indices.extend([base, base + 1 + i + 1, base + 1 + i]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AC3: the derived ranges tile the whole index buffer in DRAWS order
    /// with the recorded pipeline associations.
    #[test]
    fn multi_mesh_draw_ranges_and_pipeline_order() {
        let ranges = draw_ranges();
        assert_eq!(ranges.len(), DRAWS.len());

        // every draw starts where the previous one ended, carries DRAWS'
        // index count, and uses DRAWS' pipeline
        let mut first = 0;
        for (i, &(count, pipeline)) in DRAWS.iter().enumerate() {
            assert_eq!(
                ranges[i],
                (first, count, pipeline),
                "draw {i} must keep DRAWS' range and pipeline association"
            );
            first += count;
        }

        // the ranges are contiguous and exactly cover the index buffer
        assert_eq!(first, INDEX_COUNT);

        // every association names a real pipeline spec
        let specs = pipeline_specs();
        for &(_, _, pipeline) in &ranges {
            assert!(pipeline < specs.len());
        }
    }

    /// AC2/AC3: the two cube draws share P_CUBE's pipeline and params buffer,
    /// so their frame inputs must be identical — including the current-frame
    /// animation — while every draw's tint still matches its pipeline's spec.
    #[test]
    fn multi_mesh_shared_cube_frame_inputs() {
        let specs = pipeline_specs();
        const ELAPSED: f32 = 1.25;
        const ASPECT: f32 = 1.75;

        let elements = frame_inputs(&specs, ELAPSED, ASPECT);

        // frame element i carries pipeline DRAWS[i].1's tint
        for (i, element) in elements.iter().enumerate() {
            assert_eq!(element.tint, specs[DRAWS[i].1].tint, "draw {i}");
        }

        // the two P_CUBE draws receive identical current-frame data
        assert_eq!(elements[0].mvp.model, elements[1].mvp.model);
        assert_eq!(elements[0].mvp.view, elements[1].mvp.view);
        assert_eq!(elements[0].mvp.proj, elements[1].mvp.proj);
        assert_eq!(elements[0].tint, elements[1].tint);

        // that shared value is the cube's current animation frame (computed
        // once, not re-sampled), and it differs from the pyramid's draw
        let models = shape_models(ELAPSED);
        assert_eq!(elements[0].mvp.model, models[CUBE]);
        assert_ne!(elements[0].mvp.model, models[PYRAMID]);

        // every element shares this frame's view/projection
        let (view, proj) = camera(orbit_angle(ELAPSED), ASPECT);
        for (i, element) in elements.iter().enumerate() {
            assert_eq!(element.mvp.view, view, "draw {i}");
            assert_eq!(element.mvp.proj, proj, "draw {i}");
        }

        // each element carries its own pipeline's current model matrix: shape
        // draws animate by elapsed time, panel draws are placed in view space
        let inverse_view = view.inverse();
        for (i, element) in elements.iter().enumerate() {
            let expected = match &specs[DRAWS[i].1].placement {
                Placement::Shape(shape) => models[*shape],
                Placement::Panel(panel) => panel_model(inverse_view, ASPECT, panel),
            };
            assert_eq!(element.mvp.model, expected, "draw {i}");
        }
    }
}
