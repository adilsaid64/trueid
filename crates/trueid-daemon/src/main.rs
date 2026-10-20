//! TrueID daemon: composition root plus adapters around `trueid-core`.
//!
//! Load config, take an instance lock, wire outbound adapters into
//! [`trueid_core::TrueIdApp`], then serve the inbound Unix-socket adapter.

use std::path::PathBuf;

mod adapters;
mod composition;
mod config;
mod instance_lock;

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
    adapters::inbound::run_unix_socket(
        &socket,
        app,
        adapters::inbound::IpcServerConfig {
            socket_mode: cfg.ipc.socket_mode,
        },
    )
}
