use kitessh_domain::DomainError;
use rusqlite::Connection;
use std::path::Path;

const SCHEMA_V1: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA synchronous = NORMAL;

CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS vault_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    salt BLOB NOT NULL,
    wrapped_dek BLOB NOT NULL,
    mem_cost_kib INTEGER NOT NULL,
    time_cost INTEGER NOT NULL,
    parallelism INTEGER NOT NULL,
    keychain_enabled INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS hosts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    group_name TEXT NOT NULL,
    tags_json TEXT NOT NULL,
    hostname TEXT NOT NULL,
    port INTEGER NOT NULL,
    username TEXT NOT NULL,
    auth_kind TEXT NOT NULL,
    jump_host_id TEXT REFERENCES hosts(id) ON DELETE SET NULL,
    record_audit INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS credentials (
    host_id TEXT PRIMARY KEY REFERENCES hosts(id) ON DELETE CASCADE,
    password_ct BLOB,
    private_key_ct BLOB,
    passphrase_ct BLOB,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS known_hosts (
    host TEXT NOT NULL,
    port INTEGER NOT NULL,
    key_type TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    first_seen_at TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    PRIMARY KEY (host, port, key_type)
);

CREATE TABLE IF NOT EXISTS tunnels (
    id TEXT PRIMARY KEY,
    host_id TEXT NOT NULL REFERENCES hosts(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    local_addr TEXT NOT NULL,
    local_port INTEGER NOT NULL,
    remote_host TEXT NOT NULL,
    remote_port INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_sessions (
    id TEXT PRIMARY KEY,
    host_id TEXT NOT NULL,
    host_name TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    file_path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    duration_secs REAL NOT NULL DEFAULT 0.0
);

CREATE INDEX IF NOT EXISTS idx_hosts_group ON hosts(group_name, name);
CREATE INDEX IF NOT EXISTS idx_audit_started ON audit_sessions(started_at DESC);
"#;

const SCHEMA_V2: &str = r#"
CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
"#;

pub fn open_file(path: &Path) -> Result<Connection, DomainError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| DomainError::Storage(format!("failed to create db directory: {e}")))?;
        restrict_to_owner(parent, true);
    }
    let conn = Connection::open(path)
        .map_err(|e| DomainError::Storage(format!("failed to open sqlite db: {e}")))?;
    apply_migrations(&conn)?;
    restrict_to_owner(path, false);
    Ok(conn)
}

/// Best-effort owner-only permissions (`0700` dirs / `0600` files) on Unix so other local
/// accounts cannot read the vault database or terminal recordings. No-op on Windows, where
/// per-user profile directories already carry user-scoped ACLs.
pub fn restrict_to_owner(path: &Path, is_dir: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if is_dir { 0o700 } else { 0o600 };
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, is_dir);
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn open_file_restricts_vault_permissions_to_owner_only() {
        let tmp = tempfile::tempdir().expect("tmp");
        let nested = tmp.path().join("private-vault");
        let db_file = nested.join("vault.db");
        let _conn = open_file(&db_file).expect("open vault file");

        let dir_mode = std::fs::metadata(&nested)
            .expect("dir meta")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = std::fs::metadata(&db_file)
            .expect("file meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }
}

pub fn open_in_memory() -> Result<Connection, DomainError> {
    let conn = Connection::open_in_memory()
        .map_err(|e| DomainError::Storage(format!("failed to open in-memory sqlite: {e}")))?;
    apply_migrations(&conn)?;
    Ok(conn)
}

fn apply_migrations(conn: &Connection) -> Result<(), DomainError> {
    conn.execute_batch(SCHEMA_V1)
        .map_err(|e| DomainError::Storage(format!("failed to apply schema v1: {e}")))?;
    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (1, datetime('now'))",
        [],
    )
    .map_err(|e| DomainError::Storage(format!("failed to record migration v1: {e}")))?;

    conn.execute_batch(SCHEMA_V2)
        .map_err(|e| DomainError::Storage(format!("failed to apply schema v2: {e}")))?;
    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (2, datetime('now'))",
        [],
    )
    .map_err(|e| DomainError::Storage(format!("failed to record migration v2: {e}")))?;

    // Migration v3: multi-protocol host support (ssh, sftp, vnc, rdp, telnet, local)
    let has_v3: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version = 3",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if has_v3 == 0 {
        let _ = conn.execute(
            "ALTER TABLE hosts ADD COLUMN protocol TEXT NOT NULL DEFAULT 'ssh'",
            [],
        );
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (3, datetime('now'))",
            [],
        )
        .map_err(|e| DomainError::Storage(format!("failed to record migration v3: {e}")))?;
    }
    Ok(())
}
