//! Re-export of the progress callback. The trait lives with the other ports so
//! authenticators can report stages without an application dependency cycle.

pub use crate::ports::progress::{NoopProgress, Progress};
