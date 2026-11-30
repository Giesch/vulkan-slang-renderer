//! Negative control: `ComputePipelineConfigBuilder::build` keeps the shader's
//! push slot. A builder holding a push shader's
//! `RuntimeComputeShader<PushBlock<ScalePush>>` cannot produce a `NoPush`
//! config.

#![allow(dead_code)]

use mltrs_renderer::renderer::pipeline::{
    ComputePipelineConfig, ComputePipelineConfigBuilder, NoPush,
};

use render_graph_api_checks::generated::shader_atlas::push_compute;

fn wrong(shader: &push_compute::Shader) {
    let _config: ComputePipelineConfig<'_, NoPush> = ComputePipelineConfigBuilder {
        shader: shader.shader.clone(),
        texture_handles: vec![],
        uniform_buffer_handles: vec![],
        storage_texture_handles: vec![],
    }
    .build();
}

fn main() {}
