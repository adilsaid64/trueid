//! Inbound Unix-socket adapter. Translates JSON-lines IPC into `TrueIdApp` calls.
//!
//! - Concurrent accept (one OS thread per connection).
//! - Socket mode from config (default 0660).
//! - SO_PEERCRED authorization: root may act for any uid; others only for self.
//! - Streams [`Response::Progress`] then a final result.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use trueid_core::{AppError, Progress, TrueIdApp, UserId};
use trueid_ipc::{ErrorCode, IPC_PROTOCOL_VERSION, Request, Response};

pub struct IpcServerConfig {
    pub socket_mode: u32,
}

struct WireProgress {
    stream: Arc<Mutex<UnixStream>>,
}

impl Progress for WireProgress {
    fn report(&self, stage: &'static str, frame: Option<u32>) {
        let msg = Response::Progress {
            stage: stage.to_string(),
            frame,
        };
        let Ok(body) = serde_json::to_string(&msg) else {
            return;
        };
        if let Ok(mut s) = self.stream.lock() {
            let _ = writeln!(s, "{body}");
            let _ = s.flush();
        }
    }
}

pub fn run_unix_socket(
    path: &Path,
    app: Arc<TrueIdApp>,
    cfg: IpcServerConfig,
) -> std::io::Result<()> {
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(cfg.socket_mode))?;

    tracing::info!(
        path = %path.display(),
        mode = format!("{:#o}", cfg.socket_mode),
        ipc_version = IPC_PROTOCOL_VERSION,
        "trueid-daemon listening (unix socket)"
    );

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let app = Arc::clone(&app);
                std::thread::Builder::new()
                    .name("trueid-ipc".into())
                    .spawn(move || {
                        if let Err(e) = handle_connection(stream, &app) {
                            tracing::warn!(error = %e, "ipc: connection error");
                        }
                    })?;
            }
            Err(err) => {
                tracing::warn!(error = %err, "ipc: accept error");
            }
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct PeerCred {
    uid: u32,
    gid: u32,
    pid: i32,
}

fn peer_credentials(stream: &UnixStream) -> std::io::Result<PeerCred> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(PeerCred {
        uid: cred.uid,
        gid: cred.gid,
        pid: cred.pid,
    })
}

fn authorize(peer: PeerCred, request: &Request) -> Result<(), Response> {
    // Root (euid 0) may perform any operation.
    if peer.uid == 0 {
        return Ok(());
    }
    match request {
        Request::Ping => Ok(()),
        Request::Verify { uid } | Request::Enroll { uid } | Request::AddTemplate { uid } => {
            if peer.uid == *uid {
                Ok(())
            } else {
                Err(Response::error(
                    ErrorCode::Unauthorized,
                    format!(
                        "peer uid {} may not act on uid {uid} (need root or matching uid)",
                        peer.uid
                    ),
                ))
            }
        }
    }
}

fn map_app_error(err: AppError) -> Response {
    Response::error(ErrorCode::from_app_code(err.code()), err.to_string())
}

fn handle_connection(stream: UnixStream, app: &TrueIdApp) -> std::io::Result<()> {
    let peer = peer_credentials(&stream).unwrap_or(PeerCred {
        uid: u32::MAX,
        gid: u32::MAX,
        pid: -1,
    });

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;

    let request: Request = match serde_json::from_str(line.trim()) {
        Ok(r) => r,
        Err(e) => {
            write_final(
                &stream,
                Response::error(
                    ErrorCode::InvalidRequest,
                    format!("invalid request json: {e}"),
                ),
            )?;
            return Ok(());
        }
    };

    if let Err(resp) = authorize(peer, &request) {
        tracing::warn!(
            peer_uid = peer.uid,
            peer_pid = peer.pid,
            op = request.op_name(),
            "ipc: unauthorized"
        );
        write_final(&stream, resp)?;
        return Ok(());
    }

    let t0 = Instant::now();
    let op = request.op_name();
    tracing::info!(
        op,
        peer_uid = peer.uid,
        peer_gid = peer.gid,
        peer_pid = peer.pid,
        ?request,
        "ipc: request"
    );

    let wire = Arc::new(Mutex::new(stream.try_clone()?));
    let progress = WireProgress {
        stream: Arc::clone(&wire),
    };

    let response = dispatch(app, request, &progress);

    if let Response::Error { code, message } = &response {
        tracing::warn!(op, ?code, error = %message, "ipc: request failed");
    }

    tracing::info!(
        op,
        elapsed_ms = t0.elapsed().as_millis(),
        ok = !matches!(&response, Response::Error { .. }),
        "ipc: done"
    );

    write_final(&stream, response)
}

fn write_final(stream: &UnixStream, response: Response) -> std::io::Result<()> {
    debug_assert!(response.is_final());
    let mut stream = stream.try_clone()?;
    let body = serde_json::to_string(&response).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("response serialization: {e}"),
        )
    })?;
    writeln!(stream, "{body}")?;
    stream.flush()
}

fn dispatch(app: &TrueIdApp, request: Request, progress: &dyn Progress) -> Response {
    match request {
        Request::Ping => match app.ping() {
            Ok(()) => Response::Pong {
                ipc_version: IPC_PROTOCOL_VERSION,
            },
            Err(e) => map_app_error(e),
        },
        Request::Verify { uid } => match app.verify_with(&UserId(uid), progress) {
            Ok(accepted) => Response::VerifyResult { accepted },
            Err(e) => map_app_error(e),
        },
        Request::Enroll { uid } => match app.enroll_with(&UserId(uid), progress) {
            Ok(()) => Response::EnrollOk,
            Err(e) => map_app_error(e),
        },
        Request::AddTemplate { uid } => match app.add_template_with(&UserId(uid), progress) {
            Ok(()) => Response::AddTemplateOk,
            Err(e) => map_app_error(e),
        },
    }
}
