//! Composition root: config → outbound adapters → [`TrueIdApp`].
//!
//! Core never reads YAML or constructs V4L/ONNX types. This module is the only
//! place that chooses which outbound impl to inject. Fail-fast: validate config,
//! load models (embedder probes once), open then drop a camera session.

use std::path::PathBuf;
use std::sync::Arc;

use trueid_core::ports::{
    CaptureError, FaceAligner, FaceDetector, FaceEmbedder, FacePoseEstimator, VideoSource,
};
use trueid_core::{Embedding, PipelineFingerprint, StreamModality, TrueIdApp, TrueIdAppDeps};

use crate::adapters::outbound;
use crate::config::Config;

pub fn build(cfg: &Config) -> std::io::Result<Arc<TrueIdApp>> {
    cfg.refuse_mocks_unless_allowed()?;
    let streaming = cfg.validate()?;

    let use_rgb = cfg.camera.enable_rgb;
    let modality = if use_rgb {
        StreamModality::Rgb
    } else {
        StreamModality::Ir
    };
    let index = if use_rgb {
        cfg.camera.rgb_index
    } else {
        cfg.camera.ir_index
    };

    let debug_v4l = cfg
        .paths
        .debug_v4l_frames
        .as_ref()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let video: Arc<dyn VideoSource> = if cfg.camera.mock {
        Arc::new(outbound::MockVideoSource::with_modality(modality))
    } else {
        Arc::new(
            outbound::V4lVideoSource::open_with_dimensions(
                index,
                cfg.camera.width,
                cfg.camera.height,
                modality,
                cfg.camera.v4l.rotate_180,
                cfg.camera.v4l.flip_vertical,
                debug_v4l,
            )
            .map_err(|e| {
                std::io::Error::other(format!(
                    "camera open failed (index {index}): {e}. \
                     Set `camera.mock: true` and {ALLOW}=1 for local mock mode.",
                    ALLOW = crate::config::ALLOW_MOCKS_ENV
                ))
            })?,
        )
    };

    // Prove the device can stream before we bind IPC.
    smoke_camera(&*video)?;

    let face_embedder: Arc<dyn FaceEmbedder> = if cfg.development.mock_embedder {
        Arc::new(outbound::MockFaceEmbedder::new(Embedding::new(vec![
            1.0, 0.0, 0.0,
        ])))
    } else {
        let p = PathBuf::from(&cfg.models.face_embedding);
        outbound::build_face_embedder(&p).map_err(std::io::Error::other)?
    };

    let template_store = Arc::new(
        outbound::FileTemplateStore::open(&cfg.paths.templates)
            .map_err(|e| std::io::Error::other(e.to_string()))?,
    );

    let matcher = Arc::new(outbound::CosineMatcher::new(
        cfg.verification.match_threshold,
    ));

    let detector: Arc<dyn FaceDetector> = if cfg.development.mock_detector {
        Arc::new(outbound::FullFrameFaceDetector)
    } else {
        let p = PathBuf::from(&cfg.models.face_detector);
        outbound::build_face_detector(&p).map_err(std::io::Error::other)?
    };

    let debug_aligned = cfg
        .paths
        .debug_aligned_faces
        .as_ref()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let aligner: Arc<dyn FaceAligner> = if cfg.development.passthrough_aligner {
        Arc::new(outbound::PassthroughFaceAligner)
    } else {
        Arc::new(outbound::CropFaceAligner::with_debug_dir(debug_aligned))
    };

    let pose_estimator: Arc<dyn FacePoseEstimator> =
        if cfg.development.passthrough_pose_estimator || cfg.development.mock_detector {
            Arc::new(outbound::PassthroughFacePoseEstimator)
        } else {
            Arc::new(outbound::GeometricLandmarkPoseEstimator::default())
        };

    let pipeline = PipelineFingerprint::new(
        face_embedder.embedder_id(),
        modality,
        face_embedder.embedding_dim(),
    );
    tracing::info!(
        embedder = %pipeline.embedder_id,
        ?modality,
        embedding_dim = pipeline.embedding_dim,
        "pipeline fingerprint"
    );

    let health = Arc::new(outbound::ProbeHealth::new(Arc::clone(&video)));

    Ok(Arc::new(TrueIdApp::new(TrueIdAppDeps {
        health,
        video,
        detector,
        aligner,
        pose_estimator,
        liveness: Arc::new(outbound::AlwaysLiveLiveness),
        face_embedder,
        template_store,
        matcher,
        streaming,
        pipeline,
    })))
}

fn smoke_camera(video: &dyn VideoSource) -> std::io::Result<()> {
    match video.open_session() {
        Ok(mut session) => {
            session.next_frame().map_err(|e| {
                std::io::Error::other(format!("camera smoke next_frame failed: {e}"))
            })?;
            Ok(())
        }
        Err(CaptureError::Busy) => {
            // Another instance should already be blocked by the flock; treat as ok.
            tracing::warn!("camera busy during smoke test; continuing");
            Ok(())
        }
        Err(e) => Err(std::io::Error::other(format!(
            "camera smoke open_session failed: {e}"
        ))),
    }
}
