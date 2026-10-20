//! Application service: enroll / verify / add-template over a video stream.
//!
//! This is the inbound port. Driving adapters call these methods; they do not
//! reach outbound adapters directly.

use std::sync::Arc;
use std::time::Instant;

use crate::domain::error::DomainError;
use crate::domain::{Embedding, PipelineFingerprint, TemplateBundle, UserId};
use crate::ports::{
    EmbeddingMatcher, FaceAligner, FaceDetector, FaceEmbedder, FacePoseEstimator, Health,
    HealthStatus, LivenessChecker, TemplateStore, VideoSession, VideoSource,
};

use super::error::AppError;
use super::pipeline::FacePipeline;
use super::progress::{NoopProgress, Progress};
use super::verification_decision::{VerificationDecider, template_quorum_required};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamLimits {
    pub warmup_discard: u32,
    pub max_frames: u32,
}

impl StreamLimits {
    pub const fn new(warmup_discard: u32, max_frames: u32) -> Self {
        Self {
            warmup_discard,
            max_frames,
        }
    }

    pub fn validate(self) -> Result<Self, AppError> {
        if self.max_frames == 0 {
            return Err(AppError::InvalidConfig(
                "StreamLimits.max_frames must be >= 1".into(),
            ));
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamingPolicy {
    pub enroll: StreamLimits,
    pub verify: StreamLimits,
}

impl Default for StreamingPolicy {
    fn default() -> Self {
        Self {
            enroll: StreamLimits::new(2, 5),
            verify: StreamLimits::new(2, 3),
        }
    }
}

impl StreamingPolicy {
    pub fn validate(self) -> Result<Self, AppError> {
        Ok(Self {
            enroll: self.enroll.validate()?,
            verify: self.verify.validate()?,
        })
    }
}

pub struct TrueIdAppDeps {
    pub health: Arc<dyn Health>,
    pub video: Arc<dyn VideoSource>,
    pub detector: Arc<dyn FaceDetector>,
    pub aligner: Arc<dyn FaceAligner>,
    pub pose_estimator: Arc<dyn FacePoseEstimator>,
    pub liveness: Arc<dyn LivenessChecker>,
    pub face_embedder: Arc<dyn FaceEmbedder>,
    pub template_store: Arc<dyn TemplateStore>,
    pub matcher: Arc<dyn EmbeddingMatcher>,
    pub streaming: StreamingPolicy,
    /// Live pipeline identity stamped onto new enrollments.
    pub pipeline: PipelineFingerprint,
}

pub struct TrueIdApp {
    health: Arc<dyn Health>,
    video: Arc<dyn VideoSource>,
    pipeline: FacePipeline,
    template_store: Arc<dyn TemplateStore>,
    verification: VerificationDecider,
    streaming: StreamingPolicy,
    fingerprint: PipelineFingerprint,
}

impl TrueIdApp {
    pub fn new(deps: TrueIdAppDeps) -> Self {
        Self {
            health: deps.health,
            video: deps.video,
            pipeline: FacePipeline::new(
                deps.detector,
                deps.aligner,
                deps.pose_estimator,
                deps.liveness,
                deps.face_embedder,
            ),
            template_store: deps.template_store,
            verification: VerificationDecider::new(deps.matcher.clone()),
            streaming: deps.streaming,
            fingerprint: deps.pipeline,
        }
    }

    pub fn pipeline_fingerprint(&self) -> &PipelineFingerprint {
        &self.fingerprint
    }

    fn require_healthy(&self) -> Result<(), AppError> {
        match self.health.status() {
            HealthStatus::Healthy => Ok(()),
            HealthStatus::Degraded { reason } => Err(AppError::Unhealthy(reason)),
        }
    }

    fn ensure_pipeline_compatible(&self, bundle: &TemplateBundle) -> Result<(), AppError> {
        match &bundle.pipeline {
            None => Err(DomainError::LegacyTemplatesRequireReenroll.into()),
            Some(stored) if stored.compatible_with(&self.fingerprint) => Ok(()),
            Some(stored) => Err(DomainError::PipelineMismatch(format!(
                "stored embedder={} modality={:?} dim={}; live embedder={} modality={:?} dim={}",
                stored.embedder_id,
                stored.modality,
                stored.embedding_dim,
                self.fingerprint.embedder_id,
                self.fingerprint.modality,
                self.fingerprint.embedding_dim,
            ))
            .into()),
        }
    }

    fn load_enrolled(&self, user: &UserId) -> Result<TemplateBundle, AppError> {
        let bundle = self
            .template_store
            .load_all(user)?
            .filter(|b| b.has_any_enrollment())
            .ok_or(DomainError::NoEnrolledTemplate)?;
        self.ensure_pipeline_compatible(&bundle)?;
        Ok(bundle)
    }

    fn open_capture(
        &self,
        limits: StreamLimits,
        progress: &dyn Progress,
    ) -> Result<(Box<dyn VideoSession>, StreamLimits), AppError> {
        let limits = limits.validate()?;
        progress.report("open_session", None);
        let mut session = self.video.open_session()?;
        progress.report("warmup", None);
        for i in 0..limits.warmup_discard {
            session.next_frame()?;
            tracing::trace!(frame = i, "warmup discard");
        }
        Ok((session, limits))
    }

    /// Pull up to `limits.max_frames` embeddings. `early_stop` sees the probes
    /// so far (including skipped frames as `None`) and may end the burst early.
    fn pull_probes(
        &self,
        op: &'static str,
        limits: StreamLimits,
        progress: &dyn Progress,
        mut early_stop: impl FnMut(&[Option<Embedding>]) -> bool,
    ) -> Result<Vec<Option<Embedding>>, AppError> {
        tracing::info!(
            op,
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
            if early_stop(&probes) {
                tracing::info!(
                    op,
                    frames_tried = probes.len(),
                    elapsed_ms = t_stream.elapsed().as_millis(),
                    "stream early stop"
                );
                return Ok(probes);
            }
        }

        tracing::info!(
            op,
            collected = probes.iter().flatten().count(),
            elapsed_ms = t_stream.elapsed().as_millis(),
            "stream processed"
        );
        Ok(probes)
    }

    fn template_from_capture(
        &self,
        op: &'static str,
        limits: StreamLimits,
        progress: &dyn Progress,
    ) -> Result<Embedding, AppError> {
        let probes = self.pull_probes(op, limits, progress, |_| false)?;
        let embeddings: Vec<Embedding> = probes.into_iter().flatten().collect();
        if embeddings.is_empty() {
            tracing::warn!(op, "no usable embeddings from any frame");
            return Err(DomainError::NoUsableFaceInCapture.into());
        }
        let template =
            Embedding::try_average(&embeddings).ok_or(DomainError::EmbeddingAggregationFailed)?;
        tracing::info!(
            op,
            from_frames = embeddings.len(),
            template_dim = template.dim(),
            "template averaged"
        );
        Ok(template)
    }

    pub fn ping(&self) -> Result<(), AppError> {
        self.require_healthy()
    }

    pub fn verify(&self, user: &UserId) -> Result<bool, AppError> {
        self.verify_with(user, &NoopProgress)
    }

    pub fn verify_with(&self, user: &UserId, progress: &dyn Progress) -> Result<bool, AppError> {
        let span = tracing::info_span!("verify", uid = user.0);
        let _g = span.enter();
        self.require_healthy()?;

        let bundle = self.load_enrolled(user)?;
        let n_templates = bundle.templates.len();
        let quorum_need = template_quorum_required(n_templates);
        tracing::info!(
            templates = n_templates,
            quorum_required = quorum_need,
            template_dim = bundle.templates.first().map(|e| e.dim()).unwrap_or(0),
            "verify: templates loaded"
        );

        let t_stream = Instant::now();
        let probes = self.pull_probes("verify", self.streaming.verify, progress, |probes| {
            self.verification.verify_burst(&bundle, probes).accepted
        })?;

        let outcome = self.verification.verify_burst(&bundle, &probes);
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

    pub fn enroll(&self, user: &UserId) -> Result<(), AppError> {
        self.enroll_with(user, &NoopProgress)
    }

    pub fn enroll_with(&self, user: &UserId, progress: &dyn Progress) -> Result<(), AppError> {
        let span = tracing::info_span!("enroll", uid = user.0);
        let _g = span.enter();
        self.require_healthy()?;

        if self
            .template_store
            .load_all(user)?
            .is_some_and(|b| b.has_any_enrollment())
        {
            return Err(DomainError::AlreadyEnrolled.into());
        }

        let template = self.template_from_capture("enroll", self.streaming.enroll, progress)?;
        if template.dim() != self.fingerprint.embedding_dim {
            return Err(AppError::InvalidConfig(format!(
                "embedder produced dim {} but pipeline fingerprint expects {}",
                template.dim(),
                self.fingerprint.embedding_dim
            )));
        }
        let mut bundle = TemplateBundle::with_pipeline(self.fingerprint.clone());
        bundle.templates.push(template);
        self.template_store.save_all(user, &bundle)?;
        tracing::info!(
            embedder = %self.fingerprint.embedder_id,
            dim = self.fingerprint.embedding_dim,
            "enroll: stored ok"
        );
        Ok(())
    }

    pub fn add_template(&self, user: &UserId) -> Result<(), AppError> {
        self.add_template_with(user, &NoopProgress)
    }

    pub fn add_template_with(
        &self,
        user: &UserId,
        progress: &dyn Progress,
    ) -> Result<(), AppError> {
        let span = tracing::info_span!("add_template", uid = user.0);
        let _g = span.enter();
        self.require_healthy()?;

        let mut bundle = self.load_enrolled(user)?;
        tracing::debug!(
            existing_templates = bundle.templates.len(),
            "add_template: loaded existing"
        );

        let new_t = self.template_from_capture("add_template", self.streaming.enroll, progress)?;
        bundle.templates.push(new_t);
        tracing::info!(
            templates = bundle.templates.len(),
            template_dim = bundle.templates.last().map(|e| e.dim()).unwrap_or(0),
            "add_template: appended templates"
        );
        self.template_store.save_all(user, &bundle)?;
        tracing::info!("add_template: stored ok");
        Ok(())
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
