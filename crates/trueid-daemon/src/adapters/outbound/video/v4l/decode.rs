use std::io::Cursor;

use image::imageops;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbImage};
use trueid_core::ports::CaptureError;
use trueid_core::{PixelFormat, StreamModality};
use v4l::FourCC;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum V4lPixelFix {
    None,
    Rotate180,
    FlipVertical,
}

pub(super) fn decode_payload(
    fourcc: &FourCC,
    payload: &[u8],
    width: u32,
    height: u32,
    modality: StreamModality,
    pixel_fix: V4lPixelFix,
) -> Result<(Vec<u8>, u32, u32, PixelFormat), CaptureError> {
    let (bytes, w, h, skip_sensor_fix) = if matches_fourcc(fourcc, b"MJPG") {
        decode_mjpeg_apply_exif(payload)?
    } else if matches_fourcc(fourcc, b"YUYV") {
        let bytes = yuyv_to_rgb(payload, width, height)?;
        (bytes, width, height, false)
    } else if matches_fourcc(fourcc, b"GREY") || matches_fourcc(fourcc, b"Y800") {
        if modality == StreamModality::Ir {
            let expected = (width * height) as usize;
            if payload.len() < expected {
                return Err(CaptureError::Failed(format!(
                    "IR buffer too short: {} < {expected}",
                    payload.len()
                )));
            }
            let bytes = payload[..expected].to_vec();
            return Ok((bytes, width, height, PixelFormat::Gray8));
        }
        let bytes = grey8_to_rgb(payload, width, height)?;
        (bytes, width, height, false)
    } else {
        return Err(CaptureError::Failed(format!(
            "unsupported fourcc {:?} (want MJPG, YUYV, GREY, or Y800)",
            fourcc.str().unwrap_or("?")
        )));
    };
    let (bytes, w, h) = apply_optional_sensor_fix(bytes, w, h, skip_sensor_fix, pixel_fix)?;
    Ok((bytes, w, h, PixelFormat::Rgb8))
}

fn matches_fourcc(f: &FourCC, tag: &[u8; 4]) -> bool {
    f.repr == *tag
}

fn apply_optional_sensor_fix(
    rgb: Vec<u8>,
    width: u32,
    height: u32,
    skip_sensor_fix: bool,
    fix: V4lPixelFix,
) -> Result<(Vec<u8>, u32, u32), CaptureError> {
    if fix == V4lPixelFix::None {
        return Ok((rgb, width, height));
    }
    if skip_sensor_fix {
        tracing::info!(
            ?fix,
            "v4l: skipping sensor fix (MJPEG already oriented via EXIF; \
             rotate_180 would flip it again)"
        );
        return Ok((rgb, width, height));
    }
    let img = RgbImage::from_raw(width, height, rgb)
        .ok_or_else(|| CaptureError::Failed("sensor fix: invalid rgb dimensions".into()))?;
    let out = if fix == V4lPixelFix::Rotate180 {
        imageops::rotate180(&img)
    } else {
        imageops::flip_vertical(&img)
    };
    let w = out.width();
    let h = out.height();
    Ok((out.into_raw(), w, h))
}

fn decode_mjpeg_apply_exif(payload: &[u8]) -> Result<(Vec<u8>, u32, u32, bool), CaptureError> {
    let mut decoder = ImageReader::with_format(Cursor::new(payload), ImageFormat::Jpeg)
        .into_decoder()
        .map_err(|e| CaptureError::Failed(format!("mjpeg decoder: {e}")))?;
    let orientation = decoder
        .orientation()
        .map_err(|e| CaptureError::Failed(format!("mjpeg orientation: {e}")))?;
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| CaptureError::Failed(format!("mjpeg decode: {e}")))?;
    if orientation != Orientation::NoTransforms {
        tracing::debug!(?orientation, "v4l: applying JPEG EXIF orientation");
    }
    img.apply_orientation(orientation);
    let rgb = img.to_rgb8();
    let w = rgb.width();
    let h = rgb.height();
    let skip_sensor_fix = orientation != Orientation::NoTransforms;
    Ok((rgb.into_raw(), w, h, skip_sensor_fix))
}

fn grey8_to_rgb(data: &[u8], width: u32, height: u32) -> Result<Vec<u8>, CaptureError> {
    let w = width as usize;
    let h = height as usize;
    let expected = w
        .checked_mul(h)
        .ok_or_else(|| CaptureError::Failed("grey frame dimensions overflow".into()))?;
    if data.len() < expected {
        return Err(CaptureError::Failed(format!(
            "grey buffer too short: {} < {expected}",
            data.len()
        )));
    }
    let mut out = Vec::with_capacity(expected * 3);
    for &g in &data[..expected] {
        out.push(g);
        out.push(g);
        out.push(g);
    }
    Ok(out)
}

#[inline]
fn yuv_bt601_to_rgb(y: i32, u: i32, v: i32) -> (u8, u8, u8) {
    let c = y - 16;
    let d = u - 128;
    let e = v - 128;
    let r = (298 * c + 409 * e + 128) >> 8;
    let g = (298 * c - 100 * d - 208 * e + 128) >> 8;
    let b = (298 * c + 516 * d + 128) >> 8;
    (
        r.clamp(0, 255) as u8,
        g.clamp(0, 255) as u8,
        b.clamp(0, 255) as u8,
    )
}

fn yuyv_to_rgb(data: &[u8], width: u32, height: u32) -> Result<Vec<u8>, CaptureError> {
    if !width.is_multiple_of(2) {
        return Err(CaptureError::Failed(format!(
            "YUYV requires even width, got {width}"
        )));
    }
    let w = width as usize;
    let h = height as usize;
    let expected = w * h * 2;
    if data.len() < expected {
        return Err(CaptureError::Failed(format!(
            "yuyv buffer too short: {} < {expected}",
            data.len()
        )));
    }
    let data = &data[..expected];

    let mut out = vec![0u8; w * h * 3];
    for row in 0..h {
        for col in (0..w).step_by(2) {
            let i = row * w * 2 + col * 2;
            let y0 = data[i] as i32;
            let u = data[i + 1] as i32;
            let y1 = data[i + 2] as i32;
            let v = data[i + 3] as i32;

            let (r0, g0, b0) = yuv_bt601_to_rgb(y0, u, v);
            let (r1, g1, b1) = yuv_bt601_to_rgb(y1, u, v);

            let o0 = (row * w + col) * 3;
            out[o0] = r0;
            out[o0 + 1] = g0;
            out[o0 + 2] = b0;
            let o1 = (row * w + col + 1) * 3;
            out[o1] = r1;
            out[o1 + 1] = g1;
            out[o1 + 2] = b1;
        }
    }
    Ok(out)
}
