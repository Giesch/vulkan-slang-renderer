//! Negative case for P2.1: a wrong buffer element type must not compile.
//!
//! Identical to `cases/positive/right_buffer_element_type.rs` except that the
//! read-write pointer field `particles_out` takes the `OtherElement` buffer
//! instead of the `Particle` buffer.

#![allow(dead_code)]

use mltrs_renderer::renderer::pipeline::{Compute, NoPush, PipelineHandle};
use mltrs_renderer::renderer::render_graph::{
    ComputeNode, ComputePipelineKey, GpuUpdatedSlot, dispatch,
};
use mltrs_renderer::renderer::{GpuUpdatedBufferHandle, UniformBufferHandle};

use render_graph_api_checks::generated::shader_atlas::other_compute::{
    OtherParams, OtherParamsBindings,
};
use render_graph_api_checks::generated::shader_atlas::particles::{OtherElement, Particle};
use render_graph_api_checks::generated::shader_atlas::sim_compute::{SimParams, SimParamsBindings};

fn nodes(
    sim_pipeline: &PipelineHandle<Compute, NoPush>,
    sim_params: &UniformBufferHandle<SimParams>,
    particles: &GpuUpdatedBufferHandle<Particle>,
    other_pipeline: &PipelineHandle<Compute, NoPush>,
    other_params: &UniformBufferHandle<OtherParams>,
    others: &GpuUpdatedBufferHandle<OtherElement>,
) -> (ComputeNode<SimParams>, ComputeNode<OtherParams>) {
    let sim_pipeline_key = ComputePipelineKey::from(sim_pipeline);
    let other_pipeline_key = ComputePipelineKey::from(other_pipeline);

    let slots = GpuUpdatedSlot::from(particles);
    let other_slots = GpuUpdatedSlot::from(others);

    (
        dispatch(sim_pipeline_key, sim_params, [1, 1, 1]).with_param_bindings(SimParamsBindings {
            particles_in: slots.previous(),
            particles_out: other_slots.current(),
        }),
        dispatch(other_pipeline_key, other_params, [1, 1, 1]).with_param_bindings(
            OtherParamsBindings {
                items: other_slots.current(),
            },
        ),
    )
}

fn main() {}
