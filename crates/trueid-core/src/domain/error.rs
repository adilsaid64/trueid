use thiserror::Error;

/// Failures the application decides, independent of which biometric ran.
#[derive(Debug, Error)]
pub enum DomainError {
    #[error("no enrolled template for this user")]
    NoEnrolledTemplate,

    #[error("user already has an enrolled template")]
    AlreadyEnrolled,

    /// Live pipeline token does not match the token stored with the enrollment.
    #[error("template pipeline mismatch: {0}")]
    PipelineMismatch(String),

    /// The requested method is not registered on this daemon.
    #[error("unknown authentication method `{0}`")]
    UnknownMethod(String),
}
