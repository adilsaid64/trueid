//! Application services (the inbound port): `ping`, `enroll`, `verify`, `add_template`.
//!
//! Driving adapters call [`app::TrueIdApp`]. This layer depends on [`crate::ports`]
//! and [`crate::domain`] only. Face capture lives in [`face`] and is one strategy.

pub mod app;
pub mod error;
pub mod face;
pub mod progress;
pub mod streaming;
pub mod verification_decision;
