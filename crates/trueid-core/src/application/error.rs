use thiserror::Error;

use crate::domain::error::DomainError;
use crate::ports::{
    AlignError, CaptureError, DetectError, FaceEmbedError, LivenessError, PoseError, StoreError,
};

#[derive(Debug, Error)]
pub enum AppError {
    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error("daemon is not healthy: {0}")]
    Unhealthy(&'static str),

    #[error("resource busy")]
    Busy,

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error(transparent)]
    Capture(CaptureError),

    #[error(transparent)]
    Detect(#[from] DetectError),

    #[error(transparent)]
    Align(#[from] AlignError),

    #[error(transparent)]
    Liveness(#[from] LivenessError),

    #[error(transparent)]
    Pose(#[from] PoseError),

    #[error(transparent)]
    FaceEmbed(#[from] FaceEmbedError),

    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<CaptureError> for AppError {
    fn from(err: CaptureError) -> Self {
        match err {
            CaptureError::Busy => Self::Busy,
            other => Self::Capture(other),
        }
    }
}

impl AppError {
    /// Stable machine-readable code for IPC / PAM.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Domain(DomainError::NoEnrolledTemplate) => "no_enrollment",
            Self::Domain(DomainError::AlreadyEnrolled) => "already_enrolled",
            Self::Domain(DomainError::NoUsableFaceInCapture) => "no_usable_face",
            Self::Domain(DomainError::EmbeddingAggregationFailed) => "embed_aggregate",
            Self::Domain(DomainError::LegacyTemplatesRequireReenroll) => "legacy_templates",
            Self::Domain(DomainError::PipelineMismatch(_)) => "pipeline_mismatch",
            Self::Unhealthy(_) => "unhealthy",
            Self::Busy => "busy",
            Self::InvalidConfig(_) => "invalid_config",
            Self::Capture(_) => "capture",
            Self::Detect(_) => "detect",
            Self::Align(_) => "align",
            Self::Liveness(LivenessError::NotLive) => "not_live",
            Self::Liveness(_) => "liveness",
            Self::Pose(PoseError::NotFrontal) => "not_frontal",
            Self::Pose(_) => "pose",
            Self::FaceEmbed(_) => "embed",
            Self::Store(_) => "store",
        }
    }
}
