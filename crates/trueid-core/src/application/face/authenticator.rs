//! Face strategy. Capture, averaging, and quorum stay here so the application
//! service never sees a frame or an embedding.

use std::sync::Arc;
use std::time::Instant;

use crate::application::streaming::{StreamLimits, StreamingPolicy};
use crate::application::verification_decision::VerificationDecider;
use crate::domain::error::DomainError;
use crate::domain::{
    Embedding, EnrollmentRecord, MethodId, PipelineFingerprint, TEMPLATE_SCHEMA_VERSION,
    TemplateBundle,
};
use crate::ports::{
    BiometricAuthenticator, CaptureError, CaptureIntent, EmbeddingMatcher, FaceAligner,
    FaceDetector, FaceEmbedder, FacePoseEstimator, Health, HealthStatus, LivenessChecker,
    MethodError, Progress, VideoSession, VideoSource,
};

use super::error::FaceError;
use super::pipeline::FacePipeline;
use super::record::{decode_templates, encode_templates};

pub struct FaceAuthenticatorDeps {
    pub id: MethodId,
    pub health: Arc<dyn Health>,
    pub video: Arc<dyn VideoSource>,
    pub detector: Arc<dyn FaceDetector>,
    pub aligner: Arc<dyn FaceAligner>,
    pub pose_estimator: Arc<dyn FacePoseEstimator>,
    pub liveness: Arc<dyn LivenessChecker>,
    pub face_embedder: Arc<dyn FaceEmbedder>,
    pub matcher: Arc<dyn EmbeddingMatcher>,
    pub streaming: StreamingPolicy,
}

pub struct FaceAuthenticator {
    id: MethodId,
    pipeline_id: String,
    health: Arc<dyn Health>,
    video: Arc<dyn VideoSource>,
    pipeline: FacePipeline,
    verification: VerificationDecider,
    streaming: StreamingPolicy,
    fingerprint: PipelineFingerprint,
}

impl FaceAuthenticator {
    pub fn new(deps: FaceAuthenticatorDeps) -> Self {
        let fingerprint = PipelineFingerprint::new(
            deps.face_embedder.embedder_id(),
            deps.video.modality(),
            deps.face_embedder.embedding_dim(),
        );
        let pipeline_id = fingerprint.token();
        Self {
            id: deps.id,
            pipeline_id,
            health: deps.health,
            video: deps.video,
            pipeline: FacePipeline::new(
                deps.detector,
                deps.aligner,
                deps.pose_estimator,
                deps.liveness,
                deps.face_embedder,
            ),
            verification: VerificationDecider::new(deps.matcher),
            streaming: deps.streaming,
            fingerprint,
        }
    }

    fn record_from_templates(&self, templates: Vec<Embedding>) -> EnrollmentRecord {
        EnrollmentRecord {
            method_id: self.id.clone(),
            pipeline_id: Some(self.pipeline_id.clone()),
            payload: encode_templates(&templates),
        }
    }

    fn templates_from(&self, record: &EnrollmentRecord) -> Result<Vec<Embedding>, MethodError> {
        let templates = decode_templates(&record.payload)?;
        if templates.is_empty() {
            return Err(MethodError::new(
                "store",
                "face enrollment contains no templates",
            ));
        }
        Ok(templates)
    }

    fn open_capture(
        &self,
        limits: StreamLimits,
        progress: &dyn Progress,
    ) -> Result<(Box<dyn VideoSession>, StreamLimits), FaceError> {
        let limits = limits
            .validate()
            .map_err(|e| FaceError::Capture(CaptureError::Failed(e.to_string())))?;
        progress.report("open_session", None);
        let mut session = self.video.open_session()?;
        progress.report("warmup", None);
        for i in 0..limits.warmup_discard {
            session.next_frame()?;
            tracing::trace!(frame = i, "warmup discard");
        }
        Ok((session, limits))
    }

    fn pull_probes<T>(
        &self,
        op: &'static str,
        limits: StreamLimits,
        progress: &dyn Progress,
        mut on_probes: impl FnMut(&[Option<Embedding>]) -> Option<T>,
    ) -> Result<(Vec<Option<Embedding>>, Option<T>), FaceError> {
        tracing::info!(
            op,
            method = %self.id,
            warmup_discard = limits.warmup_discard,
            max_frames = limits.max_frames,
            "stream limits"
        );

        let t_stream = Instant::now();
        let (mut session, limits) = self.open_capture(limits, progress)?;
        let mut probes = Vec::with_capacity(limits.max_frames as usize);
        for i in 0..limits.max_frames {
            progress.report("frame", Some(i));
            let frame = session.next_frame()?;
            let emb = self.pipeline.try_embed(&frame)?;
            if emb.is_none() {
                tracing::debug!(op, frame_index = i, "frame skipped");
            } else {
                tracing::debug!(op, frame_index = i, "frame contributed embedding");
            }
            probes.push(emb);
            if let Some(stop) = on_probes(&probes) {
                tracing::info!(
                    op,
                    frames_tried = probes.len(),
                    elapsed_ms = t_stream.elapsed().as_millis(),
                    "stream early stop"
                );
                return Ok((probes, Some(stop)));
            }
        }

        tracing::info!(
            op,
            collected = probes.iter().flatten().count(),
            elapsed_ms = t_stream.elapsed().as_millis(),
            "stream processed"
        );
        Ok((probes, None))
    }

    fn template_from_capture(
        &self,
        op: &'static str,
        limits: StreamLimits,
        progress: &dyn Progress,
    ) -> Result<Embedding, FaceError> {
        let (probes, _) = self.pull_probes::<()>(op, limits, progress, |_| None)?;
        let embeddings: Vec<Embedding> = probes.into_iter().flatten().collect();
        if embeddings.is_empty() {
            tracing::warn!(op, "no usable embeddings from any frame");
            return Err(DomainError::NoUsableFaceInCapture.into());
        }
        let template =
            Embedding::try_average(&embeddings).ok_or(DomainError::EmbeddingAggregationFailed)?;
        debug_assert_eq!(
            template.dim(),
            self.fingerprint.embedding_dim,
            "embedder dim drifted from pipeline fingerprint"
        );
        tracing::info!(
            op,
            from_frames = embeddings.len(),
            template_dim = template.dim(),
            "template averaged"
        );
        Ok(template)
    }
}

impl BiometricAuthenticator for FaceAuthenticator {
    fn id(&self) -> &MethodId {
        &self.id
    }

    fn pipeline_id(&self) -> &str {
        &self.pipeline_id
    }

    fn health(&self) -> HealthStatus {
        self.health.status()
    }

    fn capture(
        &self,
        existing: Option<&EnrollmentRecord>,
        intent: CaptureIntent,
        progress: &dyn Progress,
    ) -> Result<EnrollmentRecord, MethodError> {
        let op = match intent {
            CaptureIntent::Create => "enroll",
            CaptureIntent::Append => "add_template",
        };
        let template = self
            .template_from_capture(op, self.streaming.enroll, progress)
            .map_err(FaceError::into_method)?;
        let templates = match intent {
            CaptureIntent::Create => vec![template],
            CaptureIntent::Append => {
                let Some(existing) = existing else {
                    return Err(MethodError::new(
                        "no_enrollment",
                        "no enrolled template for this user",
                    ));
                };
                let mut templates = self.templates_from(existing)?;
                templates.push(template);
                templates
            }
        };
        Ok(self.record_from_templates(templates))
    }

    fn verify(
        &self,
        enrolled: &EnrollmentRecord,
        progress: &dyn Progress,
    ) -> Result<bool, MethodError> {
        let templates = self.templates_from(enrolled)?;
        let bundle = TemplateBundle {
            schema_version: TEMPLATE_SCHEMA_VERSION,
            pipeline: Some(self.fingerprint.clone()),
            templates,
        };
        let n_templates = bundle.templates.len();
        tracing::info!(
            method = %self.id,
            templates = n_templates,
            template_dim = bundle.templates.first().map(|e| e.dim()).unwrap_or(0),
            "verify: templates loaded"
        );

        let t_stream = Instant::now();
        let (probes, early) = self
            .pull_probes("verify", self.streaming.verify, progress, |probes| {
                let outcome = self.verification.verify_burst(&bundle, probes);
                outcome.accepted.then_some(outcome)
            })
            .map_err(FaceError::into_method)?;

        let outcome = early.unwrap_or_else(|| self.verification.verify_burst(&bundle, &probes));
        tracing::info!(
            accepted = outcome.accepted,
            quorum = outcome.quorum,
            best_sim = outcome.best_sim,
            has_probe = outcome.has_probe,
            elapsed_ms = t_stream.elapsed().as_millis(),
            templates = n_templates,
            "verify: match"
        );
        Ok(outcome.accepted)
    }
}
