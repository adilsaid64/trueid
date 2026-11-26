use std::sync::Arc;
use std::time::Instant;

use crate::domain::{Embedding, Frame};
use crate::ports::{
    FaceAligner, FaceDetector, FaceEmbedder, FacePoseEstimator, LivenessChecker, LivenessError,
    PoseError,
};

use super::error::FaceError;

pub(crate) struct FacePipeline {
    detector: Arc<dyn FaceDetector>,
    aligner: Arc<dyn FaceAligner>,
    pose_estimator: Arc<dyn FacePoseEstimator>,
    liveness: Arc<dyn LivenessChecker>,
    face_embedder: Arc<dyn FaceEmbedder>,
}

impl FacePipeline {
    pub(crate) fn new(
        detector: Arc<dyn FaceDetector>,
        aligner: Arc<dyn FaceAligner>,
        pose_estimator: Arc<dyn FacePoseEstimator>,
        liveness: Arc<dyn LivenessChecker>,
        face_embedder: Arc<dyn FaceEmbedder>,
    ) -> Self {
        Self {
            detector,
            aligner,
            pose_estimator,
            liveness,
            face_embedder,
        }
    }

    fn try_align(&self, frame: &Frame) -> Result<Option<Frame>, FaceError> {
        let t0 = Instant::now();

        let Some(det) = self.detector.detect_primary(frame)? else {
            tracing::debug!(
                w = frame.width(),
                h = frame.height(),
                elapsed_ms = t0.elapsed().as_millis(),
                "pipeline: detect → no face"
            );
            return Ok(None);
        };
        tracing::debug!(
            w = frame.width(),
            h = frame.height(),
            bbox = ?det.bbox,
            has_landmarks = det.landmarks.is_some(),
            "pipeline: detect → face"
        );

        let aligned = self.aligner.align(frame, &det)?;

        match self.pose_estimator.check_frontal(&aligned, &det) {
            Ok(()) => {}
            Err(PoseError::NotFrontal) => {
                tracing::info!(
                    w = frame.width(),
                    h = frame.height(),
                    elapsed_ms = t0.elapsed().as_millis(),
                    "discarding frame: pose not frontal (head not toward camera)"
                );
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        }

        Ok(Some(aligned))
    }

    pub(crate) fn try_embed(&self, frame: &Frame) -> Result<Option<Embedding>, FaceError> {
        let t0 = Instant::now();
        let Some(aligned) = self.try_align(frame)? else {
            return Ok(None);
        };
        match self.liveness.verify_live(&aligned) {
            Ok(()) => {}
            Err(LivenessError::NotLive) => {
                tracing::debug!(
                    elapsed_ms = t0.elapsed().as_millis(),
                    "pipeline: liveness → not live"
                );
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        }

        let t_emb = Instant::now();
        let emb = self.face_embedder.embed(&aligned)?;
        let summ = emb.summary();
        tracing::debug!(
            dim = emb.dim(),
            embed_ms = t_emb.elapsed().as_millis(),
            total_ms = t0.elapsed().as_millis(),
            probe_min = summ.min,
            probe_max = summ.max,
            probe_mean = summ.mean,
            probe_l2 = summ.l2_norm,
            "pipeline: embed ok"
        );
        Ok(Some(emb))
    }
}
