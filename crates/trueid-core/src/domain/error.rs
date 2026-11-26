use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("no enrollment for this user and method")]
    NoEnrollment,

    #[error("user already enrolled for this method")]
    AlreadyEnrolled,

    #[error("pipeline mismatch: {0}")]
    PipelineMismatch(String),

    #[error("unknown authentication method `{0}`")]
    UnknownMethod(String),
}
