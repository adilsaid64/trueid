use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use trueid_core::ports::{CaptureError, VideoSession, VideoSource};
use trueid_core::{Frame, StreamModality};
use v4l::buffer::Type;
use v4l::io::traits::Stream as V4lStream;
use v4l::io::userptr::Stream as UserptrStream;
use v4l::{Device, FourCC};

use super::capture::{grab_raw_payload, io_to_capture, negotiate_format};
use super::debug::maybe_dump_v4l_burst;
use super::decode::{V4lPixelFix, decode_payload};

pub struct V4lVideoSource {
    index: u32,
    width: u32,
    height: u32,
    modality: StreamModality,
    pixel_fix: V4lPixelFix,
    debug_frames_root: Option<PathBuf>,
    busy: Arc<Mutex<bool>>,
}

impl V4lVideoSource {
    pub fn open_with_dimensions(
        index: u32,
        width: u32,
        height: u32,
        modality: StreamModality,
        rotate_180: bool,
        flip_vertical: bool,
        debug_frames_root: Option<PathBuf>,
    ) -> Result<Self, CaptureError> {
        let dev = Device::new(index as usize).map_err(io_to_capture)?;
        let _active = negotiate_format(&dev, width, height, modality)?;
        let _stream =
            UserptrStream::with_buffers(&dev, Type::VideoCapture, 4).map_err(io_to_capture)?;
        drop(_stream);
        drop(dev);

        let pixel_fix = if rotate_180 {
            V4lPixelFix::Rotate180
        } else if flip_vertical {
            V4lPixelFix::FlipVertical
        } else {
            V4lPixelFix::None
        };
        if pixel_fix != V4lPixelFix::None {
            tracing::info!(?pixel_fix, "v4l: sensor pixel fix enabled");
        }

        Ok(Self {
            index,
            width,
            height,
            modality,
            pixel_fix,
            debug_frames_root,
            busy: Arc::new(Mutex::new(false)),
        })
    }

    fn mark_idle(&self) {
        if let Ok(mut g) = self.busy.lock() {
            *g = false;
        }
    }
}

struct V4lVideoSession {
    busy: Arc<Mutex<bool>>,
    /// Kept so the device outlives the stream.
    _dev: Device,
    stream: UserptrStream,
    fourcc: FourCC,
    width: u32,
    height: u32,
    modality: StreamModality,
    pixel_fix: V4lPixelFix,
    debug_frames_root: Option<PathBuf>,
    debug_accum: Vec<Frame>,
}

impl VideoSession for V4lVideoSession {
    fn next_frame(&mut self) -> Result<Frame, CaptureError> {
        let raw = grab_raw_payload(&mut self.stream)?;
        let (bytes, fw, fh, format) = decode_payload(
            &self.fourcc,
            &raw,
            self.width,
            self.height,
            self.modality,
            self.pixel_fix,
        )?;
        let frame = Frame::new(self.modality, fw, fh, format, bytes)
            .map_err(|e| CaptureError::Failed(e.to_string()))?;
        if self.debug_frames_root.is_some() {
            self.debug_accum.push(frame.clone());
        }
        Ok(frame)
    }
}

impl Drop for V4lVideoSession {
    fn drop(&mut self) {
        let _ = V4lStream::stop(&mut self.stream);
        if let Ok(mut g) = self.busy.lock() {
            *g = false;
        }
        maybe_dump_v4l_burst(
            self.debug_frames_root.as_deref(),
            self.modality,
            &self.debug_accum,
        );
    }
}

impl VideoSource for V4lVideoSource {
    fn modality(&self) -> StreamModality {
        self.modality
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
        drop(busy);

        let t0 = Instant::now();
        tracing::debug!("v4l: open streaming session");

        let dev = match Device::new(self.index as usize) {
            Ok(d) => d,
            Err(e) => {
                self.mark_idle();
                return Err(io_to_capture(e));
            }
        };
        let active = match negotiate_format(&dev, self.width, self.height, self.modality) {
            Ok(a) => a,
            Err(e) => {
                self.mark_idle();
                return Err(e);
            }
        };
        let fourcc = active.fourcc;
        let width = active.width;
        let height = active.height;
        let stream = match UserptrStream::with_buffers(&dev, Type::VideoCapture, 4) {
            Ok(s) => s,
            Err(e) => {
                self.mark_idle();
                return Err(io_to_capture(e));
            }
        };

        tracing::info!(
            modality = ?self.modality,
            fourcc = ?fourcc.str().unwrap_or("?"),
            negotiated_w = width,
            negotiated_h = height,
            elapsed_ms = t0.elapsed().as_millis(),
            "v4l: streaming session started"
        );

        Ok(Box::new(V4lVideoSession {
            busy: Arc::clone(&self.busy),
            _dev: dev,
            stream,
            fourcc,
            width,
            height,
            modality: self.modality,
            pixel_fix: self.pixel_fix,
            debug_frames_root: self.debug_frames_root.clone(),
            debug_accum: Vec::new(),
        }))
    }
}
