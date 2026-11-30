//! Negative control: a picking pipeline takes a `NoPush` config, so a
//! `DynamicPush` config cannot create one.

#![allow(dead_code)]

use mltrs_renderer::renderer::Renderer;
use mltrs_renderer::renderer::pipeline::{DynamicPush, Graphics, PipelineConfig};

fn wrong(renderer: &mut Renderer, config: PipelineConfig<'_, Graphics, DynamicPush>) {
    let _ = renderer.create_picking_pipeline(config);
}

fn main() {}
