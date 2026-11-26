//! Domain types: users, methods, frames, faces, embeddings, enrollments.
//!
//! No I/O. No ports. Application and adapters both depend on these.

pub mod embedding;
pub mod enrollment;
pub mod error;
pub mod face;
pub mod frame;
pub mod method;
pub mod templates;
pub mod user;

pub use embedding::{Embedding, EmbeddingSummary};
pub use enrollment::{ENROLLMENT_SCHEMA_VERSION, EnrollmentRecord};
pub use face::{BoundingBox, FaceDetection, FaceLandmarks};
pub use frame::{Frame, FrameError, PixelFormat, StreamModality};
pub use method::{MethodId, MethodIdError};
pub use templates::{PipelineFingerprint, TEMPLATE_SCHEMA_VERSION, TemplateBundle};
pub use user::UserId;
