//! Passive-spoof / quality gate: Laplacian variance + luma contrast on the aligned face.
//!
//! Not a learned FAS model — rejects blurry / flat / uniformly printed crops that
//! lack edge energy. Keep thresholds tunable via config.

use trueid_core::ports::{LivenessChecker, LivenessError};
use trueid_core::{Frame, PixelFormat};

#[derive(Debug, Clone)]
pub struct TextureLiveness {
    pub min_laplacian_var: f32,
    pub min_luma_std: f32,
}

impl TextureLiveness {
    pub fn new(min_laplacian_var: f32, min_luma_std: f32) -> Self {
        Self {
            min_laplacian_var,
            min_luma_std,
        }
    }
}

impl LivenessChecker for TextureLiveness {
    fn verify_live(&self, aligned_face: &Frame) -> Result<(), LivenessError> {
        let gray = to_luma8(aligned_face)?;
        let w = aligned_face.width() as usize;
        let h = aligned_face.height() as usize;
        if w < 3 || h < 3 {
            return Err(LivenessError::Failed(
                "aligned face too small for liveness".into(),
            ));
        }

        let (mean, std) = luma_mean_std(&gray);
        if std < self.min_luma_std {
            tracing::debug!(std, min = self.min_luma_std, "liveness: low contrast");
            return Err(LivenessError::NotLive);
        }

        let lap_var = laplacian_variance(&gray, w, h);
        if lap_var < self.min_laplacian_var {
            tracing::debug!(
                lap_var,
                min = self.min_laplacian_var,
                "liveness: low laplacian variance"
            );
            return Err(LivenessError::NotLive);
        }

        tracing::trace!(lap_var, luma_std = std, luma_mean = mean, "liveness: ok");
        Ok(())
    }
}

fn to_luma8(frame: &Frame) -> Result<Vec<u8>, LivenessError> {
    let bytes = frame.bytes();
    match frame.format() {
        PixelFormat::Gray8 => Ok(bytes.to_vec()),
        PixelFormat::Rgb8 => {
            let mut out = Vec::with_capacity(bytes.len() / 3);
            for chunk in bytes.chunks_exact(3) {
                // BT.601 luma
                let y =
                    (77u32 * chunk[0] as u32 + 150 * chunk[1] as u32 + 29 * chunk[2] as u32) >> 8;
                out.push(y as u8);
            }
            Ok(out)
        }
    }
}

fn luma_mean_std(gray: &[u8]) -> (f32, f32) {
    let n = gray.len() as f32;
    if n == 0.0 {
        return (0.0, 0.0);
    }
    let mut sum = 0.0f32;
    let mut sum_sq = 0.0f32;
    for &v in gray {
        let x = v as f32;
        sum += x;
        sum_sq += x * x;
    }
    let mean = sum / n;
    let var = (sum_sq / n) - (mean * mean);
    (mean, var.max(0.0).sqrt())
}

/// 3×3 Laplacian variance (focus / texture energy).
fn laplacian_variance(gray: &[u8], w: usize, h: usize) -> f32 {
    let mut sum = 0.0f32;
    let mut sum_sq = 0.0f32;
    let mut n = 0.0f32;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let lap = gray[i.wrapping_sub(w)] as i32
                + gray[i - 1] as i32
                + gray[i + 1] as i32
                + gray[i + w] as i32
                - 4 * gray[i] as i32;
            let v = lap as f32;
            sum += v;
            sum_sq += v * v;
            n += 1.0;
        }
    }
    if n == 0.0 {
        return 0.0;
    }
    let mean = sum / n;
    ((sum_sq / n) - (mean * mean)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use trueid_core::{Frame, PixelFormat, StreamModality};

    fn gray_frame(w: u32, h: u32, fill: impl Fn(u32, u32) -> u8) -> Frame {
        let mut bytes = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                bytes.push(fill(x, y));
            }
        }
        Frame::new(StreamModality::Rgb, w, h, PixelFormat::Gray8, bytes).unwrap()
    }

    #[test]
    fn rejects_flat_frame() {
        let gate = TextureLiveness::new(40.0, 12.0);
        let frame = gray_frame(32, 32, |_, _| 128);
        assert!(matches!(
            gate.verify_live(&frame),
            Err(LivenessError::NotLive)
        ));
    }

    #[test]
    fn accepts_high_texture_frame() {
        let gate = TextureLiveness::new(40.0, 12.0);
        // Checkerboard → strong edges + contrast.
        let frame = gray_frame(32, 32, |x, y| if (x + y) % 2 == 0 { 0 } else { 255 });
        assert!(gate.verify_live(&frame).is_ok());
    }
}
