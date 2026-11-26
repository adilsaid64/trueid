//! Daemon YAML config. Core does not read this file; [`crate::composition`] maps it
//! onto `trueid_core` types and outbound adapter constructors.
//!
//! Resolution order:
//! 1. `TRUEID_CONFIG` env
//! 2. `/etc/trueid/config.yaml`
//! 3. (dev only) `TRUEID_DEV=1` → bundled crate config, then `./config/config.yaml`

use serde::Deserialize;
use std::fs;
use std::io;
use std::path::PathBuf;

use trueid_core::{MethodId, StreamLimits, StreamingPolicy};
use trueid_ipc::DEFAULT_SOCKET_PATH;

const SYSTEM_CONFIG: &str = "/etc/trueid/config.yaml";
const BUNDLED_CONFIG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/config/config.yaml");
pub const CONFIG_ENV: &str = "TRUEID_CONFIG";
pub const DEV_ENV: &str = "TRUEID_DEV";
pub const ALLOW_MOCKS_ENV: &str = "TRUEID_ALLOW_MOCKS";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub logging: LoggingConfig,
    pub ipc: IpcConfig,
    pub daemon: DaemonConfig,
    pub camera: CameraConfig,
    pub models: ModelsConfig,
    pub paths: PathsConfig,
    pub verification: VerificationConfig,
    pub liveness: LivenessConfig,
    pub development: DevelopmentConfig,
    /// Named methods. Empty means the top-level camera block is one `face` method.
    pub auth: AuthConfig,
}

/// Optional privilege drop after camera open + socket bind (when started as root).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct DaemonConfig {
    pub user: Option<String>,
    pub group: Option<String>,
}

/// Passive texture / quality gate thresholds (aligned face crop).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LivenessConfig {
    /// Minimum Laplacian variance (edge energy). Flat prints fail here.
    pub min_laplacian_var: f32,
    /// Minimum luma stddev (contrast).
    pub min_luma_std: f32,
}

impl Default for LivenessConfig {
    fn default() -> Self {
        Self {
            min_laplacian_var: 40.0,
            min_luma_std: 12.0,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LoggingConfig {
    pub level: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct IpcConfig {
    /// Absolute path; overridden by `TRUEID_SOCKET` when set.
    pub socket_path: String,
    /// Octal mode as integer (e.g. 432 == 0o660).
    pub socket_mode: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CameraConfig {
    pub rgb_index: u32,
    pub enable_rgb: bool,
    pub ir_index: u32,
    pub enable_ir: bool,
    pub width: u32,
    pub height: u32,
    pub mock: bool,
    pub v4l: V4lConfig,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct V4lConfig {
    pub rotate_180: bool,
    pub flip_vertical: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ModelsConfig {
    pub face_embedding: String,
    pub face_detector: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct PathsConfig {
    pub templates: String,
    pub runtime_dir: String,
    pub debug_aligned_faces: Option<String>,
    pub debug_v4l_frames: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct VerificationConfig {
    pub match_threshold: f32,
    /// Enroll vs verify streaming limits (warmup discard + max frames).
    pub capture: CapturePolicyYaml,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CapturePolicyYaml {
    pub enroll: StreamLimitsYaml,
    pub verify: StreamLimitsYaml,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct StreamLimitsYaml {
    pub warmup_discard: u32,
    /// Maximum frames to pull from the camera after warmup (legacy key: `frame_count`).
    #[serde(alias = "frame_count")]
    pub max_frames: u32,
}

impl StreamLimitsYaml {
    fn from_limits(limits: StreamLimits) -> Self {
        Self {
            warmup_discard: limits.warmup_discard,
            max_frames: limits.max_frames,
        }
    }
}

impl Default for StreamLimitsYaml {
    fn default() -> Self {
        Self::from_limits(StreamingPolicy::default().verify)
    }
}

impl Default for CapturePolicyYaml {
    fn default() -> Self {
        let policy = StreamingPolicy::default();
        Self {
            enroll: StreamLimitsYaml::from_limits(policy.enroll),
            verify: StreamLimitsYaml::from_limits(policy.verify),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AuthConfig {
    pub default: Option<String>,
    pub methods: Vec<AuthMethodConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthMethodConfig {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub camera: Option<CameraConfig>,
    #[serde(default)]
    pub models: Option<ModelsConfig>,
    #[serde(default)]
    pub verification: Option<VerificationConfig>,
    #[serde(default)]
    pub liveness: Option<LivenessConfig>,
    #[serde(default)]
    pub development: Option<DevelopmentConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodKind {
    Face,
}

/// One method after inheritance from the top-level blocks.
#[derive(Debug, Clone)]
pub struct ResolvedMethod {
    pub id: MethodId,
    pub kind: MethodKind,
    pub camera: CameraConfig,
    pub models: ModelsConfig,
    pub liveness: LivenessConfig,
    pub development: DevelopmentConfig,
    pub streaming: StreamingPolicy,
    pub match_threshold: f32,
}

#[derive(Debug, Clone)]
pub struct ResolvedAuth {
    pub default_method: MethodId,
    pub methods: Vec<ResolvedMethod>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct DevelopmentConfig {
    pub mock_embedder: bool,
    pub mock_detector: bool,
    pub passthrough_aligner: bool,
    pub passthrough_pose_estimator: bool,
    /// Skip texture liveness (always pass). Requires `TRUEID_ALLOW_MOCKS=1`.
    pub passthrough_liveness: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".to_string(),
        }
    }
}

impl Default for IpcConfig {
    fn default() -> Self {
        Self {
            socket_path: DEFAULT_SOCKET_PATH.to_string(),
            socket_mode: 0o660,
        }
    }
}

impl Default for CameraConfig {
    fn default() -> Self {
        Self {
            rgb_index: 0,
            ir_index: 2,
            enable_rgb: true,
            enable_ir: false,
            width: 640,
            height: 480,
            mock: false,
            v4l: V4lConfig::default(),
        }
    }
}

impl Default for ModelsConfig {
    fn default() -> Self {
        Self {
            face_embedding: "/var/lib/trueid/models/face_embedding.onnx".to_string(),
            face_detector: "/var/lib/trueid/models/face_detection_yunet_2023mar.onnx".to_string(),
        }
    }
}

impl Default for PathsConfig {
    fn default() -> Self {
        Self {
            templates: "/var/lib/trueid/templates".to_string(),
            runtime_dir: "/run/trueid".to_string(),
            debug_aligned_faces: None,
            debug_v4l_frames: None,
        }
    }
}

impl Default for VerificationConfig {
    fn default() -> Self {
        Self {
            match_threshold: 0.70,
            capture: CapturePolicyYaml::default(),
        }
    }
}

fn development_uses_mocks(dev: &DevelopmentConfig) -> bool {
    dev.mock_embedder
        || dev.mock_detector
        || dev.passthrough_aligner
        || dev.passthrough_pose_estimator
        || dev.passthrough_liveness
}

impl Config {
    pub fn uses_mocks(&self) -> bool {
        let top = self.camera.mock || development_uses_mocks(&self.development);
        let methods = self.auth.methods.iter().any(|method| {
            method.camera.as_ref().is_some_and(|camera| camera.mock)
                || method
                    .development
                    .as_ref()
                    .is_some_and(development_uses_mocks)
        });
        top || methods
    }

    pub fn refuse_mocks_unless_allowed(&self) -> io::Result<()> {
        if !self.uses_mocks() {
            return Ok(());
        }
        let allowed = std::env::var_os(ALLOW_MOCKS_ENV).is_some_and(|v| v != "0");
        if allowed {
            tracing::warn!(
                "development mocks enabled ({ALLOW_MOCKS_ENV} set); not for production auth"
            );
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "refusing to start with development mocks enabled; \
                 set {ALLOW_MOCKS_ENV}=1 to override (local/dev only)"
            ),
        ))
    }

    /// Method list after applying legacy top-level camera settings.
    ///
    /// Does not check that model files exist. [`Self::validate`] does.
    pub fn resolve_auth(&self) -> io::Result<ResolvedAuth> {
        if self.auth.methods.is_empty() {
            let id = MethodId::face();
            let default_method = match &self.auth.default {
                None => id.clone(),
                Some(raw) => parse_method_id(raw)?,
            };
            if default_method != id {
                return Err(invalid(format!(
                    "legacy config only provides method `face` (auth.default is `{default_method}`)"
                )));
            }
            return Ok(ResolvedAuth {
                default_method: id.clone(),
                methods: vec![self.materialize_face(id, None)?],
            });
        }

        let mut methods = Vec::with_capacity(self.auth.methods.len());
        for method in &self.auth.methods {
            let id = parse_method_id(&method.id)?;
            if methods
                .iter()
                .any(|existing: &ResolvedMethod| existing.id == id)
            {
                return Err(invalid(format!("duplicate authentication method `{id}`")));
            }
            let kind = match method.kind.as_str() {
                "face" => MethodKind::Face,
                other => {
                    return Err(invalid(format!("unknown method kind `{other}` on `{id}`")));
                }
            };
            let resolved = match kind {
                MethodKind::Face => self.materialize_face(id, Some(method))?,
            };
            methods.push(resolved);
        }

        let default_method = match &self.auth.default {
            Some(raw) => parse_method_id(raw)?,
            None if methods.len() == 1 => methods[0].id.clone(),
            None => {
                return Err(invalid(
                    "auth.default is required when more than one method is configured",
                ));
            }
        };
        if !methods.iter().any(|method| method.id == default_method) {
            return Err(invalid(format!(
                "auth.default `{default_method}` is not a configured method"
            )));
        }
        Ok(ResolvedAuth {
            default_method,
            methods,
        })
    }

    fn materialize_face(
        &self,
        id: MethodId,
        method: Option<&AuthMethodConfig>,
    ) -> io::Result<ResolvedMethod> {
        let camera = method
            .and_then(|method| method.camera.clone())
            .unwrap_or_else(|| self.camera.clone());
        let models = method
            .and_then(|method| method.models.clone())
            .unwrap_or_else(|| self.models.clone());
        let verification = method
            .and_then(|method| method.verification.clone())
            .unwrap_or_else(|| self.verification.clone());
        let liveness = method
            .and_then(|method| method.liveness.clone())
            .unwrap_or_else(|| self.liveness.clone());
        let development = method
            .and_then(|method| method.development.clone())
            .unwrap_or_else(|| self.development.clone());

        if camera.enable_rgb == camera.enable_ir {
            return Err(invalid(format!(
                "method `{id}` must enable exactly one of camera.enable_rgb or camera.enable_ir"
            )));
        }
        if !(0.0..=1.0).contains(&verification.match_threshold) {
            return Err(invalid(format!(
                "method `{id}` match_threshold={} (expected 0.0..=1.0)",
                verification.match_threshold
            )));
        }
        if liveness.min_laplacian_var < 0.0 || liveness.min_luma_std < 0.0 {
            return Err(invalid(format!(
                "method `{id}` liveness thresholds must be >= 0"
            )));
        }
        let streaming = StreamingPolicy {
            enroll: StreamLimits::new(
                verification.capture.enroll.warmup_discard,
                verification.capture.enroll.max_frames,
            ),
            verify: StreamLimits::new(
                verification.capture.verify.warmup_discard,
                verification.capture.verify.max_frames,
            ),
        };
        let streaming = streaming
            .validate()
            .map_err(|e| invalid(format!("method `{id}` capture limits: {e}")))?;

        Ok(ResolvedMethod {
            id,
            kind: MethodKind::Face,
            camera,
            models,
            liveness,
            development,
            streaming,
            match_threshold: verification.match_threshold,
        })
    }

    /// Structural checks before wiring adapters (models probed here, devices in composition).
    pub fn validate(&self) -> io::Result<ResolvedAuth> {
        if self.ipc.socket_mode & 0o777 != self.ipc.socket_mode {
            return Err(invalid(format!(
                "ipc.socket_mode={:#o} (use a permission mode like 432 / 0o660)",
                self.ipc.socket_mode
            )));
        }
        if self.paths.templates.trim().is_empty() {
            return Err(invalid("paths.templates is empty"));
        }
        if self.paths.runtime_dir.trim().is_empty() {
            return Err(invalid("paths.runtime_dir is empty"));
        }

        let resolved = self.resolve_auth()?;
        for method in &resolved.methods {
            if method.kind != MethodKind::Face {
                continue;
            }
            if !method.development.mock_embedder {
                let p = PathBuf::from(&method.models.face_embedding);
                if !p.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!(
                            "method `{}` face embedding model not found at {} (set models.face_embedding or development.mock_embedder)",
                            method.id,
                            p.display()
                        ),
                    ));
                }
            }
            if !method.development.mock_detector {
                let p = PathBuf::from(&method.models.face_detector);
                if !p.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!(
                            "method `{}` face detector model not found at {} (set models.face_detector or development.mock_detector)",
                            method.id,
                            p.display()
                        ),
                    ));
                }
            }
        }
        Ok(resolved)
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("invalid config: {}", message.into()),
    )
}

fn parse_method_id(raw: &str) -> io::Result<MethodId> {
    MethodId::new(raw).map_err(|_| invalid(format!("method id `{raw}`")))
}

fn resolve_config_path() -> io::Result<PathBuf> {
    if let Some(p) = std::env::var_os(CONFIG_ENV) {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Ok(path);
        }
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{CONFIG_ENV} set but file missing: {}", path.display()),
        ));
    }

    let system = PathBuf::from(SYSTEM_CONFIG);
    if system.is_file() {
        return Ok(system);
    }

    let dev = std::env::var_os(DEV_ENV).is_some_and(|v| v != "0");
    if dev {
        for path in [
            PathBuf::from(BUNDLED_CONFIG),
            PathBuf::from("config/config.yaml"),
        ] {
            if path.is_file() {
                return Ok(path);
            }
        }
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "{DEV_ENV}=1 but no bundled config found (tried {BUNDLED_CONFIG}, config/config.yaml)"
            ),
        ));
    }

    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "no config found; set {CONFIG_ENV}, install {SYSTEM_CONFIG}, or set {DEV_ENV}=1 for local bundled config"
        ),
    ))
}

pub fn load_config() -> io::Result<(Config, PathBuf)> {
    let path = resolve_config_path()?;
    let contents = fs::read_to_string(&path)
        .map_err(|e| io::Error::new(e.kind(), format!("failed to read {}: {e}", path.display())))?;
    let cfg: Config = serde_yaml::from_str(&contents).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid YAML in {}: {e}", path.display()),
        )
    })?;
    Ok((cfg, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_defaults_match_core_policy() {
        let yaml = CapturePolicyYaml::default();
        let policy = StreamingPolicy::default();
        assert_eq!(yaml.enroll.warmup_discard, policy.enroll.warmup_discard);
        assert_eq!(yaml.enroll.max_frames, policy.enroll.max_frames);
        assert_eq!(yaml.verify.warmup_discard, policy.verify.warmup_discard);
        assert_eq!(yaml.verify.max_frames, policy.verify.max_frames);
    }

    #[test]
    fn rejects_invalid_yaml() {
        assert!(serde_yaml::from_str::<Config>("logging: [").is_err());
    }

    #[test]
    fn uses_mocks_detects_flags() {
        let mut cfg = Config::default();
        assert!(!cfg.uses_mocks());
        cfg.camera.mock = true;
        assert!(cfg.uses_mocks());
    }

    #[test]
    fn legacy_yaml_resolves_one_face_method() {
        let cfg: Config = serde_yaml::from_str(
            "camera:\n  enable_rgb: true\n  enable_ir: false\n  rgb_index: 3\n",
        )
        .unwrap();
        let resolved = cfg.resolve_auth().unwrap();
        assert_eq!(resolved.default_method.as_str(), "face");
        assert_eq!(resolved.methods.len(), 1);
        assert_eq!(resolved.methods[0].id.as_str(), "face");
        assert_eq!(resolved.methods[0].kind, MethodKind::Face);
        assert!(resolved.methods[0].camera.enable_rgb);
        assert_eq!(resolved.methods[0].camera.rgb_index, 3);
    }

    #[test]
    fn auth_methods_resolve_named_face_channels() {
        let cfg: Config = serde_yaml::from_str(
            r#"
auth:
  default: face-ir
  methods:
    - id: face-rgb
      kind: face
      camera:
        enable_rgb: true
        enable_ir: false
        rgb_index: 0
    - id: face-ir
      kind: face
      camera:
        enable_rgb: false
        enable_ir: true
        ir_index: 2
"#,
        )
        .unwrap();
        let resolved = cfg.resolve_auth().unwrap();
        assert_eq!(resolved.default_method.as_str(), "face-ir");
        let ids: Vec<_> = resolved
            .methods
            .iter()
            .map(|method| method.id.as_str())
            .collect();
        assert_eq!(ids, ["face-rgb", "face-ir"]);
        assert!(resolved.methods[0].camera.enable_rgb);
        assert!(resolved.methods[1].camera.enable_ir);
        assert!(!cfg.uses_mocks());
    }

    #[test]
    fn method_level_mock_counts_as_mocks() {
        let cfg: Config = serde_yaml::from_str(
            r#"
auth:
  methods:
    - id: face
      kind: face
      camera:
        mock: true
        enable_rgb: true
        enable_ir: false
"#,
        )
        .unwrap();
        assert!(cfg.uses_mocks());
        let resolved = cfg.resolve_auth().unwrap();
        assert_eq!(resolved.default_method.as_str(), "face");
        assert!(resolved.methods[0].camera.mock);
    }
}
