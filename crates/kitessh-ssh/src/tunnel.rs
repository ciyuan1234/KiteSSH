use crate::session::ManagedSession;
use kitessh_domain::{DomainError, TunnelSpec, TunnelStatus};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::{net::TcpListener, sync::RwLock};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct TunnelMetrics {
    active_connections: AtomicU64,
    bytes_up: AtomicU64,
    bytes_down: AtomicU64,
}

impl Default for TunnelMetrics {
    fn default() -> Self {
        Self {
            active_connections: AtomicU64::new(0),
            bytes_up: AtomicU64::new(0),
            bytes_down: AtomicU64::new(0),
        }
    }
}

struct ActiveConnGuard(Arc<TunnelMetrics>);

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.0.active_connections.fetch_sub(1, Ordering::Relaxed);
    }
}

struct ActiveTunnel {
    spec: TunnelSpec,
    bound_port: u16,
    metrics: Arc<TunnelMetrics>,
    cancel: CancellationToken,
}

/// Manages local port forwarding (`-L`) listeners multiplexed over live SSH sessions.
#[derive(Default)]
pub struct TunnelManager {
    active: RwLock<HashMap<Uuid, ActiveTunnel>>,
}

impl TunnelManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a local TCP listener forwarding connections through `session` to `spec.remote_host:spec.remote_port`.
    pub async fn start_tunnel(
        &self,
        session: Arc<ManagedSession>,
        spec: TunnelSpec,
    ) -> Result<TunnelStatus, DomainError> {
        {
            let guard = self.active.read().await;
            if let Some(existing) = guard.get(&spec.id) {
                return Ok(status_from_active(existing));
            }
        }

        let bind_addr = format!("{}:{}", spec.local_addr, spec.local_port);
        let listener = TcpListener::bind(&bind_addr).await.map_err(|e| {
            DomainError::Tunnel(format!("failed to bind local address {bind_addr}: {e}"))
        })?;
        let bound_port = listener
            .local_addr()
            .map_err(|e| DomainError::Tunnel(format!("failed to read bound port: {e}")))?
            .port();

        let metrics = Arc::new(TunnelMetrics::default());
        let cancel = session.cancellation_token().child_token();
        let task_cancel = cancel.clone();
        let task_metrics = Arc::clone(&metrics);
        let remote_host = spec.remote_host.clone();
        let remote_port = spec.remote_port;

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = task_cancel.cancelled() => break,
                    accept_res = listener.accept() => {
                        let Ok((mut local_stream, peer_addr)) = accept_res else {
                            break;
                        };
                        let sess = Arc::clone(&session);
                        let rhost = remote_host.clone();
                        let conn_metrics = Arc::clone(&task_metrics);
                        let conn_cancel = task_cancel.child_token();

                        tokio::spawn(async move {
                            conn_metrics.active_connections.fetch_add(1, Ordering::Relaxed);
                            let _guard = ActiveConnGuard(Arc::clone(&conn_metrics));

                            let channel = match sess
                                .open_direct_tcpip(
                                    &rhost,
                                    remote_port,
                                    &peer_addr.ip().to_string(),
                                    peer_addr.port(),
                                )
                                .await
                            {
                                Ok(ch) => ch,
                                Err(e) => {
                                    tracing::warn!("tunnel direct-tcpip failed: {e}");
                                    return;
                                }
                            };

                            let mut remote_stream = channel.into_stream();
                            tokio::select! {
                                () = conn_cancel.cancelled() => {}
                                res = tokio::io::copy_bidirectional(&mut local_stream, &mut remote_stream) => {
                                    if let Ok((up, down)) = res {
                                        conn_metrics.bytes_up.fetch_add(up, Ordering::Relaxed);
                                        conn_metrics.bytes_down.fetch_add(down, Ordering::Relaxed);
                                    }
                                }
                            }
                        });
                    }
                }
            }
        });

        let active_tunnel = ActiveTunnel {
            spec: spec.clone(),
            bound_port,
            metrics,
            cancel,
        };
        let status = status_from_active(&active_tunnel);
        {
            let mut guard = self.active.write().await;
            guard.insert(spec.id, active_tunnel);
        }
        Ok(status)
    }

    pub async fn stop_tunnel(&self, tunnel_id: Uuid) {
        let removed = {
            let mut guard = self.active.write().await;
            guard.remove(&tunnel_id)
        };
        if let Some(t) = removed {
            t.cancel.cancel();
        }
    }

    pub async fn stop_all(&self) {
        let all: Vec<_> = {
            let mut guard = self.active.write().await;
            guard.drain().map(|(_, t)| t).collect()
        };
        for t in all {
            t.cancel.cancel();
        }
    }

    /// Merges live runtime metrics into persisted tunnel specs.
    pub async fn list_statuses(&self, specs: Vec<TunnelSpec>) -> Vec<TunnelStatus> {
        let guard = self.active.read().await;
        specs
            .into_iter()
            .map(|spec| {
                if let Some(active) = guard.get(&spec.id) {
                    status_from_active(active)
                } else {
                    TunnelStatus {
                        spec,
                        active: false,
                        bound_port: None,
                        active_connections: 0,
                        bytes_up: 0,
                        bytes_down: 0,
                    }
                }
            })
            .collect()
    }
}

fn status_from_active(active: &ActiveTunnel) -> TunnelStatus {
    TunnelStatus {
        spec: active.spec.clone(),
        active: !active.cancel.is_cancelled(),
        bound_port: Some(active.bound_port),
        active_connections: active.metrics.active_connections.load(Ordering::Relaxed),
        bytes_up: active.metrics.bytes_up.load(Ordering::Relaxed),
        bytes_down: active.metrics.bytes_down.load(Ordering::Relaxed),
    }
}
