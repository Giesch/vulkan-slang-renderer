//! Negative control: a `DynamicPush` pipeline's push payloads are checked at
//! runtime by `PlainRenderGraph` and frame submission, so its handle cannot
//! drive a typed draw node.

#![allow(dead_code)]

use mltrs_renderer::renderer::pipeline::{DynamicPush, Graphics, PipelineHandle};
use mltrs_renderer::renderer::render_graph::{SingletonSlot, draw_vertex_count};
use mltrs_renderer::renderer::{SingletonBufferHandle, UniformBufferHandle};

use render_graph_api_checks::generated::shader_atlas::mesh::{
    MeshParams, MeshParamsBindings, MeshVertex,
};

fn wrong(
    pipeline: &PipelineHandle<Graphics, DynamicPush>,
    params: &UniformBufferHandle<MeshParams>,
    vertices: &SingletonBufferHandle<MeshVertex>,
) {
    let bindings = MeshParamsBindings {
        vertices: SingletonSlot::from(vertices).addr(),
    };
    let _ = draw_vertex_count(pipeline, params, 3, bindings);
}

fn main() {}
