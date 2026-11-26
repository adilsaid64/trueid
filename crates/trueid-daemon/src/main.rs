//! TrueID daemon: composition root plus adapters around `trueid-core`.
//!
//! Load config → instance lock → open camera/models → bind socket → optional
//! privilege drop → serve until SIGTERM/SIGINT (drain in-flight IPC).

use std::path::PathBuf;

mod adapters;
mod composition;
mod config;
mod instance_lock;
mod privileges;

fn init_tracing(level: &str) {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .or_else(|_| tracing_subscriber::EnvFilter::try_new(level))
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .try_init();
}

fn resolved_socket_path(cfg: &config::Config) -> PathBuf {
    if std::env::var_os(trueid_ipc::SOCKET_PATH_ENV).is_some() {
        trueid_ipc::socket_path()
    } else {
        PathBuf::from(&cfg.ipc.socket_path)
    }
}

fn main() -> std::io::Result<()> {
    let (cfg, cfg_path) = config::load_config()?;
    init_tracing(&cfg.logging.level);

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        config = %cfg_path.display(),
        "starting trueid-daemon"
    );

    let runtime_dir = PathBuf::from(&cfg.paths.runtime_dir);
    let _lock = instance_lock::InstanceLock::acquire(&runtime_dir)?;

    let socket = resolved_socket_path(&cfg);
    let app = composition::build(&cfg)?;

    let bound = adapters::inbound::bind_unix_socket(
        &socket,
        adapters::inbound::IpcServerConfig {
            socket_mode: cfg.ipc.socket_mode,
        },
    )?;

    if let Some(user) = cfg.daemon.user.as_deref().filter(|u| !u.is_empty()) {
        let group = cfg.daemon.group.as_deref().filter(|g| !g.is_empty());
        // Socket must be reachable after drop; chown before setuid.
        privileges::chown_path(&bound.path, user, group)?;
        if let Some(parent) = bound.path.parent() {
            let _ = privileges::chown_path(parent, user, group);
        }
        privileges::drop_to(user, group)?;
    }

    adapters::inbound::serve_unix_socket(bound, app)
}
