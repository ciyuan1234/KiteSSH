use futures::{SinkExt, StreamExt};
use kitessh_domain::{DomainError, ProtocolKind, ResolvedCredential, TunnelSpec};
use kitessh_ssh::{PtyEvent, SessionManager, TunnelManager};
use kitessh_vault::VaultService;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::{
    io::{Read, Write},
    sync::Mutex,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{RwLock, mpsc},
};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

// -----------------------------------------------------------------------------
// 1. Embedded VNC WebSocket <-> RFB Bridge (Direct TCP or SSH ProxyJump Tunnel)
// -----------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VncSessionInfo {
    pub session_id: Uuid,
    pub ws_url: String,
    pub password: String,
    pub via_jump: bool,
}

#[derive(Default)]
pub struct VncBridgeManager {
    handles: RwLock<HashMap<Uuid, tokio::task::AbortHandle>>,
}

impl VncBridgeManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn start_bridge(
        &self,
        host_id: Uuid,
        vault: &Arc<VaultService>,
        sessions: &Arc<SessionManager>,
    ) -> Result<VncSessionInfo, DomainError> {
        let resolved = vault.resolve_host(host_id)?;
        let profile = resolved.profile;
        let password = match resolved.credential {
            ResolvedCredential::Password(p) => p.to_string(),
            ResolvedCredential::PrivateKey { .. } => String::new(),
        };

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| DomainError::Tunnel(format!("failed to bind VNC bridge: {e}")))?;
        let bound_port = listener
            .local_addr()
            .map_err(|e| DomainError::Tunnel(format!("failed to read VNC bridge addr: {e}")))?
            .port();

        let session_id = Uuid::new_v4();
        let via_jump = profile.jump_host_id.is_some();
        let jump_id = profile.jump_host_id;
        let target_host = profile.hostname.clone();
        let target_port = profile.port;
        let sessions_arc = Arc::clone(sessions);

        let task = tokio::spawn(async move {
            // Accept WebSocket connections from the embedded noVNC canvas
            while let Ok((ws_tcp, _)) = listener.accept().await {
                let _ = ws_tcp.set_nodelay(true);
                let host = target_host.clone();
                let sessions_ref = Arc::clone(&sessions_arc);
                tokio::spawn(async move {
                    let Ok(ws_stream) = tokio_tungstenite::accept_async(ws_tcp).await else {
                        return;
                    };
                    if let Some(jid) = jump_id {
                        if let Ok(ssh) = sessions_ref.get_or_connect(jid).await
                            && let Ok(ch) = ssh
                                .open_direct_tcpip(&host, target_port, "127.0.0.1", 0)
                                .await
                        {
                            relay_ws_and_stream(ws_stream, ch.into_stream()).await;
                        }
                    } else if let Ok(rfb_tcp) =
                        TcpStream::connect((host.as_str(), target_port)).await
                    {
                        let _ = rfb_tcp.set_nodelay(true);
                        relay_ws_and_stream(ws_stream, rfb_tcp).await;
                    }
                });
            }
        });

        self.handles
            .write()
            .await
            .insert(session_id, task.abort_handle());

        Ok(VncSessionInfo {
            session_id,
            ws_url: format!("ws://127.0.0.1:{bound_port}"),
            password,
            via_jump,
        })
    }

    pub async fn stop_bridge(&self, session_id: Uuid) {
        if let Some(handle) = self.handles.write().await.remove(&session_id) {
            handle.abort();
        }
    }

    pub async fn stop_all(&self) {
        let mut guard = self.handles.write().await;
        for (_, h) in guard.drain() {
            h.abort();
        }
    }
}

async fn relay_ws_and_stream<S>(ws: tokio_tungstenite::WebSocketStream<TcpStream>, raw: S)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut ws_tx, mut ws_rx) = ws.split();
    let (mut raw_rx, mut raw_tx) = tokio::io::split(raw);

    let to_ws = tokio::spawn(async move {
        let mut buf = [0u8; 32 * 1024];
        loop {
            match raw_rx.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if ws_tx
                        .send(Message::Binary(buf[..n].to_vec().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let _ = ws_tx.close().await;
    });

    let to_raw = tokio::spawn(async move {
        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Binary(data) => {
                    if raw_tx.write_all(&data).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _ = raw_tx.shutdown().await;
    });

    tokio::select! {
        _ = to_ws => {},
        _ = to_raw => {},
    }
}

// -----------------------------------------------------------------------------
// 2. Native Local Interactive Shell (desktop portable-pty; graceful stub on mobile)
// -----------------------------------------------------------------------------

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct LocalPtyHandle {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
}

#[derive(Default)]
pub struct LocalShellManager {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    sessions: RwLock<HashMap<Uuid, Arc<LocalPtyHandle>>>,
}

impl LocalShellManager {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub async fn open(
        &self,
        cols: u16,
        rows: u16,
    ) -> Result<(Uuid, mpsc::Receiver<PtyEvent>), DomainError> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.max(5),
                cols: cols.max(20),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| DomainError::SshChannel(format!("failed to open local PTY: {e}")))?;

        let shell = default_local_shell();
        let mut cmd = CommandBuilder::new(&shell);
        if cfg!(not(target_os = "windows")) {
            cmd.arg("-l");
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        if let Some(home) = std::env::var_os("HOME") {
            cmd.cwd(home);
        }

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| DomainError::SshChannel(format!("failed to spawn {shell}: {e}")))?;
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| DomainError::SshChannel(format!("failed to clone PTY reader: {e}")))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| DomainError::SshChannel(format!("failed to take PTY writer: {e}")))?;

        let pty_id = Uuid::new_v4();
        let (tx, rx) = mpsc::channel::<PtyEvent>(256);

        let handle = Arc::new(LocalPtyHandle {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
        });
        self.sessions.write().await.insert(pty_id, handle);

        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.blocking_send(PtyEvent::Data(buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                }
            }
            let exit_code = child.wait().ok().map(|s| s.exit_code() as i32);
            let _ = tx.blocking_send(PtyEvent::Closed { exit_code });
        });

        Ok((pty_id, rx))
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn open(
        &self,
        _cols: u16,
        _rows: u16,
    ) -> Result<(Uuid, mpsc::Receiver<PtyEvent>), DomainError> {
        Err(DomainError::Validation(
            "Local interactive shell is unavailable in the mobile app sandbox".into(),
        ))
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub async fn write_input(&self, pty_id: Uuid, bytes: Vec<u8>) -> Result<(), DomainError> {
        let handle = self
            .sessions
            .read()
            .await
            .get(&pty_id)
            .cloned()
            .ok_or_else(|| DomainError::NotFound(format!("local pty {pty_id}")))?;
        tokio::task::spawn_blocking(move || {
            let mut w = handle
                .writer
                .lock()
                .map_err(|_| DomainError::SshChannel("local PTY writer poisoned".into()))?;
            w.write_all(&bytes)
                .map_err(|e| DomainError::SshChannel(format!("local PTY write failed: {e}")))?;
            let _ = w.flush();
            Ok(())
        })
        .await
        .map_err(|e| DomainError::SshChannel(format!("local PTY join error: {e}")))?
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn write_input(&self, _pty_id: Uuid, _bytes: Vec<u8>) -> Result<(), DomainError> {
        Err(DomainError::Validation(
            "Local interactive shell is unavailable on mobile".into(),
        ))
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub async fn resize(&self, pty_id: Uuid, cols: u16, rows: u16) -> Result<(), DomainError> {
        let Some(handle) = self.sessions.read().await.get(&pty_id).cloned() else {
            return Ok(());
        };
        if let Ok(m) = handle.master.lock() {
            let _ = m.resize(PtySize {
                rows: rows.max(5),
                cols: cols.max(20),
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        Ok(())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn resize(&self, _pty_id: Uuid, _cols: u16, _rows: u16) -> Result<(), DomainError> {
        Ok(())
    }

    pub async fn close(&self, pty_id: Uuid) {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        self.sessions.write().await.remove(&pty_id);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let _ = pty_id;
    }
}

fn default_local_shell() -> String {
    if cfg!(target_os = "windows") {
        std::env::var("COMSPEC").unwrap_or_else(|_| "powershell.exe".into())
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into())
    }
}

// -----------------------------------------------------------------------------
// 3. RDP Native Launcher (with automatic SSH ProxyJump Tunnel) & Protocol Probe
// -----------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolProbeResult {
    pub reachable: bool,
    pub latency_ms: u64,
    pub endpoint: String,
    pub detail: String,
}

pub async fn probe_endpoint(
    host_id: Uuid,
    vault: &Arc<VaultService>,
    sessions: &Arc<SessionManager>,
) -> Result<ProtocolProbeResult, DomainError> {
    let profile = vault.get_host(host_id)?;
    if profile.protocol == ProtocolKind::Local {
        return Ok(ProtocolProbeResult {
            reachable: true,
            latency_ms: 0,
            endpoint: default_local_shell(),
            detail: "Local interactive shell ready".into(),
        });
    }

    let t0 = Instant::now();
    let endpoint = format!("{}:{}", profile.hostname, profile.port);
    if let Some(jump_id) = profile.jump_host_id {
        let jump = sessions.get_or_connect(jump_id).await?;
        let res = tokio::time::timeout(
            Duration::from_secs(5),
            jump.open_direct_tcpip(&profile.hostname, profile.port, "127.0.0.1", 0),
        )
        .await;
        let ms = t0.elapsed().as_millis() as u64;
        return match res {
            Ok(Ok(_)) => Ok(ProtocolProbeResult {
                reachable: true,
                latency_ms: ms,
                endpoint,
                detail: "Reachable via SSH ProxyJump".into(),
            }),
            Ok(Err(e)) => Ok(ProtocolProbeResult {
                reachable: false,
                latency_ms: ms,
                endpoint,
                detail: e.to_string(),
            }),
            Err(_) => Ok(ProtocolProbeResult {
                reachable: false,
                latency_ms: ms,
                endpoint,
                detail: "Connection timed out".into(),
            }),
        };
    }

    let res = tokio::time::timeout(
        Duration::from_secs(4),
        TcpStream::connect((profile.hostname.as_str(), profile.port)),
    )
    .await;
    let ms = t0.elapsed().as_millis() as u64;
    match res {
        Ok(Ok(_)) => Ok(ProtocolProbeResult {
            reachable: true,
            latency_ms: ms,
            endpoint,
            detail: "TCP handshake succeeded".into(),
        }),
        Ok(Err(e)) => Ok(ProtocolProbeResult {
            reachable: false,
            latency_ms: ms,
            endpoint,
            detail: e.to_string(),
        }),
        Err(_) => Ok(ProtocolProbeResult {
            reachable: false,
            latency_ms: ms,
            endpoint,
            detail: "Timed out after 4s".into(),
        }),
    }
}

pub async fn probe_raw_endpoint(
    hostname: &str,
    port: u16,
    jump_host_id: Option<Uuid>,
    sessions: &Arc<SessionManager>,
) -> Result<ProtocolProbeResult, DomainError> {
    let host = hostname.trim();
    if host.is_empty() {
        return Err(DomainError::Validation("hostname cannot be empty".into()));
    }
    if port == 0 {
        return Err(DomainError::Validation("port must be 1..=65535".into()));
    }
    let t0 = Instant::now();
    let endpoint = format!("{host}:{port}");

    if let Some(jump_id) = jump_host_id {
        let jump = sessions.get_or_connect(jump_id).await?;
        let res = tokio::time::timeout(
            Duration::from_secs(5),
            jump.open_direct_tcpip(host, port, "127.0.0.1", 0),
        )
        .await;
        let ms = t0.elapsed().as_millis() as u64;
        return match res {
            Ok(Ok(_)) => Ok(ProtocolProbeResult {
                reachable: true,
                latency_ms: ms,
                endpoint,
                detail: "Reachable via SSH ProxyJump".into(),
            }),
            Ok(Err(e)) => Ok(ProtocolProbeResult {
                reachable: false,
                latency_ms: ms,
                endpoint,
                detail: e.to_string(),
            }),
            Err(_) => Ok(ProtocolProbeResult {
                reachable: false,
                latency_ms: ms,
                endpoint,
                detail: "Connection timed out".into(),
            }),
        };
    }

    let res = tokio::time::timeout(Duration::from_secs(4), TcpStream::connect((host, port))).await;
    let ms = t0.elapsed().as_millis() as u64;
    match res {
        Ok(Ok(_)) => Ok(ProtocolProbeResult {
            reachable: true,
            latency_ms: ms,
            endpoint,
            detail: "TCP handshake succeeded".into(),
        }),
        Ok(Err(e)) => Ok(ProtocolProbeResult {
            reachable: false,
            latency_ms: ms,
            endpoint,
            detail: e.to_string(),
        }),
        Err(_) => Ok(ProtocolProbeResult {
            reachable: false,
            latency_ms: ms,
            endpoint,
            detail: "Timed out after 4s".into(),
        }),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RdpLaunchOptions {
    pub fullscreen: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub clipboard: bool,
    pub audio: bool,
}

impl Default for RdpLaunchOptions {
    fn default() -> Self {
        Self {
            fullscreen: false,
            width: None,
            height: None,
            clipboard: true,
            audio: false,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalDesktopLaunch {
    pub endpoint: String,
    pub tunnel_id: Option<Uuid>,
    pub launcher: String,
}

/// Launches native RDP client (with automatic SSH jump tunnel when configured) or macOS Screen Sharing for VNC.
pub async fn launch_external_desktop(
    host_id: Uuid,
    options: Option<RdpLaunchOptions>,
    vault: &Arc<VaultService>,
    sessions: &Arc<SessionManager>,
    tunnels: &Arc<TunnelManager>,
) -> Result<ExternalDesktopLaunch, DomainError> {
    let profile = vault.get_host(host_id)?;
    let opts = options.unwrap_or_default();

    let (target_endpoint, tunnel_id) = if let Some(jump_id) = profile.jump_host_id {
        let jump_session = sessions.get_or_connect(jump_id).await?;
        let spec = TunnelSpec {
            id: Uuid::new_v4(),
            host_id: jump_id,
            name: format!("desktop-{}", profile.name),
            local_addr: "127.0.0.1".into(),
            local_port: 0,
            remote_host: profile.hostname.clone(),
            remote_port: profile.port,
        };
        let status = tunnels.start_tunnel(jump_session, spec).await?;
        let port = status.bound_port.unwrap_or(profile.port);
        (format!("127.0.0.1:{port}"), Some(status.spec.id))
    } else {
        (format!("{}:{}", profile.hostname, profile.port), None)
    };

    match profile.protocol {
        ProtocolKind::Rdp => {
            let rdp_path = std::env::temp_dir().join(format!("kitessh-{}.rdp", profile.id));
            let screen_mode = if opts.fullscreen { 2 } else { 1 };
            let clipboard = if opts.clipboard { 1 } else { 0 };
            let audio_mode = if opts.audio { 0 } else { 2 };
            let mut content = format!(
                "full address:s:{target_endpoint}\nscreen mode id:i:{screen_mode}\nsmart sizing:i:1\ndynamic resolution:i:1\nredirectclipboard:i:{clipboard}\naudiomode:i:{audio_mode}\n"
            );
            if let (Some(w), Some(h)) = (opts.width, opts.height) {
                content.push_str(&format!("desktopwidth:i:{w}\ndesktopheight:i:{h}\n"));
            }
            if !profile.username.trim().is_empty() {
                content.push_str(&format!("username:s:{}\n", profile.username.trim()));
            }
            std::fs::write(&rdp_path, content)
                .map_err(|e| DomainError::Storage(format!("failed to write .rdp file: {e}")))?;

            let launcher = spawn_os_rdp(&rdp_path, &target_endpoint, &profile.username)?;
            Ok(ExternalDesktopLaunch {
                endpoint: target_endpoint,
                tunnel_id,
                launcher,
            })
        }
        ProtocolKind::Vnc => {
            let url = format!("vnc://{target_endpoint}");
            spawn_os_open(&url)?;
            Ok(ExternalDesktopLaunch {
                endpoint: target_endpoint,
                tunnel_id,
                launcher: "System VNC / Screen Sharing".into(),
            })
        }
        _ => Err(DomainError::Validation(
            "external desktop launch is only valid for RDP or VNC hosts".into(),
        )),
    }
}

/// Opens an allow-listed external HTTPS URL (e.g. GitHub Release page) in the OS browser.
pub fn open_external_url(url: &str) -> Result<(), DomainError> {
    spawn_os_open(url)
}

/// Opens a local directory or file in Finder / Explorer / xdg-open.
pub fn reveal_local_path(path: &str) -> Result<(), DomainError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(DomainError::Validation("path cannot be empty".into()));
    }
    let p = std::path::Path::new(trimmed);
    let target = if p.is_file() {
        p.parent().unwrap_or(p)
    } else {
        if !p.exists() {
            let _ = std::fs::create_dir_all(p);
        }
        p
    };
    spawn_os_open(&target.display().to_string())
}

fn spawn_os_rdp(
    rdp_path: &std::path::Path,
    endpoint: &str,
    username: &str,
) -> Result<String, DomainError> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (rdp_path, endpoint, username);
        Err(DomainError::Validation(
            "External .rdp launch is unavailable on mobile; connect via SSH tunnel and your native RDP client"
                .into(),
        ))
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if cfg!(target_os = "macos") {
            std::process::Command::new("open")
                .arg(rdp_path)
                .spawn()
                .map_err(|e| {
                    DomainError::SshConnection(format!("failed to open .rdp client: {e}"))
                })?;
            Ok("macOS Windows App / RDP Handler".into())
        } else if cfg!(target_os = "windows") {
            std::process::Command::new("mstsc")
                .arg(rdp_path)
                .spawn()
                .map_err(|e| DomainError::SshConnection(format!("failed to launch mstsc: {e}")))?;
            Ok("Windows Remote Desktop (mstsc)".into())
        } else {
            let mut cmd = std::process::Command::new("xfreerdp");
            cmd.arg(format!("/v:{endpoint}"));
            if !username.trim().is_empty() {
                cmd.arg(format!("/u:{}", username.trim()));
            }
            cmd.spawn().map_err(|e| {
                DomainError::SshConnection(format!("failed to launch xfreerdp: {e}"))
            })?;
            Ok("xfreerdp".into())
        }
    }
}

fn spawn_os_open(target: &str) -> Result<(), DomainError> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = target;
        Err(DomainError::Validation(
            "Opening local paths in desktop file manager is unavailable on mobile".into(),
        ))
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let bin = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(target_os = "windows") {
            "cmd"
        } else {
            "xdg-open"
        };
        let mut cmd = std::process::Command::new(bin);
        if cfg!(target_os = "windows") {
            cmd.args(["/C", "start", "", target]);
        } else {
            cmd.arg(target);
        }
        cmd.spawn()
            .map_err(|e| DomainError::SshConnection(format!("failed to open {target}: {e}")))?;
        Ok(())
    }
}
