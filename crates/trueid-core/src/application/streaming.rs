//! Capture burst limits for enroll / verify.

use super::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamLimits {
    pub warmup_discard: u32,
    pub max_frames: u32,
}

impl StreamLimits {
    pub const fn new(warmup_discard: u32, max_frames: u32) -> Self {
        Self {
            warmup_discard,
            max_frames,
        }
    }

    pub fn validate(self) -> Result<Self, AppError> {
        if self.max_frames == 0 {
            return Err(AppError::InvalidConfig(
                "StreamLimits.max_frames must be >= 1".into(),
            ));
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamingPolicy {
    pub enroll: StreamLimits,
    pub verify: StreamLimits,
}

impl Default for StreamingPolicy {
    fn default() -> Self {
        Self {
            enroll: StreamLimits::new(2, 5),
            verify: StreamLimits::new(2, 3),
        }
    }
}

impl StreamingPolicy {
    pub fn validate(self) -> Result<Self, AppError> {
        Ok(Self {
            enroll: self.enroll.validate()?,
            verify: self.verify.validate()?,
        })
    }
}
