//! Face strategy: camera burst → detect → align → pose → liveness → embed.
//!
//! This is the first [`crate::BiometricAuthenticator`]. Sensor and model
//! adapters are injected; this module does not open devices or files.

mod authenticator;
mod error;
mod pipeline;
mod record;
mod templates;
mod verification;

pub use authenticator::{FaceAuthenticator, FaceAuthenticatorDeps};

#[cfg(test)]
pub(crate) use templates::PipelineFingerprint;

#[cfg(test)]
pub(crate) use record::{decode_templates, encode_templates};
