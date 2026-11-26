//! Composition root: config → outbound adapters → [`TrueIdApp`].
//!
//! Core never reads YAML or constructs V4L/ONNX types. This module is the only
//! place that chooses which strategy and which outbound impl to inject.
//! A new biometric is a new [`MethodKind`] arm here.

use std::path::PathBuf;
use std::sync::Arc;

use trueid_core::ports::{CaptureError, VideoSource};
use trueid_core::{
    BiometricAuthenticator, Embedding, FaceAuthenticator, FaceAuthenticatorDeps, MethodId,
    StreamModality, TrueIdApp, TrueIdAppDeps,
};

use crate::adapters::outbound;
use crate::config::{Config, MethodKind, ResolvedMethod};

pub fn build(cfg: &Config) -> std::io::Result<Arc<TrueIdApp>> {
    cfg.refuse_mocks_unless_allowed()?;
    let resolved = cfg.validate()?;

    let template_store = Arc::new(
        outbound::FileTemplateStore::open(&cfg.paths.templates)
            .map_err(|e| std::io::Error::other(e.to_string()))?,
    );

    let mut methods: Vec<Arc<dyn BiometricAuthenticator>> =
        Vec::with_capacity(resolved.methods.len());
    for method in &resolved.methods {
        let built = match method.kind {
            MethodKind::Face => build_face(cfg, method)?,
        };
        methods.push(built);
    }

    let app = TrueIdApp::new(TrueIdAppDeps {
        methods,
        default_method: resolved.default_method,
        template_store,
    })
    .map_err(|e| std::io::Error::other(e.to_string()))?;

    Ok(Arc::new(app))
}

fn build_face(
    cfg: &Config,
    method: &ResolvedMethod,
) -> std::io::Result<Arc<dyn BiometricAuthenticator>> {
    let use_rgb = method.camera.enable_rgb;
    let modality = if use_rgb {
        StreamModality::Rgb
    } else {
        StreamModality::Ir
    };
    let index = if use_rgb {
        method.camera.rgb_index
    } else {
        method.camera.ir_index
    };

    let debug_v4l = cfg
        .paths
        .debug_v4l_frames
        .as_ref()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let video: Arc<dyn VideoSource> = if method.camera.mock {
        Arc::new(outbound::MockVideoSource::with_modality(modality))
    } else {
        Arc::new(
            outbound::V4lVideoSource::open_with_dimensions(
                index,
                method.camera.width,
                method.camera.height,
                modality,
                method.camera.v4l.rotate_180,
                method.camera.v4l.flip_vertical,
                debug_v4l,
            )
            .map_err(|e| {
                std::io::Error::other(format!(
                    "method `{}` camera open failed (index {index}): {e}. \
                     Set `camera.mock: true` and {ALLOW}=1 for local mock mode.",
                    method.id,
                    ALLOW = crate::config::ALLOW_MOCKS_ENV
                ))
            })?,
        )
    };

    smoke_camera(method.id.as_str(), &*video)?;

    let face_embedder: Arc<dyn trueid_core::FaceEmbedder> = if method.development.mock_embedder {
        Arc::new(outbound::MockFaceEmbedder::new(Embedding::new(vec![
            1.0, 0.0, 0.0,
        ])))
    } else {
        let p = PathBuf::from(&method.models.face_embedding);
        outbound::build_face_embedder(&p).map_err(std::io::Error::other)?
    };

    let detector: Arc<dyn trueid_core::FaceDetector> = if method.development.mock_detector {
        Arc::new(outbound::FullFrameFaceDetector)
    } else {
        let p = PathBuf::from(&method.models.face_detector);
        outbound::build_face_detector(&p).map_err(std::io::Error::other)?
    };

    let debug_aligned = cfg
        .paths
        .debug_aligned_faces
        .as_ref()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let aligner: Arc<dyn trueid_core::FaceAligner> = if method.development.passthrough_aligner {
        Arc::new(outbound::PassthroughFaceAligner)
    } else {
        Arc::new(outbound::LandmarkWarpAligner::with_debug_dir(debug_aligned))
    };

    let pose_estimator: Arc<dyn trueid_core::FacePoseEstimator> =
        if method.development.passthrough_pose_estimator || method.development.mock_detector {
            Arc::new(outbound::PassthroughFacePoseEstimator)
        } else {
            Arc::new(outbound::GeometricLandmarkPoseEstimator::default())
        };

    let liveness: Arc<dyn trueid_core::LivenessChecker> = if method.development.passthrough_liveness
    {
        Arc::new(outbound::AlwaysLiveLiveness)
    } else {
        Arc::new(outbound::TextureLiveness::new(
            method.liveness.min_laplacian_var,
            method.liveness.min_luma_std,
        ))
    };

    let health = Arc::new(outbound::ProbeHealth::new(Arc::clone(&video)));
    let id = MethodId::new(method.id.as_str()).map_err(|e| std::io::Error::other(e.to_string()))?;

    tracing::info!(
        method = %id,
        embedder = %face_embedder.embedder_id(),
        ?modality,
        embedding_dim = face_embedder.embedding_dim(),
        "face method"
    );

    let face = FaceAuthenticator::new(FaceAuthenticatorDeps {
        id,
        health,
        video,
        detector,
        aligner,
        pose_estimator,
        liveness,
        face_embedder,
        matcher: Arc::new(outbound::CosineMatcher::new(method.match_threshold)),
        streaming: method.streaming,
    });
    Ok(Arc::new(face))
}

fn smoke_camera(method: &str, video: &dyn VideoSource) -> std::io::Result<()> {
    match video.open_session() {
        Ok(mut session) => {
            session.next_frame().map_err(|e| {
                std::io::Error::other(format!(
                    "method `{method}` camera smoke next_frame failed: {e}"
                ))
            })?;
            Ok(())
        }
        Err(CaptureError::Busy) => {
            tracing::warn!(method, "camera busy during smoke test; continuing");
            Ok(())
        }
        Err(e) => Err(std::io::Error::other(format!(
            "method `{method}` camera smoke open_session failed: {e}"
        ))),
    }
}
