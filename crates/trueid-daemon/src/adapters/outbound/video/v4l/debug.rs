use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use image::{GrayImage, RgbImage};
use trueid_core::{Frame, PixelFormat, StreamModality};

pub(super) fn maybe_dump_v4l_burst(
    root: Option<&Path>,
    modality: StreamModality,
    frames: &[Frame],
) {
    let Some(root) = root else {
        return;
    };
    if frames.is_empty() {
        return;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let burst_dir = root.join(modality.as_str()).join(format!("burst_{nanos}"));
    if let Err(e) = std::fs::create_dir_all(&burst_dir) {
        tracing::warn!(error = %e, dir = %burst_dir.display(), "v4l debug: mkdir failed");
        return;
    }
    for (i, frame) in frames.iter().enumerate() {
        let path = burst_dir.join(format!("frame_{i:03}.png"));
        if let Err(e) = save_frame_png(frame, &path) {
            tracing::warn!(
                error = %e,
                path = %path.display(),
                "v4l debug: save png failed"
            );
        }
    }
    tracing::info!(
        dir = %burst_dir.display(),
        frames = frames.len(),
        ?modality,
        "v4l: debug frames written"
    );
}

fn save_frame_png(frame: &Frame, path: &Path) -> Result<(), io::Error> {
    let map_img = |e: image::ImageError| io::Error::other(e.to_string());
    match frame.format() {
        PixelFormat::Rgb8 => {
            let img = RgbImage::from_raw(frame.width(), frame.height(), frame.bytes().to_vec())
                .ok_or_else(|| io::Error::other("debug v4l: invalid rgb8 dimensions"))?;
            img.save(path).map_err(map_img)?;
        }
        PixelFormat::Gray8 => {
            let img = GrayImage::from_raw(frame.width(), frame.height(), frame.bytes().to_vec())
                .ok_or_else(|| io::Error::other("debug v4l: invalid gray8 dimensions"))?;
            img.save(path).map_err(map_img)?;
        }
    }
    Ok(())
}
