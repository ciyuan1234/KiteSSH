use crate::{
    crypto::{
        KdfParams, VaultCipher, derive_kek, derive_passwordless_kek, generate_salt, unwrap_dek,
        wrap_dek,
    },
    db,
    keychain::KeychainStore,
};
use chrono::{DateTime, Utc};
use kitessh_domain::{
    AppSettings, AuditSessionMeta, AuthKind, CommandSnippet, CreateHostInput, DomainError,
    HostKeyCheck, HostProfile, KnownHostRecord, ProtocolKind, ResolvedCredential, ResolvedHost,
    TunnelSpec, UpdateHostInput, VaultStatus,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex, RwLock},
};
use uuid::Uuid;
use zeroize::Zeroizing;

/// Thread-safe local vault managing encrypted credentials, host inventory, `known_hosts`, tunnels, and audit index.
pub struct VaultService {
    conn: Mutex<Connection>,
    cipher: RwLock<Option<VaultCipher>>,
    keychain: Arc<dyn KeychainStore>,
    kdf_params: KdfParams,
}

impl VaultService {
    pub fn open(db_path: &Path, keychain: Arc<dyn KeychainStore>) -> Result<Self, DomainError> {
        Self::open_with_kdf(db_path, keychain, KdfParams::default())
    }

    pub fn open_with_kdf(
        db_path: &Path,
        keychain: Arc<dyn KeychainStore>,
        kdf_params: KdfParams,
    ) -> Result<Self, DomainError> {
        let conn = db::open_file(db_path)?;
        Ok(Self {
            conn: Mutex::new(conn),
            cipher: RwLock::new(None),
            keychain,
            kdf_params,
        })
    }

    pub fn open_in_memory(
        keychain: Arc<dyn KeychainStore>,
        kdf_params: KdfParams,
    ) -> Result<Self, DomainError> {
        let conn = db::open_in_memory()?;
        Ok(Self {
            conn: Mutex::new(conn),
            cipher: RwLock::new(None),
            keychain,
            kdf_params,
        })
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, DomainError> {
        self.conn
            .lock()
            .map_err(|_| DomainError::Storage("sqlite mutex poisoned".into()))
    }

    fn with_cipher<T>(
        &self,
        f: impl FnOnce(&VaultCipher) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        let guard = self
            .cipher
            .read()
            .map_err(|_| DomainError::Crypto("vault cipher lock poisoned".into()))?;
        let cipher = guard.as_ref().ok_or(DomainError::VaultLocked)?;
        f(cipher)
    }

    pub fn status(&self) -> Result<VaultStatus, DomainError> {
        let meta = self.read_meta()?;
        let Some(meta) = meta else {
            return Ok(VaultStatus::Uninitialized);
        };
        let unlocked = self
            .cipher
            .read()
            .map_err(|_| DomainError::Crypto("vault cipher lock poisoned".into()))?
            .is_some();
        if unlocked {
            Ok(VaultStatus::Unlocked {
                keychain_enabled: meta.keychain_enabled,
            })
        } else {
            let keychain_available = meta.keychain_enabled && self.keychain.is_available();
            Ok(VaultStatus::Locked { keychain_available })
        }
    }

    /// Returns `true` if the vault is protected by an explicit Argon2id Master Password.
    pub fn has_master_password(&self) -> Result<bool, DomainError> {
        Ok(self
            .read_meta()?
            .map(|m| m.kdf_params.mem_cost_kib > 0)
            .unwrap_or(false))
    }

    /// Returns `true` when the active platform keychain backend reports available.
    pub fn keychain_available(&self) -> bool {
        self.keychain.is_available()
    }

    pub(crate) fn kdf_params(&self) -> KdfParams {
        self.kdf_params
    }

    /// Initializes a zero-friction passwordless vault (still using random DEK + AES-256-GCM + AAD),
    /// or unlocks an existing passwordless vault immediately. If the user has already configured a
    /// Master Password (`mem_cost_kib > 0`), this leaves the vault locked and returns its status.
    pub fn initialize_or_unlock_passwordless(&self) -> Result<VaultStatus, DomainError> {
        if let Some(meta) = self.read_meta()? {
            if meta.kdf_params.mem_cost_kib > 0 {
                return self.status();
            }
            let kek = derive_passwordless_kek(&meta.salt);
            let dek = unwrap_dek(&kek, &meta.wrapped_dek)?;
            let mut guard = self
                .cipher
                .write()
                .map_err(|_| DomainError::Crypto("vault cipher lock poisoned".into()))?;
            *guard = Some(VaultCipher::from_raw_dek(*dek));
            return Ok(VaultStatus::Unlocked {
                keychain_enabled: meta.keychain_enabled,
            });
        }

        let salt = generate_salt();
        let kek = derive_passwordless_kek(&salt);
        let cipher = VaultCipher::generate();
        let wrapped_dek = wrap_dek(&kek, cipher.dek_bytes())?;
        let now = Utc::now().to_rfc3339();
        {
            let conn = self.lock_conn()?;
            conn.execute(
                "INSERT INTO vault_meta (id, salt, wrapped_dek, mem_cost_kib, time_cost, parallelism, keychain_enabled, created_at, updated_at)
                 VALUES (1, ?1, ?2, 0, 0, 0, 0, ?3, ?4)",
                params![salt.as_slice(), wrapped_dek, now, now],
            )
            .map_err(|e| DomainError::Storage(format!("failed to persist passwordless meta: {e}")))?;
        }
        let mut guard = self
            .cipher
            .write()
            .map_err(|_| DomainError::Crypto("vault cipher lock poisoned".into()))?;
        *guard = Some(cipher);

        Ok(VaultStatus::Unlocked {
            keychain_enabled: false,
        })
    }

    /// Initializes a brand-new vault with Envelope Encryption (random DEK wrapped by Argon2id KEK).
    pub fn initialize(
        &self,
        master_password: &str,
        enable_keychain: bool,
    ) -> Result<VaultStatus, DomainError> {
        if master_password.len() < 8 {
            return Err(DomainError::Validation(
                "master password must be at least 8 characters".into(),
            ));
        }
        if self.read_meta()?.is_some() {
            return Err(DomainError::VaultAlreadyInitialized);
        }

        let salt = generate_salt();
        let kek = derive_kek(master_password, &salt, self.kdf_params)?;
        let cipher = VaultCipher::generate();
        let wrapped_dek = wrap_dek(&kek, cipher.dek_bytes())?;

        let mut stored_in_keychain = false;
        if enable_keychain && self.keychain.is_available() {
            self.keychain.save_dek(cipher.dek_bytes())?;
            stored_in_keychain = true;
        }

        let now = Utc::now().to_rfc3339();
        {
            let conn = self.lock_conn()?;
            conn.execute(
                "INSERT INTO vault_meta (id, salt, wrapped_dek, mem_cost_kib, time_cost, parallelism, keychain_enabled, created_at, updated_at)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    salt.as_slice(),
                    wrapped_dek,
                    self.kdf_params.mem_cost_kib,
                    self.kdf_params.time_cost,
                    self.kdf_params.parallelism,
                    i64::from(stored_in_keychain),
                    now,
                    now,
                ],
            )
            .map_err(|e| DomainError::Storage(format!("failed to persist vault_meta: {e}")))?;
        }

        let mut guard = self
            .cipher
            .write()
            .map_err(|_| DomainError::Crypto("vault cipher lock poisoned".into()))?;
        *guard = Some(cipher);

        Ok(VaultStatus::Unlocked {
            keychain_enabled: stored_in_keychain,
        })
    }

    /// Unlocks the vault using the Master Password and optionally persists the DEK in the OS keychain.
    pub fn unlock_with_password(
        &self,
        master_password: &str,
        enable_keychain: Option<bool>,
    ) -> Result<VaultStatus, DomainError> {
        let meta = self.read_meta()?.ok_or(DomainError::VaultNotInitialized)?;
        let kek = derive_kek(master_password, &meta.salt, meta.kdf_params)?;
        let dek = unwrap_dek(&kek, &meta.wrapped_dek)?;
        let cipher = VaultCipher::from_raw_dek(*dek);

        let mut keychain_enabled = meta.keychain_enabled;
        if let Some(requested) = enable_keychain {
            if requested && self.keychain.is_available() {
                self.keychain.save_dek(cipher.dek_bytes())?;
                keychain_enabled = true;
            } else if !requested {
                let _ = self.keychain.delete_dek();
                keychain_enabled = false;
            }
            let conn = self.lock_conn()?;
            conn.execute(
                "UPDATE vault_meta SET keychain_enabled = ?1, updated_at = ?2 WHERE id = 1",
                params![i64::from(keychain_enabled), Utc::now().to_rfc3339()],
            )
            .map_err(|e| DomainError::Storage(format!("failed to update keychain flag: {e}")))?;
        }

        let mut guard = self
            .cipher
            .write()
            .map_err(|_| DomainError::Crypto("vault cipher lock poisoned".into()))?;
        *guard = Some(cipher);

        Ok(VaultStatus::Unlocked { keychain_enabled })
    }

    /// Attempts automatic unlock from the OS keychain if enabled.
    pub fn try_unlock_with_keychain(&self) -> Result<bool, DomainError> {
        let Some(meta) = self.read_meta()? else {
            return Ok(false);
        };
        if !meta.keychain_enabled || !self.keychain.is_available() {
            return Ok(false);
        }
        let Some(dek) = self.keychain.load_dek()? else {
            return Ok(false);
        };

        let mut guard = self
            .cipher
            .write()
            .map_err(|_| DomainError::Crypto("vault cipher lock poisoned".into()))?;
        *guard = Some(VaultCipher::from_raw_dek(*dek));
        Ok(true)
    }

    /// Locks the vault and drops the in-memory DEK (zeroized automatically).
    pub fn lock(&self) -> Result<VaultStatus, DomainError> {
        {
            let mut guard = self
                .cipher
                .write()
                .map_err(|_| DomainError::Crypto("vault cipher lock poisoned".into()))?;
            *guard = None;
        }
        self.status()
    }

    /// O(1) Master Password setup / rotation: verifies current password (or upgrades from
    /// passwordless mode when `mem_cost_kib == 0`) and re-wraps the existing DEK with Argon2id.
    pub fn change_master_password(
        &self,
        current_password: &str,
        new_password: &str,
    ) -> Result<(), DomainError> {
        if new_password.len() < 8 {
            return Err(DomainError::Validation(
                "new master password must be at least 8 characters".into(),
            ));
        }
        let meta = self.read_meta()?.ok_or(DomainError::VaultNotInitialized)?;
        let old_kek = if meta.kdf_params.mem_cost_kib == 0 {
            derive_passwordless_kek(&meta.salt)
        } else {
            derive_kek(current_password, &meta.salt, meta.kdf_params)?
        };
        let dek = unwrap_dek(&old_kek, &meta.wrapped_dek)?;

        let new_salt = generate_salt();
        let new_kek = derive_kek(new_password, &new_salt, self.kdf_params)?;
        let new_wrapped = wrap_dek(&new_kek, &dek)?;

        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE vault_meta
             SET salt = ?1, wrapped_dek = ?2, mem_cost_kib = ?3, time_cost = ?4, parallelism = ?5, updated_at = ?6
             WHERE id = 1",
            params![
                new_salt.as_slice(),
                new_wrapped,
                self.kdf_params.mem_cost_kib,
                self.kdf_params.time_cost,
                self.kdf_params.parallelism,
                Utc::now().to_rfc3339(),
            ],
        )
        .map_err(|e| DomainError::Storage(format!("failed to rotate master password: {e}")))?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Host Inventory & Encrypted Credentials
    // -------------------------------------------------------------------------

    pub fn create_host(&self, input: CreateHostInput) -> Result<HostProfile, DomainError> {
        validate_host_fields(
            input.protocol,
            &input.name,
            &input.hostname,
            input.port,
            &input.username,
        )?;

        let id = Uuid::new_v4();
        let now = Utc::now();

        let EncryptedCredentials {
            password_ct,
            private_key_ct,
            passphrase_ct,
        } = self.with_cipher(|cipher| {
            encrypt_credentials_for_create(
                cipher,
                id,
                input.protocol,
                input.auth_kind,
                input.password.as_deref(),
                input.private_key_pem.as_deref(),
                input.passphrase.as_deref(),
            )
        })?;

        let tags_json = serde_json::to_string(&input.tags)
            .map_err(|e| DomainError::Storage(format!("failed to serialize tags: {e}")))?;

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO hosts (id, name, group_name, tags_json, protocol, hostname, port, username, auth_kind, jump_host_id, record_audit, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                id.to_string(),
                input.name.trim(),
                input.group_name.trim(),
                tags_json,
                input.protocol.as_str(),
                input.hostname.trim(),
                i64::from(input.port),
                input.username.trim(),
                input.auth_kind.as_str(),
                input.jump_host_id.map(|u| u.to_string()),
                i64::from(input.record_audit),
                now.to_rfc3339(),
                now.to_rfc3339(),
            ],
        )
        .map_err(|e| DomainError::Storage(format!("failed to insert host: {e}")))?;

        conn.execute(
            "INSERT INTO credentials (host_id, password_ct, private_key_ct, passphrase_ct, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id.to_string(),
                password_ct,
                private_key_ct,
                passphrase_ct,
                now.to_rfc3339(),
            ],
        )
        .map_err(|e| DomainError::Storage(format!("failed to insert credentials: {e}")))?;

        Ok(HostProfile {
            id,
            name: input.name.trim().to_string(),
            group_name: input.group_name.trim().to_string(),
            tags: input.tags,
            protocol: input.protocol,
            hostname: input.hostname.trim().to_string(),
            port: input.port,
            username: input.username.trim().to_string(),
            auth_kind: input.auth_kind,
            jump_host_id: input.jump_host_id,
            record_audit: input.record_audit,
            created_at: now,
            updated_at: now,
        })
    }

    /// Creates a host profile with empty/unset credentials (used by `~/.ssh/config` import and
    /// metadata-only local sync so no fake placeholder password is ever stored or transmitted).
    /// Attempting to connect before setting credentials fails safely in `resolve_host`.
    pub fn create_host_metadata_only(
        &self,
        input: CreateHostInput,
        forced_id: Option<Uuid>,
    ) -> Result<HostProfile, DomainError> {
        validate_host_fields(
            input.protocol,
            &input.name,
            &input.hostname,
            input.port,
            &input.username,
        )?;

        let id = forced_id.unwrap_or_else(Uuid::new_v4);
        let now = Utc::now();
        let tags_json = serde_json::to_string(&input.tags)
            .map_err(|e| DomainError::Storage(format!("failed to serialize tags: {e}")))?;

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO hosts (id, name, group_name, tags_json, protocol, hostname, port, username, auth_kind, jump_host_id, record_audit, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                id.to_string(),
                input.name.trim(),
                input.group_name.trim(),
                tags_json,
                input.protocol.as_str(),
                input.hostname.trim(),
                i64::from(input.port),
                input.username.trim(),
                input.auth_kind.as_str(),
                input.jump_host_id.map(|u| u.to_string()),
                i64::from(input.record_audit),
                now.to_rfc3339(),
                now.to_rfc3339(),
            ],
        )
        .map_err(|e| DomainError::Storage(format!("failed to insert imported host: {e}")))?;

        conn.execute(
            "INSERT INTO credentials (host_id, password_ct, private_key_ct, passphrase_ct, updated_at)
             VALUES (?1, NULL, NULL, NULL, ?2)",
            params![id.to_string(), now.to_rfc3339()],
        )
        .map_err(|e| DomainError::Storage(format!("failed to insert empty credentials row: {e}")))?;

        Ok(HostProfile {
            id,
            name: input.name.trim().to_string(),
            group_name: input.group_name.trim().to_string(),
            tags: input.tags,
            protocol: input.protocol,
            hostname: input.hostname.trim().to_string(),
            port: input.port,
            username: input.username.trim().to_string(),
            auth_kind: input.auth_kind,
            jump_host_id: input.jump_host_id,
            record_audit: input.record_audit,
            created_at: now,
            updated_at: now,
        })
    }

    pub(crate) fn overwrite_host_credentials(
        &self,
        host_id: Uuid,
        password: Option<&str>,
        private_key_pem: Option<&str>,
        passphrase: Option<&str>,
    ) -> Result<(), DomainError> {
        let (pw_ct, key_ct, pp_ct) = self.with_cipher(|cipher| {
            let pw = match password.filter(|s| !s.is_empty()) {
                Some(p) => {
                    Some(cipher.encrypt_with_aad(p.as_bytes(), &cred_aad(host_id, "password"))?)
                }
                None => None,
            };
            let key = match private_key_pem.filter(|s| !s.trim().is_empty()) {
                Some(k) => {
                    Some(cipher.encrypt_with_aad(k.as_bytes(), &cred_aad(host_id, "private_key"))?)
                }
                None => None,
            };
            let pp = match passphrase.filter(|s| !s.is_empty()) {
                Some(p) => {
                    Some(cipher.encrypt_with_aad(p.as_bytes(), &cred_aad(host_id, "passphrase"))?)
                }
                None => None,
            };
            Ok((pw, key, pp))
        })?;

        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE credentials
             SET password_ct = COALESCE(?1, password_ct),
                 private_key_ct = COALESCE(?2, private_key_ct),
                 passphrase_ct = COALESCE(?3, passphrase_ct),
                 updated_at = ?4
             WHERE host_id = ?5",
            params![
                pw_ct,
                key_ct,
                pp_ct,
                Utc::now().to_rfc3339(),
                host_id.to_string()
            ],
        )
        .map_err(|e| DomainError::Storage(format!("failed to restore synced credentials: {e}")))?;
        Ok(())
    }

    pub fn update_host(&self, input: UpdateHostInput) -> Result<HostProfile, DomainError> {
        validate_host_fields(
            input.protocol,
            &input.name,
            &input.hostname,
            input.port,
            &input.username,
        )?;
        if input.jump_host_id == Some(input.id) {
            return Err(DomainError::CyclicJumpChain(vec![input.id]));
        }

        // Verify vault is unlocked and pre-encrypt any newly provided secrets.
        let new_password_ct = match input.password.as_deref() {
            Some(p) if !p.is_empty() => Some(self.with_cipher(|c| {
                c.encrypt_with_aad(p.as_bytes(), &cred_aad(input.id, "password"))
            })?),
            _ => None,
        };
        let new_key_ct = match input.private_key_pem.as_deref() {
            Some(k) if !k.is_empty() => Some(self.with_cipher(|c| {
                c.encrypt_with_aad(k.as_bytes(), &cred_aad(input.id, "private_key"))
            })?),
            _ => None,
        };
        let new_passphrase_ct = match input.passphrase.as_deref() {
            Some(pp) if !pp.is_empty() => Some(self.with_cipher(|c| {
                c.encrypt_with_aad(pp.as_bytes(), &cred_aad(input.id, "passphrase"))
            })?),
            _ => None,
        };

        let existing = self.get_host(input.id)?;
        let now = Utc::now();
        let tags_json = serde_json::to_string(&input.tags)
            .map_err(|e| DomainError::Storage(format!("failed to serialize tags: {e}")))?;

        {
            let conn = self.lock_conn()?;
            conn.execute(
                "UPDATE hosts
                 SET name = ?1, group_name = ?2, tags_json = ?3, protocol = ?4, hostname = ?5, port = ?6,
                     username = ?7, auth_kind = ?8, jump_host_id = ?9, record_audit = ?10, updated_at = ?11
                 WHERE id = ?12",
                params![
                    input.name.trim(),
                    input.group_name.trim(),
                    tags_json,
                    input.protocol.as_str(),
                    input.hostname.trim(),
                    i64::from(input.port),
                    input.username.trim(),
                    input.auth_kind.as_str(),
                    input.jump_host_id.map(|u| u.to_string()),
                    i64::from(input.record_audit),
                    now.to_rfc3339(),
                    input.id.to_string(),
                ],
            )
            .map_err(|e| DomainError::Storage(format!("failed to update host: {e}")))?;

            if let Some(ct) = new_password_ct {
                conn.execute(
                    "UPDATE credentials SET password_ct = ?1, updated_at = ?2 WHERE host_id = ?3",
                    params![ct, now.to_rfc3339(), input.id.to_string()],
                )
                .map_err(|e| DomainError::Storage(format!("failed to update password: {e}")))?;
            }
            if let Some(ct) = new_key_ct {
                conn.execute(
                    "UPDATE credentials SET private_key_ct = ?1, updated_at = ?2 WHERE host_id = ?3",
                    params![ct, now.to_rfc3339(), input.id.to_string()],
                )
                .map_err(|e| DomainError::Storage(format!("failed to update private key: {e}")))?;
            }
            if let Some(ct) = new_passphrase_ct {
                conn.execute(
                    "UPDATE credentials SET passphrase_ct = ?1, updated_at = ?2 WHERE host_id = ?3",
                    params![ct, now.to_rfc3339(), input.id.to_string()],
                )
                .map_err(|e| DomainError::Storage(format!("failed to update passphrase: {e}")))?;
            }
        }

        // Validate that updated jump_host_id did not introduce a cycle.
        if input.jump_host_id.is_some()
            && let Err(e) = self.resolve_jump_chain(input.id)
        {
            // Rollback jump_host_id on cycle detection
            let conn = self.lock_conn()?;
            let _ = conn.execute(
                "UPDATE hosts SET jump_host_id = ?1 WHERE id = ?2",
                params![
                    existing.jump_host_id.map(|u| u.to_string()),
                    input.id.to_string()
                ],
            );
            return Err(e);
        }

        self.get_host(input.id)
    }

    pub fn delete_host(&self, host_id: Uuid) -> Result<(), DomainError> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "DELETE FROM hosts WHERE id = ?1",
                params![host_id.to_string()],
            )
            .map_err(|e| DomainError::Storage(format!("failed to delete host: {e}")))?;
        if affected == 0 {
            return Err(DomainError::NotFound(format!("host {host_id}")));
        }
        Ok(())
    }

    pub fn list_hosts(&self) -> Result<Vec<HostProfile>, DomainError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, group_name, tags_json, protocol, hostname, port, username, auth_kind, jump_host_id, record_audit, created_at, updated_at
                 FROM hosts ORDER BY group_name ASC, name ASC",
            )
            .map_err(|e| DomainError::Storage(format!("failed to query hosts: {e}")))?;

        let rows = stmt
            .query_map([], map_host_row)
            .map_err(|e| DomainError::Storage(format!("failed to read host rows: {e}")))?;

        let mut hosts = Vec::new();
        for row in rows {
            hosts.push(row.map_err(|e| DomainError::Storage(format!("row error: {e}")))??);
        }
        Ok(hosts)
    }

    pub fn get_host(&self, host_id: Uuid) -> Result<HostProfile, DomainError> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT id, name, group_name, tags_json, protocol, hostname, port, username, auth_kind, jump_host_id, record_audit, created_at, updated_at
             FROM hosts WHERE id = ?1",
            params![host_id.to_string()],
            map_host_row,
        )
        .optional()
        .map_err(|e| DomainError::Storage(format!("failed to fetch host: {e}")))?
        .ok_or_else(|| DomainError::NotFound(format!("host {host_id}")))?
    }

    /// Decrypts credentials for a single host when the vault is unlocked.
    pub fn resolve_host(&self, host_id: Uuid) -> Result<ResolvedHost, DomainError> {
        let profile = self.get_host(host_id)?;
        let creds = {
            let conn = self.lock_conn()?;
            conn.query_row(
                "SELECT password_ct, private_key_ct, passphrase_ct FROM credentials WHERE host_id = ?1",
                params![host_id.to_string()],
                |r| {
                    Ok(EncryptedCredentials {
                        password_ct: r.get(0)?,
                        private_key_ct: r.get(1)?,
                        passphrase_ct: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(|e| DomainError::Storage(format!("failed to read credentials: {e}")))?
            .ok_or_else(|| DomainError::NotFound(format!("credentials for host {host_id}")))?
        };
        let EncryptedCredentials {
            password_ct: pw_ct,
            private_key_ct: key_ct,
            passphrase_ct: pp_ct,
        } = creds;

        let credential = self.with_cipher(|cipher| match profile.auth_kind {
            AuthKind::Password => match pw_ct {
                Some(ct) => {
                    let pt = cipher.decrypt_with_aad(&ct, &cred_aad(host_id, "password"))?;
                    let pw = String::from_utf8(pt.to_vec())
                        .map_err(|e| DomainError::Crypto(format!("invalid utf8 password: {e}")))?;
                    Ok(ResolvedCredential::Password(Zeroizing::new(pw)))
                }
                None if !matches!(profile.protocol, ProtocolKind::Ssh | ProtocolKind::Sftp) => {
                    Ok(ResolvedCredential::Password(Zeroizing::new(String::new())))
                }
                None => Err(DomainError::Validation(format!(
                    "host {} missing password",
                    profile.name
                ))),
            },
            AuthKind::PrivateKey => {
                let ct = key_ct.ok_or_else(|| {
                    DomainError::Validation(format!("host {} missing private key", profile.name))
                })?;
                let pt = cipher.decrypt_with_aad(&ct, &cred_aad(host_id, "private_key"))?;
                let pem = String::from_utf8(pt.to_vec())
                    .map_err(|e| DomainError::Crypto(format!("invalid utf8 private key: {e}")))?;
                let passphrase = match pp_ct {
                    Some(pp_bytes) => {
                        let pp_pt =
                            cipher.decrypt_with_aad(&pp_bytes, &cred_aad(host_id, "passphrase"))?;
                        let s = String::from_utf8(pp_pt.to_vec()).map_err(|e| {
                            DomainError::Crypto(format!("invalid utf8 passphrase: {e}"))
                        })?;
                        Some(Zeroizing::new(s))
                    }
                    None => None,
                };
                Ok(ResolvedCredential::PrivateKey {
                    pem: Zeroizing::new(pem),
                    passphrase,
                })
            }
        })?;

        Ok(ResolvedHost {
            profile,
            credential,
        })
    }

    /// Resolves the ordered jump chain `[bastion_1, ..., bastion_n, target]` with DAG cycle detection.
    pub fn resolve_jump_chain(
        &self,
        target_host_id: Uuid,
    ) -> Result<Vec<ResolvedHost>, DomainError> {
        let mut visited = HashSet::new();
        let mut order_ids = Vec::new();
        let mut current = Some(target_host_id);

        while let Some(id) = current {
            if !visited.insert(id) {
                order_ids.push(id);
                return Err(DomainError::CyclicJumpChain(order_ids));
            }
            let host = self.get_host(id)?;
            order_ids.push(id);
            current = host.jump_host_id;
        }

        // Reverse so hops run outermost bastion -> ... -> target
        order_ids.reverse();
        let mut resolved = Vec::with_capacity(order_ids.len());
        for id in order_ids {
            resolved.push(self.resolve_host(id)?);
        }
        Ok(resolved)
    }

    // -------------------------------------------------------------------------
    // Known Hosts (TOFU + MITM Detection)
    // -------------------------------------------------------------------------

    pub fn check_known_host(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
        fingerprint: &str,
    ) -> Result<HostKeyCheck, DomainError> {
        let conn = self.lock_conn()?;
        let existing: Option<String> = conn
            .query_row(
                "SELECT fingerprint FROM known_hosts WHERE host = ?1 AND port = ?2 AND key_type = ?3",
                params![host, i64::from(port), key_type],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(format!("failed to query known_hosts: {e}")))?;

        match existing {
            None => Ok(HostKeyCheck::UnknownFirstUse),
            Some(expected) if expected == fingerprint => {
                let _ = conn.execute(
                    "UPDATE known_hosts SET last_seen_at = ?1 WHERE host = ?2 AND port = ?3 AND key_type = ?4",
                    params![Utc::now().to_rfc3339(), host, i64::from(port), key_type],
                );
                Ok(HostKeyCheck::Trusted)
            }
            Some(expected) => Ok(HostKeyCheck::Mismatch {
                expected_fingerprint: expected,
            }),
        }
    }

    pub fn trust_known_host(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
        fingerprint: &str,
    ) -> Result<(), DomainError> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO known_hosts (host, port, key_type, fingerprint, first_seen_at, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(host, port, key_type) DO UPDATE SET fingerprint = excluded.fingerprint, last_seen_at = excluded.last_seen_at",
            params![host, i64::from(port), key_type, fingerprint, now, now],
        )
        .map_err(|e| DomainError::Storage(format!("failed to trust host key: {e}")))?;
        Ok(())
    }

    pub fn list_known_hosts(&self) -> Result<Vec<KnownHostRecord>, DomainError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT host, port, key_type, fingerprint, first_seen_at, last_seen_at
                 FROM known_hosts ORDER BY host ASC, port ASC",
            )
            .map_err(|e| DomainError::Storage(format!("failed to query known_hosts: {e}")))?;
        let rows = stmt
            .query_map([], |r| {
                let port: i64 = r.get(1)?;
                let first_str: String = r.get(4)?;
                let last_str: String = r.get(5)?;
                Ok((
                    r.get::<_, String>(0)?,
                    port,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    first_str,
                    last_str,
                ))
            })
            .map_err(|e| DomainError::Storage(format!("failed to read known_hosts: {e}")))?;

        let mut out = Vec::new();
        for row in rows {
            let (host, port, key_type, fingerprint, first_str, last_str) =
                row.map_err(|e| DomainError::Storage(format!("row error: {e}")))?;
            out.push(KnownHostRecord {
                host,
                port: u16::try_from(port).unwrap_or(22),
                key_type,
                fingerprint,
                first_seen_at: parse_rfc3339(&first_str)?,
                last_seen_at: parse_rfc3339(&last_str)?,
            });
        }
        Ok(out)
    }

    pub fn remove_known_host(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
    ) -> Result<(), DomainError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM known_hosts WHERE host = ?1 AND port = ?2 AND key_type = ?3",
            params![host, i64::from(port), key_type],
        )
        .map_err(|e| DomainError::Storage(format!("failed to remove known_host: {e}")))?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Saved Tunnels & Audit Session Index
    // -------------------------------------------------------------------------

    pub fn save_tunnel(&self, spec: &TunnelSpec) -> Result<(), DomainError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO tunnels (id, host_id, name, local_addr, local_port, remote_host, remote_port)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, local_addr = excluded.local_addr,
               local_port = excluded.local_port, remote_host = excluded.remote_host, remote_port = excluded.remote_port",
            params![
                spec.id.to_string(),
                spec.host_id.to_string(),
                spec.name,
                spec.local_addr,
                i64::from(spec.local_port),
                spec.remote_host,
                i64::from(spec.remote_port),
            ],
        )
        .map_err(|e| DomainError::Storage(format!("failed to save tunnel: {e}")))?;
        Ok(())
    }

    pub fn list_tunnels(&self, host_id: Option<Uuid>) -> Result<Vec<TunnelSpec>, DomainError> {
        let conn = self.lock_conn()?;
        let query = if host_id.is_some() {
            "SELECT id, host_id, name, local_addr, local_port, remote_host, remote_port FROM tunnels WHERE host_id = ?1 ORDER BY name ASC"
        } else {
            "SELECT id, host_id, name, local_addr, local_port, remote_host, remote_port FROM tunnels ORDER BY name ASC"
        };
        let mut stmt = conn
            .prepare(query)
            .map_err(|e| DomainError::Storage(format!("failed to prepare tunnels query: {e}")))?;
        let mut out = Vec::new();
        let mapper = |r: &rusqlite::Row<'_>| -> rusqlite::Result<(String, String, String, String, i64, String, i64)> {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        };

        let raw_rows: Vec<_> = if let Some(hid) = host_id {
            stmt.query_map(params![hid.to_string()], mapper)
                .map_err(|e| DomainError::Storage(format!("query tunnels error: {e}")))?
                .collect()
        } else {
            stmt.query_map([], mapper)
                .map_err(|e| DomainError::Storage(format!("query tunnels error: {e}")))?
                .collect()
        };

        for row in raw_rows {
            let (id, hid, name, local_addr, local_port, remote_host, remote_port) =
                row.map_err(|e| DomainError::Storage(format!("tunnel row error: {e}")))?;
            out.push(TunnelSpec {
                id: parse_uuid(&id)?,
                host_id: parse_uuid(&hid)?,
                name,
                local_addr,
                local_port: u16::try_from(local_port).unwrap_or(0),
                remote_host,
                remote_port: u16::try_from(remote_port).unwrap_or(80),
            });
        }
        Ok(out)
    }

    pub fn delete_tunnel(&self, tunnel_id: Uuid) -> Result<(), DomainError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM tunnels WHERE id = ?1",
            params![tunnel_id.to_string()],
        )
        .map_err(|e| DomainError::Storage(format!("failed to delete tunnel: {e}")))?;
        Ok(())
    }

    pub fn insert_audit_session(&self, meta: &AuditSessionMeta) -> Result<(), DomainError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO audit_sessions (id, host_id, host_name, started_at, ended_at, width, height, file_path, size_bytes, duration_secs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                meta.id.to_string(),
                meta.host_id.to_string(),
                meta.host_name,
                meta.started_at.to_rfc3339(),
                meta.ended_at.map(|t| t.to_rfc3339()),
                i64::from(meta.width),
                i64::from(meta.height),
                meta.file_path,
                meta.size_bytes as i64,
                meta.duration_secs,
            ],
        )
        .map_err(|e| DomainError::Storage(format!("failed to insert audit session: {e}")))?;
        Ok(())
    }

    pub fn finish_audit_session(
        &self,
        id: Uuid,
        ended_at: DateTime<Utc>,
        size_bytes: u64,
        duration_secs: f64,
    ) -> Result<(), DomainError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE audit_sessions SET ended_at = ?1, size_bytes = ?2, duration_secs = ?3 WHERE id = ?4",
            params![
                ended_at.to_rfc3339(),
                size_bytes as i64,
                duration_secs,
                id.to_string()
            ],
        )
        .map_err(|e| DomainError::Storage(format!("failed to finish audit session: {e}")))?;
        Ok(())
    }

    pub fn list_audit_sessions(&self) -> Result<Vec<AuditSessionMeta>, DomainError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, host_id, host_name, started_at, ended_at, width, height, file_path, size_bytes, duration_secs
                 FROM audit_sessions ORDER BY started_at DESC",
            )
            .map_err(|e| DomainError::Storage(format!("failed to query audit sessions: {e}")))?;

        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, f64>(9)?,
                ))
            })
            .map_err(|e| DomainError::Storage(format!("failed to read audit sessions: {e}")))?;

        let mut out = Vec::new();
        for row in rows {
            let (id, hid, host_name, started, ended, w, h, path, size, dur) =
                row.map_err(|e| DomainError::Storage(format!("audit row error: {e}")))?;
            out.push(AuditSessionMeta {
                id: parse_uuid(&id)?,
                host_id: parse_uuid(&hid)?,
                host_name,
                started_at: parse_rfc3339(&started)?,
                ended_at: match ended {
                    Some(s) => Some(parse_rfc3339(&s)?),
                    None => None,
                },
                width: u16::try_from(w).unwrap_or(120),
                height: u16::try_from(h).unwrap_or(32),
                file_path: path,
                size_bytes: u64::try_from(size).unwrap_or(0),
                duration_secs: dur,
            });
        }
        Ok(out)
    }

    pub fn delete_audit_session(&self, id: Uuid) -> Result<Option<String>, DomainError> {
        let conn = self.lock_conn()?;
        let path: Option<String> = conn
            .query_row(
                "SELECT file_path FROM audit_sessions WHERE id = ?1",
                params![id.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(format!("failed to lookup audit session: {e}")))?;
        conn.execute(
            "DELETE FROM audit_sessions WHERE id = ?1",
            params![id.to_string()],
        )
        .map_err(|e| DomainError::Storage(format!("failed to delete audit session: {e}")))?;
        Ok(path)
    }

    // -------------------------------------------------------------------------
    // Persisted Application Settings (Available even while Vault is Locked)
    // -------------------------------------------------------------------------

    pub fn load_settings(&self) -> Result<AppSettings, DomainError> {
        let conn = self.lock_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings_v1'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(format!("failed to load settings: {e}")))?;

        match raw {
            Some(json) => serde_json::from_str(&json).map_err(|e| {
                DomainError::Storage(format!("failed to deserialize app settings: {e}"))
            }),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), DomainError> {
        let json = serde_json::to_string(settings)
            .map_err(|e| DomainError::Storage(format!("failed to serialize app settings: {e}")))?;
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO app_settings (key, value_json, updated_at)
             VALUES ('app_settings_v1', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![json, Utc::now().to_rfc3339()],
        )
        .map_err(|e| DomainError::Storage(format!("failed to save app settings: {e}")))?;
        Ok(())
    }

    pub fn load_snippets(&self) -> Result<Vec<CommandSnippet>, DomainError> {
        let conn = self.lock_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'snippets_v1'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(format!("failed to load snippets: {e}")))?;

        match raw {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| DomainError::Storage(format!("failed to deserialize snippets: {e}"))),
            None => Ok(default_snippets()),
        }
    }

    pub fn save_snippets(&self, snippets: &[CommandSnippet]) -> Result<(), DomainError> {
        let json = serde_json::to_string(snippets)
            .map_err(|e| DomainError::Storage(format!("failed to serialize snippets: {e}")))?;
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO app_settings (key, value_json, updated_at)
             VALUES ('snippets_v1', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![json, Utc::now().to_rfc3339()],
        )
        .map_err(|e| DomainError::Storage(format!("failed to save snippets: {e}")))?;
        Ok(())
    }

    pub fn set_keychain_enabled(&self, enable: bool) -> Result<bool, DomainError> {
        let mut enabled = false;
        if enable {
            if !self.keychain.is_available() {
                return Err(DomainError::Keychain(
                    "OS keychain store is unavailable on this platform".into(),
                ));
            }
            self.with_cipher(|cipher| self.keychain.save_dek(cipher.dek_bytes()))?;
            enabled = true;
        } else {
            let _ = self.keychain.delete_dek();
        }
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE vault_meta SET keychain_enabled = ?1, updated_at = ?2 WHERE id = 1",
            params![i64::from(enabled), Utc::now().to_rfc3339()],
        )
        .map_err(|e| DomainError::Storage(format!("failed to update keychain setting: {e}")))?;
        Ok(enabled)
    }

    fn read_meta(&self) -> Result<Option<VaultMetaRow>, DomainError> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT salt, wrapped_dek, mem_cost_kib, time_cost, parallelism, keychain_enabled FROM vault_meta WHERE id = 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, Vec<u8>>(1)?,
                        r.get::<_, u32>(2)?,
                        r.get::<_, u32>(3)?,
                        r.get::<_, u32>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| DomainError::Storage(format!("failed to read vault_meta: {e}")))?;

        let Some((salt_vec, wrapped_dek, mem_cost_kib, time_cost, parallelism, kc)) = row else {
            return Ok(None);
        };
        if salt_vec.len() != 16 {
            return Err(DomainError::Crypto("stored salt has invalid length".into()));
        }
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&salt_vec);
        Ok(Some(VaultMetaRow {
            salt,
            wrapped_dek,
            kdf_params: KdfParams {
                mem_cost_kib,
                time_cost,
                parallelism,
            },
            keychain_enabled: kc != 0,
        }))
    }
}

struct VaultMetaRow {
    salt: [u8; 16],
    wrapped_dek: Vec<u8>,
    kdf_params: KdfParams,
    keychain_enabled: bool,
}

fn cred_aad(host_id: Uuid, field: &str) -> Vec<u8> {
    format!("{host_id}:{field}").into_bytes()
}

struct EncryptedCredentials {
    password_ct: Option<Vec<u8>>,
    private_key_ct: Option<Vec<u8>>,
    passphrase_ct: Option<Vec<u8>>,
}

fn encrypt_credentials_for_create(
    cipher: &VaultCipher,
    host_id: Uuid,
    protocol: ProtocolKind,
    auth_kind: AuthKind,
    password: Option<&str>,
    private_key_pem: Option<&str>,
    passphrase: Option<&str>,
) -> Result<EncryptedCredentials, DomainError> {
    let requires_secret = matches!(protocol, ProtocolKind::Ssh | ProtocolKind::Sftp);
    match auth_kind {
        AuthKind::Password => match password.filter(|s| !s.is_empty()) {
            Some(pw) => {
                let ct = cipher.encrypt_with_aad(pw.as_bytes(), &cred_aad(host_id, "password"))?;
                Ok(EncryptedCredentials {
                    password_ct: Some(ct),
                    private_key_ct: None,
                    passphrase_ct: None,
                })
            }
            None if !requires_secret => Ok(EncryptedCredentials {
                password_ct: None,
                private_key_ct: None,
                passphrase_ct: None,
            }),
            None => Err(DomainError::Validation("password is required".into())),
        },
        AuthKind::PrivateKey => {
            let pem = private_key_pem
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| DomainError::Validation("private key PEM is required".into()))?;
            let key_ct =
                cipher.encrypt_with_aad(pem.as_bytes(), &cred_aad(host_id, "private_key"))?;
            let pp_ct = match passphrase.filter(|s| !s.is_empty()) {
                Some(pp) => {
                    Some(cipher.encrypt_with_aad(pp.as_bytes(), &cred_aad(host_id, "passphrase"))?)
                }
                None => None,
            };
            Ok(EncryptedCredentials {
                password_ct: None,
                private_key_ct: Some(key_ct),
                passphrase_ct: pp_ct,
            })
        }
    }
}

fn validate_host_fields(
    protocol: ProtocolKind,
    name: &str,
    hostname: &str,
    port: u16,
    username: &str,
) -> Result<(), DomainError> {
    if name.trim().is_empty() {
        return Err(DomainError::Validation("host name cannot be empty".into()));
    }
    if protocol == ProtocolKind::Local {
        return Ok(());
    }
    if hostname.trim().is_empty() {
        return Err(DomainError::Validation("hostname cannot be empty".into()));
    }
    if port == 0 {
        return Err(DomainError::Validation("port must be 1..=65535".into()));
    }
    if matches!(protocol, ProtocolKind::Ssh | ProtocolKind::Sftp) && username.trim().is_empty() {
        return Err(DomainError::Validation("username cannot be empty".into()));
    }
    Ok(())
}

fn map_host_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Result<HostProfile, DomainError>> {
    let id_str: String = r.get(0)?;
    let name: String = r.get(1)?;
    let group_name: String = r.get(2)?;
    let tags_json: String = r.get(3)?;
    let protocol_str: String = r.get(4)?;
    let hostname: String = r.get(5)?;
    let port: i64 = r.get(6)?;
    let username: String = r.get(7)?;
    let auth_kind_str: String = r.get(8)?;
    let jump_str: Option<String> = r.get(9)?;
    let record_audit: i64 = r.get(10)?;
    let created_str: String = r.get(11)?;
    let updated_str: String = r.get(12)?;

    let parsed = (|| -> Result<HostProfile, DomainError> {
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let protocol = ProtocolKind::parse(&protocol_str).unwrap_or(ProtocolKind::Ssh);
        let auth_kind = AuthKind::parse(&auth_kind_str)
            .ok_or_else(|| DomainError::Storage(format!("invalid auth_kind: {auth_kind_str}")))?;
        let jump_host_id = match jump_str {
            Some(s) => Some(parse_uuid(&s)?),
            None => None,
        };
        Ok(HostProfile {
            id: parse_uuid(&id_str)?,
            name,
            group_name,
            tags,
            protocol,
            hostname,
            port: u16::try_from(port).unwrap_or(protocol.default_port()),
            username,
            auth_kind,
            jump_host_id,
            record_audit: record_audit != 0,
            created_at: parse_rfc3339(&created_str)?,
            updated_at: parse_rfc3339(&updated_str)?,
        })
    })();
    Ok(parsed)
}

fn default_snippets() -> Vec<CommandSnippet> {
    let presets = [
        (
            "System Overview",
            "uname -a && uptime && free -h",
            "System",
            true,
        ),
        ("Disk Usage", "df -hT", "System", true),
        (
            "Top Processes",
            "ps aux --sort=-%cpu | head -n 15",
            "System",
            true,
        ),
        ("Listening Ports", "ss -tulnp", "Network", true),
        (
            "Docker Containers",
            "docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'",
            "Docker",
            true,
        ),
        ("Follow Journal", "journalctl -n 50 -f", "Logs", false),
    ];
    presets
        .into_iter()
        .enumerate()
        .map(
            |(idx, (name, command, category, auto_enter))| CommandSnippet {
                id: Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0100 + idx as u128),
                name: name.into(),
                command: command.into(),
                category: category.into(),
                auto_enter,
            },
        )
        .collect()
}

fn parse_uuid(s: &str) -> Result<Uuid, DomainError> {
    Uuid::parse_str(s).map_err(|e| DomainError::Storage(format!("invalid uuid '{s}': {e}")))
}

fn parse_rfc3339(s: &str) -> Result<DateTime<Utc>, DomainError> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| DomainError::Storage(format!("invalid timestamp '{s}': {e}")))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::keychain::MemoryKeychainStore;

    fn test_vault() -> VaultService {
        VaultService::open_in_memory(
            Arc::new(MemoryKeychainStore::available()),
            KdfParams::fast_for_tests(),
        )
        .expect("in-memory vault")
    }

    #[test]
    fn vault_lifecycle_keychain_and_password_rotation() {
        let vault = test_vault();
        assert_eq!(vault.status().expect("status"), VaultStatus::Uninitialized);

        let st = vault.initialize("master-pass-123", true).expect("init");
        assert_eq!(
            st,
            VaultStatus::Unlocked {
                keychain_enabled: true
            }
        );

        let created = vault
            .create_host(CreateHostInput {
                name: "prod-web-01".into(),
                group_name: "Production".into(),
                tags: vec!["web".into(), "linux".into()],
                protocol: ProtocolKind::Ssh,
                hostname: "10.0.1.10".into(),
                port: 22,
                username: "ops".into(),
                auth_kind: AuthKind::Password,
                password: Some("s3cr3t!".into()),
                private_key_pem: None,
                passphrase: None,
                jump_host_id: None,
                record_audit: true,
            })
            .expect("create host");

        // Lock clears in-memory DEK -> resolving fails
        vault.lock().expect("lock");
        assert!(matches!(
            vault.resolve_host(created.id),
            Err(DomainError::VaultLocked)
        ));

        // Keychain unlock succeeds seamlessly
        assert!(vault.try_unlock_with_keychain().expect("kc unlock"));
        let resolved = vault.resolve_host(created.id).expect("resolve host");
        match resolved.credential {
            ResolvedCredential::Password(p) => assert_eq!(p.as_str(), "s3cr3t!"),
            _ => panic!("expected password credential"),
        }

        // Rotate master password & verify unlocking with new password still decrypts existing host
        vault
            .change_master_password("master-pass-123", "new-master-pass-456")
            .expect("rotate");
        vault.lock().expect("lock2");
        assert!(matches!(
            vault.unlock_with_password("master-pass-123", None),
            Err(DomainError::InvalidMasterPassword)
        ));
        vault
            .unlock_with_password("new-master-pass-456", None)
            .expect("unlock new");
        let resolved2 = vault
            .resolve_host(created.id)
            .expect("resolve after rotate");
        match resolved2.credential {
            ResolvedCredential::Password(p) => assert_eq!(p.as_str(), "s3cr3t!"),
            _ => panic!("expected password"),
        }
    }

    #[test]
    fn jump_chain_resolution_and_cycle_rejection() {
        let vault = test_vault();
        vault.initialize("master-pass-123", false).expect("init");

        let bastion = vault
            .create_host(CreateHostInput {
                name: "bastion".into(),
                group_name: "Edge".into(),
                tags: vec![],
                protocol: ProtocolKind::Ssh,
                hostname: "127.0.0.1".into(),
                port: 2221,
                username: "ops".into(),
                auth_kind: AuthKind::Password,
                password: Some("p1".into()),
                private_key_pem: None,
                passphrase: None,
                jump_host_id: None,
                record_audit: true,
            })
            .expect("bastion");

        let target = vault
            .create_host(CreateHostInput {
                name: "target-b".into(),
                group_name: "Internal".into(),
                tags: vec![],
                protocol: ProtocolKind::Ssh,
                hostname: "target-b".into(),
                port: 22,
                username: "ops".into(),
                auth_kind: AuthKind::Password,
                password: Some("p2".into()),
                private_key_pem: None,
                passphrase: None,
                jump_host_id: Some(bastion.id),
                record_audit: true,
            })
            .expect("target");

        let chain = vault.resolve_jump_chain(target.id).expect("chain");
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].profile.name, "bastion");
        assert_eq!(chain[1].profile.name, "target-b");

        // Attempting to make bastion jump through target must fail with CyclicJumpChain!
        let err = vault
            .update_host(UpdateHostInput {
                id: bastion.id,
                name: bastion.name.clone(),
                group_name: bastion.group_name.clone(),
                tags: vec![],
                protocol: bastion.protocol,
                hostname: bastion.hostname.clone(),
                port: bastion.port,
                username: bastion.username.clone(),
                auth_kind: bastion.auth_kind,
                password: None,
                private_key_pem: None,
                passphrase: None,
                jump_host_id: Some(target.id),
                record_audit: true,
            })
            .expect_err("cycle must be rejected");
        assert!(matches!(err, DomainError::CyclicJumpChain(_)));
    }

    #[test]
    fn known_hosts_tofu_and_mitm_mismatch_detection() {
        let vault = test_vault();
        assert_eq!(
            vault
                .check_known_host("10.0.0.1", 22, "ssh-ed25519", "SHA256:aaa")
                .expect("check 1"),
            HostKeyCheck::UnknownFirstUse
        );

        vault
            .trust_known_host("10.0.0.1", 22, "ssh-ed25519", "SHA256:aaa")
            .expect("trust");

        assert_eq!(
            vault
                .check_known_host("10.0.0.1", 22, "ssh-ed25519", "SHA256:aaa")
                .expect("check 2"),
            HostKeyCheck::Trusted
        );

        assert_eq!(
            vault
                .check_known_host("10.0.0.1", 22, "ssh-ed25519", "SHA256:EVIL")
                .expect("check 3"),
            HostKeyCheck::Mismatch {
                expected_fingerprint: "SHA256:aaa".into()
            }
        );
    }

    #[test]
    fn app_settings_persist_even_when_vault_locked() {
        let vault = test_vault();
        let default_cfg = vault.load_settings().expect("default settings");
        assert_eq!(default_cfg.general.locale, kitessh_domain::Locale::ZhCn);
        assert_eq!(default_cfg.terminal.font_size, 13.5);

        let mut updated = default_cfg;
        updated.general.locale = kitessh_domain::Locale::EnUs;
        updated.terminal.font_size = 15.0;
        updated.security.auto_lock_minutes = 15;
        vault.save_settings(&updated).expect("save settings");

        let reloaded = vault.load_settings().expect("reload settings");
        assert_eq!(reloaded, updated);

        // Command snippets load defaults and round-trip edits
        let defaults = vault.load_snippets().expect("default snippets");
        assert!(!defaults.is_empty());
        let mut custom = defaults;
        custom.push(CommandSnippet {
            id: Uuid::new_v4(),
            name: "Nginx Reload".into(),
            command: "sudo nginx -t && sudo systemctl reload nginx".into(),
            category: "Web".into(),
            auto_enter: false,
        });
        vault.save_snippets(&custom).expect("save snippets");
        assert_eq!(vault.load_snippets().expect("reload snippets"), custom);
    }

    #[test]
    fn passwordless_quickstart_and_o1_master_password_upgrade() {
        let vault = test_vault();
        assert!(!vault.has_master_password().expect("no pw initially"));

        // 1. Auto-initialize passwordless vault
        let st = vault
            .initialize_or_unlock_passwordless()
            .expect("passwordless init");
        assert!(matches!(st, VaultStatus::Unlocked { .. }));
        assert!(!vault.has_master_password().expect("still passwordless"));

        // 2. Store an encrypted host credential
        let host = vault
            .create_host(CreateHostInput {
                name: "quick-node".into(),
                group_name: "Lab".into(),
                tags: vec![],
                protocol: ProtocolKind::Ssh,
                hostname: "127.0.0.1".into(),
                port: 2222,
                username: "ops".into(),
                auth_kind: AuthKind::Password,
                password: Some("secret-123".into()),
                private_key_pem: None,
                passphrase: None,
                jump_host_id: None,
                record_audit: true,
            })
            .expect("create host");

        // 3. Re-lock and verify passwordless auto-unlock works seamlessly
        vault.lock().expect("lock");
        let st2 = vault
            .initialize_or_unlock_passwordless()
            .expect("auto unlock");
        assert!(matches!(st2, VaultStatus::Unlocked { .. }));
        let resolved = vault.resolve_host(host.id).expect("resolve");
        assert!(matches!(
            resolved.credential,
            ResolvedCredential::Password(ref p) if p.as_str() == "secret-123"
        ));

        // 4. Upgrade to full Argon2id Master Password in O(1) without losing credentials
        vault
            .change_master_password("", "my-strong-passphrase")
            .expect("upgrade to master password");
        assert!(vault.has_master_password().expect("now password protected"));

        // 5. Once Master Password is set, passwordless unlock must NOT bypass lock
        vault.lock().expect("lock after upgrade");
        let st3 = vault
            .initialize_or_unlock_passwordless()
            .expect("must remain locked");
        assert!(matches!(st3, VaultStatus::Locked { .. }));

        // 6. Unlock with the new Master Password and verify credential still decrypts!
        vault
            .unlock_with_password("my-strong-passphrase", None)
            .expect("unlock with master password");
        let resolved2 = vault.resolve_host(host.id).expect("resolve after upgrade");
        assert!(matches!(
            resolved2.credential,
            ResolvedCredential::Password(ref p) if p.as_str() == "secret-123"
        ));
    }
}
