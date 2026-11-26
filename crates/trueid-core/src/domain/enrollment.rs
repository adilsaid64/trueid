use super::MethodId;

/// Bump when the on-disk enrollment envelope changes.
pub const ENROLLMENT_SCHEMA_VERSION: u32 = 2;

/// Opaque enrollment for one user and one method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrollmentRecord {
    pub method_id: MethodId,
    pub pipeline_id: String,
    pub payload: Vec<u8>,
}
