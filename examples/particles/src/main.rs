use std::time::Instant;

mod generated;

use glam::{Vec2, Vec4};

use mltrs::game::*;
use mltrs::renderer::{
    ComputeNode, DrawError, DrawNode, FrameRenderer, GpuUpdatedBufferHandle, GpuUpdatedSlot,
    PreparedRenderGraph, RenderGraph, Renderer, ResourcePlanner, UniformBufferHandle,
    render_graph::{dispatch, draw_vertex_count},
};

use crate::generated::shader_atlas::ShaderAtlas;
use crate::generated::shader_atlas::particle_render;
use crate::generated::shader_atlas::particle_update_compute;
use crate::generated::shader_atlas::particles;

fn main() -> eros::Result<()> {
    Particles::run()
}

const NUM_PARTICLES: u32 = 4096;

type ParticlesGraph = PreparedRenderGraph<(
    ComputeNode<particle_update_compute::SimParams>,
    DrawNode<particle_render::RenderParams>,
)>;

struct Particles {
    last_frame: Instant,
    graph: ParticlesGraph,
    _particle_buffer: GpuUpdatedBufferHandle<particles::Particle>,
    _sim_params_buffer: UniformBufferHandle<particle_update_compute::SimParams>,
    _render_params_buffer: UniformBufferHandle<particle_render::RenderParams>,
}

impl Game for Particles {
    type EditState = ();
    type Atlas = ShaderAtlas;

    fn window_title() -> &'static str {
        "Particles"
    }

    fn initial_window_size() -> (u32, u32) {
        (800, 800)
    }

    fn setup(renderer: &mut Renderer, shaders: ShaderAtlas) -> eros::Result<Self>
    where
        Self: Sized,
    {
        let initial_particles = create_initial_particles();

        let mut particle_buffer =
            renderer.create_gpu_updated_buffer::<particles::Particle>(NUM_PARTICLES)?;

        let sim_params_buffer =
            renderer.create_uniform_buffer::<particle_update_compute::SimParams>()?;

        let render_params_buffer =
            renderer.create_uniform_buffer::<particle_render::RenderParams>()?;

        renderer.write_gpu_updated_all_frames(&mut particle_buffer, &initial_particles);

        let compute_resources = particle_update_compute::Resources {
            sim_params_buffer: &sim_params_buffer,
        };
        let compute_config = shaders
            .particle_update_compute
            .pipeline_config(compute_resources);
        let compute_pipeline = renderer.create_compute_pipeline(compute_config)?;

        let render_resources = particle_render::Resources {
            render_params_buffer: &render_params_buffer,
        };
        let render_config = shaders.particle_render.pipeline_config(render_resources);
        let render_pipeline = renderer.create_pipeline(render_config)?;

        let workgroup_size = particle_update_compute::WORKGROUP_SIZE[0];
        let workgroup_count = NUM_PARTICLES.div_ceil(workgroup_size);
        let vertex_count = NUM_PARTICLES * 6; // 6 vertices per particle quad

        let particles = GpuUpdatedSlot::from(&particle_buffer);

        let graph = RenderGraph::new(
            ResourcePlanner::new(),
            (
                dispatch(
                    &compute_pipeline,
                    &sim_params_buffer,
                    [workgroup_count, 1, 1],
                )
                .with_param_bindings(particle_update_compute::SimParamsBindings {
                    particles_in: particles.previous(),
                    particles_out: particles.current(),
                }),
                draw_vertex_count(
                    &render_pipeline,
                    &render_params_buffer,
                    vertex_count,
                    particle_render::RenderParamsBindings {
                        particles: particles.current().into(),
                    },
                ),
            ),
        )?
        .prepare(renderer)?;

        let last_frame = Instant::now();

        Ok(Self {
            last_frame,
            graph,
            _particle_buffer: particle_buffer,
            _sim_params_buffer: sim_params_buffer,
            _render_params_buffer: render_params_buffer,
        })
    }

    fn draw(&mut self, renderer: FrameRenderer) -> Result<(), DrawError> {
        let now = Instant::now();
        let delta_time = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;

        self.graph.execute(
            renderer,
            &(
                particle_update_compute::SimParamsData { delta_time },
                particle_render::RenderParamsData {
                    particle_count: NUM_PARTICLES,
                },
            ),
        )
    }
}

fn create_initial_particles() -> Vec<particles::Particle> {
    let mut particles = Vec::with_capacity(NUM_PARTICLES as usize);

    for i in 0..NUM_PARTICLES {
        let t = i as f32 / NUM_PARTICLES as f32;
        let angle = t * std::f32::consts::TAU * 4.0;
        let radius = t * 0.5;

        let position = Vec2::new(angle.cos() * radius, angle.sin() * radius);

        // Tangential velocity for spiral motion
        let speed = 0.1 + t * 0.3;
        let velocity = Vec2::new(-angle.sin() * speed, angle.cos() * speed);

        // Color: cycle through hues
        let hue = t * 6.0;
        let color = hue_to_rgb(hue);

        particles.push(particles::Particle {
            position,
            velocity,
            color,
        });
    }

    particles
}

fn hue_to_rgb(hue: f32) -> Vec4 {
    let h = hue % 6.0;
    let f = h - h.floor();

    let (r, g, b) = match h.floor() as u32 {
        0 => (1.0, f, 0.0),
        1 => (1.0 - f, 1.0, 0.0),
        2 => (0.0, 1.0, f),
        3 => (0.0, 1.0 - f, 1.0),
        4 => (f, 0.0, 1.0),
        _ => (1.0, 0.0, 1.0 - f),
    };

    Vec4::new(r, g, b, 1.0)
}
