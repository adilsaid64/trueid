use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("no enrolled template for this user")]
    NoEnrolledTemplate,

    #[error("user already has an enrolled template")]
    AlreadyEnrolled,

    #[error("could not average embeddings")]
    EmbeddingAggregationFailed,

    #[error("no face passed the pipeline in this capture")]
    NoUsableFaceInCapture,

    /// Stored templates were written by an older daemon with no pipeline id.
    #[error(
        "enrolled templates have no pipeline fingerprint; re-enroll after upgrading the daemon"
    )]
    LegacyTemplatesRequireReenroll,

    /// Live embedder/modality/dim does not match what produced the stored templates.
    #[error("template pipeline mismatch: {0}")]
    PipelineMismatch(String),

    /// The requested method is not registered on this daemon.
    #[error("unknown authentication method `{0}`")]
    UnknownMethod(String),
}
