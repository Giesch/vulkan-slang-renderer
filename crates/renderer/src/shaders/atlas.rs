/// The generated `ShaderAtlas` struct: every shader entry in a crate, plus the
/// one slang source dir that they were all generated from.
///
/// A project has exactly one of these. `Game::run` reads `SHADERS_SOURCE_DIR`
/// off the type before the atlas exists, so the renderer can start watching
/// before any pipeline is created.
pub trait ShaderAtlasRoot {
    /// Absolute path to the slang source dir that this atlas was generated from
    /// (baked in with the consuming crate's manifest dir). Shader hot reload
    /// watches and recompiles from it when enabled.
    ///
    /// A `&str` rather than a `&Path` because `Path::new` is not a `const fn`.
    const SHADERS_SOURCE_DIR: &'static str;

    fn init() -> Self;
}

/// The atlas of a game whose pipelines are all created at runtime from
/// precompiled SPIR-V. No slang source dir exists, so nothing is watched.
pub struct NoAtlas;

impl ShaderAtlasRoot for NoAtlas {
    const SHADERS_SOURCE_DIR: &'static str = "";

    fn init() -> Self {
        Self
    }
}
