//! Health that proves the camera can still open a session (or is busy serving one).

use std::sync::Arc;

use trueid_core::ports::{CaptureError, Health, HealthStatus, VideoSource};

pub struct ProbeHealth {
    video: Arc<dyn VideoSource>,
}

impl ProbeHealth {
    pub fn new(video: Arc<dyn VideoSource>) -> Self {
        Self { video }
    }
}

impl Health for ProbeHealth {
    fn status(&self) -> HealthStatus {
        match self.video.open_session() {
            Ok(_session) => HealthStatus::Healthy,
            // Another enroll/verify holds the camera — the device is fine.
            Err(CaptureError::Busy) => HealthStatus::Healthy,
            Err(_) => HealthStatus::Degraded {
                reason: "camera unavailable",
            },
        }
    }
}
