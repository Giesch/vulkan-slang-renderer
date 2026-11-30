//! Positive control: a `DynamicPush` pipeline handle converts into the
//! `PlainPipeline` binding of its own family, which is the only graph entry
//! point that accepts it.

#![allow(dead_code)]

use mltrs_renderer::renderer::pipeline::{
    Compute, DynamicPush, Graphics, GraphicsIndirect, PipelineHandle,
};
use mltrs_renderer::renderer::render_graph::plain::PlainPipeline;

fn bindings(
    graphics: &PipelineHandle<Graphics, DynamicPush>,
    indirect: &PipelineHandle<GraphicsIndirect, DynamicPush>,
    compute: &PipelineHandle<Compute, DynamicPush>,
) -> [PlainPipeline; 3] {
    [
        PlainPipeline::graphics(graphics),
        PlainPipeline::graphics_indirect(indirect),
        PlainPipeline::compute(compute),
    ]
}

fn main() {}
