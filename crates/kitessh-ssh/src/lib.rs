//! Pure-Rust asynchronous SSH operations engine for KiteSSH.
//!
//! Built on `russh` + `russh-sftp` + `tokio`, with zero GUI/Tauri dependency.

pub mod audit;
pub mod batch;
pub mod handler;
pub mod pty;
pub mod session;
pub mod sftp;
pub mod telemetry;
pub mod telnet;
pub mod tunnel;

pub use audit::{CastRecorder, encode_cast_event_line, read_cast_file};
pub use batch::{assess_command, assess_command_with_strictness, run_batch};
pub use pty::{AuditFrameTap, FrameCoalescer, PtyEvent, PtyManager, PtySessionSummary};
pub use session::{ExecOutput, ManagedSession, SessionManager};
pub use sftp::TransferManager;
pub use telemetry::{TelemetryPrevState, collect_telemetry_once, parse_telemetry_raw};
pub use telnet::TelnetManager;
pub use tunnel::TunnelManager;
