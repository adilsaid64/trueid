use thiserror::Error;

use crate::domain::error::DomainError;
use crate::ports::{
    AlignError, CaptureError, DetectError, FaceEmbedError, LivenessError, MethodError, PoseError,
};

/// Failures inside the face strategy. Converted to [`MethodError`] at the boundary.
#[derive(Debug, Error)]
pub enum FaceError {
    #[error(transparent)]
    Domain(#[from] DomainError),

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
    Embed(#[from] FaceEmbedError),
}

impl From<CaptureError> for FaceError {
    fn from(err: CaptureError) -> Self {
        Self::Capture(err)
    }
}

impl FaceError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Domain(DomainError::NoEnrolledTemplate) => "no_enrollment",
            Self::Domain(DomainError::AlreadyEnrolled) => "already_enrolled",
            Self::Domain(DomainError::NoUsableFaceInCapture) => "no_usable_face",
            Self::Domain(DomainError::EmbeddingAggregationFailed) => "embed_aggregate",
            Self::Domain(DomainError::LegacyTemplatesRequireReenroll) => "legacy_templates",
            Self::Domain(DomainError::PipelineMismatch(_)) => "pipeline_mismatch",
            Self::Domain(DomainError::UnknownMethod(_)) => "unknown_method",
            Self::Capture(CaptureError::Busy) => "busy",
            Self::Capture(_) => "capture",
            Self::Detect(_) => "detect",
            Self::Align(_) => "align",
            Self::Liveness(LivenessError::NotLive) => "not_live",
            Self::Liveness(_) => "liveness",
            Self::Pose(PoseError::NotFrontal) => "not_frontal",
            Self::Pose(_) => "pose",
            Self::Embed(_) => "embed",
        }
    }

    pub fn into_method(self) -> MethodError {
        let code = self.code();
        MethodError::new(code, self.to_string())
    }
}
