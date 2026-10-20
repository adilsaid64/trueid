use std::sync::{Arc, Mutex};

use trueid_core::ports::{CaptureError, VideoSession, VideoSource};
use trueid_core::{Frame, PixelFormat, StreamModality};

pub struct MockVideoSession {
    frame: Frame,
    busy: Arc<Mutex<bool>>,
}

impl VideoSession for MockVideoSession {
    fn next_frame(&mut self) -> Result<Frame, CaptureError> {
        Ok(self.frame.clone())
    }
}

impl Drop for MockVideoSession {
    fn drop(&mut self) {
        if let Ok(mut g) = self.busy.lock() {
            *g = false;
        }
    }
}

pub struct MockVideoSource {
    frame: Frame,
    busy: Arc<Mutex<bool>>,
}

impl MockVideoSource {
    pub fn with_modality(modality: StreamModality) -> Self {
        Self {
            frame: Frame::new(modality, 2, 2, PixelFormat::Gray8, vec![0, 255, 128, 64])
                .expect("2×2 Gray8 is 4 bytes"),
            busy: Arc::new(Mutex::new(false)),
        }
    }
}

impl VideoSource for MockVideoSource {
    fn modality(&self) -> StreamModality {
        self.frame.modality()
    }

    fn open_session(&self) -> Result<Box<dyn VideoSession>, CaptureError> {
        let mut busy = self
            .busy
            .lock()
            .map_err(|_| CaptureError::Failed("camera busy mutex poisoned".into()))?;
        if *busy {
            return Err(CaptureError::Busy);
        }
        *busy = true;
        Ok(Box::new(MockVideoSession {
            frame: self.frame.clone(),
            busy: Arc::clone(&self.busy),
        }))
    }
}
