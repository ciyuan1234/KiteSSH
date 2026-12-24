use crate::session::ManagedSession;
use kitessh_domain::{DomainError, SftpEntry, TransferDirection, TransferProgress, TransferState};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, OpenFlags},
};
use std::{
    collections::HashMap,
    io::SeekFrom,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::RwLock,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const DEFAULT_CHUNK_KIB: usize = 128; // 128 KiB streaming chunk (constant memory)
const MAX_INLINE_TEXT_BYTES: usize = 2 * 1024 * 1024; // 2 MiB limit for inline text editor
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Opens an SFTP subsystem session multiplexed over an existing SSH connection.
pub async fn open_sftp_session(session: &ManagedSession) -> Result<SftpSession, DomainError> {
    let channel = session.open_session_channel().await?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| DomainError::Sftp(format!("failed to request sftp subsystem: {e}")))?;
    SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| DomainError::Sftp(format!("failed to initialize sftp session: {e}")))
}

/// Lists directory contents at `path`, returning `(canonical_path, sorted_entries)`.
pub async fn list_dir(
    session: &ManagedSession,
    path: &str,
) -> Result<(String, Vec<SftpEntry>), DomainError> {
    let sftp = open_sftp_session(session).await?;
    let target = if path.trim().is_empty() { "." } else { path };
    let canonical = sftp
        .canonicalize(target)
        .await
        .map_err(|e| DomainError::Sftp(format!("canonicalize '{target}' failed: {e}")))?;

    let read_dir = sftp
        .read_dir(canonical.as_str())
        .await
        .map_err(|e| DomainError::Sftp(format!("read_dir '{canonical}' failed: {e}")))?;

    let mut entries = Vec::new();
    for entry in read_dir {
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let meta = entry.metadata();
        let is_dir = meta.is_dir();
        let is_symlink = meta.is_symlink();
        let permissions = meta.permissions.unwrap_or(0);
        let full_path = if canonical == "/" {
            format!("/{name}")
        } else {
            format!("{}/{name}", canonical.trim_end_matches('/'))
        };
        entries.push(SftpEntry {
            name,
            path: full_path,
            is_dir,
            is_symlink,
            size: meta.size.unwrap_or(0),
            permissions,
            mode_display: format_unix_mode(permissions, is_dir, is_symlink),
            modified_at: meta.mtime.map(i64::from),
        });
    }

    let _ = sftp.close().await;

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok((canonical, entries))
}

pub async fn create_dir(session: &ManagedSession, path: &str) -> Result<(), DomainError> {
    let sftp = open_sftp_session(session).await?;
    sftp.create_dir(path)
        .await
        .map_err(|e| DomainError::Sftp(format!("mkdir '{path}' failed: {e}")))?;
    let _ = sftp.close().await;
    Ok(())
}

pub async fn rename_entry(
    session: &ManagedSession,
    old_path: &str,
    new_path: &str,
) -> Result<(), DomainError> {
    let sftp = open_sftp_session(session).await?;
    sftp.rename(old_path, new_path).await.map_err(|e| {
        DomainError::Sftp(format!("rename '{old_path}' -> '{new_path}' failed: {e}"))
    })?;
    let _ = sftp.close().await;
    Ok(())
}

pub async fn remove_file(session: &ManagedSession, path: &str) -> Result<(), DomainError> {
    let sftp = open_sftp_session(session).await?;
    sftp.remove_file(path)
        .await
        .map_err(|e| DomainError::Sftp(format!("remove_file '{path}' failed: {e}")))?;
    let _ = sftp.close().await;
    Ok(())
}

pub async fn remove_dir(session: &ManagedSession, path: &str) -> Result<(), DomainError> {
    let sftp = open_sftp_session(session).await?;
    sftp.remove_dir(path)
        .await
        .map_err(|e| DomainError::Sftp(format!("remove_dir '{path}' failed: {e}")))?;
    let _ = sftp.close().await;
    Ok(())
}

pub async fn chmod_entry(
    session: &ManagedSession,
    path: &str,
    permissions: u32,
) -> Result<(), DomainError> {
    let sftp = open_sftp_session(session).await?;
    let mut attrs = FileAttributes::empty();
    attrs.permissions = Some(permissions);
    sftp.set_metadata(path, attrs)
        .await
        .map_err(|e| DomainError::Sftp(format!("chmod '{path}' failed: {e}")))?;
    let _ = sftp.close().await;
    Ok(())
}

/// Reads a small UTF-8 text file over SFTP for inline viewing/editing (capped at 2 MiB).
pub async fn read_text_file(session: &ManagedSession, path: &str) -> Result<String, DomainError> {
    let sftp = open_sftp_session(session).await?;
    let meta = sftp
        .metadata(path)
        .await
        .map_err(|e| DomainError::Sftp(format!("stat '{path}' failed: {e}")))?;
    let size = meta.size.unwrap_or(0) as usize;
    if size > MAX_INLINE_TEXT_BYTES {
        let _ = sftp.close().await;
        return Err(DomainError::Validation(format!(
            "file is too large for inline editor ({} KiB > 2048 KiB); download instead",
            size / 1024
        )));
    }

    let mut file = sftp
        .open(path)
        .await
        .map_err(|e| DomainError::Sftp(format!("open '{path}' failed: {e}")))?;
    let mut bytes = Vec::with_capacity(size.min(65536));
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let n = file
            .read(&mut chunk)
            .await
            .map_err(|e| DomainError::Sftp(format!("read '{path}' failed: {e}")))?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > MAX_INLINE_TEXT_BYTES {
            let _ = file.close().await;
            let _ = sftp.close().await;
            return Err(DomainError::Validation(
                "file exceeds 2 MiB inline editor limit".into(),
            ));
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    let _ = file.close().await;
    let _ = sftp.close().await;

    if bytes.contains(&0u8) {
        return Err(DomainError::Validation(
            "binary file detected (contains NUL bytes); cannot open in text editor".into(),
        ));
    }

    String::from_utf8(bytes).map_err(|_| {
        DomainError::Validation("file is not valid UTF-8 text; download to inspect locally".into())
    })
}

/// Saves UTF-8 text content back to a remote file over SFTP.
pub async fn write_text_file(
    session: &ManagedSession,
    path: &str,
    content: &str,
) -> Result<(), DomainError> {
    if content.len() > MAX_INLINE_TEXT_BYTES {
        return Err(DomainError::Validation(
            "content exceeds 2 MiB inline editor limit".into(),
        ));
    }
    let sftp = open_sftp_session(session).await?;
    let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE;
    let mut file = sftp
        .open_with_flags(path, flags)
        .await
        .map_err(|e| DomainError::Sftp(format!("open '{path}' for write failed: {e}")))?;
    file.write_all(content.as_bytes())
        .await
        .map_err(|e| DomainError::Sftp(format!("write '{path}' failed: {e}")))?;
    file.flush()
        .await
        .map_err(|e| DomainError::Sftp(format!("flush '{path}' failed: {e}")))?;
    let _ = file.close().await;
    let _ = sftp.close().await;
    Ok(())
}

/// Manages active and completed SFTP transfers with streaming chunk I/O, cancellation, and resume.
#[derive(Default)]
pub struct TransferManager {
    cancels: RwLock<HashMap<Uuid, CancellationToken>>,
    records: RwLock<HashMap<Uuid, TransferProgress>>,
}

impl TransferManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn cancel(&self, transfer_id: Uuid) -> bool {
        let guard = self.cancels.read().await;
        if let Some(tok) = guard.get(&transfer_id) {
            tok.cancel();
            true
        } else {
            false
        }
    }

    pub async fn list_transfers(&self) -> Vec<TransferProgress> {
        let guard = self.records.read().await;
        guard.values().cloned().collect()
    }

    /// Streams a remote file to `local_path` via `<local_path>.kitessh.part` with atomic rename and resume.
    pub async fn download_file<F>(
        &self,
        session: &ManagedSession,
        remote_path: &str,
        local_path: &Path,
        resume: bool,
        transfer_id: Option<Uuid>,
        on_progress: F,
    ) -> Result<TransferProgress, DomainError>
    where
        F: Fn(TransferProgress) + Send + Sync,
    {
        self.download_file_with_chunk(
            session,
            remote_path,
            local_path,
            resume,
            transfer_id,
            DEFAULT_CHUNK_KIB,
            on_progress,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn download_file_with_chunk<F>(
        &self,
        session: &ManagedSession,
        remote_path: &str,
        local_path: &Path,
        resume: bool,
        transfer_id: Option<Uuid>,
        chunk_size_kib: usize,
        on_progress: F,
    ) -> Result<TransferProgress, DomainError>
    where
        F: Fn(TransferProgress) + Send + Sync,
    {
        let id = transfer_id.unwrap_or_else(Uuid::new_v4);
        let cancel = session.cancellation_token().child_token();
        self.register_cancel(id, cancel.clone()).await;

        let sftp = open_sftp_session(session).await?;
        let remote_meta = sftp
            .metadata(remote_path)
            .await
            .map_err(|e| DomainError::Sftp(format!("stat '{remote_path}' failed: {e}")))?;
        let total_bytes = remote_meta.size.unwrap_or(0);

        if let Some(parent) = local_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| DomainError::Sftp(format!("create local parent dir failed: {e}")))?;
        }

        let part_path = part_file_path(local_path);
        let resumed_from = if resume && part_path.exists() {
            let existing_len = tokio::fs::metadata(&part_path)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            if existing_len < total_bytes {
                existing_len
            } else {
                0
            }
        } else {
            0
        };

        let mut remote_file = sftp
            .open(remote_path)
            .await
            .map_err(|e| DomainError::Sftp(format!("open remote '{remote_path}' failed: {e}")))?;
        if resumed_from > 0 {
            remote_file
                .seek(SeekFrom::Start(resumed_from))
                .await
                .map_err(|e| DomainError::Sftp(format!("seek remote failed: {e}")))?;
        }

        let mut local_opts = tokio::fs::OpenOptions::new();
        local_opts.create(true).write(true);
        if resumed_from == 0 {
            local_opts.truncate(true);
        }
        let mut local_file = local_opts
            .open(&part_path)
            .await
            .map_err(|e| DomainError::Sftp(format!("open part file failed: {e}")))?;
        if resumed_from > 0 {
            local_file
                .seek(SeekFrom::Start(resumed_from))
                .await
                .map_err(|e| DomainError::Sftp(format!("seek local part failed: {e}")))?;
        }

        let started = Instant::now();
        let mut last_emit = Instant::now();
        let mut bytes_done = resumed_from;
        let chunk_bytes = chunk_size_kib.clamp(32, 1024) * 1024;
        let mut buf = vec![0u8; chunk_bytes];

        let mut progress = TransferProgress {
            transfer_id: id,
            host_id: session.host_id,
            direction: TransferDirection::Download,
            local_path: local_path.display().to_string(),
            remote_path: remote_path.to_string(),
            bytes_done,
            total_bytes,
            speed_bps: 0.0,
            eta_secs: None,
            resumed_from,
            state: TransferState::Running,
        };
        self.save_record(&progress).await;
        on_progress(progress.clone());

        let result: Result<(), DomainError> = loop {
            if cancel.is_cancelled() {
                break Err(DomainError::TransferCancelled(id));
            }
            let n = match remote_file.read(&mut buf).await {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) => break Err(DomainError::Sftp(format!("sftp read error: {e}"))),
            };
            if let Err(e) = local_file.write_all(&buf[..n]).await {
                break Err(DomainError::Sftp(format!("local write error: {e}")));
            }
            bytes_done += n as u64;

            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                update_speed_eta(&mut progress, bytes_done, started);
                self.save_record(&progress).await;
                on_progress(progress.clone());
                last_emit = Instant::now();
            }
        };

        let _ = local_file.flush().await;
        drop(local_file);
        let _ = remote_file.close().await;
        let _ = sftp.close().await;
        self.unregister_cancel(id).await;

        update_speed_eta(&mut progress, bytes_done, started);
        match result {
            Ok(()) => {
                tokio::fs::rename(&part_path, local_path)
                    .await
                    .map_err(|e| DomainError::Sftp(format!("atomic rename failed: {e}")))?;
                progress.state = TransferState::Completed;
                progress.eta_secs = Some(0.0);
                self.save_record(&progress).await;
                on_progress(progress.clone());
                Ok(progress)
            }
            Err(DomainError::TransferCancelled(_)) => {
                // Intentionally retain `.kitessh.part` so the caller can resume later.
                progress.state = TransferState::Cancelled;
                self.save_record(&progress).await;
                on_progress(progress.clone());
                Err(DomainError::TransferCancelled(id))
            }
            Err(e) => {
                progress.state = TransferState::Failed(e.to_string());
                self.save_record(&progress).await;
                on_progress(progress);
                Err(e)
            }
        }
    }

    /// Streams a local file to `remote_path` in configurable KiB chunks with cancellation and resume support.
    pub async fn upload_file<F>(
        &self,
        session: &ManagedSession,
        local_path: &Path,
        remote_path: &str,
        resume: bool,
        transfer_id: Option<Uuid>,
        on_progress: F,
    ) -> Result<TransferProgress, DomainError>
    where
        F: Fn(TransferProgress) + Send + Sync,
    {
        self.upload_file_with_chunk(
            session,
            local_path,
            remote_path,
            resume,
            transfer_id,
            DEFAULT_CHUNK_KIB,
            on_progress,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upload_file_with_chunk<F>(
        &self,
        session: &ManagedSession,
        local_path: &Path,
        remote_path: &str,
        resume: bool,
        transfer_id: Option<Uuid>,
        chunk_size_kib: usize,
        on_progress: F,
    ) -> Result<TransferProgress, DomainError>
    where
        F: Fn(TransferProgress) + Send + Sync,
    {
        let id = transfer_id.unwrap_or_else(Uuid::new_v4);
        let cancel = session.cancellation_token().child_token();
        self.register_cancel(id, cancel.clone()).await;

        let local_meta = tokio::fs::metadata(local_path)
            .await
            .map_err(|e| DomainError::Sftp(format!("stat local file failed: {e}")))?;
        let total_bytes = local_meta.len();

        let sftp = open_sftp_session(session).await?;
        let resumed_from = if resume {
            match sftp.metadata(remote_path).await {
                Ok(meta) => {
                    let remote_len = meta.size.unwrap_or(0);
                    if remote_len < total_bytes {
                        remote_len
                    } else {
                        0
                    }
                }
                Err(_) => 0,
            }
        } else {
            0
        };

        let mut local_file = tokio::fs::File::open(local_path)
            .await
            .map_err(|e| DomainError::Sftp(format!("open local file failed: {e}")))?;
        if resumed_from > 0 {
            local_file
                .seek(SeekFrom::Start(resumed_from))
                .await
                .map_err(|e| DomainError::Sftp(format!("seek local file failed: {e}")))?;
        }

        let flags = if resumed_from > 0 {
            OpenFlags::WRITE | OpenFlags::CREATE
        } else {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE
        };
        let mut remote_file = sftp
            .open_with_flags(remote_path, flags)
            .await
            .map_err(|e| DomainError::Sftp(format!("open remote '{remote_path}' failed: {e}")))?;
        if resumed_from > 0 {
            remote_file
                .seek(SeekFrom::Start(resumed_from))
                .await
                .map_err(|e| DomainError::Sftp(format!("seek remote file failed: {e}")))?;
        }

        let started = Instant::now();
        let mut last_emit = Instant::now();
        let mut bytes_done = resumed_from;
        let chunk_bytes = chunk_size_kib.clamp(32, 1024) * 1024;
        let mut buf = vec![0u8; chunk_bytes];

        let mut progress = TransferProgress {
            transfer_id: id,
            host_id: session.host_id,
            direction: TransferDirection::Upload,
            local_path: local_path.display().to_string(),
            remote_path: remote_path.to_string(),
            bytes_done,
            total_bytes,
            speed_bps: 0.0,
            eta_secs: None,
            resumed_from,
            state: TransferState::Running,
        };
        self.save_record(&progress).await;
        on_progress(progress.clone());

        let result: Result<(), DomainError> = loop {
            if cancel.is_cancelled() {
                break Err(DomainError::TransferCancelled(id));
            }
            let n = match local_file.read(&mut buf).await {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) => break Err(DomainError::Sftp(format!("local read error: {e}"))),
            };
            if let Err(e) = remote_file.write_all(&buf[..n]).await {
                break Err(DomainError::Sftp(format!("sftp write error: {e}")));
            }
            bytes_done += n as u64;

            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                update_speed_eta(&mut progress, bytes_done, started);
                self.save_record(&progress).await;
                on_progress(progress.clone());
                last_emit = Instant::now();
            }
        };

        let _ = remote_file.flush().await;
        let _ = remote_file.close().await;
        let _ = sftp.close().await;
        self.unregister_cancel(id).await;

        update_speed_eta(&mut progress, bytes_done, started);
        match result {
            Ok(()) => {
                progress.state = TransferState::Completed;
                progress.eta_secs = Some(0.0);
                self.save_record(&progress).await;
                on_progress(progress.clone());
                Ok(progress)
            }
            Err(DomainError::TransferCancelled(_)) => {
                progress.state = TransferState::Cancelled;
                self.save_record(&progress).await;
                on_progress(progress.clone());
                Err(DomainError::TransferCancelled(id))
            }
            Err(e) => {
                progress.state = TransferState::Failed(e.to_string());
                self.save_record(&progress).await;
                on_progress(progress);
                Err(e)
            }
        }
    }

    async fn register_cancel(&self, id: Uuid, tok: CancellationToken) {
        let mut guard = self.cancels.write().await;
        guard.insert(id, tok);
    }

    async fn unregister_cancel(&self, id: Uuid) {
        let mut guard = self.cancels.write().await;
        guard.remove(&id);
    }

    async fn save_record(&self, progress: &TransferProgress) {
        let mut guard = self.records.write().await;
        guard.insert(progress.transfer_id, progress.clone());
    }
}

pub fn part_file_path(local_path: &Path) -> PathBuf {
    let mut os = local_path.as_os_str().to_os_string();
    os.push(".kitessh.part");
    PathBuf::from(os)
}

fn update_speed_eta(progress: &mut TransferProgress, bytes_done: u64, started: Instant) {
    progress.bytes_done = bytes_done;
    let delta_bytes = bytes_done.saturating_sub(progress.resumed_from) as f64;
    let elapsed = started.elapsed().as_secs_f64().max(0.001);
    let speed = delta_bytes / elapsed;
    progress.speed_bps = speed;
    if speed > 1.0 && progress.total_bytes >= bytes_done {
        progress.eta_secs = Some((progress.total_bytes - bytes_done) as f64 / speed);
    } else {
        progress.eta_secs = None;
    }
}

pub fn format_unix_mode(mode: u32, is_dir: bool, is_symlink: bool) -> String {
    let kind = if is_symlink {
        'l'
    } else if is_dir {
        'd'
    } else {
        '-'
    };
    let flags = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    let mut s = String::with_capacity(10);
    s.push(kind);
    for (bit, ch) in flags {
        s.push(if mode & bit != 0 { ch } else { '-' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_unix_permission_bits() {
        assert_eq!(format_unix_mode(0o755, true, false), "drwxr-xr-x");
        assert_eq!(format_unix_mode(0o600, false, false), "-rw-------");
        assert_eq!(format_unix_mode(0o777, false, true), "lrwxrwxrwx");
    }
}
