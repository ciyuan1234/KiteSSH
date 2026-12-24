use crate::{AppSettings, CommandSnippet, HostProfile, KnownHostRecord, PlatformOs, TunnelSpec};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const SYNC_BUNDLE_VERSION: u8 = 1;

/// User-consented scope controlling exactly which datasets enter a local-first sync bundle.
/// Credentials are strictly excluded by default and require explicit opt-in + transfer passphrase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncScope {
    pub include_hosts: bool,
    pub include_snippets: bool,
    pub include_tunnels: bool,
    pub include_settings: bool,
    pub include_known_hosts: bool,
    pub include_credentials: bool,
}

impl Default for SyncScope {
    fn default() -> Self {
        Self {
            include_hosts: true,
            include_snippets: true,
            include_tunnels: true,
            include_settings: false,
            include_known_hosts: false,
            include_credentials: false,
        }
    }
}

/// Deterministic conflict policy chosen explicitly by the user after inspecting the preview diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncConflictPolicy {
    #[default]
    KeepLocal,
    PreferIncoming,
    KeepBoth,
}

/// Argon2id + AES-256-GCM encrypted credentials container for optional offline transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedCredentialsBlob {
    pub salt_b64: String,
    pub mem_cost_kib: u32,
    pub time_cost: u32,
    pub parallelism: u32,
    pub ciphertext_b64: String,
}

/// Portable, auditable local-first sync package exchanged via local files / AirDrop / Syncthing / LAN.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncBundle {
    pub format_version: u8,
    pub exported_at: DateTime<Utc>,
    pub source_device: String,
    pub source_os: PlatformOs,
    pub scope: SyncScope,
    #[serde(default)]
    pub hosts: Vec<HostProfile>,
    #[serde(default)]
    pub snippets: Vec<CommandSnippet>,
    #[serde(default)]
    pub tunnels: Vec<TunnelSpec>,
    #[serde(default)]
    pub known_hosts: Vec<KnownHostRecord>,
    #[serde(default)]
    pub settings: Option<AppSettings>,
    #[serde(default)]
    pub encrypted_credentials: Option<EncryptedCredentialsBlob>,
}

/// Single conflicting record surfaced before any local data is modified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictItem {
    pub entity_type: String,
    pub id: String,
    pub name: String,
    pub local_updated_at: String,
    pub incoming_updated_at: String,
    pub changed_fields: Vec<String>,
}

/// Dry-run diff computed prior to user consent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreviewReport {
    pub format_version: u8,
    pub source_device: String,
    pub source_os: PlatformOs,
    pub exported_at: DateTime<Utc>,
    pub has_encrypted_credentials: bool,
    pub credentials_unlocked: bool,
    pub hosts_to_add: usize,
    pub hosts_unchanged: usize,
    pub host_conflicts: Vec<SyncConflictItem>,
    pub snippets_to_add: usize,
    pub tunnels_to_add: usize,
    pub known_hosts_to_add: usize,
    pub will_update_settings: bool,
}

/// Summary returned after an explicitly confirmed local-first merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncApplyResult {
    pub hosts_added: usize,
    pub hosts_updated: usize,
    pub hosts_kept_both: usize,
    pub hosts_skipped: usize,
    pub credentials_restored: usize,
    pub snippets_merged: usize,
    pub tunnels_merged: usize,
    pub known_hosts_merged: usize,
    pub settings_updated: bool,
}
