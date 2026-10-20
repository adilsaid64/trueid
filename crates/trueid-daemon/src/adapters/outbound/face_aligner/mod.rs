//! Outbound `FaceAligner`: landmark warp or bbox crop.

mod landmark_warp;
mod passthrough;

pub use landmark_warp::LandmarkWarpAligner;
pub use passthrough::PassthroughFaceAligner;
