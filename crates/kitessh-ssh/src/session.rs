use crate::handler::KiteClientHandler;
use chrono::{DateTime, Utc};
use kitessh_domain::{DomainError, ResolvedCredential, ResolvedHost, SessionInfo, SessionStatus};
use kitessh_vault::VaultService;
use russh::{
    Channel, ChannelMsg, Disconnect, client,
    keys::{PrivateKeyWithHashAlg, decode_secret_key},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 15;
const DEFAULT_KEEPALIVE_INTERVAL_SECS: u64 = 20;

/// Captured output from executing a single command over a multiplexed SSH exec channel.
#[derive(Debug, Clone)]
pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
}

/// A live multiplexed SSH connection to a single target host, retaining upstream ProxyJump handles.
pub struct ManagedSession {
    pub session_id: Uuid,
    pub host_id: Uuid,
    pub host_name: String,
    pub connected_at: DateTime<Utc>,
    pub jump_hops: Vec<String>,
    handle: Arc<client::Handle<KiteClientHandler>>,
    /// Keeps upstream jump-host sessions alive for the entire lifetime of the tunneled target handle.
    jump_guards: Vec<Arc<client::Handle<KiteClientHandler>>>,
    cancel: CancellationToken,
}

impl ManagedSession {
    pub fn info(&self) -> SessionInfo {
        let status = if self.is_closed() {
            SessionStatus::Disconnected
        } else {
            SessionStatus::Connected
        };
        SessionInfo {
            session_id: self.session_id,
            host_id: self.host_id,
            host_name: self.host_name.clone(),
            status,
            connected_at: self.connected_at,
            jump_hops: self.jump_hops.clone(),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.handle.is_closed() || self.cancel.is_cancelled()
    }

    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    /// Opens a fresh multiplexed SSH session channel (used by PTY, SFTP, Telemetry, Batch).
    pub async fn open_session_channel(&self) -> Result<Channel<client::Msg>, DomainError> {
        self.handle
            .channel_open_session()
            .await
            .map_err(|e| DomainError::SshChannel(format!("failed to open session channel: {e}")))
    }

    /// Opens a `direct-tcpip` forwarding channel (used by local port forwarding `-L`).
    pub async fn open_direct_tcpip(
        &self,
        remote_host: &str,
        remote_port: u16,
        originator_addr: &str,
        originator_port: u16,
    ) -> Result<Channel<client::Msg>, DomainError> {
        self.handle
            .channel_open_direct_tcpip(
                remote_host,
                u32::from(remote_port),
                originator_addr,
                u32::from(originator_port),
            )
            .await
            .map_err(|e| {
                DomainError::Tunnel(format!(
                    "failed to open direct-tcpip to {remote_host}:{remote_port}: {e}"
                ))
            })
    }

    /// Runs a command on a new multiplexed channel with timeout isolation.
    pub async fn exec_command(
        &self,
        command: &str,
        timeout: Duration,
    ) -> Result<ExecOutput, DomainError> {
        let fut = async {
            let mut channel = self.open_session_channel().await?;
            channel
                .exec(true, command)
                .await
                .map_err(|e| DomainError::SshChannel(format!("exec request failed: {e}")))?;

            let mut stdout_buf = Vec::new();
            let mut stderr_buf = Vec::new();
            let mut exit_code: Option<i32> = None;

            while let Some(msg) = channel.wait().await {
                match msg {
                    ChannelMsg::Data { data } => stdout_buf.extend_from_slice(&data),
                    ChannelMsg::ExtendedData { data, ext: 1 } => {
                        stderr_buf.extend_from_slice(&data);
                    }
                    ChannelMsg::ExitStatus { exit_status } => {
                        exit_code = Some(exit_status as i32);
                    }
                    ChannelMsg::Close => break,
                    _ => {}
                }
            }

            Ok(ExecOutput {
                stdout: String::from_utf8_lossy(&stdout_buf).into_owned(),
                stderr: String::from_utf8_lossy(&stderr_buf).into_owned(),
                exit_code,
            })
        };

        tokio::time::timeout(timeout, fut).await.map_err(|_| {
            DomainError::Timeout(format!("command timed out after {}s", timeout.as_secs()))
        })?
    }

    /// Gracefully disconnects the target session and upstream bastion handles in reverse order.
    pub async fn disconnect(&self) {
        self.cancel.cancel();
        let _ = self
            .handle
            .disconnect(Disconnect::ByApplication, "KiteSSH disconnect", "en")
            .await;
        for guard in self.jump_guards.iter().rev() {
            let _ = guard
                .disconnect(Disconnect::ByApplication, "KiteSSH jump teardown", "en")
                .await;
        }
    }
}

/// Manages active multiplexed SSH sessions across hosts with automatic reuse and ProxyJump support.
pub struct SessionManager {
    vault: Arc<VaultService>,
    sessions: RwLock<HashMap<Uuid, Arc<ManagedSession>>>,
}

impl SessionManager {
    pub fn new(vault: Arc<VaultService>) -> Self {
        Self {
            vault,
            sessions: RwLock::new(HashMap::new()),
        }
    }

    pub fn vault(&self) -> &Arc<VaultService> {
        &self.vault
    }

    /// Returns an existing healthy session for `host_id`, or establishes a new connection (including jump chain).
    pub async fn get_or_connect(&self, host_id: Uuid) -> Result<Arc<ManagedSession>, DomainError> {
        {
            let guard = self.sessions.read().await;
            if let Some(existing) = guard.get(&host_id)
                && !existing.is_closed()
            {
                return Ok(Arc::clone(existing));
            }
        }
        self.connect_fresh(host_id).await
    }

    /// Forces a fresh connection for `host_id` (disconnecting any stale session first).
    pub async fn connect_fresh(&self, host_id: Uuid) -> Result<Arc<ManagedSession>, DomainError> {
        let chain = self.vault.resolve_jump_chain(host_id)?;
        let session = self.connect_resolved_chain(&chain).await?;

        let old = {
            let mut guard = self.sessions.write().await;
            guard.insert(host_id, Arc::clone(&session))
        };
        if let Some(prev) = old {
            prev.disconnect().await;
        }
        Ok(session)
    }

    /// Connects a pre-resolved jump chain `[bastion_1, ..., target]` without caching in the pool.
    /// Useful for isolated tests or ephemeral operations.
    pub async fn connect_resolved_chain(
        &self,
        chain: &[ResolvedHost],
    ) -> Result<Arc<ManagedSession>, DomainError> {
        if chain.is_empty() {
            return Err(DomainError::Validation("empty host chain".into()));
        }

        let ssh_cfg = self
            .vault
            .load_settings()
            .map(|s| s.ssh)
            .unwrap_or_default();
        let connect_timeout = Duration::from_secs(
            if ssh_cfg.connect_timeout_secs == 0 {
                DEFAULT_CONNECT_TIMEOUT_SECS
            } else {
                ssh_cfg.connect_timeout_secs
            }
            .clamp(3, 120),
        );
        let keepalive_interval = if ssh_cfg.keepalive_interval_secs == 0 {
            None
        } else {
            Some(Duration::from_secs(
                ssh_cfg
                    .keepalive_interval_secs
                    .max(DEFAULT_KEEPALIVE_INTERVAL_SECS.min(5))
                    .clamp(5, 300),
            ))
        };

        let mut config = client::Config::default();
        config.nodelay = true;
        config.keepalive_interval = keepalive_interval;
        config.keepalive_max = 3;
        let config = Arc::new(config);

        let mut upstream_handles: Vec<Arc<client::Handle<KiteClientHandler>>> = Vec::new();
        let mut jump_hops: Vec<String> = Vec::new();

        for (idx, hop) in chain.iter().enumerate() {
            let (handler, rejection) = KiteClientHandler::new(
                hop.profile.hostname.clone(),
                hop.profile.port,
                Arc::clone(&self.vault),
            );

            let mut handle = if idx == 0 {
                let addr = (hop.profile.hostname.as_str(), hop.profile.port);
                let res = tokio::time::timeout(
                    connect_timeout,
                    client::connect(Arc::clone(&config), addr, handler),
                )
                .await
                .map_err(|_| {
                    DomainError::Timeout(format!(
                        "connect to {}:{} timed out after {}s",
                        hop.profile.hostname,
                        hop.profile.port,
                        connect_timeout.as_secs()
                    ))
                })?;
                map_connect_result(res, &rejection, &hop.profile.hostname, hop.profile.port)?
            } else {
                let prev = upstream_handles.last().ok_or_else(|| {
                    DomainError::SshConnection("missing parent jump handle".into())
                })?;
                let tunnel_chan = prev
                    .channel_open_direct_tcpip(
                        hop.profile.hostname.as_str(),
                        u32::from(hop.profile.port),
                        "127.0.0.1",
                        0,
                    )
                    .await
                    .map_err(|e| {
                        DomainError::SshConnection(format!(
                            "jump tunnel to {}:{} failed: {e}",
                            hop.profile.hostname, hop.profile.port
                        ))
                    })?;

                let stream = tunnel_chan.into_stream();
                let res = tokio::time::timeout(
                    connect_timeout,
                    client::connect_stream(Arc::clone(&config), stream, handler),
                )
                .await
                .map_err(|_| {
                    DomainError::Timeout(format!(
                        "tunneled handshake to {}:{} timed out after {}s",
                        hop.profile.hostname,
                        hop.profile.port,
                        connect_timeout.as_secs()
                    ))
                })?;
                map_connect_result(res, &rejection, &hop.profile.hostname, hop.profile.port)?
            };

            authenticate_handle(&mut handle, hop).await?;

            if idx + 1 < chain.len() {
                jump_hops.push(hop.profile.name.clone());
                upstream_handles.push(Arc::new(handle));
            } else {
                return Ok(Arc::new(ManagedSession {
                    session_id: Uuid::new_v4(),
                    host_id: hop.profile.id,
                    host_name: hop.profile.name.clone(),
                    connected_at: Utc::now(),
                    jump_hops,
                    handle: Arc::new(handle),
                    jump_guards: upstream_handles,
                    cancel: CancellationToken::new(),
                }));
            }
        }

        Err(DomainError::SshConnection(
            "unexpected empty target after chain loop".into(),
        ))
    }

    pub async fn get_active(&self, host_id: Uuid) -> Option<Arc<ManagedSession>> {
        let guard = self.sessions.read().await;
        guard.get(&host_id).filter(|s| !s.is_closed()).cloned()
    }

    pub async fn disconnect_host(&self, host_id: Uuid) {
        let removed = {
            let mut guard = self.sessions.write().await;
            guard.remove(&host_id)
        };
        if let Some(session) = removed {
            session.disconnect().await;
        }
    }

    pub async fn disconnect_all(&self) {
        let all: Vec<_> = {
            let mut guard = self.sessions.write().await;
            guard.drain().map(|(_, s)| s).collect()
        };
        for session in all {
            session.disconnect().await;
        }
    }

    pub async fn list_sessions(&self) -> Vec<SessionInfo> {
        let guard = self.sessions.read().await;
        guard.values().map(|s| s.info()).collect()
    }
}

fn map_connect_result<T>(
    result: Result<T, russh::Error>,
    rejection: &Arc<Mutex<Option<DomainError>>>,
    host: &str,
    port: u16,
) -> Result<T, DomainError> {
    match result {
        Ok(val) => Ok(val),
        Err(err) => {
            if let Ok(mut guard) = rejection.lock()
                && let Some(domain_err) = guard.take()
            {
                return Err(domain_err);
            }
            Err(DomainError::SshConnection(format!(
                "failed to connect to {host}:{port}: {err}"
            )))
        }
    }
}

async fn authenticate_handle(
    handle: &mut client::Handle<KiteClientHandler>,
    hop: &ResolvedHost,
) -> Result<(), DomainError> {
    let user = hop.profile.username.as_str();
    match &hop.credential {
        ResolvedCredential::Password(pw) => {
            let res = handle
                .authenticate_password(user, pw.as_str())
                .await
                .map_err(|e| DomainError::SshAuthFailed(format!("password auth error: {e}")))?;
            if !res.success() {
                return Err(DomainError::SshAuthFailed(format!(
                    "password rejected for {user}@{}",
                    hop.profile.hostname
                )));
            }
        }
        ResolvedCredential::PrivateKey { pem, passphrase } => {
            let key = decode_secret_key(pem.as_str(), passphrase.as_deref().map(String::as_str))
                .map_err(|e| {
                    DomainError::SshAuthFailed(format!("failed to decode private key: {e}"))
                })?;

            let hash_alg = if key.algorithm().is_rsa() {
                handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(|e| {
                        DomainError::SshAuthFailed(format!("rsa hash negotiation failed: {e}"))
                    })?
                    .flatten()
            } else {
                None
            };

            let key_with_alg = PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg);
            let res = handle
                .authenticate_publickey(user, key_with_alg)
                .await
                .map_err(|e| DomainError::SshAuthFailed(format!("public key auth error: {e}")))?;
            if !res.success() {
                return Err(DomainError::SshAuthFailed(format!(
                    "public key rejected for {user}@{}",
                    hop.profile.hostname
                )));
            }
        }
    }
    Ok(())
}
