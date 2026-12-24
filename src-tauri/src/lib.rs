mod protocols;
mod ssh_config;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use directories::{ProjectDirs, UserDirs};
use kitessh_domain::{
    AppSettings, AuditSessionMeta, AuthKind, BatchHostResult, BatchRequest, CastEvent, CastHeader,
    CommandAssessment, CommandSnippet, CreateHostInput, DomainError, HostProfile, KnownHostRecord,
    PlatformCapabilities, ProtocolKind, SessionInfo, SftpEntry, SyncApplyResult, SyncBundle,
    SyncConflictPolicy, SyncPreviewReport, SyncScope, TelemetrySnapshot, TransferProgress,
    TunnelSpec, TunnelStatus, UpdateHostInput, VaultStatus,
};
use kitessh_ssh::{
    AuditFrameTap, CastRecorder, PtyEvent, PtyManager, PtySessionSummary, SessionManager,
    TelemetryPrevState, TelnetManager, TransferManager, TunnelManager,
    assess_command_with_strictness, collect_telemetry_once, read_cast_file, run_batch, sftp,
};
use kitessh_vault::{OsKeychainStore, VaultService};
use protocols::{
    ExternalDesktopLaunch, LocalShellManager, ProtocolProbeResult, RdpLaunchOptions,
    VncBridgeManager, VncSessionInfo, launch_external_desktop, probe_endpoint, probe_raw_endpoint,
    reveal_local_path as os_reveal_local_path,
};
use serde::Serialize;
use ssh_config::{SshConfigImportResult, import_default_ssh_config};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use tauri::Manager;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::{RwLock, mpsc};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

#[derive(Clone, Copy)]
enum TerminalTransport {
    Ssh,
    Telnet,
    Local,
}

pub struct AppState {
    pub vault: Arc<VaultService>,
    pub sessions: Arc<SessionManager>,
    pub ptys: Arc<PtyManager>,
    pub telnets: Arc<TelnetManager>,
    pub local_shells: Arc<LocalShellManager>,
    pub vnc_bridges: Arc<VncBridgeManager>,
    pub tunnels: Arc<TunnelManager>,
    pub transfers: Arc<TransferManager>,
    pub telemetry_prev: Arc<RwLock<HashMap<Uuid, TelemetryPrevState>>>,
    pty_transports: Arc<RwLock<HashMap<Uuid, TerminalTransport>>>,
    pub db_path: PathBuf,
    pub audit_dir: PathBuf,
}

impl AppState {
    fn initialize() -> Result<Self, DomainError> {
        let proj = ProjectDirs::from("dev", "kitessh", "KiteSSH")
            .ok_or_else(|| DomainError::Storage("failed to resolve app data dir".into()))?;
        let data_dir = proj.data_local_dir().to_path_buf();
        let db_path = data_dir.join("vault.db");
        let audit_dir = data_dir.join("recordings");
        std::fs::create_dir_all(&audit_dir)
            .map_err(|e| DomainError::Storage(format!("failed to create recordings dir: {e}")))?;

        let vault = Arc::new(VaultService::open(&db_path, Arc::new(OsKeychainStore))?);
        let status = vault
            .initialize_or_unlock_passwordless()
            .unwrap_or(VaultStatus::Uninitialized);
        if matches!(
            status,
            VaultStatus::Locked {
                keychain_available: true
            }
        ) {
            let _ = vault.try_unlock_with_keychain();
        }

        let sessions = Arc::new(SessionManager::new(Arc::clone(&vault)));
        Ok(Self {
            vault,
            sessions,
            ptys: Arc::new(PtyManager::new()),
            telnets: Arc::new(TelnetManager::new()),
            local_shells: Arc::new(LocalShellManager::new()),
            vnc_bridges: Arc::new(VncBridgeManager::new()),
            tunnels: Arc::new(TunnelManager::new()),
            transfers: Arc::new(TransferManager::new()),
            telemetry_prev: Arc::new(RwLock::new(HashMap::new())),
            pty_transports: Arc::new(RwLock::new(HashMap::new())),
            db_path,
            audit_dir,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiError {
    code: String,
    message: String,
    details: Option<serde_json::Value>,
}

impl From<DomainError> for ApiError {
    fn from(err: DomainError) -> Self {
        match &err {
            DomainError::HostKeyVerificationRequired {
                host,
                port,
                key_type,
                fingerprint,
            } => Self {
                code: "HOST_KEY_UNKNOWN".into(),
                message: err.to_string(),
                details: Some(serde_json::json!({
                    "host": host,
                    "port": port,
                    "keyType": key_type,
                    "fingerprint": fingerprint,
                })),
            },
            DomainError::HostKeyMismatch {
                host,
                port,
                key_type,
                expected_fingerprint,
                actual_fingerprint,
            } => Self {
                code: "HOST_KEY_MISMATCH".into(),
                message: err.to_string(),
                details: Some(serde_json::json!({
                    "host": host,
                    "port": port,
                    "keyType": key_type,
                    "expectedFingerprint": expected_fingerprint,
                    "actualFingerprint": actual_fingerprint,
                })),
            },
            DomainError::DangerousCommandBlocked {
                command,
                reason,
                confirm_token,
            } => Self {
                code: "DANGEROUS_COMMAND_BLOCKED".into(),
                message: err.to_string(),
                details: Some(serde_json::json!({
                    "command": command,
                    "reason": reason,
                    "confirmToken": confirm_token,
                })),
            },
            _ => Self {
                code: "ERROR".into(),
                message: err.to_string(),
                details: None,
            },
        }
    }
}

type CmdResult<T> = Result<T, ApiError>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VaultOverview {
    status: VaultStatus,
    has_master_password: bool,
}

#[tauri::command]
fn vault_overview(state: State<'_, AppState>) -> CmdResult<VaultOverview> {
    Ok(VaultOverview {
        status: state.vault.status()?,
        has_master_password: state.vault.has_master_password()?,
    })
}

#[tauri::command]
fn vault_unlock(
    password: String,
    enable_keychain: Option<bool>,
    state: State<'_, AppState>,
) -> CmdResult<VaultOverview> {
    let status = state
        .vault
        .unlock_with_password(&password, enable_keychain)?;
    Ok(VaultOverview {
        status,
        has_master_password: state.vault.has_master_password()?,
    })
}

#[tauri::command]
fn vault_unlock_keychain(state: State<'_, AppState>) -> CmdResult<VaultOverview> {
    let ok = state.vault.try_unlock_with_keychain()?;
    if !ok {
        return Err(ApiError {
            code: "KEYCHAIN_UNAVAILABLE".into(),
            message: "OS Keychain unlock unavailable".into(),
            details: None,
        });
    }
    Ok(VaultOverview {
        status: state.vault.status()?,
        has_master_password: state.vault.has_master_password()?,
    })
}

#[tauri::command]
async fn vault_lock(state: State<'_, AppState>) -> CmdResult<VaultOverview> {
    state.vnc_bridges.stop_all().await;
    state.tunnels.stop_all().await;
    state.sessions.disconnect_all().await;
    let status = state.vault.lock()?;
    Ok(VaultOverview {
        status,
        has_master_password: state.vault.has_master_password()?,
    })
}

#[tauri::command]
fn vault_change_password(
    current_password: String,
    new_password: String,
    state: State<'_, AppState>,
) -> CmdResult<VaultOverview> {
    state
        .vault
        .change_master_password(&current_password, &new_password)?;
    Ok(VaultOverview {
        status: state.vault.status()?,
        has_master_password: state.vault.has_master_password()?,
    })
}

#[tauri::command]
fn vault_set_keychain(enable: bool, state: State<'_, AppState>) -> CmdResult<bool> {
    Ok(state.vault.set_keychain_enabled(enable)?)
}

#[tauri::command]
fn settings_load(state: State<'_, AppState>) -> CmdResult<AppSettings> {
    let mut cfg = state.vault.load_settings()?;
    if cfg.sftp.default_download_dir == "/tmp/kitessh-downloads"
        && let Some(dir) = UserDirs::new().and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
    {
        cfg.sftp.default_download_dir = dir.display().to_string();
    }
    Ok(cfg)
}

#[tauri::command]
fn settings_save(settings: AppSettings, state: State<'_, AppState>) -> CmdResult<()> {
    state.vault.save_settings(&settings)?;
    Ok(())
}

#[tauri::command]
fn snippets_load(state: State<'_, AppState>) -> CmdResult<Vec<CommandSnippet>> {
    Ok(state.vault.load_snippets()?)
}

#[tauri::command]
fn snippets_save(snippets: Vec<CommandSnippet>, state: State<'_, AppState>) -> CmdResult<()> {
    state.vault.save_snippets(&snippets)?;
    Ok(())
}

#[tauri::command]
fn reveal_local_path(path: String) -> CmdResult<()> {
    os_reveal_local_path(&path)?;
    Ok(())
}

#[tauri::command]
fn read_local_key_file(path: String) -> CmdResult<String> {
    let p = PathBuf::from(path.trim());
    let meta = std::fs::metadata(&p)
        .map_err(|e| DomainError::Storage(format!("cannot read key file: {e}")))?;
    if meta.len() > 256 * 1024 {
        return Err(DomainError::Validation(
            "selected file is larger than 256 KiB; does not look like a private key".into(),
        )
        .into());
    }
    let content = std::fs::read_to_string(&p)
        .map_err(|e| DomainError::Storage(format!("failed to read key file as UTF-8: {e}")))?;
    if !content.contains("PRIVATE KEY") {
        return Err(DomainError::Validation(
            "selected file does not contain a PEM/OpenSSH PRIVATE KEY block".into(),
        )
        .into());
    }
    Ok(content)
}

#[tauri::command]
fn ssh_config_import(state: State<'_, AppState>) -> CmdResult<SshConfigImportResult> {
    Ok(import_default_ssh_config(&state.vault)?)
}

#[tauri::command]
fn hosts_export_json(target_path: String, state: State<'_, AppState>) -> CmdResult<usize> {
    let hosts = state.vault.list_hosts()?;
    let json = serde_json::to_string_pretty(&hosts)
        .map_err(|e| DomainError::Storage(format!("failed to serialize hosts: {e}")))?;
    std::fs::write(&target_path, json)
        .map_err(|e| DomainError::Storage(format!("failed to write export file: {e}")))?;
    Ok(hosts.len())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StorageInfo {
    db_path: String,
    audit_dir: String,
    audit_count: usize,
    audit_bytes: u64,
}

#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
fn open_release_url(url: String) -> CmdResult<()> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://github.com/ciyuan1234/KiteSSH") {
        return Err(DomainError::Validation(
            "only official KiteSSH GitHub release URLs are permitted".into(),
        )
        .into());
    }
    protocols::open_external_url(trimmed)?;
    Ok(())
}

#[tauri::command]
fn platform_capabilities(state: State<'_, AppState>) -> PlatformCapabilities {
    PlatformCapabilities::for_current_target(state.vault.keychain_available())
}

#[tauri::command]
fn sync_export_file(
    target_path: String,
    scope: SyncScope,
    transfer_passphrase: Option<String>,
    state: State<'_, AppState>,
) -> CmdResult<SyncBundle> {
    let caps = PlatformCapabilities::for_current_target(state.vault.keychain_available());
    let device_name = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| format!("{:?}-device", caps.os));
    let bundle = state.vault.export_sync_bundle(
        scope,
        device_name,
        caps.os,
        transfer_passphrase.as_deref(),
    )?;
    let json = serde_json::to_string_pretty(&bundle)
        .map_err(|e| DomainError::Storage(format!("failed to serialize sync bundle: {e}")))?;
    std::fs::write(&target_path, json)
        .map_err(|e| DomainError::Storage(format!("failed to write sync bundle: {e}")))?;
    kitessh_vault::db::restrict_to_owner(std::path::Path::new(&target_path), false);
    Ok(bundle)
}

#[tauri::command]
fn sync_preview_file(
    source_path: String,
    transfer_passphrase: Option<String>,
    state: State<'_, AppState>,
) -> CmdResult<SyncPreviewReport> {
    let raw = std::fs::read_to_string(&source_path)
        .map_err(|e| DomainError::Storage(format!("failed to read sync bundle: {e}")))?;
    let bundle: SyncBundle = serde_json::from_str(&raw)
        .map_err(|e| DomainError::Validation(format!("invalid sync bundle JSON: {e}")))?;
    Ok(state
        .vault
        .preview_sync_bundle(&bundle, transfer_passphrase.as_deref())?)
}

#[tauri::command]
fn sync_apply_file(
    source_path: String,
    policy: SyncConflictPolicy,
    transfer_passphrase: Option<String>,
    state: State<'_, AppState>,
) -> CmdResult<SyncApplyResult> {
    let raw = std::fs::read_to_string(&source_path)
        .map_err(|e| DomainError::Storage(format!("failed to read sync bundle: {e}")))?;
    let bundle: SyncBundle = serde_json::from_str(&raw)
        .map_err(|e| DomainError::Validation(format!("invalid sync bundle JSON: {e}")))?;
    Ok(state
        .vault
        .apply_sync_bundle(&bundle, policy, transfer_passphrase.as_deref())?)
}

#[tauri::command]
fn storage_info(state: State<'_, AppState>) -> CmdResult<StorageInfo> {
    let list = state.vault.list_audit_sessions()?;
    Ok(StorageInfo {
        db_path: state.db_path.display().to_string(),
        audit_dir: state.audit_dir.display().to_string(),
        audit_count: list.len(),
        audit_bytes: list.iter().map(|s| s.size_bytes).sum(),
    })
}

#[tauri::command]
fn storage_clear_recordings(state: State<'_, AppState>) -> CmdResult<()> {
    let list = state.vault.list_audit_sessions()?;
    for item in list {
        let _ = std::fs::remove_file(&item.file_path);
        let _ = state.vault.delete_audit_session(item.id);
    }
    Ok(())
}

#[tauri::command]
fn host_list(state: State<'_, AppState>) -> CmdResult<Vec<HostProfile>> {
    Ok(state.vault.list_hosts()?)
}

#[tauri::command]
fn host_create(input: CreateHostInput, state: State<'_, AppState>) -> CmdResult<HostProfile> {
    Ok(state.vault.create_host(input)?)
}

#[tauri::command]
fn host_update(input: UpdateHostInput, state: State<'_, AppState>) -> CmdResult<HostProfile> {
    Ok(state.vault.update_host(input)?)
}

#[tauri::command]
async fn host_delete(host_id: Uuid, state: State<'_, AppState>) -> CmdResult<()> {
    state.sessions.disconnect_host(host_id).await;
    state.vault.delete_host(host_id)?;
    Ok(())
}

#[tauri::command]
fn host_seed_docker(state: State<'_, AppState>) -> CmdResult<Vec<HostProfile>> {
    let existing = state.vault.list_hosts()?;
    let existing_names: HashSet<String> = existing.iter().map(|h| h.name.clone()).collect();
    let default_record_audit = state
        .vault
        .load_settings()
        .map(|s| s.security.default_record_audit)
        .unwrap_or(false);
    let key_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|root| root.join("docker/keys/test_ed25519"));
    let pem = key_path.and_then(|p| std::fs::read_to_string(p).ok());

    let mut bastion_id = existing.iter().find(|h| h.name == "bastion").map(|h| h.id);

    if !existing_names.contains("bastion")
        && let Ok(b) = state.vault.create_host(CreateHostInput {
            name: "bastion".into(),
            group_name: "Docker Lab".into(),
            tags: vec!["jump".into()],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2221,
            username: "ops".into(),
            auth_kind: if pem.is_some() {
                AuthKind::PrivateKey
            } else {
                AuthKind::Password
            },
            password: if pem.is_none() {
                Some("kitessh-test-pass".into())
            } else {
                None
            },
            private_key_pem: pem.clone(),
            passphrase: None,
            jump_host_id: None,
            record_audit: default_record_audit,
        })
    {
        bastion_id = Some(b.id);
    }

    if !existing_names.contains("target-a") {
        let _ = state.vault.create_host(CreateHostInput {
            name: "target-a".into(),
            group_name: "Docker Lab".into(),
            tags: vec!["debian".into()],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2222,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: default_record_audit,
        });
    }

    if !existing_names.contains("target-b") {
        let _ = state.vault.create_host(CreateHostInput {
            name: "target-b".into(),
            group_name: "Docker Lab".into(),
            tags: vec!["internal".into()],
            protocol: ProtocolKind::Ssh,
            hostname: "target-b".into(),
            port: 22,
            username: "ops".into(),
            auth_kind: if pem.is_some() {
                AuthKind::PrivateKey
            } else {
                AuthKind::Password
            },
            password: if pem.is_none() {
                Some("kitessh-test-pass".into())
            } else {
                None
            },
            private_key_pem: pem,
            passphrase: None,
            jump_host_id: bastion_id,
            record_audit: default_record_audit,
        });
    }

    if !existing_names.contains("target-c") {
        let _ = state.vault.create_host(CreateHostInput {
            name: "target-c".into(),
            group_name: "Docker Lab".into(),
            tags: vec!["alpine".into()],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2223,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: default_record_audit,
        });
    }

    Ok(state.vault.list_hosts()?)
}

#[tauri::command]
async fn session_list(state: State<'_, AppState>) -> CmdResult<Vec<SessionInfo>> {
    Ok(state.sessions.list_sessions().await)
}

#[tauri::command]
async fn session_disconnect(host_id: Uuid, state: State<'_, AppState>) -> CmdResult<()> {
    state.sessions.disconnect_host(host_id).await;
    Ok(())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PtyDataPayload {
    pty_id: Uuid,
    data_b64: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PtyClosedPayload {
    pty_id: Uuid,
    exit_code: Option<i32>,
}

fn spawn_pty_forwarder(app: AppHandle, pty_id: Uuid, mut rx: mpsc::Receiver<PtyEvent>) {
    tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            match ev {
                PtyEvent::Data(bytes) => {
                    let _ = app.emit(
                        "pty-data",
                        PtyDataPayload {
                            pty_id,
                            data_b64: BASE64.encode(&bytes),
                        },
                    );
                }
                PtyEvent::Closed { exit_code } => {
                    let _ = app.emit("pty-closed", PtyClosedPayload { pty_id, exit_code });
                    break;
                }
            }
        }
    });
}

#[tauri::command]
async fn pty_open(
    host_id: Uuid,
    cols: u16,
    rows: u16,
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<PtySessionSummary> {
    let host = state.vault.get_host(host_id)?;

    match host.protocol {
        ProtocolKind::Local => {
            let (pty_id, rx) = state.local_shells.open(cols, rows).await?;
            state
                .pty_transports
                .write()
                .await
                .insert(pty_id, TerminalTransport::Local);
            spawn_pty_forwarder(app, pty_id, rx);
            Ok(PtySessionSummary {
                pty_id,
                host_id,
                cols,
                rows,
                audit_session_id: None,
            })
        }
        ProtocolKind::Telnet => {
            let (pty_id, rx) = if let Some(jump_id) = host.jump_host_id {
                let jump = state.sessions.get_or_connect(jump_id).await?;
                state
                    .telnets
                    .open_via_ssh(&jump, &host.hostname, host.port)
                    .await?
            } else {
                state.telnets.open_direct(&host.hostname, host.port).await?
            };
            state
                .pty_transports
                .write()
                .await
                .insert(pty_id, TerminalTransport::Telnet);
            spawn_pty_forwarder(app, pty_id, rx);
            Ok(PtySessionSummary {
                pty_id,
                host_id,
                cols,
                rows,
                audit_session_id: None,
            })
        }
        ProtocolKind::Ssh | ProtocolKind::Sftp => {
            let session = state.sessions.get_or_connect(host_id).await?;
            let (audit_id, audit_tap): (Option<Uuid>, Option<Arc<dyn AuditFrameTap>>) =
                if host.record_audit {
                    match CastRecorder::start(
                        &state.audit_dir,
                        Arc::clone(&state.vault),
                        host.id,
                        host.name.clone(),
                        cols,
                        rows,
                    ) {
                        Ok(rec) => (Some(rec.session_id), Some(rec as Arc<dyn AuditFrameTap>)),
                        Err(e) => {
                            tracing::warn!("audit recorder start failed: {e}");
                            (None, None)
                        }
                    }
                } else {
                    (None, None)
                };

            let (summary, rx) = state
                .ptys
                .open_pty(&session, cols, rows, audit_id, audit_tap)
                .await?;
            state
                .pty_transports
                .write()
                .await
                .insert(summary.pty_id, TerminalTransport::Ssh);
            spawn_pty_forwarder(app, summary.pty_id, rx);
            Ok(summary)
        }
        _ => Err(DomainError::Validation(format!(
            "protocol '{}' does not open a terminal PTY",
            host.protocol.as_str()
        ))
        .into()),
    }
}

#[tauri::command]
async fn local_pty_open(
    cols: u16,
    rows: u16,
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<PtySessionSummary> {
    let (pty_id, rx) = state.local_shells.open(cols, rows).await?;
    state
        .pty_transports
        .write()
        .await
        .insert(pty_id, TerminalTransport::Local);
    spawn_pty_forwarder(app, pty_id, rx);
    Ok(PtySessionSummary {
        pty_id,
        host_id: Uuid::nil(),
        cols,
        rows,
        audit_session_id: None,
    })
}

#[tauri::command]
async fn pty_write(pty_id: Uuid, data_b64: String, state: State<'_, AppState>) -> CmdResult<()> {
    let bytes = BASE64.decode(data_b64).map_err(|e| ApiError {
        code: "INVALID_INPUT".into(),
        message: format!("invalid base64 payload: {e}"),
        details: None,
    })?;
    let transport = state
        .pty_transports
        .read()
        .await
        .get(&pty_id)
        .copied()
        .unwrap_or(TerminalTransport::Ssh);
    match transport {
        TerminalTransport::Ssh => state.ptys.write_input(pty_id, bytes).await?,
        TerminalTransport::Telnet => state.telnets.write_input(pty_id, bytes).await?,
        TerminalTransport::Local => state.local_shells.write_input(pty_id, bytes).await?,
    }
    Ok(())
}

#[tauri::command]
async fn pty_resize(
    pty_id: Uuid,
    cols: u16,
    rows: u16,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let transport = state
        .pty_transports
        .read()
        .await
        .get(&pty_id)
        .copied()
        .unwrap_or(TerminalTransport::Ssh);
    match transport {
        TerminalTransport::Ssh => state.ptys.resize(pty_id, cols, rows).await?,
        TerminalTransport::Local => state.local_shells.resize(pty_id, cols, rows).await?,
        TerminalTransport::Telnet => {}
    }
    Ok(())
}

#[tauri::command]
async fn pty_close(pty_id: Uuid, state: State<'_, AppState>) -> CmdResult<()> {
    let transport = state.pty_transports.write().await.remove(&pty_id);
    match transport.unwrap_or(TerminalTransport::Ssh) {
        TerminalTransport::Ssh => state.ptys.close_pty(pty_id).await,
        TerminalTransport::Telnet => state.telnets.close(pty_id).await,
        TerminalTransport::Local => state.local_shells.close(pty_id).await,
    }
    Ok(())
}

#[tauri::command]
async fn vnc_start(host_id: Uuid, state: State<'_, AppState>) -> CmdResult<VncSessionInfo> {
    Ok(state
        .vnc_bridges
        .start_bridge(host_id, &state.vault, &state.sessions)
        .await?)
}

#[tauri::command]
async fn vnc_stop(session_id: Uuid, state: State<'_, AppState>) -> CmdResult<()> {
    state.vnc_bridges.stop_bridge(session_id).await;
    Ok(())
}

#[tauri::command]
async fn desktop_launch_external(
    host_id: Uuid,
    options: Option<RdpLaunchOptions>,
    state: State<'_, AppState>,
) -> CmdResult<ExternalDesktopLaunch> {
    Ok(launch_external_desktop(
        host_id,
        options,
        &state.vault,
        &state.sessions,
        &state.tunnels,
    )
    .await?)
}

#[tauri::command]
async fn protocol_probe(
    host_id: Uuid,
    state: State<'_, AppState>,
) -> CmdResult<ProtocolProbeResult> {
    Ok(probe_endpoint(host_id, &state.vault, &state.sessions).await?)
}

#[tauri::command]
async fn protocol_probe_raw(
    hostname: String,
    port: u16,
    jump_host_id: Option<Uuid>,
    state: State<'_, AppState>,
) -> CmdResult<ProtocolProbeResult> {
    Ok(probe_raw_endpoint(&hostname, port, jump_host_id, &state.sessions).await?)
}

#[tauri::command]
async fn telemetry_poll(host_id: Uuid, state: State<'_, AppState>) -> CmdResult<TelemetrySnapshot> {
    let session = state.sessions.get_or_connect(host_id).await?;
    let prev = state.telemetry_prev.read().await.get(&host_id).cloned();
    let (snap, next) = collect_telemetry_once(&session, prev.as_ref()).await?;
    state.telemetry_prev.write().await.insert(host_id, next);
    Ok(snap)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SftpListResult {
    canonical_path: String,
    entries: Vec<SftpEntry>,
}

#[tauri::command]
async fn sftp_list(
    host_id: Uuid,
    path: String,
    state: State<'_, AppState>,
) -> CmdResult<SftpListResult> {
    let session = state.sessions.get_or_connect(host_id).await?;
    let (canonical_path, entries) = sftp::list_dir(&session, &path).await?;
    Ok(SftpListResult {
        canonical_path,
        entries,
    })
}

#[tauri::command]
async fn sftp_mkdir(host_id: Uuid, path: String, state: State<'_, AppState>) -> CmdResult<()> {
    let session = state.sessions.get_or_connect(host_id).await?;
    sftp::create_dir(&session, &path).await?;
    Ok(())
}

#[tauri::command]
async fn sftp_remove(
    host_id: Uuid,
    path: String,
    is_dir: bool,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let session = state.sessions.get_or_connect(host_id).await?;
    if is_dir {
        sftp::remove_dir(&session, &path).await?;
    } else {
        sftp::remove_file(&session, &path).await?;
    }
    Ok(())
}

#[tauri::command]
async fn sftp_rename(
    host_id: Uuid,
    old_path: String,
    new_path: String,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let session = state.sessions.get_or_connect(host_id).await?;
    sftp::rename_entry(&session, &old_path, &new_path).await?;
    Ok(())
}

#[tauri::command]
async fn sftp_read_text(
    host_id: Uuid,
    path: String,
    state: State<'_, AppState>,
) -> CmdResult<String> {
    let session = state.sessions.get_or_connect(host_id).await?;
    Ok(sftp::read_text_file(&session, &path).await?)
}

#[tauri::command]
async fn sftp_write_text(
    host_id: Uuid,
    path: String,
    content: String,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let session = state.sessions.get_or_connect(host_id).await?;
    sftp::write_text_file(&session, &path, &content).await?;
    Ok(())
}

#[tauri::command]
async fn sftp_upload(
    host_id: Uuid,
    local_path: String,
    remote_path: String,
    resume: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<TransferProgress> {
    let session = state.sessions.get_or_connect(host_id).await?;
    let chunk_kib = state
        .vault
        .load_settings()
        .map(|s| s.sftp.chunk_size_kib)
        .unwrap_or(128);
    let progress = state
        .transfers
        .upload_file_with_chunk(
            &session,
            &PathBuf::from(local_path),
            &remote_path,
            resume,
            None,
            chunk_kib,
            move |p| {
                let _ = app.emit("sftp-progress", p);
            },
        )
        .await?;
    Ok(progress)
}

#[tauri::command]
async fn sftp_download(
    host_id: Uuid,
    remote_path: String,
    local_path: String,
    resume: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<TransferProgress> {
    let session = state.sessions.get_or_connect(host_id).await?;
    let chunk_kib = state
        .vault
        .load_settings()
        .map(|s| s.sftp.chunk_size_kib)
        .unwrap_or(128);
    let progress = state
        .transfers
        .download_file_with_chunk(
            &session,
            &remote_path,
            &PathBuf::from(local_path),
            resume,
            None,
            chunk_kib,
            move |p| {
                let _ = app.emit("sftp-progress", p);
            },
        )
        .await?;
    Ok(progress)
}

#[tauri::command]
async fn sftp_cancel(transfer_id: Uuid, state: State<'_, AppState>) -> CmdResult<()> {
    let _ = state.transfers.cancel(transfer_id).await;
    Ok(())
}

#[tauri::command]
async fn tunnel_list(state: State<'_, AppState>) -> CmdResult<Vec<TunnelStatus>> {
    let specs = state.vault.list_tunnels(None)?;
    Ok(state.tunnels.list_statuses(specs).await)
}

#[tauri::command]
fn tunnel_save(spec: TunnelSpec, state: State<'_, AppState>) -> CmdResult<()> {
    state.vault.save_tunnel(&spec)?;
    Ok(())
}

#[tauri::command]
async fn tunnel_delete(tunnel_id: Uuid, state: State<'_, AppState>) -> CmdResult<()> {
    state.tunnels.stop_tunnel(tunnel_id).await;
    state.vault.delete_tunnel(tunnel_id)?;
    Ok(())
}

#[tauri::command]
async fn tunnel_start(spec: TunnelSpec, state: State<'_, AppState>) -> CmdResult<TunnelStatus> {
    let session = state.sessions.get_or_connect(spec.host_id).await?;
    Ok(state.tunnels.start_tunnel(session, spec).await?)
}

#[tauri::command]
async fn tunnel_stop(tunnel_id: Uuid, state: State<'_, AppState>) -> CmdResult<()> {
    state.tunnels.stop_tunnel(tunnel_id).await;
    Ok(())
}

#[tauri::command]
fn batch_assess(command: String, state: State<'_, AppState>) -> CommandAssessment {
    let strictness = state
        .vault
        .load_settings()
        .map(|s| s.security.guard_strictness)
        .unwrap_or_default();
    assess_command_with_strictness(&command, strictness)
}

#[tauri::command]
async fn batch_run(
    req: BatchRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<Vec<BatchHostResult>> {
    let res = run_batch(Arc::clone(&state.sessions), req, move |item| {
        let _ = app.emit("batch-progress", item);
    })
    .await?;
    Ok(res)
}

#[tauri::command]
fn audit_list(state: State<'_, AppState>) -> CmdResult<Vec<AuditSessionMeta>> {
    Ok(state.vault.list_audit_sessions()?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CastRecording {
    header: CastHeader,
    events: Vec<CastEvent>,
}

#[tauri::command]
fn audit_read(file_path: String) -> CmdResult<CastRecording> {
    let (header, events) = read_cast_file(&PathBuf::from(file_path))?;
    Ok(CastRecording { header, events })
}

#[tauri::command]
fn audit_delete(session_id: Uuid, state: State<'_, AppState>) -> CmdResult<()> {
    if let Some(path) = state.vault.delete_audit_session(session_id)? {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

#[tauri::command]
fn known_hosts_list(state: State<'_, AppState>) -> CmdResult<Vec<KnownHostRecord>> {
    Ok(state.vault.list_known_hosts()?)
}

#[tauri::command]
fn known_hosts_trust(
    host: String,
    port: u16,
    key_type: String,
    fingerprint: String,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    state
        .vault
        .trust_known_host(&host, port, &key_type, &fingerprint)?;
    Ok(())
}

#[tauri::command]
fn known_hosts_remove(
    host: String,
    port: u16,
    key_type: String,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    state.vault.remove_known_host(&host, port, &key_type)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .try_init();

    let state = match AppState::initialize() {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("failed to initialize KiteSSH state: {e}");
            return;
        }
    };

    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let builder = builder
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build());

    if let Err(e) = builder
        .manage(state)
        .setup(|app| {
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            if let Some(window) = app.get_webview_window("main") {
                #[cfg(target_os = "macos")]
                {
                    use window_vibrancy::{
                        NSVisualEffectMaterial, NSVisualEffectState, apply_vibrancy,
                    };
                    let _ = apply_vibrancy(
                        &window,
                        NSVisualEffectMaterial::UnderWindowBackground,
                        Some(NSVisualEffectState::Active),
                        None,
                    );
                }
                #[cfg(target_os = "windows")]
                {
                    let _ = window_vibrancy::apply_mica(&window, None)
                        .or_else(|_| window_vibrancy::apply_acrylic(&window, None));
                }
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            let _ = app;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            vault_overview,
            vault_unlock,
            vault_unlock_keychain,
            vault_lock,
            vault_change_password,
            vault_set_keychain,
            settings_load,
            settings_save,
            app_version,
            open_release_url,
            platform_capabilities,
            sync_export_file,
            sync_preview_file,
            sync_apply_file,
            snippets_load,
            snippets_save,
            reveal_local_path,
            read_local_key_file,
            ssh_config_import,
            hosts_export_json,
            storage_info,
            storage_clear_recordings,
            host_list,
            host_create,
            host_update,
            host_delete,
            host_seed_docker,
            session_list,
            session_disconnect,
            pty_open,
            local_pty_open,
            pty_write,
            pty_resize,
            pty_close,
            vnc_start,
            vnc_stop,
            desktop_launch_external,
            protocol_probe,
            protocol_probe_raw,
            telemetry_poll,
            sftp_list,
            sftp_mkdir,
            sftp_rename,
            sftp_read_text,
            sftp_write_text,
            sftp_remove,
            sftp_upload,
            sftp_download,
            sftp_cancel,
            tunnel_list,
            tunnel_save,
            tunnel_delete,
            tunnel_start,
            tunnel_stop,
            batch_assess,
            batch_run,
            audit_list,
            audit_read,
            audit_delete,
            known_hosts_list,
            known_hosts_trust,
            known_hosts_remove,
        ])
        .run(tauri::generate_context!())
    {
        tracing::error!("tauri runtime error: {e}");
    }
}
