use crate::domain::{Embedding, StreamModality};

/// Identifies the capture and embed pipeline that produced a face template.
///
/// Verify and add-template refuse enrollments whose token does not match the
/// live pipeline, so a model swap cannot silently change who matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineFingerprint {
    pub embedder_id: String,
    pub modality: StreamModality,
    pub embedding_dim: usize,
}

impl PipelineFingerprint {
    pub fn new(
        embedder_id: impl Into<String>,
        modality: StreamModality,
        embedding_dim: usize,
    ) -> Self {
        Self {
            embedder_id: embedder_id.into(),
            modality,
            embedding_dim,
        }
    }

    /// Opaque token stored on an enrollment. Equality is the compatibility check.
    pub fn token(&self) -> String {
        format!(
            "{}\u{1e}{}\u{1e}{}",
            self.embedder_id,
            self.modality.as_str(),
            self.embedding_dim
        )
    }
}

/// Embeddings captured for one face enrollment.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateBundle {
    pub pipeline: PipelineFingerprint,
    pub templates: Vec<Embedding>,
}

impl TemplateBundle {
    pub fn new(pipeline: PipelineFingerprint) -> Self {
        Self {
            pipeline,
            templates: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatible_requires_all_fields() {
        let a = PipelineFingerprint::new("onnx:a", StreamModality::Rgb, 512);
        let b = PipelineFingerprint::new("onnx:a", StreamModality::Rgb, 512);
        let different_model = PipelineFingerprint::new("onnx:b", StreamModality::Rgb, 512);
        let different_modality = PipelineFingerprint::new("onnx:a", StreamModality::Ir, 512);
        assert_eq!(a.token(), b.token());
        assert_ne!(a.token(), different_model.token());
        assert_ne!(a.token(), different_modality.token());
    }
}
