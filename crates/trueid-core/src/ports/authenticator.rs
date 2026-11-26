use thiserror::Error;

use crate::domain::{EnrollmentRecord, MethodId};
use crate::ports::health::HealthStatus;
use crate::ports::progress::Progress;

/// How a capture relates to an enrollment that may already exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureIntent {
    /// First enrollment. The application calls this only when no record is stored.
    Create,
    /// Add another sample. The application calls this only with a compatible record.
    Append,
}

/// Failure raised by one [`BiometricAuthenticator`].
///
/// `code` is a stable string the IPC layer maps. The application forwards it
/// and does not grow a variant per biometric.
#[derive(Debug, Error)]
#[error("{message}")]
pub struct MethodError {
    code: &'static str,
    message: String,
}

impl MethodError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }
}

/// One named biometric strategy.
///
/// The application picks an implementation, then calls capture or verify.
/// Matching policy and sample types stay inside the implementation.
pub trait BiometricAuthenticator: Send + Sync {
    fn id(&self) -> &MethodId;

    /// Compatibility token stamped onto enrollments this method produces.
    fn pipeline_id(&self) -> &str;

    fn health(&self) -> HealthStatus;

    /// Returns the method-private payload. The application stamps method id and pipeline id.
    fn capture(
        &self,
        existing: Option<&EnrollmentRecord>,
        intent: CaptureIntent,
        progress: &dyn Progress,
    ) -> Result<Vec<u8>, MethodError>;

    fn verify(
        &self,
        enrolled: &EnrollmentRecord,
        progress: &dyn Progress,
    ) -> Result<bool, MethodError>;
}
