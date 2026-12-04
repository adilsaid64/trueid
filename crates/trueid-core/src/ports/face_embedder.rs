use thiserror::Error;

use crate::domain::{Embedding, Frame};

#[derive(Debug, Error)]
pub enum FaceEmbedError {
    #[error("{0}")]
    Failed(String),
}

pub trait FaceEmbedder: Send + Sync {
    fn embed(&self, frame: &Frame) -> Result<Embedding, FaceEmbedError>;

    /// Stable id stored with templates (e.g. `onnx:face_embedding.onnx:<content-hash>`).
    fn embedder_id(&self) -> &str;

    /// Output embedding length; required so enroll can stamp the pipeline fingerprint.
    fn embedding_dim(&self) -> usize;
}
