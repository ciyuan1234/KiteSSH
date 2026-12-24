use crate::{
    VaultService,
    crypto::{KdfParams, decrypt_raw, derive_kek, encrypt_raw, generate_salt},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use chrono::Utc;
use kitessh_domain::{
    CreateHostInput, DomainError, EncryptedCredentialsBlob, HostProfile, PlatformOs,
    ResolvedCredential, SYNC_BUNDLE_VERSION, SyncApplyResult, SyncBundle, SyncConflictItem,
    SyncConflictPolicy, SyncPreviewReport, SyncScope, UpdateHostInput,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;
use zeroize::Zeroizing;

const SYNC_CREDS_AAD: &[u8] = b"kitessh:sync:credentials:v1";
const MIN_SYNC_PASSPHRASE_LEN: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncCredentialRecord {
    host_id: Uuid,
    password: Option<String>,
    private_key_pem: Option<String>,
    passphrase: Option<String>,
}

impl VaultService {
    /// Exports a local-first sync bundle with explicit user-consented scope.
    /// Credentials are strictly excluded unless `scope.include_credentials == true` AND
    /// a transfer passphrase (>= 12 chars) is provided to encrypt them via Argon2id + AES-256-GCM.
    pub fn export_sync_bundle(
        &self,
        scope: SyncScope,
        source_device: String,
        source_os: PlatformOs,
        transfer_passphrase: Option<&str>,
    ) -> Result<SyncBundle, DomainError> {
        let hosts = if scope.include_hosts {
            self.list_hosts()?
        } else {
            Vec::new()
        };
        let snippets = if scope.include_snippets {
            self.load_snippets()?
        } else {
            Vec::new()
        };
        let tunnels = if scope.include_tunnels {
            self.list_tunnels(None)?
        } else {
            Vec::new()
        };
        let known_hosts = if scope.include_known_hosts {
            self.list_known_hosts()?
        } else {
            Vec::new()
        };
        let settings = if scope.include_settings {
            Some(self.load_settings()?)
        } else {
            None
        };

        let encrypted_credentials = if scope.include_credentials {
            let pass = transfer_passphrase
                .filter(|p| p.chars().count() >= MIN_SYNC_PASSPHRASE_LEN)
                .ok_or_else(|| {
                    DomainError::Validation(format!(
                        "transfer passphrase must be at least {MIN_SYNC_PASSPHRASE_LEN} characters when including credentials"
                    ))
                })?;

            let mut cred_records = Vec::new();
            for host in &hosts {
                if let Ok(resolved) = self.resolve_host(host.id) {
                    match resolved.credential {
                        ResolvedCredential::Password(pw) if !pw.is_empty() => {
                            cred_records.push(SyncCredentialRecord {
                                host_id: host.id,
                                password: Some(pw.to_string()),
                                private_key_pem: None,
                                passphrase: None,
                            });
                        }
                        ResolvedCredential::PrivateKey { pem, passphrase } => {
                            cred_records.push(SyncCredentialRecord {
                                host_id: host.id,
                                password: None,
                                private_key_pem: Some(pem.to_string()),
                                passphrase: passphrase.map(|p| p.to_string()),
                            });
                        }
                        _ => {}
                    }
                }
            }

            let plaintext = Zeroizing::new(serde_json::to_vec(&cred_records).map_err(|e| {
                DomainError::Storage(format!("failed to serialize sync credentials: {e}"))
            })?);
            let salt = generate_salt();
            let kdf = self.kdf_params();
            let kek = derive_kek(pass, &salt, kdf)?;
            let ciphertext = encrypt_raw(&kek, &plaintext, SYNC_CREDS_AAD)?;

            Some(EncryptedCredentialsBlob {
                salt_b64: BASE64.encode(salt),
                mem_cost_kib: kdf.mem_cost_kib,
                time_cost: kdf.time_cost,
                parallelism: kdf.parallelism,
                ciphertext_b64: BASE64.encode(ciphertext),
            })
        } else {
            None
        };

        Ok(SyncBundle {
            format_version: SYNC_BUNDLE_VERSION,
            exported_at: Utc::now(),
            source_device,
            source_os,
            scope,
            hosts,
            snippets,
            tunnels,
            known_hosts,
            settings,
            encrypted_credentials,
        })
    }

    /// Computes a dry-run diff of an incoming sync bundle without mutating local state.
    pub fn preview_sync_bundle(
        &self,
        bundle: &SyncBundle,
        transfer_passphrase: Option<&str>,
    ) -> Result<SyncPreviewReport, DomainError> {
        validate_bundle_version(bundle)?;

        let has_encrypted_credentials = bundle.encrypted_credentials.is_some();
        let credentials_unlocked = if let Some(blob) = &bundle.encrypted_credentials {
            if let Some(pass) = transfer_passphrase.filter(|s| !s.is_empty()) {
                let _ = decrypt_sync_credentials(blob, pass)?;
                true
            } else {
                false
            }
        } else {
            false
        };

        let local_hosts = self.list_hosts()?;
        let local_by_id: HashMap<Uuid, &HostProfile> =
            local_hosts.iter().map(|h| (h.id, h)).collect();

        let mut hosts_to_add = 0usize;
        let mut hosts_unchanged = 0usize;
        let mut host_conflicts = Vec::new();

        for incoming in &bundle.hosts {
            match local_by_id.get(&incoming.id) {
                None => hosts_to_add += 1,
                Some(local) => {
                    let changed = diff_host_fields(local, incoming);
                    if changed.is_empty() {
                        hosts_unchanged += 1;
                    } else {
                        host_conflicts.push(SyncConflictItem {
                            entity_type: "host".into(),
                            id: incoming.id.to_string(),
                            name: incoming.name.clone(),
                            local_updated_at: local.updated_at.to_rfc3339(),
                            incoming_updated_at: incoming.updated_at.to_rfc3339(),
                            changed_fields: changed,
                        });
                    }
                }
            }
        }

        let local_snippet_ids: HashSet<Uuid> =
            self.load_snippets()?.into_iter().map(|s| s.id).collect();
        let snippets_to_add = bundle
            .snippets
            .iter()
            .filter(|s| !local_snippet_ids.contains(&s.id))
            .count();

        let local_tunnel_ids: HashSet<Uuid> =
            self.list_tunnels(None)?.into_iter().map(|t| t.id).collect();
        let tunnels_to_add = bundle
            .tunnels
            .iter()
            .filter(|t| !local_tunnel_ids.contains(&t.id))
            .count();

        let local_kh: HashSet<(String, u16, String)> = self
            .list_known_hosts()?
            .into_iter()
            .map(|k| (k.host, k.port, k.key_type))
            .collect();
        let known_hosts_to_add = bundle
            .known_hosts
            .iter()
            .filter(|k| !local_kh.contains(&(k.host.clone(), k.port, k.key_type.clone())))
            .count();

        Ok(SyncPreviewReport {
            format_version: bundle.format_version,
            source_device: bundle.source_device.clone(),
            source_os: bundle.source_os,
            exported_at: bundle.exported_at,
            has_encrypted_credentials,
            credentials_unlocked,
            hosts_to_add,
            hosts_unchanged,
            host_conflicts,
            snippets_to_add,
            tunnels_to_add,
            known_hosts_to_add,
            will_update_settings: bundle.settings.is_some(),
        })
    }

    /// Applies an incoming sync bundle under the user's explicit conflict policy.
    pub fn apply_sync_bundle(
        &self,
        bundle: &SyncBundle,
        policy: SyncConflictPolicy,
        transfer_passphrase: Option<&str>,
    ) -> Result<SyncApplyResult, DomainError> {
        validate_bundle_version(bundle)?;

        let decrypted_creds: HashMap<Uuid, SyncCredentialRecord> =
            if let Some(blob) = &bundle.encrypted_credentials {
                if let Some(pass) = transfer_passphrase.filter(|s| !s.is_empty()) {
                    decrypt_sync_credentials(blob, pass)?
                        .into_iter()
                        .map(|c| (c.host_id, c))
                        .collect()
                } else {
                    HashMap::new()
                }
            } else {
                HashMap::new()
            };

        let local_hosts = self.list_hosts()?;
        let local_by_id: HashMap<Uuid, HostProfile> =
            local_hosts.into_iter().map(|h| (h.id, h)).collect();

        let mut hosts_added = 0usize;
        let mut hosts_updated = 0usize;
        let mut hosts_kept_both = 0usize;
        let mut hosts_skipped = 0usize;
        let mut credentials_restored = 0usize;

        // First pass: create/update hosts without jump links that might point to not-yet-inserted hosts.
        let mut pending_jumps: Vec<(Uuid, Uuid)> = Vec::new();
        let mut id_remap: HashMap<Uuid, Uuid> = HashMap::new();

        for incoming in &bundle.hosts {
            let cred = decrypted_creds.get(&incoming.id);
            match local_by_id.get(&incoming.id) {
                None => {
                    let created = self.create_host_metadata_only(
                        CreateHostInput {
                            name: incoming.name.clone(),
                            group_name: incoming.group_name.clone(),
                            tags: incoming.tags.clone(),
                            protocol: incoming.protocol,
                            hostname: incoming.hostname.clone(),
                            port: incoming.port,
                            username: incoming.username.clone(),
                            auth_kind: incoming.auth_kind,
                            password: None,
                            private_key_pem: None,
                            passphrase: None,
                            jump_host_id: None,
                            record_audit: incoming.record_audit,
                        },
                        Some(incoming.id),
                    )?;
                    if let Some(c) = cred {
                        self.overwrite_host_credentials(
                            created.id,
                            c.password.as_deref(),
                            c.private_key_pem.as_deref(),
                            c.passphrase.as_deref(),
                        )?;
                        credentials_restored += 1;
                    }
                    if let Some(jid) = incoming.jump_host_id {
                        pending_jumps.push((created.id, jid));
                    }
                    id_remap.insert(incoming.id, created.id);
                    hosts_added += 1;
                }
                Some(local) => {
                    let changed = diff_host_fields(local, incoming);
                    if changed.is_empty() {
                        if let Some(c) = cred {
                            self.overwrite_host_credentials(
                                local.id,
                                c.password.as_deref(),
                                c.private_key_pem.as_deref(),
                                c.passphrase.as_deref(),
                            )?;
                            credentials_restored += 1;
                        }
                        hosts_skipped += 1;
                        continue;
                    }
                    match policy {
                        SyncConflictPolicy::KeepLocal => {
                            hosts_skipped += 1;
                        }
                        SyncConflictPolicy::PreferIncoming => {
                            self.update_host(UpdateHostInput {
                                id: incoming.id,
                                name: incoming.name.clone(),
                                group_name: incoming.group_name.clone(),
                                tags: incoming.tags.clone(),
                                protocol: incoming.protocol,
                                hostname: incoming.hostname.clone(),
                                port: incoming.port,
                                username: incoming.username.clone(),
                                auth_kind: incoming.auth_kind,
                                password: cred.and_then(|c| c.password.clone()),
                                private_key_pem: cred.and_then(|c| c.private_key_pem.clone()),
                                passphrase: cred.and_then(|c| c.passphrase.clone()),
                                jump_host_id: None,
                                record_audit: incoming.record_audit,
                            })?;
                            if cred.is_some() {
                                credentials_restored += 1;
                            }
                            if let Some(jid) = incoming.jump_host_id {
                                pending_jumps.push((incoming.id, jid));
                            }
                            hosts_updated += 1;
                        }
                        SyncConflictPolicy::KeepBoth => {
                            let new_id = Uuid::new_v4();
                            let created = self.create_host_metadata_only(
                                CreateHostInput {
                                    name: format!("{} (synced)", incoming.name),
                                    group_name: incoming.group_name.clone(),
                                    tags: incoming.tags.clone(),
                                    protocol: incoming.protocol,
                                    hostname: incoming.hostname.clone(),
                                    port: incoming.port,
                                    username: incoming.username.clone(),
                                    auth_kind: incoming.auth_kind,
                                    password: None,
                                    private_key_pem: None,
                                    passphrase: None,
                                    jump_host_id: None,
                                    record_audit: incoming.record_audit,
                                },
                                Some(new_id),
                            )?;
                            if let Some(c) = cred {
                                self.overwrite_host_credentials(
                                    created.id,
                                    c.password.as_deref(),
                                    c.private_key_pem.as_deref(),
                                    c.passphrase.as_deref(),
                                )?;
                                credentials_restored += 1;
                            }
                            if let Some(jid) = incoming.jump_host_id {
                                pending_jumps.push((created.id, jid));
                            }
                            id_remap.insert(incoming.id, created.id);
                            hosts_kept_both += 1;
                        }
                    }
                }
            }
        }

        // Second pass: restore ProxyJump references safely (cycle-checked by update_host).
        let current_ids: HashSet<Uuid> = self.list_hosts()?.into_iter().map(|h| h.id).collect();
        for (host_id, raw_jump_id) in pending_jumps {
            let target_jump = id_remap.get(&raw_jump_id).copied().unwrap_or(raw_jump_id);
            if current_ids.contains(&target_jump)
                && target_jump != host_id
                && let Ok(h) = self.get_host(host_id)
            {
                let _ = self.update_host(UpdateHostInput {
                    id: h.id,
                    name: h.name,
                    group_name: h.group_name,
                    tags: h.tags,
                    protocol: h.protocol,
                    hostname: h.hostname,
                    port: h.port,
                    username: h.username,
                    auth_kind: h.auth_kind,
                    password: None,
                    private_key_pem: None,
                    passphrase: None,
                    jump_host_id: Some(target_jump),
                    record_audit: h.record_audit,
                });
            }
        }

        // Merge command snippets (deduplicated by id; PreferIncoming replaces existing)
        let mut snippets_merged = 0usize;
        if !bundle.snippets.is_empty() {
            let mut local_snippets = self.load_snippets()?;
            let mut by_id: HashMap<Uuid, usize> = local_snippets
                .iter()
                .enumerate()
                .map(|(i, s)| (s.id, i))
                .collect();
            for inc in &bundle.snippets {
                if let Some(&idx) = by_id.get(&inc.id) {
                    if policy == SyncConflictPolicy::PreferIncoming && local_snippets[idx] != *inc {
                        local_snippets[idx] = inc.clone();
                        snippets_merged += 1;
                    }
                } else {
                    by_id.insert(inc.id, local_snippets.len());
                    local_snippets.push(inc.clone());
                    snippets_merged += 1;
                }
            }
            if snippets_merged > 0 {
                self.save_snippets(&local_snippets)?;
            }
        }

        // Merge tunnel specs whose host_id exists locally
        let mut tunnels_merged = 0usize;
        let local_tunnels: HashSet<Uuid> =
            self.list_tunnels(None)?.into_iter().map(|t| t.id).collect();
        for tun in &bundle.tunnels {
            let mapped_host = id_remap.get(&tun.host_id).copied().unwrap_or(tun.host_id);
            if !current_ids.contains(&mapped_host) {
                continue;
            }
            if !local_tunnels.contains(&tun.id) || policy == SyncConflictPolicy::PreferIncoming {
                let mut spec = tun.clone();
                spec.host_id = mapped_host;
                self.save_tunnel(&spec)?;
                tunnels_merged += 1;
            }
        }

        // Merge known_hosts strictly: NEVER overwrite an existing mismatched fingerprint silently!
        let mut known_hosts_merged = 0usize;
        for kh in &bundle.known_hosts {
            if matches!(
                self.check_known_host(&kh.host, kh.port, &kh.key_type, &kh.fingerprint)?,
                kitessh_domain::HostKeyCheck::UnknownFirstUse
            ) {
                self.trust_known_host(&kh.host, kh.port, &kh.key_type, &kh.fingerprint)?;
                known_hosts_merged += 1;
            }
        }

        let settings_updated = if let Some(inc_settings) = &bundle.settings {
            self.save_settings(inc_settings)?;
            true
        } else {
            false
        };

        Ok(SyncApplyResult {
            hosts_added,
            hosts_updated,
            hosts_kept_both,
            hosts_skipped,
            credentials_restored,
            snippets_merged,
            tunnels_merged,
            known_hosts_merged,
            settings_updated,
        })
    }
}

fn validate_bundle_version(bundle: &SyncBundle) -> Result<(), DomainError> {
    if bundle.format_version != SYNC_BUNDLE_VERSION {
        return Err(DomainError::Validation(format!(
            "unsupported sync bundle version {} (expected {SYNC_BUNDLE_VERSION})",
            bundle.format_version
        )));
    }
    Ok(())
}

fn decrypt_sync_credentials(
    blob: &EncryptedCredentialsBlob,
    passphrase: &str,
) -> Result<Vec<SyncCredentialRecord>, DomainError> {
    let salt_vec = BASE64
        .decode(&blob.salt_b64)
        .map_err(|e| DomainError::Crypto(format!("invalid sync salt base64: {e}")))?;
    if salt_vec.len() != 16 {
        return Err(DomainError::Crypto("invalid sync salt length".into()));
    }
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&salt_vec);

    let ct = BASE64
        .decode(&blob.ciphertext_b64)
        .map_err(|e| DomainError::Crypto(format!("invalid sync ciphertext base64: {e}")))?;

    let kdf = KdfParams {
        mem_cost_kib: blob.mem_cost_kib.max(1024),
        time_cost: blob.time_cost.max(1),
        parallelism: blob.parallelism.max(1),
    };
    let kek = derive_kek(passphrase, &salt, kdf)?;
    let plain =
        decrypt_raw(&kek, &ct, SYNC_CREDS_AAD).map_err(|_| DomainError::InvalidMasterPassword)?;
    serde_json::from_slice(&plain)
        .map_err(|e| DomainError::Crypto(format!("invalid decrypted sync credentials JSON: {e}")))
}

fn diff_host_fields(local: &HostProfile, incoming: &HostProfile) -> Vec<String> {
    let mut changed = Vec::new();
    if local.name != incoming.name {
        changed.push("name".into());
    }
    if local.group_name != incoming.group_name {
        changed.push("groupName".into());
    }
    if local.protocol != incoming.protocol {
        changed.push("protocol".into());
    }
    if local.hostname != incoming.hostname {
        changed.push("hostname".into());
    }
    if local.port != incoming.port {
        changed.push("port".into());
    }
    if local.username != incoming.username {
        changed.push("username".into());
    }
    if local.auth_kind != incoming.auth_kind {
        changed.push("authKind".into());
    }
    if local.jump_host_id != incoming.jump_host_id {
        changed.push("jumpHostId".into());
    }
    if local.record_audit != incoming.record_audit {
        changed.push("recordAudit".into());
    }
    changed
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::MemoryKeychainStore;
    use kitessh_domain::{AuthKind, ProtocolKind};
    use std::sync::Arc;

    fn make_vault() -> VaultService {
        let v = VaultService::open_in_memory(
            Arc::new(MemoryKeychainStore::unavailable()),
            KdfParams::fast_for_tests(),
        )
        .expect("vault");
        v.initialize_or_unlock_passwordless().expect("unlock");
        v
    }

    #[test]
    fn metadata_sync_never_leaks_credentials_and_handles_conflicts() {
        let src = make_vault();
        let host = src
            .create_host(CreateHostInput {
                name: "prod-api".into(),
                group_name: "Prod".into(),
                tags: vec!["web".into()],
                protocol: ProtocolKind::Ssh,
                hostname: "10.1.0.10".into(),
                port: 22,
                username: "ops".into(),
                auth_kind: AuthKind::Password,
                password: Some("ultra-secret-password-99".into()),
                private_key_pem: None,
                passphrase: None,
                jump_host_id: None,
                record_audit: false,
            })
            .expect("host");

        let bundle = src
            .export_sync_bundle(
                SyncScope::default(),
                "mac-1".into(),
                PlatformOs::Macos,
                None,
            )
            .expect("export");
        assert!(bundle.encrypted_credentials.is_none());
        let json = serde_json::to_string(&bundle).expect("json");
        assert!(!json.contains("ultra-secret-password-99"));

        // Import into a clean destination device
        let dst = make_vault();
        let preview = dst.preview_sync_bundle(&bundle, None).expect("preview");
        assert_eq!(preview.hosts_to_add, 1);
        assert!(preview.host_conflicts.is_empty());

        let applied = dst
            .apply_sync_bundle(&bundle, SyncConflictPolicy::KeepLocal, None)
            .expect("apply");
        assert_eq!(applied.hosts_added, 1);
        assert_eq!(applied.credentials_restored, 0);
        // Connecting to metadata-only synced host fails cleanly (never plants fake password)
        assert!(dst.resolve_host(host.id).is_err());

        // Modify source host port and re-export -> conflict detected
        src.update_host(UpdateHostInput {
            id: host.id,
            name: host.name.clone(),
            group_name: host.group_name.clone(),
            tags: host.tags.clone(),
            protocol: host.protocol,
            hostname: host.hostname.clone(),
            port: 2222,
            username: host.username.clone(),
            auth_kind: host.auth_kind,
            password: None,
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("update");
        let bundle2 = src
            .export_sync_bundle(
                SyncScope::default(),
                "mac-1".into(),
                PlatformOs::Macos,
                None,
            )
            .expect("export2");
        let preview2 = dst.preview_sync_bundle(&bundle2, None).expect("preview2");
        assert_eq!(preview2.host_conflicts.len(), 1);
        assert_eq!(preview2.host_conflicts[0].changed_fields, vec!["port"]);

        // KeepBoth keeps local port 22 AND adds a synced copy with port 2222
        let kept_both = dst
            .apply_sync_bundle(&bundle2, SyncConflictPolicy::KeepBoth, None)
            .expect("keep both");
        assert_eq!(kept_both.hosts_kept_both, 1);
        assert_eq!(dst.list_hosts().expect("hosts").len(), 2);
        assert_eq!(dst.get_host(host.id).expect("orig").port, 22);

        // PreferIncoming updates the original host port to 2222
        let updated = dst
            .apply_sync_bundle(&bundle2, SyncConflictPolicy::PreferIncoming, None)
            .expect("prefer incoming");
        assert_eq!(updated.hosts_updated, 1);
        assert_eq!(dst.get_host(host.id).expect("updated").port, 2222);
    }

    #[test]
    fn encrypted_credentials_sync_roundtrip_and_tamper_rejection() {
        let src = make_vault();
        let host = src
            .create_host(CreateHostInput {
                name: "db-01".into(),
                group_name: "DB".into(),
                tags: vec![],
                protocol: ProtocolKind::Ssh,
                hostname: "10.2.0.5".into(),
                port: 22,
                username: "dba".into(),
                auth_kind: AuthKind::Password,
                password: Some("db-pass-42!".into()),
                private_key_pem: None,
                passphrase: None,
                jump_host_id: None,
                record_audit: false,
            })
            .expect("host");

        let scope = SyncScope {
            include_credentials: true,
            ..SyncScope::default()
        };
        // Short passphrase rejected
        assert!(
            src.export_sync_bundle(
                scope.clone(),
                "mac".into(),
                PlatformOs::Macos,
                Some("short")
            )
            .is_err()
        );

        let pass = "correct-horse-battery-staple";
        let bundle = src
            .export_sync_bundle(scope, "mac".into(), PlatformOs::Macos, Some(pass))
            .expect("encrypted export");
        assert!(bundle.encrypted_credentials.is_some());
        let json = serde_json::to_string(&bundle).expect("json");
        assert!(!json.contains("db-pass-42!"));

        let dst = make_vault();
        // Wrong passphrase rejected on preview
        assert!(matches!(
            dst.preview_sync_bundle(&bundle, Some("wrong-passphrase-1234")),
            Err(DomainError::InvalidMasterPassword)
        ));

        // Tampered ciphertext rejected
        let mut tampered = bundle.clone();
        if let Some(ref mut blob) = tampered.encrypted_credentials {
            let mut raw = BASE64.decode(&blob.ciphertext_b64).expect("b64");
            let last = raw.len() - 1;
            raw[last] ^= 0xFF;
            blob.ciphertext_b64 = BASE64.encode(raw);
        }
        assert!(matches!(
            dst.preview_sync_bundle(&tampered, Some(pass)),
            Err(DomainError::InvalidMasterPassword)
        ));

        // Valid passphrase unlocks preview and restores credential under dst's own vault DEK
        let preview = dst
            .preview_sync_bundle(&bundle, Some(pass))
            .expect("preview ok");
        assert!(preview.credentials_unlocked);

        let res = dst
            .apply_sync_bundle(&bundle, SyncConflictPolicy::KeepLocal, Some(pass))
            .expect("apply ok");
        assert_eq!(res.credentials_restored, 1);
        let resolved = dst.resolve_host(host.id).expect("resolve synced");
        assert!(matches!(
            resolved.credential,
            ResolvedCredential::Password(ref p) if p.as_str() == "db-pass-42!"
        ));
    }

    #[test]
    fn known_hosts_sync_never_overwrites_existing_mismatched_fingerprint() {
        let src = make_vault();
        src.trust_known_host("10.0.0.9", 22, "ssh-ed25519", "SHA256:INCOMING")
            .expect("trust src");
        let bundle = src
            .export_sync_bundle(
                SyncScope {
                    include_hosts: false,
                    include_snippets: false,
                    include_tunnels: false,
                    include_settings: false,
                    include_known_hosts: true,
                    include_credentials: false,
                },
                "mac".into(),
                PlatformOs::Macos,
                None,
            )
            .expect("export");

        let dst = make_vault();
        dst.trust_known_host("10.0.0.9", 22, "ssh-ed25519", "SHA256:PINNED_LOCAL")
            .expect("trust dst");

        let res = dst
            .apply_sync_bundle(&bundle, SyncConflictPolicy::PreferIncoming, None)
            .expect("apply");
        assert_eq!(res.known_hosts_merged, 0);
        // Pinned local key remains untouched (anti-MITM invariant)
        assert_eq!(
            dst.check_known_host("10.0.0.9", 22, "ssh-ed25519", "SHA256:PINNED_LOCAL")
                .expect("check"),
            kitessh_domain::HostKeyCheck::Trusted
        );
    }
}
