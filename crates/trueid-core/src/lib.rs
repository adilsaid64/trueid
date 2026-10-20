//! Hexagon interior: domain types, outbound ports, and application services.
//!
//! This crate has no camera, ONNX, filesystem, or YAML dependencies.
//! The daemon injects outbound adapters via [`TrueIdAppDeps`].
//! Driving adapters (CLI, PAM, Unix IPC) call [`TrueIdApp`] methods.

pub mod application;
pub mod domain;
pub mod ports;

pub use application::app::{TrueIdApp, TrueIdAppDeps};
pub use application::streaming::{StreamLimits, StreamingPolicy};
pub use application::error::AppError;
pub use application::progress::{NoopProgress, Progress};
pub use application::verification_decision::{BurstVerificationOutcome, VerificationDecider};
pub use domain::error::DomainError;
pub use domain::{
    BoundingBox, Embedding, EmbeddingSummary, FaceDetection, FaceLandmarks, Frame, FrameError,
    PipelineFingerprint, PixelFormat, StreamModality, TEMPLATE_SCHEMA_VERSION, TemplateBundle,
    UserId,
};
pub use ports::{
    AlignError, CaptureError, DetectError, FaceAligner, FaceDetector, FaceEmbedError, FaceEmbedder,
    FacePoseEstimator, LivenessChecker, LivenessError, PoseError, VideoSession, VideoSource,
};
