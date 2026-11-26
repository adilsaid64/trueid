//! Outbound ports. Implementations live in `trueid-daemon`.
//! Driving adapters call [`crate::TrueIdApp`], not traits here.

pub mod authenticator;
pub mod enrollment_store;
pub mod face_aligner;
pub mod face_detector;
pub mod face_embedder;
pub mod face_pose;
pub mod health;
pub mod liveness;
pub mod matcher;
pub mod progress;
pub mod video;

pub use authenticator::{BiometricAuthenticator, MethodError};
pub use enrollment_store::{EnrollmentStore, StoreError};
pub use face_aligner::{AlignError, FaceAligner};
pub use face_detector::{DetectError, FaceDetector};
pub use face_embedder::{FaceEmbedError, FaceEmbedder};
pub use face_pose::{FacePoseEstimator, PoseError};
pub use health::{Health, HealthStatus};
pub use liveness::{LivenessChecker, LivenessError};
pub use matcher::EmbeddingMatcher;
pub use progress::{NoopProgress, Progress};
pub use video::{CaptureError, VideoSession, VideoSource};
