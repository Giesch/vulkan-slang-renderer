//! Selects a graphics pipeline's draw kind from shader reflection.
//!
//! Because `RuntimeShader::new` validates the vertex entry point against the
//! draw kind only in debug builds, the host derives the draw kind from
//! reflection instead of trusting the Roc-declared `PipelineKind`. The
//! declared kind is still used in the graph description for draw validation,
//! so the host verifies in every build that the two match.

use mltrs_render_graph::plain::PipelineKind;

/// Draw kind for a host graphics pipeline, covering the two graphics variants
/// of `PipelineKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsDrawKind {
    /// Direct draws (`PipelineKind::Graphics`).
    Direct,
    /// Indirect draws (`PipelineKind::GraphicsIndirect`).
    Indirect,
}

impl GraphicsDrawKind {
    fn pipeline_kind(self) -> PipelineKind {
        match self {
            GraphicsDrawKind::Direct => PipelineKind::Graphics,
            GraphicsDrawKind::Indirect => PipelineKind::GraphicsIndirect,
        }
    }
}

/// Returns `GraphicsDrawKind::Indirect` when the vertex entry point reads
/// `SV_DrawIndex`, and `GraphicsDrawKind::Direct` otherwise.
///
/// Returns an error if `declared_kind` does not match the reflected
/// `PipelineKind`.
pub fn graphics_draw_kind(
    declared_kind: PipelineKind,
    declares_draw_index: bool,
) -> anyhow::Result<GraphicsDrawKind> {
    let draw_kind = if declares_draw_index {
        GraphicsDrawKind::Indirect
    } else {
        GraphicsDrawKind::Direct
    };
    let reflected_kind = draw_kind.pipeline_kind();

    anyhow::ensure!(
        declared_kind == reflected_kind,
        "pipeline is declared as {declared_kind:?}, but its vertex entry point {} SV_DrawIndex, \
         making it a {reflected_kind:?} pipeline; regenerate stale Roc shader modules with \
         `mltrs shaders compile`",
        if declares_draw_index {
            "reads"
        } else {
            "does not read"
        },
    );

    Ok(draw_kind)
}

#[cfg(test)]
mod tests {
    use super::{GraphicsDrawKind, PipelineKind, graphics_draw_kind};

    #[test]
    fn graphics_draw_kind_follows_the_shader() {
        assert_eq!(
            graphics_draw_kind(PipelineKind::Graphics, false).unwrap(),
            GraphicsDrawKind::Direct
        );
        assert_eq!(
            graphics_draw_kind(PipelineKind::GraphicsIndirect, true).unwrap(),
            GraphicsDrawKind::Indirect
        );
    }

    #[test]
    fn graphics_draw_kind_rejects_a_declared_kind_the_shader_disagrees_with() {
        let error = graphics_draw_kind(PipelineKind::GraphicsIndirect, false)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("does not read SV_DrawIndex") && error.contains("Graphics pipeline"),
            "{error}"
        );

        let error = graphics_draw_kind(PipelineKind::Graphics, true)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("reads SV_DrawIndex") && error.contains("GraphicsIndirect pipeline"),
            "{error}"
        );

        assert!(graphics_draw_kind(PipelineKind::Compute, false).is_err());
        assert!(graphics_draw_kind(PipelineKind::Compute, true).is_err());
    }
}
