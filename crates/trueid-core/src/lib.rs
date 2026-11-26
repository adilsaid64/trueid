//! Hexagon interior: domain types, outbound ports, and application services.
//!
//! This crate has no camera, ONNX, filesystem, or YAML dependencies.
//! The daemon injects outbound adapters and biometric methods via [`TrueIdAppDeps`].
//! Driving adapters (CLI, PAM, Unix IPC) call [`TrueIdApp`] methods.

pub mod application;
pub mod domain;
pub mod ports;

pub use application::app::{TrueIdApp, TrueIdAppDeps};
pub use application::error::AppError;
pub use application::face::{
    FaceAuthenticator, FaceAuthenticatorDeps, enrollment_from_legacy_bundle,
};
pub use application::progress::{NoopProgress, Progress};
pub use application::streaming::{StreamLimits, StreamingPolicy};
pub use application::verification_decision::{BurstVerificationOutcome, VerificationDecider};
pub use domain::error::DomainError;
pub use domain::{
    BoundingBox, ENROLLMENT_SCHEMA_VERSION, Embedding, EmbeddingSummary, EnrollmentRecord,
    FaceDetection, FaceLandmarks, Frame, FrameError, MethodId, MethodIdError, PipelineFingerprint,
    PixelFormat, StreamModality, TEMPLATE_SCHEMA_VERSION, TemplateBundle, UserId,
};
pub use ports::{
    AlignError, BiometricAuthenticator, CaptureError, CaptureIntent, DetectError, EmbeddingMatcher,
    FaceAligner, FaceDetector, FaceEmbedError, FaceEmbedder, FacePoseEstimator, Health,
    HealthStatus, LivenessChecker, LivenessError, MethodError, PoseError, StoreError,
    TemplateStore, VideoSession, VideoSource,
};
