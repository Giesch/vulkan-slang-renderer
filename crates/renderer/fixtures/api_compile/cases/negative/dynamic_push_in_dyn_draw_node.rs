//! Negative control: `DynDrawNode` stages no push constants, so it takes only
//! `NoPush` keys and rejects a `DynamicPush` pipeline handle.

#![allow(dead_code)]

use mltrs_renderer::renderer::pipeline::{DynamicPush, Graphics, PipelineHandle};
use mltrs_renderer::renderer::render_graph::DynDrawNode;
use mltrs_renderer::renderer::{UniformBufferHandle, UniformBytes};

fn wrong(
    pipeline: &PipelineHandle<Graphics, DynamicPush>,
    uniform: &UniformBufferHandle<UniformBytes>,
) {
    let _ = DynDrawNode::vertex_count(pipeline, uniform, 16, 3);
}

fn main() {}
