use std::io;

use trueid_core::StreamModality;
use trueid_core::ports::CaptureError;
use v4l::io::traits::CaptureStream;
use v4l::io::userptr::Stream as UserptrStream;
use v4l::video::Capture;
use v4l::{Device, Format, FourCC};

pub(super) fn negotiate_format(
    dev: &Device,
    width: u32,
    height: u32,
    modality: StreamModality,
) -> Result<Format, CaptureError> {
    (match modality {
        StreamModality::Rgb => dev
            .set_format(&Format::new(width, height, FourCC::new(b"MJPG")))
            .or_else(|_| dev.set_format(&Format::new(width, height, FourCC::new(b"YUYV"))))
            .or_else(|_| dev.set_format(&Format::new(width, height, FourCC::new(b"GREY"))))
            .or_else(|_| dev.set_format(&Format::new(width, height, FourCC::new(b"Y800")))),
        StreamModality::Ir => dev
            .set_format(&Format::new(width, height, FourCC::new(b"GREY")))
            .or_else(|_| dev.set_format(&Format::new(width, height, FourCC::new(b"Y800")))),
    })
    .map_err(io_to_capture)
}

pub(super) fn io_to_capture(e: io::Error) -> CaptureError {
    CaptureError::Failed(e.to_string())
}

pub(super) fn grab_raw_payload(stream: &mut UserptrStream) -> Result<Vec<u8>, CaptureError> {
    let (buf, meta) = stream.next().map_err(io_to_capture)?;
    let len = meta.bytesused as usize;
    if len == 0 {
        return Err(CaptureError::Failed("empty camera frame".into()));
    }
    if len > buf.len() {
        return Err(CaptureError::Failed(format!(
            "invalid frame length {} > {}",
            len,
            buf.len()
        )));
    }
    Ok(buf[..len].to_vec())
}
