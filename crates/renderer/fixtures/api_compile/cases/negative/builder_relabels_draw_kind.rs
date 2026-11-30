//! Negative control: `PipelineConfigBuilder::build` keeps the shader's
//! draw-call kind. A builder holding an indirect mesh's
//! `RuntimeShader<GraphicsIndirect, _>` cannot produce a `Graphics` config.

#![allow(dead_code)]

use mltrs_renderer::renderer::pipeline::{Graphics, NoPush, PipelineConfig, PipelineConfigBuilder};

use render_graph_api_checks::generated::shader_atlas::indirect_mesh;

fn wrong(shader: &indirect_mesh::Shader) {
    let _config: PipelineConfig<'_, Graphics, NoPush> = PipelineConfigBuilder {
        shader: shader.shader.clone(),
        texture_handles: vec![],
        uniform_buffer_handles: vec![],
        storage_texture_handles: vec![],
    }
    .build();
}

fn main() {}
