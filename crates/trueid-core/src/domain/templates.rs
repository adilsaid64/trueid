use super::{Embedding, StreamModality};

/// On-disk / in-memory schema for [`TemplateBundle`]. Bump when JSON shape changes.
pub const TEMPLATE_SCHEMA_VERSION: u32 = 1;

/// Identifies the capture + embed pipeline that produced a template.
///
/// Verify and add-template refuse bundles that do not match the live daemon
/// pipeline so a model swap cannot silently break (or weaken) matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineFingerprint {
    /// Stable id for the embedder (e.g. `onnx:face_embedding.onnx`, `mock:const`).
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

    pub fn compatible_with(&self, other: &Self) -> bool {
        self.embedder_id == other.embedder_id
            && self.modality == other.modality
            && self.embedding_dim == other.embedding_dim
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

/// All probe templates for one user (from the active camera stream at enrollment time).
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateBundle {
    pub schema_version: u32,
    /// `None` only for legacy files written before schema v1.
    pub pipeline: Option<PipelineFingerprint>,
    pub templates: Vec<Embedding>,
}

impl TemplateBundle {
    pub fn empty() -> Self {
        Self {
            schema_version: TEMPLATE_SCHEMA_VERSION,
            pipeline: None,
            templates: Vec::new(),
        }
    }

    pub fn with_pipeline(pipeline: PipelineFingerprint) -> Self {
        Self {
            schema_version: TEMPLATE_SCHEMA_VERSION,
            pipeline: Some(pipeline),
            templates: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.templates.is_empty()
    }

    /// Legacy on-disk templates written before pipeline fingerprints existed.
    pub fn legacy(templates: Vec<Embedding>) -> Self {
        Self {
            schema_version: 0,
            pipeline: None,
            templates,
        }
    }
}

impl Default for TemplateBundle {
    fn default() -> Self {
        Self::empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatible_requires_all_fields() {
        let a = PipelineFingerprint::new("onnx:a", StreamModality::Rgb, 512);
        let b = PipelineFingerprint::new("onnx:a", StreamModality::Rgb, 512);
        let c = PipelineFingerprint::new("onnx:b", StreamModality::Rgb, 512);
        assert!(a.compatible_with(&b));
        assert!(!a.compatible_with(&c));
    }
}
