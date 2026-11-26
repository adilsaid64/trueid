use thiserror::Error;

use crate::domain::error::DomainError;
use crate::ports::{MethodError, StoreError};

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
    Store(#[from] StoreError),

    /// Failure reported by the selected method. `code` is defined by that method.
    #[error("{message}")]
    Method { code: &'static str, message: String },
}

impl AppError {
    pub fn from_method(err: MethodError) -> Self {
        match err.code() {
            "busy" => Self::Busy,
            code => Self::Method {
                code,
                message: err.to_string(),
            },
        }
    }

    /// Stable machine-readable code for IPC / PAM.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Domain(DomainError::NoEnrolledTemplate) => "no_enrollment",
            Self::Domain(DomainError::AlreadyEnrolled) => "already_enrolled",
            Self::Domain(DomainError::NoUsableFaceInCapture) => "no_usable_face",
            Self::Domain(DomainError::EmbeddingAggregationFailed) => "embed_aggregate",
            Self::Domain(DomainError::LegacyTemplatesRequireReenroll) => "legacy_templates",
            Self::Domain(DomainError::PipelineMismatch(_)) => "pipeline_mismatch",
            Self::Domain(DomainError::UnknownMethod(_)) => "unknown_method",
            Self::Unhealthy(_) => "unhealthy",
            Self::Busy => "busy",
            Self::InvalidConfig(_) => "invalid_config",
            Self::Store(_) => "store",
            Self::Method { code, .. } => code,
        }
    }
}
