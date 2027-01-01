pub mod particle_render;
pub mod particle_update_compute;
pub mod particles;

use ::mltrs::shaders::atlas::ShaderAtlasRoot;

pub struct ShaderAtlas {
    pub particle_render: particle_render::Shader,
    pub particle_update_compute: particle_update_compute::Shader,
}

impl ShaderAtlasRoot for ShaderAtlas {
    const SHADERS_SOURCE_DIR: &'static str = concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/source");

    fn init() -> Self {
        Self {
            particle_render: particle_render::Shader::init(),
            particle_update_compute: particle_update_compute::Shader::init(),
        }
    }
}
