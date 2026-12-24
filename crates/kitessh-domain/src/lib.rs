//! Pure domain models, value objects, and typed errors for KiteSSH.
//!
//! This crate intentionally performs **zero I/O** and has no dependency on
//! Tauri, SQLite, networking, or OS keychains.

pub mod error;
pub mod host;
pub mod ops;
pub mod platform;
pub mod settings;
pub mod sync;

pub use error::{ApiError, DomainError};
pub use host::{
    AuthKind, CreateHostInput, HostKeyCheck, HostProfile, KnownHostRecord, ProtocolKind,
    ResolvedCredential, ResolvedHost, UpdateHostInput, VaultStatus,
};
pub use ops::{
    AuditSessionMeta, BatchHostResult, BatchHostStatus, BatchRequest, CastEvent, CastHeader,
    CommandAssessment, CommandRiskLevel, CommandSnippet, DiskUsage, NetInterfaceRate, ProcessInfo,
    SessionInfo, SessionStatus, SftpEntry, TelemetrySnapshot, TransferDirection, TransferProgress,
    TransferState, TunnelSpec, TunnelStatus,
};
pub use platform::{PlatformCapabilities, PlatformFormFactor, PlatformOs};
pub use settings::{
    AccentPreset, AppSettings, CursorStyleSetting, GeneralSettings, GuardStrictness, Locale,
    SecuritySettings, SftpSettings, SshOpsSettings, TerminalColorScheme, TerminalSettings,
    ThemeModeSetting, UiDensity,
};
pub use sync::{
    EncryptedCredentialsBlob, SYNC_BUNDLE_VERSION, SyncApplyResult, SyncBundle, SyncConflictItem,
    SyncConflictPolicy, SyncPreviewReport, SyncScope,
};
