//! JSON-lines Unix protocol between driving adapters (CLI, PAM) and the daemon.
//!
//! Wire format: one request line, then zero or more [`Response::Progress`] lines,
//! then exactly one final response (result or error).

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const IPC_PROTOCOL_VERSION: u32 = 4;

/// Client read timeout waiting for the daemon reply. Enroll/verify/append can take tens of seconds.
pub const IPC_READ_TIMEOUT: Duration = Duration::from_secs(120);

/// Maximum accepted request line length on the daemon (JSON request is tiny).
pub const IPC_MAX_REQUEST_BYTES: usize = 8 * 1024;

/// How long the daemon waits for the client to finish sending a request line.
pub const IPC_REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Cap concurrent IPC handler threads (authorized local clients still).
pub const IPC_MAX_IN_FLIGHT: usize = 32;

pub const DEFAULT_SOCKET_PATH: &str = "/run/trueid/trueid.sock";

/// Env override for the socket path (daemon and clients).
pub const SOCKET_PATH_ENV: &str = "TRUEID_SOCKET";

pub fn socket_path() -> PathBuf {
    std::env::var_os(SOCKET_PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SOCKET_PATH))
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Verify {
        uid: u32,
        /// Absent means the daemon's configured default method.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<String>,
    },
    Enroll {
        uid: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<String>,
    },
    Append {
        uid: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<String>,
    },
}

impl Request {
    pub fn op_name(&self) -> &'static str {
        match self {
            Request::Ping => "ping",
            Request::Verify { .. } => "verify",
            Request::Enroll { .. } => "enroll",
            Request::Append { .. } => "append",
        }
    }

    pub fn target_uid(&self) -> Option<u32> {
        match self {
            Request::Ping => None,
            Request::Verify { uid, .. }
            | Request::Enroll { uid, .. }
            | Request::Append { uid, .. } => Some(*uid),
        }
    }
}

/// Stable error codes shared by daemon, CLI, and PAM.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Unhealthy,
    Busy,
    NoEnrollment,
    AlreadyEnrolled,
    PipelineMismatch,
    Capture,
    Store,
    Unauthorized,
    InvalidRequest,
    InvalidConfig,
    UnknownMethod,
    /// The method rejected the sample. The method's own code is `Response` detail.
    SampleRejected,
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unhealthy => "unhealthy",
            Self::Busy => "busy",
            Self::NoEnrollment => "no_enrollment",
            Self::AlreadyEnrolled => "already_enrolled",
            Self::PipelineMismatch => "pipeline_mismatch",
            Self::Capture => "capture",
            Self::Store => "store",
            Self::Unauthorized => "unauthorized",
            Self::InvalidRequest => "invalid_request",
            Self::InvalidConfig => "invalid_config",
            Self::UnknownMethod => "unknown_method",
            Self::SampleRejected => "sample_rejected",
            Self::Internal => "internal",
        }
    }

    /// Map `AppError::code()` / method stage strings.
    /// Keep app-level arms in sync with `trueid_core::AppError::code`.
    /// Unknown codes map to [`Self::Internal`] so typos never look like biometric rejection.
    pub fn from_app_code(code: &str) -> Self {
        match code {
            "unhealthy" => Self::Unhealthy,
            "busy" => Self::Busy,
            "no_enrollment" => Self::NoEnrollment,
            "already_enrolled" => Self::AlreadyEnrolled,
            "pipeline_mismatch" => Self::PipelineMismatch,
            "capture" => Self::Capture,
            "store" => Self::Store,
            "invalid_config" => Self::InvalidConfig,
            "unknown_method" => Self::UnknownMethod,
            // Face / method stage codes — detail on the wire carries the exact code.
            "no_usable_face"
            | "embed_aggregate"
            | "detect"
            | "align"
            | "not_live"
            | "liveness"
            | "not_frontal"
            | "pose"
            | "embed" => Self::SampleRejected,
            _ => Self::Internal,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Response {
    Progress {
        stage: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        frame: Option<u32>,
    },
    Pong {
        ipc_version: u32,
    },
    VerifyResult {
        accepted: bool,
    },
    EnrollOk,
    AppendOk,
    Error {
        code: ErrorCode,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

impl Response {
    pub fn is_final(&self) -> bool {
        !matches!(self, Self::Progress { .. })
    }

    pub fn error(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::Error {
            code,
            message: message.into(),
            detail: None,
        }
    }
}

pub struct RpcOutcome {
    pub progress: Vec<(String, Option<u32>)>,
    pub response: Response,
}

/// Send a request and collect progress + final response.
pub fn send_request(request: Request) -> std::io::Result<RpcOutcome> {
    send_request_to(socket_path(), request)
}

pub fn send_request_to(path: impl AsRef<Path>, request: Request) -> std::io::Result<RpcOutcome> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(IPC_READ_TIMEOUT))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;

    let request_json = serde_json::to_string(&request)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    stream.write_all(request_json.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut progress = Vec::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "empty response",
            ));
        }
        let response: Response = serde_json::from_str(line.trim())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        match response {
            Response::Progress { stage, frame } => progress.push((stage, frame)),
            other => {
                return Ok(RpcOutcome {
                    progress,
                    response: other,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_op_name() {
        assert_eq!(Request::Ping.op_name(), "ping");
        assert_eq!(
            Request::Verify {
                uid: 1,
                method: None
            }
            .op_name(),
            "verify"
        );
        assert_eq!(
            Request::Enroll {
                uid: 1,
                method: None
            }
            .op_name(),
            "enroll"
        );
        assert_eq!(
            Request::Append {
                uid: 1,
                method: None
            }
            .op_name(),
            "append"
        );
    }

    #[test]
    fn request_ping_roundtrip() {
        let json = serde_json::to_string(&Request::Ping).unwrap();
        assert_eq!(json, r#"{"op":"ping"}"#);
        let back: Request = serde_json::from_str(&json).unwrap();
        assert_eq!(back, Request::Ping);
    }

    #[test]
    fn response_error_roundtrip() {
        let r = Response::error(ErrorCode::Busy, "camera busy");
        let json = serde_json::to_string(&r).unwrap();
        let back: Response = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn response_progress_roundtrip() {
        let r = Response::Progress {
            stage: "frame".into(),
            frame: Some(2),
        };
        let json = serde_json::to_string(&r).unwrap();
        let back: Response = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
        assert!(!r.is_final());
    }

    #[test]
    fn response_pong_roundtrip() {
        let r = Response::Pong {
            ipc_version: IPC_PROTOCOL_VERSION,
        };
        let json = serde_json::to_string(&r).unwrap();
        let back: Response = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn error_code_from_app_code() {
        assert_eq!(ErrorCode::from_app_code("busy"), ErrorCode::Busy);
        assert_eq!(
            ErrorCode::from_app_code("no_enrollment"),
            ErrorCode::NoEnrollment
        );
        assert_eq!(
            ErrorCode::from_app_code("pipeline_mismatch"),
            ErrorCode::PipelineMismatch
        );
        assert_eq!(
            ErrorCode::from_app_code("no_usable_face"),
            ErrorCode::SampleRejected
        );
        assert_eq!(
            ErrorCode::from_app_code("not_frontal"),
            ErrorCode::SampleRejected
        );
        assert_eq!(ErrorCode::from_app_code("wat"), ErrorCode::Internal);
        assert_eq!(
            ErrorCode::from_app_code("unknown_method"),
            ErrorCode::UnknownMethod
        );
    }

    #[test]
    fn unknown_app_code_is_internal_not_sample_rejected() {
        assert_eq!(ErrorCode::from_app_code("typo_new_code"), ErrorCode::Internal);
        assert_ne!(
            ErrorCode::from_app_code("typo_new_code"),
            ErrorCode::SampleRejected
        );
    }

    #[test]
    fn verify_without_method_uses_daemon_default() {
        let back: Request = serde_json::from_str(r#"{"op":"verify","uid":7}"#).unwrap();
        assert_eq!(
            back,
            Request::Verify {
                uid: 7,
                method: None
            }
        );
        let json = serde_json::to_string(&back).unwrap();
        assert_eq!(json, r#"{"op":"verify","uid":7}"#);
    }

    #[test]
    fn verify_with_method_roundtrip() {
        let request = Request::Verify {
            uid: 7,
            method: Some("face-ir".into()),
        };
        let json = serde_json::to_string(&request).unwrap();
        let back: Request = serde_json::from_str(&json).unwrap();
        assert_eq!(back, request);
    }

    #[test]
    fn known_app_codes_never_collapse_to_internal() {
        for code in [
            "unhealthy",
            "busy",
            "no_enrollment",
            "already_enrolled",
            "pipeline_mismatch",
            "capture",
            "store",
            "invalid_config",
            "unknown_method",
            "no_usable_face",
            "not_frontal",
        ] {
            assert_ne!(
                ErrorCode::from_app_code(code),
                ErrorCode::Internal,
                "{code}"
            );
        }
    }
}
