//! Outbound `LivenessChecker`: texture/quality gate or always-live (dev).

mod always_live;
mod texture;

pub use always_live::AlwaysLiveLiveness;
pub use texture::TextureLiveness;
