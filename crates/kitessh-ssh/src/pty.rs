use crate::session::ManagedSession;
use kitessh_domain::DomainError;
use russh::ChannelMsg;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{RwLock, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Default PTY output coalescing limits (ADR-0004): flush every 4ms or 32 KiB.
pub const DEFAULT_COALESCE_WINDOW: Duration = Duration::from_millis(4);
pub const DEFAULT_COALESCE_MAX_BYTES: usize = 32 * 1024;

/// Non-blocking sink hook invoked with raw PTY output chunks for audit recording.
pub trait AuditFrameTap: Send + Sync {
    fn on_output(&self, bytes: &[u8]);
    fn finish(&self);
}

/// Outbound events emitted by an active PTY session.
#[derive(Debug, Clone)]
pub enum PtyEvent {
    Data(Vec<u8>),
    Closed { exit_code: Option<i32> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtySessionSummary {
    pub pty_id: Uuid,
    pub host_id: Uuid,
    pub cols: u16,
    pub rows: u16,
    pub audit_session_id: Option<Uuid>,
}

/// Adaptive frame coalescer batching small PTY chunks while capping latency and IPC rate.
pub struct FrameCoalescer {
    buffer: Vec<u8>,
    max_bytes: usize,
}

impl FrameCoalescer {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            buffer: Vec::with_capacity(max_bytes.min(64 * 1024)),
            max_bytes: max_bytes.max(1024),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    /// Appends incoming bytes and returns a flushed batch immediately if `max_bytes` is reached.
    pub fn push(&mut self, chunk: &[u8]) -> Option<Vec<u8>> {
        self.buffer.extend_from_slice(chunk);
        if self.buffer.len() >= self.max_bytes {
            Some(self.flush())
        } else {
            None
        }
    }

    /// Drains any buffered bytes into an owned vector.
    pub fn flush(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buffer)
    }
}

enum PtyCommand {
    Input(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Close,
}

struct ActivePty {
    summary: PtySessionSummary,
    cmd_tx: mpsc::Sender<PtyCommand>,
    cancel: CancellationToken,
}

/// Manages open interactive PTY terminal sessions across multiplexed SSH handles.
#[derive(Default)]
pub struct PtyManager {
    sessions: RwLock<HashMap<Uuid, ActivePty>>,
}

impl PtyManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens an interactive PTY shell on `session`, returning its summary and coalesced event stream.
    pub async fn open_pty(
        &self,
        session: &Arc<ManagedSession>,
        cols: u16,
        rows: u16,
        audit_session_id: Option<Uuid>,
        audit_tap: Option<Arc<dyn AuditFrameTap>>,
    ) -> Result<(PtySessionSummary, mpsc::Receiver<PtyEvent>), DomainError> {
        let mut channel = session.open_session_channel().await?;
        channel
            .request_pty(
                true,
                "xterm-256color",
                u32::from(cols.max(20)),
                u32::from(rows.max(5)),
                0,
                0,
                &[],
            )
            .await
            .map_err(|e| DomainError::SshChannel(format!("request_pty failed: {e}")))?;

        channel
            .request_shell(true)
            .await
            .map_err(|e| DomainError::SshChannel(format!("request_shell failed: {e}")))?;

        let pty_id = Uuid::new_v4();
        let summary = PtySessionSummary {
            pty_id,
            host_id: session.host_id,
            cols,
            rows,
            audit_session_id,
        };

        let (cmd_tx, mut cmd_rx) = mpsc::channel::<PtyCommand>(256);
        let (event_tx, event_rx) = mpsc::channel::<PtyEvent>(256);
        let cancel = session.cancellation_token().child_token();
        let task_cancel = cancel.clone();

        tokio::spawn(async move {
            let mut coalescer = FrameCoalescer::new(DEFAULT_COALESCE_MAX_BYTES);
            let mut flush_timer = tokio::time::interval(DEFAULT_COALESCE_WINDOW);
            flush_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut exit_code: Option<i32> = None;

            loop {
                tokio::select! {
                    biased;
                    () = task_cancel.cancelled() => {
                        let _ = channel.close().await;
                        break;
                    }
                    maybe_cmd = cmd_rx.recv() => {
                        match maybe_cmd {
                            Some(PtyCommand::Input(bytes)) => {
                                if let Err(e) = channel.data(bytes.as_slice()).await {
                                    tracing::debug!("pty {pty_id} write error: {e}");
                                    break;
                                }
                            }
                            Some(PtyCommand::Resize { cols, rows }) => {
                                let _ = channel
                                    .window_change(u32::from(cols.max(20)), u32::from(rows.max(5)), 0, 0)
                                    .await;
                            }
                            Some(PtyCommand::Close) | None => {
                                let _ = channel.eof().await;
                                let _ = channel.close().await;
                                break;
                            }
                        }
                    }
                    maybe_msg = channel.wait() => {
                        match maybe_msg {
                            Some(ChannelMsg::Data { data }) => {
                                if let Some(tap) = &audit_tap {
                                    tap.on_output(&data);
                                }
                                if let Some(batch) = coalescer.push(&data)
                                    && event_tx.send(PtyEvent::Data(batch)).await.is_err()
                                {
                                    break;
                                }
                            }
                            Some(ChannelMsg::ExtendedData { data, .. }) => {
                                if let Some(tap) = &audit_tap {
                                    tap.on_output(&data);
                                }
                                if let Some(batch) = coalescer.push(&data)
                                    && event_tx.send(PtyEvent::Data(batch)).await.is_err()
                                {
                                    break;
                                }
                            }
                            Some(ChannelMsg::ExitStatus { exit_status }) => {
                                exit_code = Some(exit_status as i32);
                            }
                            Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                                break;
                            }
                            _ => {}
                        }
                    }
                    _ = flush_timer.tick(), if !coalescer.is_empty() => {
                        let batch = coalescer.flush();
                        if event_tx.send(PtyEvent::Data(batch)).await.is_err() {
                            break;
                        }
                    }
                }
            }

            if !coalescer.is_empty() {
                let _ = event_tx.send(PtyEvent::Data(coalescer.flush())).await;
            }
            if let Some(tap) = &audit_tap {
                tap.finish();
            }
            let _ = event_tx.send(PtyEvent::Closed { exit_code }).await;
        });

        {
            let mut guard = self.sessions.write().await;
            guard.insert(
                pty_id,
                ActivePty {
                    summary: summary.clone(),
                    cmd_tx,
                    cancel,
                },
            );
        }

        Ok((summary, event_rx))
    }

    pub async fn write_input(&self, pty_id: Uuid, data: Vec<u8>) -> Result<(), DomainError> {
        let tx = {
            let guard = self.sessions.read().await;
            guard
                .get(&pty_id)
                .map(|p| p.cmd_tx.clone())
                .ok_or_else(|| DomainError::NotFound(format!("pty session {pty_id}")))?
        };
        tx.send(PtyCommand::Input(data))
            .await
            .map_err(|_| DomainError::SshChannel(format!("pty session {pty_id} closed")))
    }

    pub async fn resize(&self, pty_id: Uuid, cols: u16, rows: u16) -> Result<(), DomainError> {
        let tx = {
            let guard = self.sessions.read().await;
            guard
                .get(&pty_id)
                .map(|p| p.cmd_tx.clone())
                .ok_or_else(|| DomainError::NotFound(format!("pty session {pty_id}")))?
        };
        tx.send(PtyCommand::Resize { cols, rows })
            .await
            .map_err(|_| DomainError::SshChannel(format!("pty session {pty_id} closed")))
    }

    pub async fn close_pty(&self, pty_id: Uuid) {
        let removed = {
            let mut guard = self.sessions.write().await;
            guard.remove(&pty_id)
        };
        if let Some(active) = removed {
            let _ = active.cmd_tx.send(PtyCommand::Close).await;
            active.cancel.cancel();
        }
    }

    pub async fn list_ptys(&self) -> Vec<PtySessionSummary> {
        let guard = self.sessions.read().await;
        guard.values().map(|p| p.summary.clone()).collect()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn coalescer_batches_small_writes_and_flushes_at_threshold() {
        let mut c = FrameCoalescer::new(4096);
        assert!(c.push(b"hello ").is_none());
        assert!(c.push(b"world").is_none());
        assert_eq!(c.len(), 11);

        let flushed = c.flush();
        assert_eq!(flushed, b"hello world");
        assert!(c.is_empty());

        let big = vec![b'x'; 5000];
        let immediate = c.push(&big).expect("must flush once >= max_bytes");
        assert_eq!(immediate.len(), 5000);
        assert!(c.is_empty());
    }
}
