//! Domain types. No I/O. No ports.

pub mod embedding;
pub mod enrollment;
pub mod error;
pub mod face;
pub mod frame;
pub mod method;
pub mod user;

pub use embedding::{Embedding, EmbeddingError, EmbeddingSummary};
pub use enrollment::{ENROLLMENT_SCHEMA_VERSION, EnrollmentRecord};
pub use face::{BoundingBox, FaceDetection, FaceLandmarks};
pub use frame::{Frame, FrameError, PixelFormat, StreamModality};
pub use method::{MethodId, MethodIdError};
pub use user::UserId;
