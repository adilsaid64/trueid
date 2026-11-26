//! V4L2 video source: open/session, format negotiate, decode, optional debug dumps.

mod capture;
mod debug;
mod decode;
mod source;

pub use source::V4lVideoSource;
