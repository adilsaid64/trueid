//! Face strategy: detect → align → pose → liveness → embed.

mod authenticator;
mod error;
mod pipeline;
mod record;
mod templates;
mod verification;

pub use authenticator::{FaceAuthenticator, FaceAuthenticatorDeps};

#[cfg(test)]
pub(crate) use record::{decode_templates, encode_templates};
#[cfg(test)]
pub(crate) use templates::PipelineFingerprint;
