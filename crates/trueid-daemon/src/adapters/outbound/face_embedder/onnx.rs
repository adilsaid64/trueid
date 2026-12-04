//! ONNX embedder (tract). NCHW or NHWC float input.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use image::{DynamicImage, RgbImage, imageops::FilterType};
use sha2::{Digest, Sha256};
use tract_onnx::prelude::*;
use trueid_core::ports::{FaceEmbedError, FaceEmbedder};
use trueid_core::{Embedding, Frame, PixelFormat, StreamModality};

use crate::adapters::outbound::ToRgbImage;

pub struct OnnxFaceEmbedder {
    model: std::sync::Mutex<TypedRunnableModel<TypedModel>>,
    layout: InputLayout,
    input_h: usize,
    input_w: usize,
    id: String,
    embedding_dim: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputLayout {
    Nchw,
    Nhwc,
}

impl OnnxFaceEmbedder {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, FaceEmbedError> {
        let path = path.as_ref();
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("model.onnx");
        let id = content_aware_embedder_id(path, file_name)?;

        let model = tract_onnx::onnx()
            .model_for_path(path)
            .map_err(|e| FaceEmbedError::Failed(format!("load onnx {path:?}: {e}")))?
            .with_input_fact(
                0,
                InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, 112, 112)),
            )
            .map_err(|e| FaceEmbedError::Failed(format!("set input fact: {e}")))?
            .into_optimized()
            .map_err(|e| FaceEmbedError::Failed(format!("optimize onnx {path:?}: {e}")))?;

        let fact = model
            .input_fact(0)
            .map_err(|e| FaceEmbedError::Failed(format!("input fact: {e}")))?;
        if fact.datum_type != DatumType::F32 {
            return Err(FaceEmbedError::Failed(format!(
                "expected f32 model input, got {:?}",
                fact.datum_type
            )));
        }

        let shape = fact.shape.as_concrete().ok_or_else(|| {
            FaceEmbedError::Failed(
                "model input shape must be fully known (fix batch or export a fixed-shape ONNX)"
                    .into(),
            )
        })?;

        let (layout, input_h, input_w) = interpret_input_shape(shape)?;

        let model = model
            .into_runnable()
            .map_err(|e| FaceEmbedError::Failed(format!("runnable: {e}")))?;

        let mut embedder = Self {
            model: std::sync::Mutex::new(model),
            layout,
            input_h,
            input_w,
            id,
            embedding_dim: 0,
        };

        // Fail-fast: one blank inference proves the graph runs and yields the output dim.
        let probe = blank_rgb_frame(input_w as u32, input_h as u32)?;
        let emb = embedder.embed(&probe)?;
        if emb.dim() == 0 {
            return Err(FaceEmbedError::Failed(
                "embedder probe produced empty embedding".into(),
            ));
        }
        embedder.embedding_dim = emb.dim();
        tracing::info!(
            id = %embedder.id,
            embedding_dim = embedder.embedding_dim,
            input_h,
            input_w,
            "onnx face embedder ready"
        );
        Ok(embedder)
    }
}

/// `onnx:<filename>:<sha256-16>` so replacing model bytes under the same name invalidates enrollments.
fn content_aware_embedder_id(path: &Path, file_name: &str) -> Result<String, FaceEmbedError> {
    let bytes = fs::read(path).map_err(|e| {
        FaceEmbedError::Failed(format!("read onnx for fingerprint {}: {e}", path.display()))
    })?;
    if bytes.is_empty() {
        return Err(FaceEmbedError::Failed(format!(
            "onnx model is empty: {}",
            path.display()
        )));
    }
    let digest = Sha256::digest(&bytes);
    let short = digest
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    Ok(format!("onnx:{file_name}:{short}"))
}

fn blank_rgb_frame(width: u32, height: u32) -> Result<Frame, FaceEmbedError> {
    let bytes = vec![0u8; (width as usize) * (height as usize) * 3];
    Frame::new(StreamModality::Rgb, width, height, PixelFormat::Rgb8, bytes)
        .map_err(|e| FaceEmbedError::Failed(e.to_string()))
}

fn interpret_input_shape(shape: &[usize]) -> Result<(InputLayout, usize, usize), FaceEmbedError> {
    match shape.len() {
        4 => {
            if shape[1] == 3 && shape[2] != 3 {
                Ok((InputLayout::Nchw, shape[2], shape[3]))
            } else if shape[3] == 3 {
                Ok((InputLayout::Nhwc, shape[1], shape[2]))
            } else {
                Err(FaceEmbedError::Failed(format!(
                    "unrecognized 4D input shape {shape:?}: expected [1,3,H,W] or [1,H,W,3]"
                )))
            }
        }
        n => Err(FaceEmbedError::Failed(format!(
            "expected rank-4 ONNX input, got rank {n} shape {shape:?}"
        ))),
    }
}

/// Normalize uint8 RGB to [-1, 1].
fn normalize_arcface_rgb(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    (
        (r - 127.5) / 128.0,
        (g - 127.5) / 128.0,
        (b - 127.5) / 128.0,
    )
}

fn build_input_tensor(
    rgb: RgbImage,
    layout: InputLayout,
    out_h: usize,
    out_w: usize,
) -> Result<Tensor, FaceEmbedError> {
    let dyn_img = DynamicImage::ImageRgb8(rgb);
    let resized = dyn_img.resize_exact(out_w as u32, out_h as u32, FilterType::Triangle);
    let resized = resized.to_rgb8();

    let mut data = Vec::with_capacity(3 * out_h * out_w);
    match layout {
        InputLayout::Nchw => {
            for c in 0..3 {
                for y in 0..out_h {
                    for x in 0..out_w {
                        let p = resized.get_pixel(x as u32, y as u32).0;
                        let v = [p[0] as f32, p[1] as f32, p[2] as f32];
                        let n = normalize_arcface_rgb(v[0], v[1], v[2]);
                        let ch = [n.0, n.1, n.2][c];
                        data.push(ch);
                    }
                }
            }
            Tensor::from_shape(&[1, 3, out_h, out_w], &data)
        }
        InputLayout::Nhwc => {
            for y in 0..out_h {
                for x in 0..out_w {
                    let p = resized.get_pixel(x as u32, y as u32).0;
                    let n = normalize_arcface_rgb(p[0] as f32, p[1] as f32, p[2] as f32);
                    data.push(n.0);
                    data.push(n.1);
                    data.push(n.2);
                }
            }
            Tensor::from_shape(&[1, out_h, out_w, 3], &data)
        }
    }
    .map_err(|e| FaceEmbedError::Failed(format!("build tensor: {e}")))
}

fn l2_normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 1e-12 {
        for x in &mut v {
            *x /= n;
        }
    }
    v
}

impl FaceEmbedder for OnnxFaceEmbedder {
    fn embed(&self, frame: &Frame) -> Result<Embedding, FaceEmbedError> {
        let rgb = frame.to_rgb_image().map_err(FaceEmbedError::Failed)?;
        let tensor = build_input_tensor(rgb, self.layout, self.input_h, self.input_w)?;
        let input = tensor.into_tvalue();

        let outputs = self
            .model
            .lock()
            .map_err(|_| FaceEmbedError::Failed("embedder lock poisoned".into()))?
            .run(tvec!(input))
            .map_err(|e| FaceEmbedError::Failed(format!("inference: {e}")))?;

        let first = outputs
            .first()
            .ok_or_else(|| FaceEmbedError::Failed("model returned no outputs".into()))?;

        let view = first
            .to_array_view::<f32>()
            .map_err(|e| FaceEmbedError::Failed(format!("output dtype: {e}")))?;
        let flat: Vec<f32> = view.iter().copied().collect();
        Embedding::try_new(l2_normalize(flat))
            .map_err(|e| FaceEmbedError::Failed(format!("invalid embedding: {e}")))
    }

    fn embedder_id(&self) -> &str {
        &self.id
    }

    fn embedding_dim(&self) -> usize {
        self.embedding_dim
    }
}

/// Load from `models.face_embedding` path. Probes the model once (fail-fast).
pub fn build_face_embedder(model_path: &Path) -> Result<Arc<dyn FaceEmbedder>, String> {
    if !model_path.exists() {
        return Err(format!(
            "face ONNX model not found at {}.\n\
             Set `models.face_embedding` in config, or enable `development.mock_embedder`.",
            model_path.display()
        ));
    }
    Ok(Arc::new(
        OnnxFaceEmbedder::from_file(model_path).map_err(|e| e.to_string())?,
    ))
}
