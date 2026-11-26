use super::MethodId;

/// On-disk schema for an [`EnrollmentRecord`]. Bump when the JSON envelope changes.
pub const ENROLLMENT_SCHEMA_VERSION: u32 = 2;

/// Opaque enrollment for one user and one method.
///
/// `payload` belongs to the method that produced it. The application stores and
/// returns the bytes without interpreting them. `pipeline_id` is the method's
/// compatibility token; a different live pipeline refuses the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrollmentRecord {
    pub method_id: MethodId,
    pub pipeline_id: String,
    pub payload: Vec<u8>,
}
