use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::application::face::{FaceAuthenticator, FaceAuthenticatorDeps};
use crate::application::streaming::StreamingPolicy;
use crate::domain::{
    BoundingBox, Embedding, EnrollmentRecord, FaceDetection, Frame, MethodId, PipelineFingerprint,
    PixelFormat, StreamModality,
};
use crate::ports::{
    AlignError, BiometricAuthenticator, CaptureError, CaptureIntent, DetectError, EmbeddingMatcher,
    FaceAligner, FaceDetector, FaceEmbedError, FaceEmbedder, FacePoseEstimator, Health,
    HealthStatus, LivenessChecker, LivenessError, MethodError, PoseError, StoreError,
    TemplateStore, VideoSession, VideoSource,
};

struct MemoryStore {
    inner: std::sync::Mutex<std::collections::HashMap<(UserId, MethodId), EnrollmentRecord>>,
}

impl MemoryStore {
    fn empty() -> Self {
        Self {
            inner: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    fn insert(&self, user: UserId, record: EnrollmentRecord) {
        self.inner
            .lock()
            .unwrap()
            .insert((user, record.method_id.clone()), record);
    }
}

impl TemplateStore for MemoryStore {
    fn load(
        &self,
        user: &UserId,
        method: &MethodId,
    ) -> Result<Option<EnrollmentRecord>, StoreError> {
        Ok(self
            .inner
            .lock()
            .unwrap()
            .get(&(*user, method.clone()))
            .cloned())
    }

    fn save(&self, user: &UserId, record: &EnrollmentRecord) -> Result<(), StoreError> {
        self.inner
            .lock()
            .unwrap()
            .insert((*user, record.method_id.clone()), record.clone());
        Ok(())
    }
}

struct Scripted {
    id: MethodId,
    pipeline_id: String,
    health: HealthStatus,
    payload: Vec<u8>,
    captures: Arc<AtomicUsize>,
    verifies: Arc<AtomicUsize>,
}

impl Scripted {
    fn new(id: &str, payload: Vec<u8>, health: HealthStatus) -> Self {
        Self {
            id: MethodId::new(id).unwrap(),
            pipeline_id: format!("scripted:{id}"),
            health,
            payload,
            captures: Arc::new(AtomicUsize::new(0)),
            verifies: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl BiometricAuthenticator for Scripted {
    fn id(&self) -> &MethodId {
        &self.id
    }

    fn pipeline_id(&self) -> &str {
        &self.pipeline_id
    }

    fn health(&self) -> HealthStatus {
        self.health
    }

    fn capture(
        &self,
        _existing: Option<&EnrollmentRecord>,
        _intent: CaptureIntent,
        _progress: &dyn Progress,
    ) -> Result<EnrollmentRecord, MethodError> {
        self.captures.fetch_add(1, Ordering::SeqCst);
        Ok(EnrollmentRecord {
            method_id: self.id.clone(),
            pipeline_id: Some(self.pipeline_id.clone()),
            payload: self.payload.clone(),
        })
    }

    fn verify(
        &self,
        enrolled: &EnrollmentRecord,
        _progress: &dyn Progress,
    ) -> Result<bool, MethodError> {
        self.verifies.fetch_add(1, Ordering::SeqCst);
        Ok(enrolled.payload == self.payload)
    }
}

fn app_with(methods: Vec<Arc<Scripted>>, default: &MethodId, store: Arc<MemoryStore>) -> TrueIdApp {
    let methods = methods
        .into_iter()
        .map(|m| m as Arc<dyn BiometricAuthenticator>)
        .collect();
    TrueIdApp::new(TrueIdAppDeps {
        methods,
        default_method: default.clone(),
        template_store: store,
    })
    .unwrap()
}

#[test]
fn default_method_is_used_when_the_request_omits_one() {
    let alpha = Arc::new(Scripted::new(
        "alpha",
        b"alpha".to_vec(),
        HealthStatus::Healthy,
    ));
    let beta = Arc::new(Scripted::new(
        "beta",
        b"beta".to_vec(),
        HealthStatus::Healthy,
    ));
    let store = Arc::new(MemoryStore::empty());
    let app = app_with(
        vec![Arc::clone(&alpha), Arc::clone(&beta)],
        alpha.id(),
        Arc::clone(&store),
    );

    app.enroll(&UserId(1)).unwrap();

    assert!(store.load(&UserId(1), alpha.id()).unwrap().is_some());
    assert!(store.load(&UserId(1), beta.id()).unwrap().is_none());
    assert_eq!(alpha.captures.load(Ordering::SeqCst), 1);
    assert_eq!(beta.captures.load(Ordering::SeqCst), 0);
}

#[test]
fn explicit_method_does_not_touch_the_other_enrollment() {
    let alpha = Arc::new(Scripted::new(
        "alpha",
        b"alpha".to_vec(),
        HealthStatus::Healthy,
    ));
    let beta = Arc::new(Scripted::new(
        "beta",
        b"beta".to_vec(),
        HealthStatus::Healthy,
    ));
    let store = Arc::new(MemoryStore::empty());
    let app = app_with(
        vec![Arc::clone(&alpha), Arc::clone(&beta)],
        alpha.id(),
        Arc::clone(&store),
    );

    app.enroll_with(&UserId(1), Some(alpha.id()), &NoopProgress)
        .unwrap();
    app.enroll_with(&UserId(1), Some(beta.id()), &NoopProgress)
        .unwrap();

    let stored_alpha = store.load(&UserId(1), alpha.id()).unwrap().unwrap();
    let stored_beta = store.load(&UserId(1), beta.id()).unwrap().unwrap();
    assert_eq!(stored_alpha.payload, b"alpha");
    assert_eq!(stored_beta.payload, b"beta");
    assert!(
        app.verify_with(&UserId(1), Some(alpha.id()), &NoopProgress)
            .unwrap()
    );
    assert!(
        app.verify_with(&UserId(1), Some(beta.id()), &NoopProgress)
            .unwrap()
    );
    assert_eq!(alpha.verifies.load(Ordering::SeqCst), 1);
    assert_eq!(beta.verifies.load(Ordering::SeqCst), 1);
}

#[test]
fn unknown_method_fails_before_capture() {
    let alpha = Arc::new(Scripted::new(
        "alpha",
        b"alpha".to_vec(),
        HealthStatus::Healthy,
    ));
    let store = Arc::new(MemoryStore::empty());
    let app = app_with(vec![Arc::clone(&alpha)], alpha.id(), store);
    let unknown = MethodId::new("voice").unwrap();

    let err = app
        .verify_with(&UserId(1), Some(&unknown), &NoopProgress)
        .unwrap_err();

    assert_eq!(err.code(), "unknown_method");
    assert_eq!(alpha.captures.load(Ordering::SeqCst), 0);
    assert_eq!(alpha.verifies.load(Ordering::SeqCst), 0);
}

#[test]
fn append_on_empty_store_does_not_capture() {
    let alpha = Arc::new(Scripted::new(
        "alpha",
        b"alpha".to_vec(),
        HealthStatus::Healthy,
    ));
    let store = Arc::new(MemoryStore::empty());
    let app = app_with(vec![Arc::clone(&alpha)], alpha.id(), store);

    let err = app
        .add_template_with(&UserId(1), Some(alpha.id()), &NoopProgress)
        .unwrap_err();

    assert_eq!(err.code(), "no_enrollment");
    assert_eq!(alpha.captures.load(Ordering::SeqCst), 0);
}

#[test]
fn create_on_full_store_does_not_capture_again() {
    let alpha = Arc::new(Scripted::new(
        "alpha",
        b"alpha".to_vec(),
        HealthStatus::Healthy,
    ));
    let store = Arc::new(MemoryStore::empty());
    let app = app_with(vec![Arc::clone(&alpha)], alpha.id(), Arc::clone(&store));
    app.enroll_with(&UserId(1), Some(alpha.id()), &NoopProgress)
        .unwrap();

    let err = app
        .enroll_with(&UserId(1), Some(alpha.id()), &NoopProgress)
        .unwrap_err();

    assert_eq!(err.code(), "already_enrolled");
    assert_eq!(alpha.captures.load(Ordering::SeqCst), 1);
    assert_eq!(
        store.load(&UserId(1), alpha.id()).unwrap().unwrap().payload,
        b"alpha"
    );
}

#[test]
fn each_methods_health_is_independent() {
    let alpha = Arc::new(Scripted::new(
        "alpha",
        b"alpha".to_vec(),
        HealthStatus::Degraded {
            reason: "alpha offline",
        },
    ));
    let beta = Arc::new(Scripted::new(
        "beta",
        b"beta".to_vec(),
        HealthStatus::Healthy,
    ));
    let store = Arc::new(MemoryStore::empty());
    let app = app_with(
        vec![Arc::clone(&alpha), Arc::clone(&beta)],
        alpha.id(),
        store,
    );

    assert!(
        app.ping()
            .unwrap_err()
            .to_string()
            .contains("alpha offline")
    );
    app.enroll_with(&UserId(1), Some(beta.id()), &NoopProgress)
        .unwrap();
    let err = app
        .enroll_with(&UserId(1), Some(alpha.id()), &NoopProgress)
        .unwrap_err();
    assert!(err.to_string().contains("alpha offline"));
    assert_eq!(alpha.captures.load(Ordering::SeqCst), 0);
    assert_eq!(beta.captures.load(Ordering::SeqCst), 1);
}

#[test]
fn pipeline_mismatch_refuses_verify_before_the_method_runs() {
    let alpha = Arc::new(Scripted::new(
        "alpha",
        b"alpha".to_vec(),
        HealthStatus::Healthy,
    ));
    let store = Arc::new(MemoryStore::empty());
    store.insert(
        UserId(1),
        EnrollmentRecord {
            method_id: alpha.id().clone(),
            pipeline_id: Some("other-pipeline".into()),
            payload: b"alpha".to_vec(),
        },
    );
    let app = app_with(vec![Arc::clone(&alpha)], alpha.id(), store);

    let err = app
        .verify_with(&UserId(1), Some(alpha.id()), &NoopProgress)
        .unwrap_err();

    assert_eq!(err.code(), "pipeline_mismatch");
    assert_eq!(alpha.verifies.load(Ordering::SeqCst), 0);
}

#[test]
fn legacy_record_without_pipeline_requires_reenroll() {
    let alpha = Arc::new(Scripted::new(
        "alpha",
        b"alpha".to_vec(),
        HealthStatus::Healthy,
    ));
    let store = Arc::new(MemoryStore::empty());
    store.insert(
        UserId(1),
        EnrollmentRecord {
            method_id: alpha.id().clone(),
            pipeline_id: None,
            payload: b"alpha".to_vec(),
        },
    );
    let app = app_with(vec![Arc::clone(&alpha)], alpha.id(), store);

    let err = app.verify(&UserId(1)).unwrap_err();

    assert_eq!(err.code(), "legacy_templates");
    assert_eq!(alpha.verifies.load(Ordering::SeqCst), 0);
}

struct OkHealth;
impl Health for OkHealth {
    fn status(&self) -> HealthStatus {
        HealthStatus::Healthy
    }
}

struct BadHealth;
impl Health for BadHealth {
    fn status(&self) -> HealthStatus {
        HealthStatus::Degraded {
            reason: "camera offline",
        }
    }
}

struct TestVideoSession {
    frame: Frame,
}

impl VideoSession for TestVideoSession {
    fn next_frame(&mut self) -> Result<Frame, CaptureError> {
        Ok(self.frame.clone())
    }
}

struct TestVideo;

impl VideoSource for TestVideo {
    fn modality(&self) -> StreamModality {
        StreamModality::Rgb
    }

    fn open_session(&self) -> Result<Box<dyn VideoSession>, CaptureError> {
        Ok(Box::new(TestVideoSession {
            frame: Frame::new(StreamModality::Rgb, 1, 1, PixelFormat::Gray8, vec![0])
                .expect("1×1 Gray8 is 1 byte"),
        }))
    }
}

struct ConstFaceEmbedder {
    out: Embedding,
}

impl FaceEmbedder for ConstFaceEmbedder {
    fn embed(&self, _frame: &Frame) -> Result<Embedding, FaceEmbedError> {
        Ok(self.out.clone())
    }

    fn embedder_id(&self) -> &str {
        "test:const"
    }

    fn embedding_dim(&self) -> usize {
        self.out.dim()
    }
}

struct FullFrameDetector;

impl FaceDetector for FullFrameDetector {
    fn detect_primary(&self, _frame: &Frame) -> Result<Option<FaceDetection>, DetectError> {
        Ok(Some(FaceDetection {
            bbox: BoundingBox::full_frame(),
            landmarks: None,
        }))
    }
}

struct CloneAligner;

impl FaceAligner for CloneAligner {
    fn align(&self, frame: &Frame, _detection: &FaceDetection) -> Result<Frame, AlignError> {
        Ok(frame.clone())
    }
}

struct AlwaysFrontalPose;

impl FacePoseEstimator for AlwaysFrontalPose {
    fn check_frontal(
        &self,
        _aligned_face: &Frame,
        _detection: &FaceDetection,
    ) -> Result<(), PoseError> {
        Ok(())
    }
}

struct AlwaysLive;

impl LivenessChecker for AlwaysLive {
    fn verify_live(&self, _aligned_face: &Frame) -> Result<(), LivenessError> {
        Ok(())
    }
}

struct ExactMatcher;
impl EmbeddingMatcher for ExactMatcher {
    fn matches(&self, probe: &Embedding, enrolled: &Embedding) -> bool {
        probe == enrolled
    }

    fn similarity(&self, probe: &Embedding, enrolled: &Embedding) -> Option<f32> {
        Some(if probe == enrolled { 1.0 } else { 0.0 })
    }
}

fn face_record(templates: Vec<Embedding>) -> EnrollmentRecord {
    let dim = templates.first().map(|e| e.dim()).unwrap_or(0);
    let fingerprint = PipelineFingerprint::new("test:const", StreamModality::Rgb, dim);
    EnrollmentRecord {
        method_id: MethodId::face(),
        pipeline_id: Some(fingerprint.token()),
        payload: crate::application::face::encode_templates(&templates),
    }
}

fn face_app(
    health: Arc<dyn Health>,
    detector: Arc<dyn FaceDetector>,
    store: Arc<MemoryStore>,
    embed_out: Embedding,
) -> TrueIdApp {
    let face = Arc::new(FaceAuthenticator::new(FaceAuthenticatorDeps {
        id: MethodId::face(),
        health,
        video: Arc::new(TestVideo),
        detector,
        aligner: Arc::new(CloneAligner),
        pose_estimator: Arc::new(AlwaysFrontalPose),
        liveness: Arc::new(AlwaysLive),
        face_embedder: Arc::new(ConstFaceEmbedder { out: embed_out }),
        matcher: Arc::new(ExactMatcher),
        streaming: StreamingPolicy::default(),
    }));
    TrueIdApp::new(TrueIdAppDeps {
        default_method: face.id().clone(),
        methods: vec![face],
        template_store: store,
    })
    .unwrap()
}

fn app_with_store(store: Arc<MemoryStore>, embed_out: Embedding) -> TrueIdApp {
    face_app(
        Arc::new(OkHealth),
        Arc::new(FullFrameDetector),
        store,
        embed_out,
    )
}

#[test]
fn ping_ok_when_healthy() {
    let store = Arc::new(MemoryStore::empty());
    let app = app_with_store(store, Embedding::new(vec![1.0, 0.0]));
    assert!(app.ping().is_ok());
}

#[test]
fn ping_err_when_degraded() {
    let app = face_app(
        Arc::new(BadHealth),
        Arc::new(FullFrameDetector),
        Arc::new(MemoryStore::empty()),
        Embedding::new(vec![1.0]),
    );
    let err = app.ping().unwrap_err();
    assert!(err.to_string().contains("camera offline"));
}

#[test]
fn verify_no_template() {
    let store = Arc::new(MemoryStore::empty());
    let app = app_with_store(store, Embedding::new(vec![1.0, 0.0]));
    let err = app.verify(&UserId(1000)).unwrap_err();
    assert_eq!(err.code(), "no_enrollment");
}

#[test]
fn verify_match() {
    let emb = Embedding::new(vec![0.5, 0.5, 0.0]);
    let store = Arc::new(MemoryStore::empty());
    store.insert(UserId(1000), face_record(vec![emb.clone()]));
    let app = app_with_store(store, emb);
    assert!(app.verify(&UserId(1000)).unwrap());
}

#[test]
fn verify_mismatch() {
    let store = Arc::new(MemoryStore::empty());
    store.insert(
        UserId(1000),
        face_record(vec![Embedding::new(vec![1.0, 0.0, 0.0])]),
    );
    let app = app_with_store(store, Embedding::new(vec![0.0, 1.0, 0.0]));
    assert!(!app.verify(&UserId(1000)).unwrap());
}

#[test]
fn enroll_stores_template() {
    let emb = Embedding::new(vec![0.25, 0.75, 0.0]);
    let store = Arc::new(MemoryStore::empty());
    let app = app_with_store(Arc::clone(&store), emb.clone());
    app.enroll(&UserId(2000)).unwrap();
    let loaded = store
        .load(&UserId(2000), &MethodId::face())
        .unwrap()
        .unwrap();
    let templates = crate::application::face::decode_templates(&loaded.payload).unwrap();
    assert_eq!(templates, vec![emb]);
    let expected = PipelineFingerprint::new("test:const", StreamModality::Rgb, 3).token();
    assert_eq!(loaded.pipeline_id.as_deref(), Some(expected.as_str()));
}

#[test]
fn verify_rejects_legacy_templates_without_pipeline() {
    let store = Arc::new(MemoryStore::empty());
    store.insert(
        UserId(9100),
        EnrollmentRecord {
            method_id: MethodId::face(),
            pipeline_id: None,
            payload: crate::application::face::encode_templates(&[Embedding::new(vec![1.0, 0.0])]),
        },
    );
    let app = app_with_store(store, Embedding::new(vec![1.0, 0.0]));
    let err = app.verify(&UserId(9100)).unwrap_err();
    assert_eq!(err.code(), "legacy_templates");
}

#[test]
fn verify_rejects_pipeline_mismatch() {
    let store = Arc::new(MemoryStore::empty());
    store.insert(
        UserId(9101),
        EnrollmentRecord {
            method_id: MethodId::face(),
            pipeline_id: Some("onnx:other.onnx\u{1e}rgb\u{1e}2".into()),
            payload: crate::application::face::encode_templates(&[Embedding::new(vec![1.0, 0.0])]),
        },
    );
    let app = app_with_store(store, Embedding::new(vec![1.0, 0.0]));
    let err = app.verify(&UserId(9101)).unwrap_err();
    assert_eq!(err.code(), "pipeline_mismatch");
}

#[test]
fn enroll_rejects_when_already_enrolled() {
    let emb = Embedding::new(vec![1.0, 0.0]);
    let store = Arc::new(MemoryStore::empty());
    store.insert(UserId(3000), face_record(vec![emb]));
    let app = app_with_store(store, Embedding::new(vec![0.0, 1.0]));
    let err = app.enroll(&UserId(3000)).unwrap_err();
    assert_eq!(err.code(), "already_enrolled");
}

#[test]
fn enroll_then_verify_succeeds() {
    let emb = Embedding::new(vec![9.0, 1.0, 0.0]);
    let store = Arc::new(MemoryStore::empty());
    let app = app_with_store(Arc::clone(&store), emb);
    app.enroll(&UserId(4000)).unwrap();
    assert!(app.verify(&UserId(4000)).unwrap());
}

#[test]
fn verify_accepts_when_quorum_met_two_templates_one_match() {
    let t0 = Embedding::new(vec![1.0, 0.0, 0.0]);
    let t1 = Embedding::new(vec![0.0, 1.0, 0.0]);
    let store = Arc::new(MemoryStore::empty());
    store.insert(UserId(7000), face_record(vec![t0, t1.clone()]));
    let app = app_with_store(store, t1);
    assert!(app.verify(&UserId(7000)).unwrap());
}

#[test]
fn verify_rejects_when_quorum_not_met_three_templates_one_match() {
    let t0 = Embedding::new(vec![1.0, 0.0, 0.0]);
    let t1 = Embedding::new(vec![0.0, 1.0, 0.0]);
    let t2 = Embedding::new(vec![0.0, 0.0, 1.0]);
    let store = Arc::new(MemoryStore::empty());
    store.insert(UserId(7001), face_record(vec![t0, t1, t2.clone()]));
    let app = app_with_store(store, t2);
    assert!(!app.verify(&UserId(7001)).unwrap());
}

#[test]
fn add_template_requires_prior_enrollment() {
    let store = Arc::new(MemoryStore::empty());
    let app = app_with_store(store, Embedding::new(vec![1.0, 0.0]));
    let err = app.add_template(&UserId(8000)).unwrap_err();
    assert_eq!(err.code(), "no_enrollment");
}

#[test]
fn add_template_appends_without_removing_first() {
    let first = Embedding::new(vec![1.0, 0.0, 0.0]);
    let second = Embedding::new(vec![0.0, 1.0, 0.0]);
    let store = Arc::new(MemoryStore::empty());
    store.insert(UserId(9000), face_record(vec![first.clone()]));
    let app = app_with_store(Arc::clone(&store), second.clone());
    app.add_template(&UserId(9000)).unwrap();
    let all = store
        .load(&UserId(9000), &MethodId::face())
        .unwrap()
        .unwrap();
    let templates = crate::application::face::decode_templates(&all.payload).unwrap();
    assert_eq!(templates.len(), 2);
    assert_eq!(templates[0], first);
    assert_eq!(templates[1], second);
}

#[test]
fn enroll_fails_when_no_face_detected() {
    struct NoFaceDetector;
    impl FaceDetector for NoFaceDetector {
        fn detect_primary(&self, _frame: &Frame) -> Result<Option<FaceDetection>, DetectError> {
            Ok(None)
        }
    }

    let app = face_app(
        Arc::new(OkHealth),
        Arc::new(NoFaceDetector),
        Arc::new(MemoryStore::empty()),
        Embedding::new(vec![1.0, 0.0]),
    );
    let err = app.enroll(&UserId(6000)).unwrap_err();
    assert_eq!(err.code(), "no_usable_face");
}

#[test]
fn enroll_fails_when_unhealthy() {
    let app = face_app(
        Arc::new(BadHealth),
        Arc::new(FullFrameDetector),
        Arc::new(MemoryStore::empty()),
        Embedding::new(vec![1.0, 0.0]),
    );
    let err = app.enroll(&UserId(5000)).unwrap_err();
    assert!(err.to_string().contains("camera offline"));
}
