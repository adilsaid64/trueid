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

use trueid_core::{StreamLimits, StreamingPolicy};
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
    pub camera: CameraConfig,
    pub models: ModelsConfig,
    pub paths: PathsConfig,
    pub verification: VerificationConfig,
    pub development: DevelopmentConfig,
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
pub struct DevelopmentConfig {
    pub mock_embedder: bool,
    pub mock_detector: bool,
    pub passthrough_aligner: bool,
    pub passthrough_pose_estimator: bool,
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

impl Config {
    pub fn uses_mocks(&self) -> bool {
        self.camera.mock
            || self.development.mock_embedder
            || self.development.mock_detector
            || self.development.passthrough_aligner
            || self.development.passthrough_pose_estimator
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

    /// Structural checks before wiring adapters (models/camera probed in composition).
    pub fn validate(&self) -> io::Result<StreamingPolicy> {
        if self.camera.enable_rgb == self.camera.enable_ir {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid config: enable exactly one of `camera.enable_rgb` or `camera.enable_ir`",
            ));
        }
        if !(0.0..=1.0).contains(&self.verification.match_threshold) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "invalid config: verification.match_threshold={} (expected 0.0..=1.0)",
                    self.verification.match_threshold
                ),
            ));
        }
        if self.ipc.socket_mode & 0o777 != self.ipc.socket_mode {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "invalid config: ipc.socket_mode={:#o} (use a permission mode like 432 / 0o660)",
                    self.ipc.socket_mode
                ),
            ));
        }
        if self.paths.templates.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid config: paths.templates is empty",
            ));
        }
        if self.paths.runtime_dir.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid config: paths.runtime_dir is empty",
            ));
        }
        if !self.development.mock_embedder {
            let p = PathBuf::from(&self.models.face_embedding);
            if !p.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "face embedding model not found at {} (set models.face_embedding or development.mock_embedder)",
                        p.display()
                    ),
                ));
            }
        }
        if !self.development.mock_detector {
            let p = PathBuf::from(&self.models.face_detector);
            if !p.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "face detector model not found at {} (set models.face_detector or development.mock_detector)",
                        p.display()
                    ),
                ));
            }
        }

        let streaming = StreamingPolicy {
            enroll: StreamLimits::new(
                self.verification.capture.enroll.warmup_discard,
                self.verification.capture.enroll.max_frames,
            ),
            verify: StreamLimits::new(
                self.verification.capture.verify.warmup_discard,
                self.verification.capture.verify.max_frames,
            ),
        };
        streaming.validate().map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("invalid config: {e}"))
        })
    }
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
}
