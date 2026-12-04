//! Domain, ports, and application services. No camera, ONNX, filesystem, or YAML.

pub mod application;
pub mod domain;
pub mod ports;

pub use application::app::{TrueIdApp, TrueIdAppDeps};
pub use application::error::AppError;
pub use application::face::{FaceAuthenticator, FaceAuthenticatorDeps};
pub use application::streaming::{StreamLimits, StreamingPolicy};
pub use domain::error::DomainError;
pub use domain::{
    BoundingBox, ENROLLMENT_SCHEMA_VERSION, Embedding, EmbeddingError, EmbeddingSummary,
    EnrollmentRecord, FaceDetection, FaceLandmarks, Frame, FrameError, MethodId, MethodIdError,
    PixelFormat, StreamModality, UserId,
};
pub use ports::{
    AlignError, BiometricAuthenticator, CaptureError, DetectError, EmbeddingMatcher,
    EnrollmentStore, FaceAligner, FaceDetector, FaceEmbedError, FaceEmbedder, FacePoseEstimator,
    Health, HealthStatus, LivenessChecker, LivenessError, MethodError, NoopProgress, PoseError,
    Progress, StoreError, VideoSession, VideoSource,
};
