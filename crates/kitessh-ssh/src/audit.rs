use crate::pty::AuditFrameTap;
use chrono::Utc;
use kitessh_domain::{AuditSessionMeta, CastEvent, CastHeader, DomainError};
use kitessh_vault::VaultService;
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
use tokio::sync::mpsc;
use uuid::Uuid;

const AUDIT_QUEUE_CAPACITY: usize = 256;

enum RecorderMsg {
    Frame { elapsed_secs: f64, data: Vec<u8> },
    Finish,
}

/// Non-blocking asciinema v2 (`.cast`) audit recorder attached to a PTY output stream.
pub struct CastRecorder {
    pub session_id: Uuid,
    pub file_path: PathBuf,
    started_instant: Instant,
    tx: mpsc::Sender<RecorderMsg>,
    dropped_frames: Arc<AtomicU64>,
}

impl CastRecorder {
    /// Starts a new `.cast` recording, writes the v2 header, and inserts an active index row in SQLite.
    pub fn start(
        audit_dir: &Path,
        vault: Arc<VaultService>,
        host_id: Uuid,
        host_name: String,
        width: u16,
        height: u16,
    ) -> Result<Arc<Self>, DomainError> {
        std::fs::create_dir_all(audit_dir)
            .map_err(|e| DomainError::Audit(format!("failed to create audit dir: {e}")))?;
        kitessh_vault::db::restrict_to_owner(audit_dir, true);

        let session_id = Uuid::new_v4();
        let file_path = audit_dir.join(format!("{session_id}.cast"));
        let started_at = Utc::now();

        let header = CastHeader {
            version: 2,
            width,
            height,
            timestamp: started_at.timestamp(),
            title: Some(host_name.clone()),
        };
        let header_line = serde_json::to_string(&header)
            .map_err(|e| DomainError::Audit(format!("serialize cast header failed: {e}")))?;

        let mut file = std::fs::File::create(&file_path)
            .map_err(|e| DomainError::Audit(format!("create cast file failed: {e}")))?;
        kitessh_vault::db::restrict_to_owner(&file_path, false);
        writeln!(file, "{header_line}")
            .map_err(|e| DomainError::Audit(format!("write cast header failed: {e}")))?;
        file.flush()
            .map_err(|e| DomainError::Audit(format!("flush cast header failed: {e}")))?;

        let meta = AuditSessionMeta {
            id: session_id,
            host_id,
            host_name,
            started_at,
            ended_at: None,
            width,
            height,
            file_path: file_path.display().to_string(),
            size_bytes: (header_line.len() + 1) as u64,
            duration_secs: 0.0,
        };
        vault.insert_audit_session(&meta)?;

        let (tx, mut rx) = mpsc::channel::<RecorderMsg>(AUDIT_QUEUE_CAPACITY);
        let writer_path = file_path.clone();
        let started_instant = Instant::now();

        // Dedicated background writer task isolates slow disk I/O from live terminal responsiveness.
        tokio::spawn(async move {
            let mut buffered = std::io::BufWriter::new(file);
            let mut last_elapsed = 0.0_f64;

            while let Some(msg) = rx.recv().await {
                match msg {
                    RecorderMsg::Frame { elapsed_secs, data } => {
                        last_elapsed = elapsed_secs;
                        if let Ok(line) = encode_cast_event_line(elapsed_secs, "o", &data) {
                            let _ = writeln!(buffered, "{line}");
                        }
                    }
                    RecorderMsg::Finish => break,
                }
            }

            let _ = buffered.flush();
            drop(buffered);

            let size_bytes = std::fs::metadata(&writer_path)
                .map(|m| m.len())
                .unwrap_or(0);
            let duration_secs = last_elapsed.max(started_instant.elapsed().as_secs_f64());
            let _ = vault.finish_audit_session(session_id, Utc::now(), size_bytes, duration_secs);
        });

        Ok(Arc::new(Self {
            session_id,
            file_path,
            started_instant,
            tx,
            dropped_frames: Arc::new(AtomicU64::new(0)),
        }))
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }
}

impl AuditFrameTap for CastRecorder {
    fn on_output(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let elapsed_secs = self.started_instant.elapsed().as_secs_f64();
        if self
            .tx
            .try_send(RecorderMsg::Frame {
                elapsed_secs,
                data: bytes.to_vec(),
            })
            .is_err()
        {
            self.dropped_frames.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn finish(&self) {
        let _ = self.tx.try_send(RecorderMsg::Finish);
    }
}

/// Encodes a single asciinema v2 event line: `[elapsed_secs, "o", "<escaped-utf8>"]`.
pub fn encode_cast_event_line(
    elapsed_secs: f64,
    event_type: &str,
    data: &[u8],
) -> Result<String, DomainError> {
    let rounded = (elapsed_secs * 1_000_000.0).round() / 1_000_000.0;
    let text = String::from_utf8_lossy(data);
    serde_json::to_string(&(rounded, event_type, text.as_ref()))
        .map_err(|e| DomainError::Audit(format!("encode cast frame failed: {e}")))
}

/// Parses a standard asciinema v2 `.cast` file into its header and ordered event frames.
pub fn read_cast_file(path: &Path) -> Result<(CastHeader, Vec<CastEvent>), DomainError> {
    let file = std::fs::File::open(path).map_err(|e| {
        DomainError::Audit(format!("open cast file '{}' failed: {e}", path.display()))
    })?;
    let reader = BufReader::new(file);
    let mut lines = reader.lines();

    let first_line = lines
        .next()
        .ok_or_else(|| DomainError::Audit("cast file is empty".into()))?
        .map_err(|e| DomainError::Audit(format!("read cast header line failed: {e}")))?;
    let header: CastHeader = serde_json::from_str(&first_line)
        .map_err(|e| DomainError::Audit(format!("invalid cast header JSON: {e}")))?;
    if header.version != 2 {
        return Err(DomainError::Audit(format!(
            "unsupported asciinema cast version {} (expected 2)",
            header.version
        )));
    }

    let mut events = Vec::new();
    for line_res in lines {
        let line = line_res
            .map_err(|e| DomainError::Audit(format!("read cast event line failed: {e}")))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (time, event_type, data): (f64, String, String) = serde_json::from_str(trimmed)
            .map_err(|e| DomainError::Audit(format!("invalid cast event line: {e}")))?;
        events.push(CastEvent {
            time,
            event_type,
            data,
        });
    }

    Ok((header, events))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use kitessh_vault::{KdfParams, MemoryKeychainStore};

    #[tokio::test]
    async fn cast_v2_roundtrip_records_and_parses_ansi_output() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(
            VaultService::open_in_memory(
                Arc::new(MemoryKeychainStore::available()),
                KdfParams::fast_for_tests(),
            )
            .expect("vault"),
        );

        let host_id = Uuid::new_v4();
        let recorder = CastRecorder::start(
            tmp.path(),
            Arc::clone(&vault),
            host_id,
            "prod-api-01".into(),
            120,
            32,
        )
        .expect("start recorder");

        recorder.on_output(b"\x1b[32mhello\x1b[0m\r\n");
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        recorder.on_output(b"world\r\n");
        recorder.finish();

        // Give writer task a moment to flush and update SQLite
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;

        let (header, events) = read_cast_file(&recorder.file_path).expect("parse cast");
        assert_eq!(header.version, 2);
        assert_eq!(header.width, 120);
        assert_eq!(header.height, 32);
        assert_eq!(header.title.as_deref(), Some("prod-api-01"));
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event_type, "o");
        assert!(events[0].data.contains("\x1b[32mhello"));
        assert!(events[1].time >= events[0].time);

        let sessions = vault.list_audit_sessions().expect("list audit");
        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].ended_at.is_some());
        assert!(sessions[0].size_bytes > 50);
    }
}
