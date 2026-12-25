//! Negative control: direct `FrameRenderer` draws take typed push slots, so a
//! `DynamicPush` pipeline handle cannot be queued there.

#![allow(dead_code)]

use mltrs_renderer::renderer::FrameRenderer;
use mltrs_renderer::renderer::pipeline::{DynamicPush, Graphics, PipelineHandle};

fn wrong(frame: &mut FrameRenderer<'_>, pipeline: &PipelineHandle<Graphics, DynamicPush>) {
    frame.queue_draw_vertex_count(pipeline, 3);
}

fn main() {}
