//! Inbound Unix-socket adapter. Translates JSON-lines IPC into `TrueIdApp` calls.
//!
//! - Concurrent accept (one OS thread per connection).
//! - Socket mode from config (default 0660).
//! - SO_PEERCRED authorization: root may act for any uid; others only for self.
//! - Streams [`Response::Progress`] then a final result.
//! - SIGTERM / SIGINT stop accepting, then drain in-flight handlers.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use trueid_core::{AppError, MethodId, Progress, TrueIdApp, UserId};
use trueid_ipc::{
    ErrorCode, IPC_MAX_IN_FLIGHT, IPC_MAX_REQUEST_BYTES, IPC_PROTOCOL_VERSION,
    IPC_REQUEST_READ_TIMEOUT, Request, Response,
};

/// How long to wait for in-flight IPC handlers after the last accept.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(15);
const ACCEPT_POLL: Duration = Duration::from_millis(50);

pub struct IpcServerConfig {
    pub socket_mode: u32,
}

pub struct BoundSocket {
    pub listener: UnixListener,
    pub path: PathBuf,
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

/// Bind + chmod the socket. Caller may chown / drop privileges before [`serve_unix_socket`].
pub fn bind_unix_socket(path: &Path, cfg: IpcServerConfig) -> std::io::Result<BoundSocket> {
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(cfg.socket_mode))?;
    listener.set_nonblocking(true)?;

    tracing::info!(
        path = %path.display(),
        mode = format!("{:#o}", cfg.socket_mode),
        ipc_version = IPC_PROTOCOL_VERSION,
        "trueid-daemon listening (unix socket)"
    );

    Ok(BoundSocket {
        listener,
        path: path.to_path_buf(),
    })
}

/// Accept until SIGTERM/SIGINT, then drain in-flight connections and remove the socket file.
pub fn serve_unix_socket(bound: BoundSocket, app: Arc<TrueIdApp>) -> std::io::Result<()> {
    let BoundSocket { listener, path } = bound;
    install_shutdown_handler()?;

    let in_flight = Arc::new(AtomicUsize::new(0));

    while !SHUTDOWN.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let current = in_flight.load(Ordering::SeqCst);
                if current >= IPC_MAX_IN_FLIGHT {
                    tracing::warn!(
                        current,
                        limit = IPC_MAX_IN_FLIGHT,
                        "ipc: rejecting; too many connections"
                    );
                    let _ = write_final(
                        &stream,
                        Response::error(ErrorCode::Busy, "too many concurrent IPC connections"),
                    );
                    continue;
                }
                let app = Arc::clone(&app);
                let in_flight = Arc::clone(&in_flight);
                in_flight.fetch_add(1, Ordering::SeqCst);
                std::thread::Builder::new()
                    .name("trueid-ipc".into())
                    .spawn(move || {
                        if let Err(e) = handle_connection(stream, &app) {
                            tracing::warn!(error = %e, "ipc: connection error");
                        }
                        in_flight.fetch_sub(1, Ordering::SeqCst);
                    })?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(ACCEPT_POLL);
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => {
                tracing::warn!(error = %err, "ipc: accept error");
            }
        }
    }

    tracing::info!(
        in_flight = in_flight.load(Ordering::SeqCst),
        "shutdown: draining ipc handlers"
    );
    let deadline = Instant::now() + DRAIN_TIMEOUT;
    while in_flight.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
        std::thread::sleep(ACCEPT_POLL);
    }
    let left = in_flight.load(Ordering::SeqCst);
    if left > 0 {
        tracing::warn!(left, "shutdown: drain timed out; exiting anyway");
    } else {
        tracing::info!("shutdown: drain complete");
    }

    drop(listener);
    if let Err(e) = std::fs::remove_file(&path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %e, path = %path.display(), "shutdown: remove socket failed");
    }

    Ok(())
}

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

fn install_shutdown_handler() -> std::io::Result<()> {
    // Async-signal-safe: only stores an atomic. Accept loop polls nonblocking.
    let term = unsafe {
        libc::signal(
            libc::SIGTERM,
            signal_handler as *const () as libc::sighandler_t,
        )
    };
    if term == libc::SIG_ERR {
        return Err(std::io::Error::last_os_error());
    }
    let int = unsafe {
        libc::signal(
            libc::SIGINT,
            signal_handler as *const () as libc::sighandler_t,
        )
    };
    if int == libc::SIG_ERR {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

extern "C" fn signal_handler(_sig: libc::c_int) {
    SHUTDOWN.store(true, Ordering::SeqCst);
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
        Request::Verify { uid, .. } | Request::Enroll { uid, .. } | Request::Append { uid, .. } => {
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
    match &err {
        AppError::Method { code, .. } => {
            let wire = ErrorCode::from_app_code(code);
            Response::Error {
                code: wire,
                message: err.to_string(),
                detail: (wire == ErrorCode::SampleRejected).then(|| (*code).to_string()),
            }
        }
        other => Response::error(ErrorCode::from_app_code(other.code()), other.to_string()),
    }
}

fn handle_connection(stream: UnixStream, app: &TrueIdApp) -> std::io::Result<()> {
    let peer = peer_credentials(&stream).unwrap_or(PeerCred {
        uid: u32::MAX,
        gid: u32::MAX,
        pid: -1,
    });

    stream.set_read_timeout(Some(IPC_REQUEST_READ_TIMEOUT))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;

    let line = match read_request_line(&stream) {
        Ok(line) => line,
        Err(resp) => {
            write_final(&stream, resp)?;
            return Ok(());
        }
    };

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

    // Biometric ops can run for a long time; clear the short request-read timeout.
    stream.set_read_timeout(None)?;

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

    if let Response::Error { code, message, .. } = &response {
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

fn read_request_line(stream: &UnixStream) -> Result<String, Response> {
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| {
        Response::error(
            ErrorCode::Internal,
            format!("failed to clone ipc stream: {e}"),
        )
    })?);
    read_limited_request_line(&mut reader)
}

fn read_limited_request_line(reader: &mut impl BufRead) -> Result<String, Response> {
    // Cap how much we buffer: one extra byte detects oversized lines.
    let mut limited = reader.take(IPC_MAX_REQUEST_BYTES as u64 + 1);
    let mut line = String::new();
    match limited.read_line(&mut line) {
        Ok(0) => Err(Response::error(ErrorCode::InvalidRequest, "empty request")),
        Ok(_) if line.len() > IPC_MAX_REQUEST_BYTES => Err(Response::error(
            ErrorCode::InvalidRequest,
            format!("request exceeds {IPC_MAX_REQUEST_BYTES} bytes"),
        )),
        Ok(_) => Ok(line),
        Err(e)
            if e.kind() == std::io::ErrorKind::TimedOut
                || e.kind() == std::io::ErrorKind::WouldBlock =>
        {
            Err(Response::error(
                ErrorCode::InvalidRequest,
                "timed out waiting for request",
            ))
        }
        Err(e) => Err(Response::error(
            ErrorCode::Internal,
            format!("failed to read request: {e}"),
        )),
    }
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

fn parse_method(method: Option<String>) -> Result<Option<MethodId>, Response> {
    let Some(raw) = method else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Err(Response::error(
            ErrorCode::InvalidRequest,
            "method is empty",
        ));
    }
    MethodId::new(&raw).map(Some).map_err(|_| {
        Response::error(
            ErrorCode::InvalidRequest,
            format!("invalid method id `{raw}`"),
        )
    })
}

fn with_method(
    method: Option<String>,
    then: impl FnOnce(Option<MethodId>) -> Response,
) -> Response {
    match parse_method(method) {
        Ok(method) => then(method),
        Err(response) => response,
    }
}

fn dispatch(app: &TrueIdApp, request: Request, progress: &dyn Progress) -> Response {
    match request {
        Request::Ping => match app.ping() {
            Ok(()) => Response::Pong {
                ipc_version: IPC_PROTOCOL_VERSION,
            },
            Err(e) => map_app_error(e),
        },
        Request::Verify { uid, method } => with_method(method, |method| {
            match app.verify_with(&UserId(uid), method.as_ref(), progress) {
                Ok(accepted) => Response::VerifyResult { accepted },
                Err(e) => map_app_error(e),
            }
        }),
        Request::Enroll { uid, method } => with_method(method, |method| {
            match app.enroll_with(&UserId(uid), method.as_ref(), progress) {
                Ok(()) => Response::EnrollOk,
                Err(e) => map_app_error(e),
            }
        }),
        Request::Append { uid, method } => with_method(method, |method| {
            match app.append_with(&UserId(uid), method.as_ref(), progress) {
                Ok(()) => Response::AppendOk,
                Err(e) => map_app_error(e),
            }
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn request_line_within_limit_is_accepted() {
        let mut reader = Cursor::new(b"{\"op\":\"ping\"}\n".as_slice());
        let line = read_limited_request_line(&mut reader).unwrap();
        assert_eq!(line.trim(), r#"{"op":"ping"}"#);
    }

    #[test]
    fn oversized_request_line_is_rejected() {
        let mut huge = vec![b'a'; IPC_MAX_REQUEST_BYTES + 2];
        huge.push(b'\n');
        let mut reader = Cursor::new(huge);
        let err = read_limited_request_line(&mut reader).unwrap_err();
        match err {
            Response::Error {
                code: ErrorCode::InvalidRequest,
                ..
            } => {}
            other => panic!("expected InvalidRequest, got {other:?}"),
        }
    }

    #[test]
    fn empty_request_is_rejected() {
        let mut reader = Cursor::new(b"".as_slice());
        let err = read_limited_request_line(&mut reader).unwrap_err();
        match err {
            Response::Error {
                code: ErrorCode::InvalidRequest,
                message,
                ..
            } => assert!(message.contains("empty")),
            other => panic!("expected InvalidRequest, got {other:?}"),
        }
    }
}
