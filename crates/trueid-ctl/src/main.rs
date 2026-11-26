//! Driving adapter: CLI that talks to the daemon over `trueid-ipc`.

use clap::{Parser, Subcommand};
use trueid_ipc::{ErrorCode, Request, Response, RpcOutcome, send_request};
mod models;

#[cfg(unix)]
fn current_uid() -> u32 {
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
fn current_uid() -> u32 {
    0
}

#[derive(Parser)]
#[command(name = "trueid-ctl", version, about = "TrueID control tool", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    Ping,
    Verify {
        /// Linux uid whose template to check (default: your uid, same as `id -u`)
        #[arg(long)]
        uid: Option<u32>,
        /// Authentication method (default: the daemon's configured default)
        #[arg(long)]
        method: Option<String>,
    },
    Enroll {
        /// Linux uid to enroll (default: your uid, same as `id -u`)
        #[arg(long)]
        uid: Option<u32>,
        /// Authentication method (default: the daemon's configured default)
        #[arg(long)]
        method: Option<String>,
    },
    /// Append a sample for a method the user is already enrolled in.
    AddTemplate {
        /// Linux uid (default: your uid, same as `id -u`)
        #[arg(long)]
        uid: Option<u32>,
        /// Authentication method (default: the daemon's configured default)
        #[arg(long)]
        method: Option<String>,
    },
    GetModels,
}

fn uid_or_current(uid: Option<u32>) -> u32 {
    uid.unwrap_or_else(current_uid)
}

fn rpc(request: Request) -> RpcOutcome {
    match send_request(request) {
        Ok(outcome) => {
            for (stage, frame) in &outcome.progress {
                match frame {
                    Some(f) => eprintln!("progress: {stage} frame={f}"),
                    None => eprintln!("progress: {stage}"),
                }
            }
            if let Response::Error {
                code,
                message,
                detail,
            } = &outcome.response
            {
                match detail {
                    Some(detail) => {
                        eprintln!("daemon error [{}/{}]: {message}", code.as_str(), detail)
                    }
                    None => eprintln!("daemon error [{}]: {message}", code.as_str()),
                }
                let exit = match code {
                    ErrorCode::Busy => 3,
                    ErrorCode::Unauthorized => 4,
                    ErrorCode::NoEnrollment => 5,
                    _ => 1,
                };
                std::process::exit(exit);
            }
            outcome
        }
        Err(e) => {
            eprintln!("failed to reach trueid-daemon: {e}");
            std::process::exit(1);
        }
    }
}

fn unexpected(op: &str) -> ! {
    eprintln!("unexpected response for {op}");
    std::process::exit(1);
}

fn main() {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Ping) => match rpc(Request::Ping).response {
            Response::Pong { ipc_version } => {
                println!("daemon ok (ipc protocol v{ipc_version})");
            }
            _ => unexpected("ping"),
        },
        Some(Commands::Verify { uid, method }) => {
            let uid = uid_or_current(uid);
            match rpc(Request::Verify { uid, method }).response {
                Response::VerifyResult { accepted: true } => {
                    println!("verify accepted (uid {uid})");
                }
                Response::VerifyResult { accepted: false } => {
                    println!("verify rejected (uid {uid})");
                    std::process::exit(1);
                }
                _ => unexpected("verify"),
            }
        }
        Some(Commands::Enroll { uid, method }) => {
            let uid = uid_or_current(uid);
            match rpc(Request::Enroll { uid, method }).response {
                Response::EnrollOk => println!("enrolled (uid {uid})"),
                _ => unexpected("enroll"),
            }
        }
        Some(Commands::AddTemplate { uid, method }) => {
            let uid = uid_or_current(uid);
            match rpc(Request::AddTemplate { uid, method }).response {
                Response::AddTemplateOk => println!("added template (uid {uid})"),
                _ => unexpected("add-template"),
            }
        }
        Some(Commands::GetModels) => {
            if let Err(e) = models::get_models() {
                eprintln!("failed to install models: {e}");
                std::process::exit(1);
            }
        }
        None => {
            eprintln!("No subcommand. Try `trueid-ctl ping` or `--help`.");
            std::process::exit(2);
        }
    }
}
