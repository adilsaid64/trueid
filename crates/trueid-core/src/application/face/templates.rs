use crate::domain::StreamModality;

/// Capture + embed identity for a face enrollment.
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

    pub fn token(&self) -> String {
        format!(
            "{}\u{1e}{}\u{1e}{}",
            self.embedder_id,
            self.modality.as_str(),
            self.embedding_dim
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_includes_model_modality_and_dim() {
        let a = PipelineFingerprint::new("onnx:a", StreamModality::Rgb, 512);
        let same = PipelineFingerprint::new("onnx:a", StreamModality::Rgb, 512);
        let other_model = PipelineFingerprint::new("onnx:b", StreamModality::Rgb, 512);
        let other_modality = PipelineFingerprint::new("onnx:a", StreamModality::Ir, 512);
        let other_dim = PipelineFingerprint::new("onnx:a", StreamModality::Rgb, 256);
        assert_eq!(a.token(), same.token());
        assert_ne!(a.token(), other_model.token());
        assert_ne!(a.token(), other_modality.token());
        assert_ne!(a.token(), other_dim.token());
    }
}
