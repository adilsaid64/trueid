use thiserror::Error;

use crate::domain::{EnrollmentRecord, MethodId};
use crate::ports::health::HealthStatus;
use crate::ports::progress::Progress;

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

/// One named biometric strategy. Sample types and match policy stay inside the impl.
pub trait BiometricAuthenticator: Send + Sync {
    fn id(&self) -> &MethodId;

    /// Compatibility token stamped onto enrollments this method produces.
    fn pipeline_id(&self) -> &str;

    fn health(&self) -> HealthStatus;

    /// Capture a new sample. `existing` is `Some` when appending to an enrollment.
    /// Returns the method-private payload; the app stamps method and pipeline ids.
    fn capture(
        &self,
        existing: Option<&EnrollmentRecord>,
        progress: &dyn Progress,
    ) -> Result<Vec<u8>, MethodError>;

    fn verify(
        &self,
        enrolled: &EnrollmentRecord,
        progress: &dyn Progress,
    ) -> Result<bool, MethodError>;
}
